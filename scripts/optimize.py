#!/usr/bin/env python3
"""Train a profile-guided Blood build and check it against ordinary -O2.

Run from the checkout root. Supply representative projects as positional
arguments to replace the default training set. All documents must be
supported by the native engine. The candidate is installed only after the
baseline and candidate PDFs match on training and validation inputs.
"""
import argparse
import hashlib
import os
from pathlib import Path
import shutil
import struct
import subprocess
import sys
import tempfile

from hillclimb import math_workloads, varied


def workloads(root):
    # Exercise parsing and typesetting across a range of text and math
    # densities. Keep the checked-in small and math fixtures as holdouts.
    yield Path("fixtures/large.typ")
    yield varied(root, False)
    yield varied(root, True)
    for path, _ in math_workloads(root):
        if path.stem in ("math-mixed", "math-unique"):
            yield path
    table = root / "table.typ"
    table.write_text(
        '#set page(numbering:"1 / 1", header:[Report])\n'
        '#let rows = range(120)\n'
        '#table(columns: 2, table.header([Item], [Value]),'
        '..rows.map(i => ([Row #i], [#(i * i)])).flatten())\n',
        encoding="utf-8",
    )
    yield table


def digest(exe, src, env):
    data = subprocess.check_output(
        [exe, "build", src, "--engine", "native", "-o", "-"],
        env=env, stderr=subprocess.PIPE,
    )
    if not data.startswith(b"%PDF-") or not data.rstrip().endswith(b"%%EOF"):
        raise SystemExit(f"Invalid PDF from {exe} for {src}")
    return hashlib.sha256(data).digest()


def static_pie(path):
    """Check the Linux ELF64 image for PIE without a dynamic loader."""
    with path.open("rb") as f:
        header = f.read(64)
        if len(header) != 64 or not header.startswith(b"\x7fELF\x02\x01"):
            return False
        if struct.unpack_from("<H", header, 16)[0] != 3:  # ET_DYN
            return False
        offset, = struct.unpack_from("<Q", header, 32)
        size, count = struct.unpack_from("<HH", header, 54)
        if size < 56 or not count:
            return False
        for i in range(count):
            f.seek(offset + i * size)
            entry = f.read(4)
            if len(entry) != 4 or entry == b"\x03\0\0\0":  # PT_INTERP
                return False
    return True


def optimize(args, root):
    raw = root / "counts"
    raw.mkdir()
    env = dict(os.environ, SOURCE_DATE_EPOCH="1700000000")
    training = args.inputs or list(workloads(root))
    checks = list(dict.fromkeys([*training, Path("fixtures/small.typ"), Path("fixtures/math.typ")]))

    def compile_variant(name, *flags):
        path = root / name
        print(f"Building {name}", flush=True)
        build_env = env
        if name == "candidate" and args.static_pie:
            # Route the final link through Clang. Blood otherwise invokes
            # ld.lld directly using its cached dynamic-link recipe.
            options = (env.get("CCC_OVERRIDE_OPTIONS", "") + " +-static-pie").strip()
            build_env = dict(env, BLOOD_DIRECT_LD="0", CCC_OVERRIDE_OPTIONS=options)
        subprocess.run([args.blood, "build", "--release", "--opt", "2", *flags, "-o", path],
                       env=build_env, check=True)
        return path

    baseline = compile_variant("baseline")
    expected = {src: digest(baseline, src, env) for src in checks}
    # Changing LTO between the two PGO builds makes some counters stale.
    lto = ("--lto", args.lto)
    trainer = compile_variant("instrumented", *lto, "--pgo", f"generate={raw}")
    # %m merges counts for compatible binaries across invocations.
    train_env = dict(env, LLVM_PROFILE_FILE=str(raw / "%m.profraw"))
    for src in training:
        print(f"Profiling {src.name}", flush=True)
        subprocess.run([trainer, "bench", src, "-n", str(args.iterations), "--json"],
                       env=train_env, check=True, stdout=subprocess.DEVNULL)
    profiles = sorted(raw.glob("*.profraw"))
    if not profiles:
        raise SystemExit("No profile data from the instrumented executable")
    merged = root / "merged.profdata"
    subprocess.run([args.profdata, "merge", *profiles, "-o", merged], check=True)
    candidate = compile_variant("candidate", *lto, "--pgo", f"use={merged}")
    if args.static_pie and not static_pie(candidate):
        raise SystemExit("Linker did not produce a static PIE. Check Clang and the static C libraries.")
    for src in checks:
        if digest(candidate, src, env) != expected[src]:
            raise SystemExit(f"Profile-guided PDF differs for {src}")
    os.replace(candidate, args.output)
    print(f"Verified {len(checks)} byte-identical PDFs and installed {args.output}")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("inputs", type=Path, nargs="*")
    parser.add_argument("--blood", default="blood")
    parser.add_argument("--profdata", default=os.environ.get("LLVM_PROFDATA", "llvm-profdata"))
    parser.add_argument("--lto", choices=("off", "thin", "full"), default="thin",
                        help="link-time optimization for both profile builds (default: thin)")
    parser.add_argument("-n", "--iterations", type=int, default=11)
    parser.add_argument("--static-pie", action="store_true",
                        help="link the final Blood executable as a static PIE on Linux with Clang")
    parser.add_argument("-o", "--output", type=Path, default=Path("typrst-pgo"))
    args = parser.parse_args()
    if args.static_pie and not sys.platform.startswith("linux"):
        parser.error("--static-pie requires Linux")
    if args.iterations < 1:
        parser.error("iterations must be positive")
    for exe in (args.blood, args.profdata):
        if not shutil.which(exe):
            parser.error(f"missing executable {exe}")
    if args.output.is_symlink() or (args.output.exists() and
            (not args.output.is_file() or not os.access(args.output, os.X_OK))):
        parser.error(f"output would replace a symlink or non-executable file: {args.output}")
    if not args.output.parent.is_dir():
        parser.error(f"missing output directory {args.output.parent}")
    for path in args.inputs:
        if not path.is_file() or path.resolve() == args.output.resolve():
            parser.error(f"invalid training input {path}")
    if not Path("package.blood").exists():
        parser.error("run from the project root")
    # Keep the candidate on the same filesystem for atomic replacement.
    with tempfile.TemporaryDirectory(dir=args.output.absolute().parent) as tmp:
        try:
            optimize(args, Path(tmp))
        except subprocess.CalledProcessError as error:
            if error.stderr:
                print(error.stderr.decode(errors="replace"))
            raise SystemExit(f"Command failed with status {error.returncode}: {error.cmd}") from error


if __name__ == "__main__":
    main()
