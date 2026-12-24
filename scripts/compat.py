#!/usr/bin/env python3
"""Differential CLI checks over a local checkout of typst/typst tests/suite.

Each eval/paged section is compiled as a standalone document. The optional
fixture pass supplies test page dimensions, common helpers, local packages
and development assets. Both passes compare the two CLIs. Typst's own test
runner has additional helpers, fonts, features and expected diagnostics.
Compare status and the primary error for invalid input, byte-for-byte PDF for
delegated builds (fixed timestamp), and extracted text for native ones.
--layout checks page and trim sizes, text layout, bookmarks and links.
--pixels also checks individual glyphs, rule segments and page ink at 144 dpi.
"""
import argparse
import collections
import concurrent.futures
import difflib
import json
import os
from pathlib import Path
import re
import shutil
import subprocess
import sys
import tempfile
import unicodedata


def fixture_source(source):
    # Mirror the public parts of tests/src/world.rs using ordinary Typst.
    # Add only helpers that are referenced, so that an unrelated definition
    # cannot force delegation on its own.
    prefix = ['#set page(width: 120pt, height: auto, margin: 10pt)', '#set text(size: 10pt)']
    for name, definition in (
        ("test", "test(lhs, rhs) = assert.eq(lhs, rhs)"),
        ("test-repr", "test-repr(lhs, rhs) = assert.eq(repr(lhs), repr(rhs))"),
        ("print", "print(..values) = none"),
        ("conifer", 'conifer = rgb("#9feb52")'),
        ("forest", 'forest = rgb("#43a127")'),
        ("lines", 'lines(count, numbering: "A") = range(1, count + 1)'
                  '.map(n => std.numbering(numbering, n)).join("\\n")'),
    ):
        if re.search(rf"(?<![\w-]){name}(?![\w-])", source):
            prefix.append("#let " + definition)
    return "\n".join(prefix) + "\n" + source


def install_fixtures(args, work):
    packages = args.suite.parent / "packages"
    if not (args.fixtures / "files").is_dir() or not packages.is_dir():
        raise ValueError("--fixtures needs a typst-dev-assets checkout and tests/packages beside the suite")
    for folder in packages.iterdir():
        match = re.fullmatch(r"([a-z0-9-]+)-(\d+\.\d+\.\d+)", folder.name)
        if match and folder.is_dir():
            name, version = match.groups()
            shutil.copytree(folder, work / "packages" / "test" / name / version)
    shutil.copytree(args.fixtures / "files", work / "assets")
    modules = args.suite / "scripting" / "modules"
    if modules.is_dir():
        shutil.copytree(modules, work / "modules")


def examples(suite):
    header = re.compile(r"^--- (.+?) ---[ \t]*\r?\n", re.MULTILINE)
    for path in sorted(suite.rglob("*.typ")):
        parts = header.split(path.read_text(encoding="utf-8", errors="replace"))
        for title, body in zip(parts[1::2], parts[2::2]):
            name, *targets = title.split()
            if {"eval", "paged"}.intersection(targets):
                yield name, body


def run(args, env):
    return subprocess.run(args, capture_output=True, env=env, timeout=25)


def text(path, env):
    result = run(["pdftotext", "-layout", path, "-"], env)
    result.check_returncode()
    return unicodedata.normalize("NFKC", result.stdout.decode()).strip("\n ")


def check(job, settings, env):
    name, source = job
    with tempfile.TemporaryDirectory(dir=env["TMPDIR"]) as tmp:
        root = Path(tmp)
        if settings.fixtures:
            work = Path(env["TMPDIR"])
            for directory in ("modules", "assets"):
                if directory in source and (work / directory).is_dir():
                    shutil.copytree(work / directory, root / directory, copy_function=os.link)
            source = fixture_source(source)
        path, ref, out = [root / s for s in ["main.typ", "ref.pdf", "result.pdf"]]
        path.write_text(source, encoding="utf-8")
        cmd = [settings.binary, "build", path, "-o", out, "--timing"]
        if settings.native_only:
            cmd += ["--engine", "native"]
        result = run(cmd, env)
        msg = result.stderr.decode(errors="replace")
        if result.returncode not in (0, 1) or "blood trap:" in msg:
            return name, "error", msg
        if settings.native_only and result.returncode == 1 and "unsupported by native engine" in msg:
            return name, "declined", msg.splitlines()[0]
        oracle = run([settings.typst, "compile", path, ref], env)
        if result.returncode != oracle.returncode:
            return name, "status-mismatch", msg + oracle.stderr.decode(errors="replace")
        if oracle.returncode:
            if out.exists() or "engine=typst" not in msg:
                return name, "error", msg
            error = next((s for s in oracle.stderr.decode(errors="replace").splitlines()
                          if s.startswith("error:")), "")
            if not error or error not in msg:
                return name, "diagnostic-mismatch", f"expected {error!r}\n{msg[:500]}"
            return name, "both-reject", error
        if "engine=typst" in msg:
            if out.read_bytes() != ref.read_bytes():
                return name, "pdf-mismatch", msg
            return name, "typst-pdf", msg.splitlines()[0]
        if "engine=native" not in msg:
            return name, "error", msg
        actual, expected = text(out, env), text(ref, env)
        if actual != expected:
            diff = difflib.unified_diff(expected.splitlines(), actual.splitlines(), "typst", "native")
            return name, "text-mismatch", "\n".join(diff)[:1000]
        if settings.layout:
            from compare_layout import compare, fitz, links_match
            with fitz.open(ref) as expected_pdf, fitz.open(out) as actual_pdf:
                if not compare(Path(name), expected_pdf, actual_pdf, False, quiet=True):
                    return name, "layout-mismatch", msg
                if expected_pdf.get_toc() != actual_pdf.get_toc():
                    return name, "bookmark-mismatch", msg
                if not links_match(expected_pdf, actual_pdf):
                    return name, "link-mismatch", msg
                if settings.pixels:
                    from check_math import differences
                    try:
                        differences(expected_pdf, actual_pdf, pixels=True)
                    except ValueError as exc:
                        return name, "render-mismatch", str(exc)
            return name, "native-layout", ""
        return name, "native-text", ""


