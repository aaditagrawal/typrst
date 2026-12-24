#!/usr/bin/env python3
"""Compare automatic routing with Typst on local, pinned public sources.

See docs/public-corpus.md for revisions, selection and known rejections.
Defaults to templates and examples. Add paragraphs explicitly for the
separate line-breaking diagnostic.
"""
import argparse
from collections import Counter
from contextlib import suppress
import hashlib
import json
import os
from pathlib import Path
import random
import re
import shutil
import signal
import statistics
import subprocess
import tempfile
import time
import tomllib

from check_math import differences
from compare_layout import compare, fitz, links_match
from compat import text
from hillclimb import child_cpu_ns, summary


def examples(path):
    """Extract rendered source, including Typst's hidden setup lines."""
    rust = path.suffix == ".rs"
    fence = "```"
    opening = re.compile((r"(\s*/// ?\s*)" if rust else r"(\s*)") + fence + r"example\s*")
    lines = enumerate(path.read_text(encoding="utf-8").splitlines(), 1)
    for start, line in lines:
        match = opening.fullmatch(line)
        if not match:
            continue
        body = []
        for _, line in lines:
            if line.startswith(match[1]):
                line = line[len(match[1]):]
            elif rust:
                line = re.sub(r"^\s*/// ?", "", line)
            if line.strip() == fence:
                break
            if not line.startswith("<<< "):
                body.append(line.removeprefix(">>>") + "\n")
        else:
            raise ValueError(f"unterminated example at {path}:{start}")
        yield start, "".join(body)


def paragraphs(path):
    if "changelog" in path.parts:
        return
    line, code = 1, False
    for part in path.read_text(encoding="utf-8").split("\n\n"):
        fences = part.count("```")
        if fences % 2:
            code = not code
        if not code and not fences and len(part) >= 90 and re.match("[A-Z]", part):
            yield line, part + "\n"
        line += part.count("\n") + 2


def cases(suite, opts, root):
    if suite == "templates":
        preview = (opts.packages / "packages/preview").resolve()
        versions = json.loads(Path(__file__).with_name("public_templates.json").read_text())
        for name in versions["packages"]:
            package = (preview / name).resolve()
            package.relative_to(preview)
            template = tomllib.loads((package / "typst.toml").read_text(encoding="utf-8"))["template"]
            entry = (package / template["path"] / template["entrypoint"]).resolve()
            entry.relative_to(package)
            if entry.suffix != ".typ" or not entry.is_file():
                raise ValueError(f"missing .typ entrypoint for {name}")
            yield name, entry
        return

    tree = opts.typst_src
    groups = [("docs/content", "*.typ")]
    assets = {}
    if suite == "examples":
        groups.append(("crates/typst-library/src", "*.rs"))
        files = (opts.assets / "files").resolve()
        for path in files.rglob("*"):
            if path.is_file() and path.resolve().is_relative_to(files):
                assets[path.name] = path
        if not assets:
            raise ValueError(f"missing documentation assets in {files}")
    for section, pattern in groups:
        for path in sorted((tree / section).rglob(pattern)):
            extract = examples if suite == "examples" else paragraphs
            for line, body in extract(path):
                with tempfile.TemporaryDirectory(dir=root) as work:
                    entry = Path(work) / "example.typ"
                    entry.write_text(body, encoding="utf-8")
                    for name, source in assets.items():
                        if f'"{name}"' in body:
                            shutil.copyfile(source, entry.parent / name)
                    yield f"{path.relative_to(tree)}:{line}", entry


def run(entry, env, *args):
    # A delegated build has a compiler grandchild. Stop the whole group
    # before removing temporary files after an interrupt or timeout.
    with subprocess.Popen(args, cwd=entry.parent, env=env, stdin=subprocess.DEVNULL,
                          stdout=subprocess.DEVNULL, stderr=subprocess.PIPE,
                          start_new_session=os.name == "posix") as proc:
        try:
            _, log = proc.communicate(timeout=30)
        except BaseException:
            if os.name == "posix":
                with suppress(ProcessLookupError):
                    os.killpg(proc.pid, signal.SIGKILL)
            else:
                proc.kill()
            raise
        return proc.returncode, log.decode(errors="replace")


