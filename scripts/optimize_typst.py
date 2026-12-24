#!/usr/bin/env python3
"""Build a machine-local, profile-guided Typst 0.15.1 for the fallback engine.

Run from the Typrst checkout with an unmodified Typst checkout and a matching
reference CLI. Pass representative projects that need the official engine.
The training and validation documents must compile with the reference CLI.
"""
import argparse
import difflib
import hashlib
import os
from pathlib import Path
import shutil
import subprocess
import tempfile


def output(*cmd, **kwargs):
    return subprocess.check_output(cmd, text=True, **kwargs).strip()


def render(exe, src, env):
    proc = subprocess.run([exe, "compile", src, "-", "-f", "pdf", "--jobs", "1"],
                          capture_output=True, env=env)
    if proc.returncode or not proc.stdout.startswith(b"%PDF-") or not proc.stdout.rstrip().endswith(b"%%EOF"):
        raise SystemExit(f"{exe} failed on {src}\n{proc.stderr.decode(errors='replace')}")
    return hashlib.sha256(proc.stdout).digest(), proc.stderr


def optimize(args, root):
    tool = dict(line.split(": ", 1) for line in output("rustc", "-vV").splitlines() if ": " in line)
    host = tool["host"]
    sysroot = Path(output("rustc", "--print", "sysroot"))
    profdata = args.profdata or sysroot / "lib" / "rustlib" / host / "bin" / "llvm-profdata"
    if not shutil.which(profdata):
        raise SystemExit("Install llvm-tools-preview for the active rustc or pass --profdata")
    libs = os.pathsep.join(filter(None, [str(sysroot / "lib"), os.environ.get("LD_LIBRARY_PATH")]))
    llvm_env = dict(os.environ, LD_LIBRARY_PATH=libs)
    version = output(profdata, "--version", env=llvm_env)
    if "LLVM version " + tool["LLVM version"].split(".")[0] + "." not in version:
        raise SystemExit(f"llvm-profdata must match rustc's LLVM {tool['LLVM version']}")
    if not output(args.reference, "--version").startswith("typst 0.15.1 "):
        raise SystemExit("Use a Typst 0.15.1 reference CLI")

    training = args.inputs or [Path("fixtures/large.typ"), Path("fixtures/math.typ")]
    checks = list(dict.fromkeys([*training, *args.validate, Path("fixtures/small.typ"), Path("fixtures/math.typ")]))
    env = dict(os.environ, SOURCE_DATE_EPOCH="1700000000")
    expected = {src: render(args.reference, src, env) for src in checks}
    raw = root / "counts"
    raw.mkdir()
    target = args.target_dir.resolve() if args.target_dir else root / "cargo"
    artifact = target / host / "release" / "typst"
    if artifact.resolve() in {Path(shutil.which(args.reference)).resolve(), args.output.resolve()}:
        raise SystemExit("Use a separate Cargo target directory for profiling")

    def build(flag):
        # An explicit target keeps the profiling flags off build scripts.
        flags = ["-C", "target-cpu=native", "-C", flag]
        build_env = dict(env, CARGO_TARGET_DIR=str(target), CARGO_ENCODED_RUSTFLAGS="\x1f".join(flags))
        subprocess.run(["cargo", "build", "--release", "--locked", "--target", host, "-p", "typst-cli"],
                       check=True, cwd=args.source, env=build_env)
        return artifact

    def verify(exe, inputs, run_env):
        for src in inputs:
            digest, warnings = render(exe, src, run_env)
            original, diagnostics = expected[src]
            if digest != original or warnings != diagnostics:
                reason = [f"Verification failed for {src} with {exe}"]
                if original != digest:
                    reason.append(f"PDF digest changed from {original.hex()} to {digest.hex()}")
                if diagnostics != warnings:
                    diff = difflib.unified_diff(
                        diagnostics.decode(errors="replace").splitlines(),
                        warnings.decode(errors="replace").splitlines(),
                        fromfile="reference diagnostics", tofile="candidate diagnostics", lineterm="")
                    reason.append("\n".join(diff)[:2048])
                if render(args.reference, src, env) != expected[src]:
                    reason.append("The reference compiler's output also changed during the build.")
                raise SystemExit("\n".join(reason))

    # The cc crate used by openssl-sys requires an explicit flag value.
    # Keep this path stable so Cargo can reuse an instrumented build.
    # LLVM_PROFILE_FILE redirects training to this run's private directory.
    trainer = build(f"profile-generate={target / 'profiles'}")
    print(f"Training on {len(training)} inputs", flush=True)
    # Keep per-process value profiles separate. Merging them inside the
    # trainer can exhaust LLVM's fixed counters on diverse documents.
    verify(trainer, training, dict(env, LLVM_PROFILE_FILE=str(raw / "%p.profraw")))
    profiles = sorted(raw.glob("*.profraw"))
    if not profiles:
        raise SystemExit("The instrumented Typst produced no profiles")
    merged = root / "typst.profdata"
    subprocess.run([profdata, "merge", *profiles, "-o", merged], check=True, env=llvm_env)
    candidate = build(f"profile-use={merged}")
    verify(candidate, checks, env)
    # Leave Cargo's artifact intact, even when the optional target
    # directory lives on another filesystem.
    staged = root / "verified"
    shutil.copy2(candidate, staged)
    os.replace(staged, args.output)
    print(f"Verified {len(checks)} identical PDFs and diagnostics. Installed {args.output}")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("inputs", type=Path, nargs="*")
    parser.add_argument("--source", required=True, type=Path, help="Typst source checkout")
    parser.add_argument("--reference", default=os.environ.get("TYPRST_TYPST", "typst"))
    parser.add_argument("--profdata", help="llvm-profdata for the active Rust compiler")
    parser.add_argument("--target-dir", type=Path, help="reuse a Cargo build directory between training runs")
    parser.add_argument("--validate", type=Path, action="append", default=[], help="extra held-out document")
    parser.add_argument("-o", "--output", type=Path, default=Path("target/typst-pgo"))
    args = parser.parse_args()
    for exe in ("rustc", "cargo", args.reference):
        if not shutil.which(exe):
            parser.error(f"missing executable {exe}")
    if not (args.source / "crates/typst-cli/Cargo.toml").is_file():
        parser.error(f"missing Typst CLI source in {args.source}")
    if args.output.is_symlink() or (args.output.exists() and
            (not args.output.is_file() or not os.access(args.output, os.X_OK))):
        parser.error(f"refusing to replace a symlink or non-executable file at {args.output}")
    if args.output.resolve() == Path(shutil.which(args.reference)).resolve():
        parser.error("choose an output path separate from the reference CLI")
    for src in [*args.inputs, *args.validate]:
        if not src.is_file() or args.output.resolve() == src.resolve():
            parser.error(f"invalid input {src}")
    args.output.parent.mkdir(parents=True, exist_ok=True)
    with tempfile.TemporaryDirectory(prefix="typst-pgo-", dir=args.output.parent.resolve()) as work:
        optimize(args, Path(work))


if __name__ == "__main__":
    main()
