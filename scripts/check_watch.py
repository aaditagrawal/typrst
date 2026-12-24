#!/usr/bin/env python3
"""Check and time a real incremental Typst build, including filesystem latency.

By default, edit an included chapter in a temporary project. With --packages,
instead use local copies of the five templates listed in docs/public-corpus.md.
"""
import argparse
from contextlib import suppress
import os
from pathlib import Path
import shutil
import signal
from statistics import median
import subprocess
import tempfile
import time


# Each entry is (package/version, main file, file to edit).
PUBLIC = [
    ("appreciated-letter/0.2.0", "main.typ", "main.typ"),
    ("charged-ieee/0.1.4", "main.typ", "main.typ"),
    ("wonderous-book/0.1.2", "main.typ", "main.typ"),
    ("classic-unipi-thesis/0.1.0", "main.typ", "chapters/04-conclusioni.typ"),
    ("modern-uit-thesis/0.1.7", "thesis.typ", "chapters/utilities.typ"),
]


def wait_for_pdf(proc, path, expected, start, log):
    """A file's existence or a status line alone could signal a partial write."""
    while proc.poll() is None and time.perf_counter() - start < 30:
        with suppress(FileNotFoundError):
            if path.stat().st_size == len(expected) and path.read_bytes() == expected:
                return (time.perf_counter() - start) * 1000
        time.sleep(0.002)
    log.seek(0)
    raise RuntimeError(f"watch produced no matching PDF (exit {proc.poll()})\n"
                       + log.read().decode(errors="replace")[-1500:])


def check(args, root, name, entry, edit):
    project = root / "project"
    packages = args.packages / "packages" if args.packages else root / "empty"
    if args.packages:
        source_dir = packages / "preview" / name / "template"
        source_dir.resolve().relative_to(packages.resolve())
        if any(path.is_symlink() for path in source_dir.rglob("*")):
            raise ValueError(f"expected a self-contained template in {source_dir}")
        shutil.copytree(source_dir, project)
    else:
        project.mkdir()
        (project / entry).write_text('= Notes\n#include "chapter.typ"\n', encoding="utf-8")
        (project / edit).write_text('A running sum.\n\n$ sum_(i=1)^n i = n(n+1)/2 $\n', encoding="utf-8")

    env = dict(HOME=str(root), TMPDIR=str(root), LANG="C.UTF-8", PATH=os.defpath,
               TYPST_PACKAGE_PATH=str(packages), TYPST_PACKAGE_CACHE_PATH=str(root / "cache"),
               TYPST_IGNORE_SYSTEM_FONTS="true", TYPST_CERT=str(root), RAYON_NUM_THREADS="1",
               HTTP_PROXY="http://127.0.0.1:1", HTTPS_PROXY="http://127.0.0.1:1",
               TYPRST_TYPST=args.typst, SOURCE_DATE_EPOCH="1700000000")
    common = dict(cwd=project, env=env, stdin=subprocess.DEVNULL, stdout=subprocess.DEVNULL)
    source = project / edit
    original = source.read_bytes()
    revisions = [original] + [original + f"\n\nA short revision numbered {i}.\n".encode()
                              for i in range(1, args.edits + 1)]
    ref, out = root / "reference.pdf", root / "watch.pdf"
    fresh, expected = [], []
    for content in revisions:
        source.write_bytes(content)
        start = time.perf_counter()
        result = subprocess.run([args.typst, "compile", "--diagnostic-format=short", entry, ref],
                                **common, timeout=30, stderr=subprocess.PIPE)
        if result.returncode:
            raise RuntimeError(result.stderr.decode(errors="replace")[-1500:])
        fresh.append((time.perf_counter() - start) * 1000)
        expected.append(ref.read_bytes())
    if len(set(expected)) != len(revisions):
        raise ValueError(f"{name} edits must produce distinct PDFs")

    source.write_bytes(original)
    elapsed = []
    with tempfile.TemporaryFile() as log:
        start = time.perf_counter()
        proc = subprocess.Popen([args.binary, "watch", "--diagnostic-format=short", entry, out],
                                **common, stderr=log, start_new_session=True)
        try:
            elapsed.append(wait_for_pdf(proc, out, expected[0], start, log))
            for content, pdf in zip(revisions[1:], expected[1:]):
                # The watcher registers dependencies after publishing each PDF.
                time.sleep(0.05)
                start = time.perf_counter()
                source.write_bytes(content)
                elapsed.append(wait_for_pdf(proc, out, pdf, start, log))
        finally:
            with suppress(ProcessLookupError):
                os.killpg(proc.pid, signal.SIGTERM)
            try:
                proc.wait(timeout=2)
            except subprocess.TimeoutExpired:
                with suppress(ProcessLookupError):
                    os.killpg(proc.pid, signal.SIGKILL)
                proc.wait()
    print(f"{name} verified={len(elapsed)} fresh={median(fresh[1:]):.1f}ms "
          f"initial_watch={elapsed[0]:.1f}ms edited_watch={median(elapsed[1:]):.1f}ms", flush=True)


def interrupted(signum, frame):
    # A CI timeout should also run the watcher cleanup in the finally block.
    raise SystemExit(128 + signum)


def main():
    p = argparse.ArgumentParser(description=__doc__)
    p.add_argument("--binary", type=Path, default=Path("./typrst"))
    p.add_argument("--typst", default="typst")
    p.add_argument("--packages", type=Path, help="typst/packages checkout root")
    p.add_argument("--edits", type=int, default=5)
    args = p.parse_args()
    if os.name != "posix":
        p.error("the watch test needs POSIX process groups")
    signal.signal(signal.SIGTERM, interrupted)
    args.binary = args.binary.resolve()
    if args.edits < 1 or not args.binary.is_file() or not shutil.which(args.typst):
        p.error("requires a positive edit count, built Blood executable and Typst CLI")
    args.typst = str(Path(shutil.which(args.typst)).resolve())
    if args.packages:
        args.packages = args.packages.resolve()
    cases = PUBLIC if args.packages else [("include", "main.typ", "chapter.typ")]
    for case in cases:
        with tempfile.TemporaryDirectory() as tmp:
            check(args, Path(tmp), *case)


if __name__ == "__main__":
    main()