def benchmark(entry, opts, work, env, rng):
    """Time fresh builds only after checking both PDFs. Exclude verification from timings."""
    paths = {"typst": work / "ref.pdf", "auto": work / "auto.pdf"}
    commands = {
        "typst": (opts.typst, "compile", "--", entry.name, paths["typst"]),
        "auto": (opts.binary, "build", "-o", paths["auto"], "--", entry.name),
    }
    expected = {name: hashlib.sha256(path.read_bytes()).digest() for name, path in paths.items()}
    samples = {name: {"wall": [], "cpu": []} for name in commands}
    for _ in range(opts.rounds):
        for name in rng.sample(list(commands), k=2):
            path = paths[name]
            path.unlink()
            cpu = child_cpu_ns()
            start = time.perf_counter_ns()
            status, log = run(entry, env, *commands[name])
            samples[name]["wall"].append(time.perf_counter_ns() - start)
            samples[name]["cpu"].append(child_cpu_ns() - cpu)
            if status or hashlib.sha256(path.read_bytes()).digest() != expected[name]:
                raise ValueError(f"{name} changed status or PDF during timing: {log[:200]}")
    return {name: {kind: summary(values) for kind, values in costs.items()}
            for name, costs in samples.items()}


def report_timings(rows):
    for group in ("native-layout", "typst-pdf", "all"):
        selected = [r["timings"] for r in rows if "timings" in r and group in ("all", r["result"])]
        if not selected:
            continue
        print(f"  {group} timed={len(selected)}", end="")
        for metric in ("wall", "cpu"):
            ref, auto = ([case[engine][metric]["median_ns"] for case in selected]
                         for engine in ("typst", "auto"))
            if min(auto) > 0:
                median = statistics.median(a / b for a, b in zip(ref, auto))
                print(f"  {metric} median={median:.3f}x total={sum(ref) / sum(auto):.3f}x", end="")
        print(flush=True)


def check(entry, opts, work, env):
    ref, out = work / "ref.pdf", work / "auto.pdf"
    reference_status, oracle = run(entry, env, opts.typst, "compile", "--", entry.name, ref)
    status, log = run(entry, env, opts.binary, "build", "--timing", "-o", out, "--", entry.name)
    error = next((s for s in oracle.splitlines() if s.startswith("error:")), "")
    delegated = "engine=typst" in log
    if reference_status != status or status not in (0, 1) or "blood trap:" in log:
        return "error", 0, error + "\n" + log[:500]
    if status == 1:
        missing = ("file not found", "failed to download package", "package not found")
        if not delegated or not error or error not in log or out.exists() or any(s in error for s in missing):
            return "error", 0, error + "\n" + log[:500]
        return "both-reject", 0, error
    with fitz.open(ref) as expected:
        pages = len(expected)
        if delegated:
            if ref.read_bytes() != out.read_bytes():
                return "error", pages, "delegated PDF bytes differ"
            return "typst-pdf", pages, ""
        if "engine=native" not in log:
            return "error", pages, log[:500]
        with fitz.open(out) as actual:
            layout = compare(entry, expected, actual, pixels=False, quiet=True)
            if opts.pixels:
                try:
                    _, _, _, error = differences(expected, actual, pixels=True)
                except ValueError as exc:
                    return "error", pages, str(exc)
                opts.max_ink_error = max(opts.max_ink_error, error)
                if expected.get_toc() != actual.get_toc():
                    return "error", pages, "native bookmarks differ"
            if not links_match(expected, actual):
                return "error", pages, "native link targets, pages or rectangles differ"
        if not layout or text(ref, env) != text(out, env):
            return "error", pages, "native text or layout differs"
        return "native-layout", pages, ""


