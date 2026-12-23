#!/usr/bin/env python3
"""Compare Typst Universe starters and documentation examples against Typst.

    cargo build --release
    python3 -m pip install pymupdf  # dev only
    export TYPRST_FONT_PATHS="$PWD/newcm:$PWD/libertinus:$PWD/inter:$PWD/ptsans:$PWD/math"
    python3 scripts/check-cvs.py [--work target/cvs] [--compat] [basic-resume ...]
    python3 scripts/check-cvs.py --manifest scripts/documents.tsv [--compat]
    python3 scripts/check-cvs.py --recent 10 > target/recent.tsv
    python3 scripts/check-cvs.py --manifest target/recent.tsv
    python3 scripts/check-cvs.py --examples path/to/typst-checkout [--compat]

    cargo paged --locked
    export TYPRST="target/$(rustc --print host-tuple)/paged/typrst"
    python3 scripts/check-cvs.py --in-process

Use Typst 0.15.1 on PATH (or set TYPST) and target/release/typrst (or set
TYPRST). Supply New Computer Modern, New CM Math Book, Libertinus Serif, static
Inter and PT Sans for native builds. The same paths go to Typst. The default scripts/cvs.tsv
reuses --work/<name>. Explicit manifests use --work/<name>-<version>.
Missing starters are initialized with typst init. Omit names to run all.

--recent only prints TSV (name, version, template entrypoint). It selects
the most recently updated release per template, excluding versions already
in scripts/cvs.tsv or scripts/documents.tsv. Use --index for a saved snapshot.
--examples reads fenced examples from a checkout of github.com/typst/typst.
Examples that need external assets or a newer Typst may fail in the reference.

--in-process enables --compat but removes the worker and disables the Typst
executable for the candidate only. Paged builds use Typst libraries and are
reported separately from both independent native builds and external fallback.
For paged builds also check that the PDF is byte-identical or has the same
pixels at 72 dpi (downsampled for pages larger than 4096 pt).

Match means NFKC text with collapsed whitespace, page count and sizes
(0.1 pt), per-page link targets including duplicates, outline, title, author,
subject, keywords and section rules (thin lines spanning at least half a page). Report
differences from discretionary line-end hyphens separately from changed words.
Link counts are Typst/typrst. Times are single-run wall ms, excluding init
and PDF inspection; use scripts/bench.py for repeated measurements.
Exit 1 on failures or differences.
"""
import argparse
from collections import Counter
import filecmp
import json
import os
from pathlib import Path
import re
import signal
from statistics import median
import subprocess
import tempfile
import time
import unicodedata
from urllib.request import urlopen

CVS = Path(__file__).with_name("cvs.tsv")
DOCUMENTS = Path(__file__).with_name("documents.tsv")
INDEX = "https://packages.typst.org/preview/index.json"


def valid_template(name, version, entry):
    return (all(isinstance(s, str) for s in (name, version, entry))
            and re.fullmatch(r"[a-z][a-z0-9-]{0,127}", name)
            and re.fullmatch(r"[0-9]{1,10}(?:\.[0-9]{1,10}){2}", version)
            and re.fullmatch(r"[\w./ -]+\.typ", entry)
            and not entry.startswith("/") and ".." not in Path(entry).parts)


def manifest(path):
    packages = {}
    for i, line in enumerate(path.read_text(encoding="utf-8").splitlines(), 1):
        fields = line.split("\t")
        if len(fields) != 3 or not valid_template(*fields) or fields[0] in packages:
            raise ValueError(f"{path}:{i}: invalid or duplicate template")
        name, version, entry = fields
        packages[name] = (version, entry)
    return packages


def recent(index, pinned):
    if not isinstance(index, list):
        raise ValueError("expected a package index array")
    latest = {}
    for row in index:
        if not isinstance(row, dict) or not isinstance(row.get("template"), dict):
            continue
        name, version = row.get("name"), row.get("version")
        entry, updated = row["template"].get("entrypoint"), row.get("updatedAt")
        if type(updated) is not int or not valid_template(name, version, entry):
            continue
        release = (updated, tuple(map(int, version.split("."))), version, entry)
        latest[name] = max(release, latest.get(name, ()))

    # Exclude pins after deduplication so a pinned latest release doesn't
    # cause an older release of the same template to be suggested instead.
    for name in sorted(latest, key=lambda n: (-latest[n][0], n)):
        _, _, version, entry = latest[name]
        if (name, version) not in pinned:
            yield name, version, entry


