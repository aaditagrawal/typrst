#!/usr/bin/env python3
"""Compare fresh CV renders against Typst. Run from the repo root:

    cargo build --release
    python3 -m pip install pymupdf  # dev only
    export TYPRST_FONT_PATHS="$PWD/newcm:$PWD/libertinus:$PWD/inter"
    python3 scripts/check-cvs.py [--work target/cvs] [--compat] [basic-resume ...]

Use Typst 0.15.1 on PATH (or set TYPST) and target/release/typrst (or set
TYPRST). Supply New Computer Modern, Libertinus Serif and static Inter for
native builds; the same paths go to Typst. Reuse --work/<name>/<entry> or
initialize missing templates from scripts/cvs.tsv. Omit names to run all.

Match means NFKC text with collapsed whitespace, page count and sizes
(0.1 pt), per-page link targets including duplicates, outline, title and
section rules (thin horizontal lines spanning at least half a page).
Link counts are Typst/typrst. Times are single-run wall ms, excluding init
and PDF inspection; use scripts/bench.py for repeated measurements.
Exit 1 on failures or differences.
"""
import argparse
from collections import Counter
import os
from pathlib import Path
from statistics import median
import subprocess
import tempfile
import time
import unicodedata

import pymupdf


def section_rules(page):
    # Typst strokes a line and typrst fills a rectangle. Compare the
    # centerline and thickness rather than their different bounding boxes.
    for drawing in page.get_drawings():
        rect = drawing["rect"]
        if rect.width < page.rect.width / 2 or rect.height > 2:
            continue
        width = drawing["width"] or rect.height
        color = drawing["color"] or drawing["fill"] or ()
        yield (page.number, rect.x0, rect.x1, (rect.y0 + rect.y1) / 2, width,
               *(round(255 * channel) for channel in color))


def rules_match(a, b):
    return len(a) == len(b) and all(
        len(left) == len(right) and all(abs(x - y) <= 0.1 for x, y in zip(left, right))
        for left, right in zip(a, b)
    )


def inspect(path):
    with pymupdf.open(path) as doc:
        text = unicodedata.normalize("NFKC", " ".join(p.get_text() for p in doc))
        pages = [(round(p.rect.width, 1), round(p.rect.height, 1)) for p in doc]
        rules = sorted(rule for page in doc for rule in section_rules(page))
        links = Counter()
        for page in doc:
            for link in page.get_links():
                to = link.get("to")
                if isinstance(to, pymupdf.Point):
                    to = (round(to.x, 1), round(to.y, 1))
                links[page.number, link["kind"], link.get("uri"), link.get("file"),
                      link.get("nameddest"), link.get("page"), to] += 1
        return dict(text=" ".join(text.split()), pages=pages, links=links, rules=rules,
                    outline=doc.get_toc(), title=doc.metadata["title"])


def run(*cmd):
    start = time.perf_counter()
    result = subprocess.run(cmd, capture_output=True, text=True, errors="replace", timeout=60)
    ms = (time.perf_counter() - start) * 1000
    if result.returncode:
        lines = result.stderr.splitlines() or [f"exit {result.returncode}"]
        raise RuntimeError(next((s for s in lines if s.startswith("error:")), lines[0]))
    return ms, result.stderr


def main():
    parser = argparse.ArgumentParser(
        description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter
    )
    parser.add_argument("--work", type=Path, default=Path("target/cvs"))
    parser.add_argument("--compat", action="store_true", help="allow Typst fallback")
    parser.add_argument("names", nargs="*")
    args = parser.parse_args()
    lines = Path(__file__).with_name("cvs.tsv").read_text().splitlines()
    packages = {name: (v, entry) for name, v, entry in (s.split("\t") for s in lines)}
    names = dict.fromkeys(args.names) or packages
    unknown = names.keys() - packages.keys()
    if unknown:
        parser.error(f"unknown templates: {', '.join(sorted(unknown))}")

    typst = os.getenv("TYPST", "typst")
    typrst = os.getenv("TYPRST", "target/release/typrst")
    paths = os.getenv("TYPRST_FONT_PATHS", "").split(os.pathsep)
    fonts = [part for path in paths if path for part in ("--font-path", path)]
    compat = ["--compat"] if args.compat else []
    args.work.mkdir(parents=True, exist_ok=True)
    rows = {"native": [], "fallback": []}
    failures = Counter()
    print(f"{'template':26} {'engine':10} {'typst':>8} {'typrst':>8}  links  differences")
    with tempfile.TemporaryDirectory(dir=args.work) as tmp:
        for name in names:
            version, entry = packages[name]
            src = args.work / name / entry
            ref = Path(tmp) / f"{name}.typst.pdf"
            out = Path(tmp) / f"{name}.typrst.pdf"
            try:
                stage = "init"
                if not src.is_file():
                    run(typst, "init", f"@preview/{name}:{version}", src.parent)
                stage = "reference"
                ref_ms, _ = run(typst, "compile", *fonts, src, ref)
                expected = inspect(ref)
                stage = "build"
                ms, stderr = run(typrst, "build", src, "-o", out, *compat)
                actual = inspect(out)
            except (OSError, RuntimeError, ValueError, subprocess.TimeoutExpired) as e:
                failures[stage] += 1
                print(f"{name:26} {stage} failed: {e}", flush=True)
                continue
            fallback = any(line.startswith("compat: using ") for line in stderr.splitlines())
            engine = "fallback" if fallback else "native"
            diffs = [k for k in expected if k != "rules" and expected[k] != actual[k]]
            if not rules_match(expected["rules"], actual["rules"]):
                diffs.append("rules")
            ref_links, links = (sum(doc["links"].values()) for doc in (expected, actual))
            rows[engine].append((ref_ms, ms, ref_links, links, diffs))
            print(f"{name:26} {engine:10} {ref_ms:8.1f} {ms:8.1f}  "
                  f"{ref_links:2}/{links:<2}  {','.join(diffs) or '-'}", flush=True)

    print(f"\n{len(names)} selected; failures: init={failures['init']} "
          f"reference={failures['reference']} build={failures['build']}")
    matches = 0
    for engine, results in rows.items():
        if not results:
            print(f"{engine}: 0 built")
            continue
        refs, times, ref_links, links, diffs = zip(*results)
        matched = diffs.count([])
        matches += matched
        counts = Counter(key for diff in diffs for key in diff)
        print(f"{engine}: {len(results)} built, {matched} matched; links={sum(ref_links)}/{sum(links)}; "
              f"differing CVs: {dict(counts) or 'none'}; "
              f"median ms: typst={median(refs):.1f} typrst={median(times):.1f}")
    return matches != len(names)


if __name__ == "__main__":
    raise SystemExit(main())
