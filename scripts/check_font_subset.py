#!/usr/bin/env python3
"""Test explicit --ignore-system-fonts --font-path settings on a single document.

Each trial starts fresh. Require matching PDF bytes and stderr with the full
system-font build. The result applies only to this revision and environment.
"""
import argparse
import os
from pathlib import Path
import random
import shlex
import shutil
from statistics import median
import subprocess
import sys
import tempfile
import time


def main():
    p = argparse.ArgumentParser(description=__doc__)
    p.add_argument("source", type=Path)
    p.add_argument("--font-path", type=Path, required=True, action="append", help="candidate directory, repeatable")
    p.add_argument("--ignore-embedded-fonts", action="store_true", help="also disable bundled fonts in the candidate")
    p.add_argument("--binary", type=Path, default=Path("./typrst"))
    p.add_argument("--typst", default=os.getenv("TYPRST_TYPST") or "typst")
    p.add_argument("--runs", type=int, default=3, help="fresh runs per configuration")
    p.add_argument("--root", type=Path)
    p.add_argument("--package-path", type=Path)
    p.add_argument("--input", action="append", default=[], metavar="KEY=VALUE")
    args = p.parse_args()
    if os.getenv("TYPST_IGNORE_SYSTEM_FONTS", "false") != "false":
        p.error("unset TYPST_IGNORE_SYSTEM_FONTS for the full-system reference")
    if args.runs < 1 or not args.source.is_file() or not all(d.is_dir() for d in args.font_path):
        p.error("provide an input file, existing font directories and a positive --runs")
    if not args.binary.is_file() or not shutil.which(args.typst):
        p.error("requires built Blood executable and Typst CLI")
    typst = str(Path(shutil.which(args.typst)).resolve())
    common = [f"--input={item}" for item in args.input]
    if args.package_path:
        common.append(f"--package-path={args.package_path}")
    if args.root:
        common.append(f"--root={args.root}")
    subset = ["--ignore-system-fonts"]
    if args.ignore_embedded_fonts:
        subset.append("--ignore-embedded-fonts")
    subset.extend(f"--font-path={folder}" for folder in args.font_path)
    print(f"Candidate uses {shlex.join(subset)}", flush=True)
    build = [args.binary.resolve(), "build", "--engine=typst"]
    commands = {"typst": [typst, "compile"], "full": build, "subset": build + subset}
    elapsed = {name: [] for name in commands}
    order = list(commands)
    rng = random.Random(85357)
    with tempfile.TemporaryDirectory() as tmp:
        # Preserve user font discovery. Fail offline on missing packages with
        # the same Typst 0.15.1 certificate setting as check_public.py.
        env = dict(os.environ, TYPRST_TYPST=typst, SOURCE_DATE_EPOCH="1700000000", TYPST_CERT=tmp,
                   HTTP_PROXY="http://127.0.0.1:1", HTTPS_PROXY="http://127.0.0.1:1")
        reference = None
        for _ in range(args.runs):
            for name in order:
                with tempfile.TemporaryDirectory(dir=tmp) as work:
                    pdf = Path(work) / "out.pdf"
                    cmd = [*commands[name], *common, "--", args.source.absolute(), pdf]
                    start = time.perf_counter()
                    result = subprocess.run(cmd, env=env, stdin=subprocess.DEVNULL, capture_output=True)
                    elapsed[name].append((time.perf_counter() - start) * 1000)
                    if result.returncode or not pdf.is_file():
                        print(f"{name} failed (exit {result.returncode})", file=sys.stderr)
                        sys.stderr.buffer.write(result.stderr)
                        return 1
                    current = pdf.read_bytes(), result.stderr
                    if reference is None:
                        reference = current
                    if reference != current:
                        fields = [label for i, label in enumerate(("PDF", "stderr")) if reference[i] != current[i]]
                        print(f"{name} differs from Typst in {', '.join(fields)}. Keep full font discovery.",
                              file=sys.stderr)
                        return 1
            rng.shuffle(order)
    ms = {name: median(samples) for name, samples in elapsed.items()}
    print(f"PDF and stderr matched in {args.runs} runs per mode. Median wall times (ms)",
          *(f"{name}={t:.1f}" for name, t in ms.items()))
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
