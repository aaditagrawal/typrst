"""Complete files: the two programs' SVG, PNG and PDF of real documents, compared file by file.

    uv run --no-project python -I scripts/conform/files.py TYPRST TYPST [--kind svg] [--group docs|templates|readme|samples]
        [--filter RE] [--every K] [--first N] [--limit N] [--jobs N] [--keep DIR]

SVG and PDF files must have the same bytes, PNG files the same pixels and the same metadata.
"""

import argparse
import collections
import concurrent.futures
import os
import re
import signal
import subprocess
import sys
import tempfile
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
import common
import corpus
import export

GROUPS = ["templates", "docs", "readme", "samples"]


def compile(program, case, kind, out, timeout):
    out.mkdir(parents=True)
    source = case.get("source")
    command = [program, "compile", "--root", case["root"], "--package-path", case["packages"][0], "--ignore-system-fonts", "--format", kind]
    for path in case.get("fonts", []):
        command += ["--font-path", path]
    if case.get("features"):
        command += ["--features", ",".join(case["features"])]
    command += ["-" if source is not None else str(Path(case["root"]) / case["main"]), str(out / (f"{{0p}}.{kind}" if kind != "pdf" else "x.pdf"))]
    env = {**os.environ, "SOURCE_DATE_EPOCH": "1735689600", "TYPST_PACKAGE_CACHE_PATH": case["packages"][0]}
    try:
        done = subprocess.run(common.compiler_command(command), input=(source or "").encode(), capture_output=True, timeout=timeout, env=env)
    except subprocess.TimeoutExpired:
        return "timeout", ""
    return done.returncode, done.stderr.decode("utf-8", "replace")


def png_metadata(data):
    at, found = 8, []
    while at + 8 <= len(data):
        size, name = int.from_bytes(data[at:at + 4], "big"), data[at + 4:at + 8]
        if name not in (b"IDAT", b"IEND"):
            found.append((name, data[at + 8:at + 8 + size]))
        at += size + 12
    return found


def check(case, args):
    with tempfile.TemporaryDirectory(dir=args.keep, delete=args.keep is None) as tmp:
        ref, got = Path(tmp) / "ref", Path(tmp) / "got"
        code, message = compile(args.typst, case, args.kind, ref, args.timeout)
        if code == -signal.SIGKILL:
            return "reference killed", message[:200]
        if code != 0:
            return "skipped", message[:200]
        ours, message = compile(args.typrst, case, args.kind, got, args.timeout)
        if ours != 0:
            return f"exit {ours}", message[:300]
        names = sorted(p.name for p in ref.iterdir())
        if names != sorted(p.name for p in got.iterdir()):
            return "pages", f"{len(names)} files, ours {len(list(got.iterdir()))}"
        for name in names:
            a, b = (ref / name).read_bytes(), (got / name).read_bytes()
            if a == b:
                continue
            if args.kind == "png":
                if png_metadata(a) != png_metadata(b):
                    return "metadata", f"{name} {png_metadata(a)} {png_metadata(b)}"
                status, detail = export.compare(name, ref / name, got / name)
                if status != "same":
                    return status, f"{name} {detail}"
            else:
                return "bytes", f"{name}  " + export.first_diff(a.decode("utf-8", "replace"), b.decode("utf-8", "replace"), 60)
        return "same", ""


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("typrst")
    ap.add_argument("typst")
    ap.add_argument("--kind", choices=["svg", "png", "pdf"], default="svg")
    ap.add_argument("--group", action="append", choices=GROUPS)
    ap.add_argument("--filter", default="")
    ap.add_argument("--every", type=int, default=1)
    ap.add_argument("--first", type=int)
    ap.add_argument("--limit", type=int, default=30)
    ap.add_argument("--jobs", type=int, default=3)
    ap.add_argument("--timeout", type=int, default=60)
    ap.add_argument("--keep", help="existing directory that keeps the files")
    args = ap.parse_args()
    cases = [c for c in corpus.cases(args.group or GROUPS) if re.search(args.filter, c["name"])][::args.every][:args.first]
    tally = collections.Counter()
    with concurrent.futures.ThreadPoolExecutor(args.jobs) as pool:
        for case, (status, detail) in zip(cases, pool.map(lambda c: check(c, args), cases)):
            tally[status] += 1
            if status not in ("same", "skipped") and sum(tally.values()) - tally["same"] - tally["skipped"] <= args.limit:
                print(f"{case['name']}  [{status}]  {detail}", flush=True)
    print(f"\n{args.kind}: {tally['same']}/{sum(tally.values()) - tally['skipped']} identical  " + "  ".join(f"{k} {v}" for k, v in sorted(tally.items()) if k != "same"))


if __name__ == "__main__":
    main()
