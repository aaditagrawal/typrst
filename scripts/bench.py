#!/usr/bin/env python3
"""Benchmark typrst.

    python3 scripts/bench.py [N] [fixtures...]
        Wall clock of `typrst build` against `typst compile`.
        typst must be on PATH. Median and best of N (default 15).

    python3 scripts/bench.py --big
        In-process stage times for synthesized big documents, plus a
        cold and warm `typrst fonts` against a private cache directory
        (does not touch ~/.cache/typrst).
"""
import os
import statistics
import subprocess
import sys
import tempfile
import time

TYPRST = "./target/release/typrst"

LOREM = """\
#set page(paper: "a4", margin: 2.5cm)
#set text(size: 11pt)
#set par(justify: true)
= Generated
#for i in (1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15, 16, 17, 18, 19, 20) [
== Section
#lorem(4000)
- point one of the section
- point two of the section
- point three of the section
```
fn example(n) {
  return n + 1
}
```
#table(columns: (1fr, 1fr, auto), stroke: true,
  [alpha], [beta], [gamma],
  [one], [two], [three],
  [longer cell text here], [and another], [x])
]
"""


def bench(cmd, n):
    times = []
    for _ in range(n):
        t = time.perf_counter()
        result = subprocess.run(cmd, stdout=subprocess.DEVNULL, stderr=subprocess.PIPE)
        if result.returncode:
            sys.exit(f"{cmd[0]} failed: {result.stderr.decode(errors='replace')}")
        times.append((time.perf_counter() - t) * 1000)
    times.sort()
    return times[0], statistics.median(times)


def wall(n, fixtures):
    print(f"{'document':<22} {'typst compile':>22} {'typrst build':>22} {'speedup':>8}")
    for f in fixtures:
        name = os.path.basename(f)
        with tempfile.TemporaryDirectory() as td:
            t_best, t_med = bench(["typst", "compile", f, f"{td}/t.pdf"], n)
            r_best, r_med = bench([TYPRST, "build", f, "-o", f"{td}/r.pdf"], n)
            print(
                f"{name:<22} {t_med:>9.1f}ms ({t_best:.1f}) "
                f"{r_med:>9.1f}ms ({r_best:.1f}) {t_med / r_med:>7.1f}x"
            )
    print("\n(columns: median (best), ms; speedup = typst_median / typrst_median)")


def synthesize(dest):
    """Big inputs derived from fixtures/large.typ. Returns (path, iters)."""
    with open("fixtures/large.typ", encoding="utf-8") as f:
        lines = f.readlines()
    head, body = "".join(lines[:2]), "".join(lines[2:])
    prose = os.path.join(dest, "big-prose.typ")
    with open(prose, "w", encoding="utf-8") as f:
        f.write(head + body * 16)  # ~1.2 MB, same markup mix as large.typ
    lorem = os.path.join(dest, "big-lorem.typ")
    with open(lorem, "w", encoding="utf-8") as f:
        f.write(LOREM)
    jobs = [(prose, 8), (lorem, 5), ("fixtures/large.typ", 30), ("fixtures/small.typ", 50)]
    dejavu = "/usr/share/fonts/truetype/dejavu/DejaVuSans.ttf"
    if os.path.exists(dejavu):
        font = os.path.join(dest, "big-font.typ")
        fhead = head.replace(
            "#set text(size: 11pt)",
            '#set text(size: 11pt, font: "DejaVu Sans")',
        )
        with open(font, "w", encoding="utf-8") as f:
            f.write(fhead + body * 8)  # ~0.6 MB, real cmap metrics + embed
        jobs.insert(2, (font, 5))
    return jobs


def fonts_cache():
    """Cold and warm discovery. Private XDG_CACHE_HOME, so the user cache stays."""
    with tempfile.TemporaryDirectory() as td:
        env = os.environ.copy()
        env["XDG_CACHE_HOME"] = td

        def once():
            t = time.perf_counter()
            proc = subprocess.run(
                [TYPRST, "fonts"],
                stdout=subprocess.DEVNULL,
                stderr=subprocess.PIPE,
                env=env,
                check=True,
            )
            return (time.perf_counter() - t) * 1000, proc.stderr.decode()

        cold, err = once()
        warm, _ = once()
    indexed = next((ln for ln in err.splitlines() if "faces indexed" in ln), err.strip())
    print(f"\nfonts  cold {cold:.1f} ms   warm {warm:.1f} ms   ({indexed})")


def big():
    if not os.path.exists(TYPRST):
        sys.exit(f"error: {TYPRST} not found; cargo build --release first")
    with tempfile.TemporaryDirectory() as td:
        for path, n in synthesize(td):
            subprocess.run([TYPRST, "bench", path, "-n", str(n)], check=True)
    fonts_cache()


def main():
    args = sys.argv[1:]
    if "--big" in args:
        args.remove("--big")
        if args:
            sys.exit("usage: scripts/bench.py --big")
        big()
        return
    # Only the leading argument is a run count. Later numeric names
    # (`python3 scripts/bench.py 1 123`) are fixture paths.
    n = 15
    fixtures = args
    if args and args[0].isdigit():
        n = int(args[0])
        fixtures = args[1:]
    if not fixtures:
        fixtures = ["fixtures/small.typ", "fixtures/large.typ"]
    wall(n, fixtures)


if __name__ == "__main__":
    main()