def main():
    p = argparse.ArgumentParser(description=__doc__)
    p.add_argument("--packages", type=Path, help="typst/packages checkout root")
    p.add_argument("--typst-src", type=Path, help="typst/typst checkout root")
    p.add_argument("--assets", type=Path, help="typst/typst-dev-assets checkout root")
    p.add_argument("--newcm-dir", type=Path,
                   help="provide the four NewCM10 OTFs from typst-assets 0.15.1 to native rendering")
    p.add_argument("--binary", type=Path, default=Path("./typrst"))
    p.add_argument("--typst", default="typst")
    p.add_argument("--fallback-typst", help="use a different Typst build for delegation only")
    p.add_argument("--suite", action="append", choices=["templates", "examples", "paragraphs"])
    p.add_argument("--limit", type=int, help="run the first N cases of each selected suite")
    p.add_argument("--bench", choices=("all", "native"),
                   help="time verified successes in both CLIs, optionally only native matches")
    p.add_argument("--rounds", type=int, default=7, help="shuffled pairs per timed input")
    p.add_argument("--json", type=Path, help="save per-input outcomes and optional timing samples")
    p.add_argument("--pixels", action="store_true",
                   help="check native glyphs, rules, bookmarks and 144 dpi grayscale renders (NumPy)")
    args = p.parse_args()
    if args.pixels:
        try:
            import numpy
        except ImportError:
            p.error("--pixels requires numpy")
    suites = args.suite or ["templates", "examples"]
    if "templates" in suites and not args.packages:
        p.error("templates require --packages")
    if "examples" in suites and not args.assets:
        p.error("examples require --assets")
    if any(s != "templates" for s in suites) and not args.typst_src:
        p.error("examples and paragraphs require --typst-src")
    args.binary = args.binary.resolve()
    if not args.binary.is_file() or not shutil.which(args.typst) or not shutil.which("pdftotext"):
        p.error("requires built Blood executable, typst CLI and pdftotext")
    args.typst = Path(shutil.which(args.typst)).resolve()
    if args.fallback_typst is not None and not shutil.which(args.fallback_typst):
        p.error("--fallback-typst requires an executable")
    fallback = Path(shutil.which(args.fallback_typst)).resolve() if args.fallback_typst else args.typst
    if args.limit is not None and args.limit < 1:
        p.error("--limit must be positive")
    if args.bench and (args.rounds < 1 or os.name != "posix"):
        p.error("--bench requires POSIX child CPU accounting and positive --rounds")
    rng = random.Random(1729)
    report = dict(bench=args.bench, rounds=args.rounds if args.bench else 0,
                  reference=str(args.typst), fallback=str(fallback), binary=str(args.binary),
                  pixels=args.pixels, newcm=bool(args.newcm_dir), suites={})
    failed = False
    with tempfile.TemporaryDirectory() as tmp:
        root = Path(tmp)
        packages = args.packages.resolve() / "packages" if args.packages else root / "empty"
        # In Typst 0.15.1 the downloader must read this CA file before sending
        # a request. A directory makes a missing local package fail offline.
        env = dict(HOME=tmp, TMPDIR=tmp, LANG="C.UTF-8", RAYON_NUM_THREADS="1",
                   PATH=str(Path(shutil.which("pdftotext")).resolve().parent) + os.pathsep + os.defpath,
                   TYPRST_TYPST=str(fallback), SOURCE_DATE_EPOCH="1700000000",
                   TYPST_PACKAGE_PATH=str(packages), TYPST_PACKAGE_CACHE_PATH=str(root / "cache"),
                   HTTP_PROXY="http://127.0.0.1:1", HTTPS_PROXY="http://127.0.0.1:1",
                   TYPST_CERT=tmp, TYPST_IGNORE_SYSTEM_FONTS="true")
        if args.newcm_dir:
            # Supply only these faces, even when a larger font collection
            # shares their directory. Typst uses its own embedded copies.
            fonts = root / "newcm"
            fonts.mkdir()
            for variant in ("Regular", "Bold", "Italic", "BoldItalic"):
                font = args.newcm_dir / f"NewCM10-{variant}.otf"
                if not font.is_file() or not 0 < font.stat().st_size <= 1048576:
                    p.error(f"expected a NewCM10 font at {font}")
                shutil.copyfile(font, fonts / font.name)
            env["TYPRST_NEWCM_DIR"] = str(fonts)
        for suite in suites:
            rows = report["suites"][suite] = []
            counts, pages = Counter(), 0
            args.max_ink_error = 0.0
            for name, entry in cases(suite, args, root):
                row = {"input": name}
                with tempfile.TemporaryDirectory(dir=tmp) as work:
                    try:
                        result, count, details = check(entry, args, Path(work), env)
                        if args.bench and (result == "native-layout" or
                                           (result == "typst-pdf" and args.bench == "all")):
                            row["timings"] = benchmark(entry, args, Path(work), env, rng)
                    except (OSError, subprocess.SubprocessError, ValueError) as exc:
                        result, count, details = "error", 0, str(exc)
                row.update(result=result, pages=count)
                if details:
                    row["details"] = details
                rows.append(row)
                counts[result] += 1
                pages += count
                if result == "error" or (details and suite != "paragraphs"):
                    print(f"{name} ({result}) {details}", flush=True)
                if counts.total() == args.limit:
                    break
            print(suite, f"cases={counts.total()} pages={pages}",
                  *(f"{k}={v}" for k, v in sorted(counts.items())), flush=True)
            if args.pixels and counts["native-layout"]:
                print(f"worst page raster error {args.max_ink_error:.5%}", flush=True)
            if args.bench:
                report_timings(rows)
            expected = {"templates": 108, "examples": 713, "paragraphs": 397}[suite]
            if counts.total() != min(args.limit or expected, expected):
                p.error(f"unexpected {suite} count, check source revisions")
            failed |= bool(counts["error"])
    if args.json:
        args.json.write_text(json.dumps(report, indent=2) + "\n", encoding="utf-8")
    return int(failed)


if __name__ == "__main__":
    raise SystemExit(main())