def examples(checkout):
    # Typst's documentation shows <<< lines but compiles >>> lines instead.
    for folder, glob in (("docs/content", "*.typ"), ("crates/typst-library/src", "*.rs")):
        for path in sorted((checkout / folder).rglob(glob)):
            lines = enumerate(path.read_text(encoding="utf-8").splitlines(), 1)
            for number, line in lines:
                match = re.fullmatch(r"(\s*(?:/// *)?)(`{3,})example\s*", line)
                if not match:
                    continue
                prefix, fence = match.groups()
                body = []
                for _, line in lines:
                    if line.strip() == (prefix + fence).strip():
                        break
                    if line.startswith(prefix):
                        line = line.removeprefix(prefix)
                    else:
                        line = line.strip().removeprefix("///").removeprefix(" ")
                    if not line.startswith("<<<"):
                        body.append(line[3:].removeprefix(" ") if line.startswith(">>>") else line)
                else:
                    raise ValueError(f"unterminated example at {path}:{number}")
                stem = "-".join(path.relative_to(checkout).with_suffix("").parts[1:])
                yield f"{stem}-{number}", "\n".join(body) + "\n"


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
    try:
        import pymupdf
    except ImportError:
        raise SystemExit("PDF comparison requires pymupdf; install it with python -m pip install pymupdf")

    with pymupdf.open(path) as doc:
        if not doc.is_pdf or not doc.page_count or doc.needs_pass:
            raise ValueError("unreadable or empty PDF")
        text = unicodedata.normalize("NFKC", " ".join(p.get_text() for p in doc))
        # Join only a soft hyphen at an actual line break within a word.
        # Preserve printed hyphens, other spacing and page boundaries.
        joined = re.sub(r"(?<=\w)\u00ad\n(?=\w)", "", text)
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
        return dict(text=" ".join(joined.split()), wraps=" ".join(text.split()),
                    pages=pages, links=links, rules=rules,
                    outline=doc.get_toc(), **{k: doc.metadata[k] for k in
                                             ("title", "author", "subject", "keywords")})


def same_render(ref, out):
    import pymupdf

    if filecmp.cmp(ref, out, shallow=False):
        return True
    with pymupdf.open(ref) as expected, pymupdf.open(out) as actual:
        if len(expected) != len(actual):
            return False
        for a, b in zip(expected, actual):
            scale = 4096 / max(4096, a.rect.width, a.rect.height, b.rect.width, b.rect.height)
            matrix = pymupdf.Matrix(scale, scale)
            if a.get_pixmap(matrix=matrix).digest != b.get_pixmap(matrix=matrix).digest:
                return False
    return True


def run(*cmd, env=None):
    start = time.perf_counter()
    with subprocess.Popen(cmd, stdout=subprocess.DEVNULL, stderr=subprocess.PIPE,
                          text=True, errors="replace", start_new_session=True, env=env) as proc:
        try:
            _, stderr = proc.communicate(timeout=60)
        except (subprocess.TimeoutExpired, KeyboardInterrupt):
            # --compat can have a Typst child still rendering the same input.
            if os.name == "posix":
                os.killpg(proc.pid, signal.SIGKILL)
            else:
                proc.kill()
            raise
    ms = (time.perf_counter() - start) * 1000
    if proc.returncode:
        lines = stderr.splitlines() or [f"exit {proc.returncode}"]
        raise RuntimeError(next((s for s in lines if s.startswith("error:")), lines[0]))
    return ms, stderr