def main():
    p = argparse.ArgumentParser(description=__doc__)
    p.add_argument("suite", type=Path, help="typst/tests/suite at v0.15.1")
    p.add_argument("--binary", default="./typrst", type=Path)
    p.add_argument("--typst", default="typst")
    p.add_argument("--jobs", type=int, default=2)
    p.add_argument("--fixtures", type=Path, metavar="ASSETS",
                   help="add helper definitions and files from the typst-dev-assets checkout")
    p.add_argument("--filter", default="", help="only run cases containing this substring in the name")
    p.add_argument("--json", type=Path, help="record the outcome and first diagnostic for every case")
    p.add_argument("--native-only", action="store_true", help="do not run delegated cases")
    p.add_argument("--layout", action="store_true", help="also compare native layout with PyMuPDF")
    p.add_argument("--pixels", action="store_true",
                   help="include --layout and compare glyphs, rules and 144 dpi rasters with NumPy")
    args = p.parse_args()
    args.layout |= args.pixels
    if args.layout:
        try:
            from compare_layout import fitz
            if args.pixels:
                import numpy
        except ImportError as exc:
            p.error(f"layout checks require PyMuPDF and pixel checks need NumPy ({exc})")
    args.binary = args.binary.resolve()
    if not args.binary.is_file() or not shutil.which(args.typst) or not shutil.which("pdftotext"):
        p.error("requires built Blood executable, typst CLI and pdftotext")
    jobs = [job for job in examples(args.suite) if args.filter in job[0]]
    if not jobs or args.jobs < 1:
        p.error("expected a non-empty suite and positive --jobs")
    args.typst = str(Path(shutil.which(args.typst)).resolve())
    with tempfile.TemporaryDirectory() as tmp:
        work = Path(tmp)
        if args.fixtures:
            try:
                install_fixtures(args, work)
            except (OSError, ValueError) as exc:
                p.error(str(exc))
        # Use a private home and package cache on both sides. As in
        # check_public, point Typst's certificate file at a directory to
        # make missing preview packages fail before any network request.
        env = dict(HOME=tmp, TMPDIR=tmp, LANG="C.UTF-8", RAYON_NUM_THREADS="1",
                   PATH=os.environ.get("PATH", os.defpath), TYPRST_TYPST=args.typst,
                   SOURCE_DATE_EPOCH="43200" if args.fixtures else "1700000000",
                   TYPST_PACKAGE_PATH=str(work / "packages"), TYPST_PACKAGE_CACHE_PATH=str(work / "cache"),
                   HTTP_PROXY="http://127.0.0.1:1", HTTPS_PROXY="http://127.0.0.1:1",
                   TYPST_CERT=tmp, TYPST_IGNORE_SYSTEM_FONTS="true")
        return compare_cases(args, jobs, env)


def compare_cases(args, jobs, env):
    counts = collections.Counter()
    records = []
    failures = 0
    # PyMuPDF requires separate processes for concurrent document access.
    executor = concurrent.futures.ProcessPoolExecutor if args.layout else concurrent.futures.ThreadPoolExecutor
    with executor(args.jobs) as pool:
        tasks = {pool.submit(check, job, args, env): job[0] for job in jobs}
        for done in concurrent.futures.as_completed(tasks):
            try:
                name, result, details = done.result()
            except (OSError, subprocess.SubprocessError) as exc:
                name, result, details = tasks[done], "error", str(exc)
            counts[result] += 1
            if args.json:
                records.append(dict(name=name, result=result, detail=details.replace(env["TMPDIR"], "<tmp>")))
            if result.endswith("mismatch") or result == "error":
                print(f"{name} ({result})\n{details}", file=sys.stderr, flush=True)
                failures += 1
    mode = "fixture" if args.fixtures else "standalone"
    if args.json:
        report = dict(mode=mode, counts=counts, pixels=args.pixels, layout=args.layout,
                      native_only=args.native_only, cases=sorted(records, key=lambda row: row["name"]))
        args.json.write_text(json.dumps(report, ensure_ascii=False, indent=2) + "\n", encoding="utf-8")
    print(f"{len(jobs)} {mode} cases", *[f"{k}={v}" for k, v in sorted(counts.items())])
    return int(failures != 0)


if __name__ == "__main__":
    sys.exit(main())