def main():
    parser = argparse.ArgumentParser(
        description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter
    )
    parser.add_argument("--work", type=Path, default=Path("target/cvs"))
    parser.add_argument("--compat", action="store_true", help="allow Typst fallback")
    parser.add_argument("--in-process", action="store_true", help="allow paged but forbid external fallback")
    source = parser.add_mutually_exclusive_group()
    source.add_argument("--manifest", type=Path, help="compare starters from this TSV")
    source.add_argument("--recent", type=int, metavar="N", help="list N new templates as TSV")
    source.add_argument("--examples", type=Path, help="extract examples from a Typst source checkout")
    parser.add_argument("--index", type=Path, help=f"local JSON for --recent (default: {INDEX})")
    parser.add_argument("names", nargs="*")
    args = parser.parse_args()
    try:
        if args.recent is not None:
            if args.recent <= 0 or args.names or args.compat or args.in_process:
                parser.error("--recent requires a positive count and no names or build options")
            pinned = {(n, v) for path in (CVS, DOCUMENTS) for n, (v, _) in manifest(path).items()}
            with args.index.open("rb") if args.index else urlopen(INDEX, timeout=30) as stream:
                index = json.loads(stream.read(16 * 1024 * 1024))
            for row in list(recent(index, pinned))[:args.recent]:
                print(*row, sep="\t")
            return 0
        if args.index:
            parser.error("--index requires --recent")
        if args.examples:
            samples = dict(examples(args.examples))
        else:
            samples = manifest(args.manifest or CVS)
        if not samples:
            parser.error("no samples found")
    except (OSError, ValueError) as e:
        parser.error(str(e))
    names = dict.fromkeys(args.names) or samples
    unknown = names.keys() - samples.keys()
    if unknown:
        parser.error(f"unknown templates: {', '.join(sorted(unknown))}")

    typst = os.getenv("TYPST", "typst")
    typrst = os.getenv("TYPRST", "target/release/typrst")
    paths = os.getenv("TYPRST_FONT_PATHS", "").split(os.pathsep)
    fonts = [part for path in paths if path for part in ("--font-path", path)]
    compat = ["--compat"] if args.compat or args.in_process else []
    candidate = os.environ.copy()
    if args.in_process:
        candidate.pop("TYPRST_COMPAT_SOCKET", None)
        candidate["TYPST"] = os.devnull
    args.work.mkdir(parents=True, exist_ok=True)
    noun = "documents" if args.manifest or args.examples else "CVs"
    rows = {"native": [], "paged": [], "fallback": []}
    failures = Counter()
    print(f"{'template':26} {'engine':10} {'typst':>8} {'typrst':>8}  links  differences")
    with tempfile.TemporaryDirectory(dir=args.work) as tmp:
        for i, name in enumerate(names):
            ref = Path(tmp) / f"{i}.typst.pdf"
            out = Path(tmp) / f"{i}.typrst.pdf"
            try:
                stage = "init"
                if args.examples:
                    src = Path(tmp) / str(i) / "main.typ"
                    src.parent.mkdir()
                    src.write_text(samples[name], encoding="utf-8")
                else:
                    version, entry = samples[name]
                    root = args.work / (f"{name}-{version}" if args.manifest else name)
                    src = root / entry
                    if not root.exists() and not root.is_symlink():
                        run(typst, "init", f"@preview/{name}:{version}", root)
                    if (root.is_symlink() or not src.is_file()
                            or not src.resolve().is_relative_to(root.resolve())):
                        raise ValueError("missing or unsafe template entrypoint")
                stage = "reference"
                ref_ms, _ = run(typst, "compile", *fonts, src, ref)
                expected = inspect(ref)
                stage = "build"
                ms, stderr = run(typrst, "build", src, "-o", out, *compat, env=candidate)
                actual = inspect(out)
                engine = "native"
                for line in stderr.splitlines():
                    if line.startswith("compat: using "):
                        engine = "paged" if line.startswith("compat: using paged ") else "fallback"
                        break
                render_diff = engine == "paged" and not same_render(ref, out)
            except Exception as e:  # MuPDF can raise several unrelated exceptions on malformed PDFs.
                failures[stage] += 1
                print(f"{name:26} {stage} failed: {e}", flush=True)
                continue
            diffs = [k for k in expected if k not in ("rules", "wraps") and expected[k] != actual[k]]
            if not rules_match(expected["rules"], actual["rules"]):
                diffs.append("rules")
            if render_diff:
                diffs.append("pixels")
            note = "soft hyphens only" if expected["wraps"] != actual["wraps"] else "-"
            ref_links, links = (sum(doc["links"].values()) for doc in (expected, actual))
            rows[engine].append((ref_ms, ms, ref_links, links, diffs))
            print(f"{name:26} {engine:10} {ref_ms:8.1f} {ms:8.1f}  "
                  f"{ref_links:2}/{links:<2}  {','.join(diffs) or note}", flush=True)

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
              f"differing {noun}: {dict(counts) or 'none'}; "
              f"median ms: typst={median(refs):.1f} typrst={median(times):.1f}")
    print(f"Typst-assisted builds: {len(rows['paged']) + len(rows['fallback'])} "
          f"({len(rows['paged'])} linked, {len(rows['fallback'])} external)")
    return matches != len(names) or (args.in_process and bool(rows["fallback"]))


if __name__ == "__main__":
    raise SystemExit(main())
