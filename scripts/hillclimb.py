#!/usr/bin/env python3
"""Compare local Blood builds and the two CLIs on identical files.

Examples from the repository root:
  python3 scripts/hillclimb.py --rust target/release/typrst --generated
  python3 scripts/hillclimb.py --mode core --binary O2=./base --binary O3=./candidate
  python3 scripts/hillclimb.py --mode wall --allow-fallback project/main.typ
  python3 scripts/hillclimb.py --cpu --reference host=/path/to/typst project/main.typ
  python3 scripts/hillclimb.py --projects --verify --cpu --json checked.json

Every sample runs a process. A wall sample goes through file input, build and
PDF output. A core sample is the median of independent native renders within
one 'bench' invocation. Warm up each process type and shuffle in each round.
Optional CPU samples charge the whole subprocess (including startup). For
'bench', divide its process CPU by the actual number of renders.
"""
import argparse
import collections
import hashlib
import json
import os
from pathlib import Path
import platform
import random
import re
import shutil
import statistics
import subprocess
import tempfile
import time

from bench import synthesize


def child_cpu_ns():
    import resource
    usage = resource.getrusage(resource.RUSAGE_CHILDREN)
    return round((usage.ru_utime + usage.ru_stime) * 1e9)


def executable(cmd):
    found = shutil.which(cmd)
    if not found:
        raise argparse.ArgumentTypeError(f"cannot execute {cmd!r}")
    return str(Path(found).resolve())


def variant(arg):
    name, sep, cmd = arg.partition("=")
    if not sep or not re.fullmatch("[a-zA-Z0-9_.-]+", name) or name in ("typst", "rust"):
        raise argparse.ArgumentTypeError("expected NAME=EXECUTABLE")
    return name, executable(cmd)


def varied(dest, justify):
    """Unique paragraphs with a range of lengths and optional inline markup."""
    rng = random.Random(46389)
    words = re.findall(r"[a-z]{2,}", Path("fixtures/large.typ").read_text())
    words += ["different", "reference", "office", "World", "waffle", "curious", "efficient",
              "chapter", "deliberation", "Typography", "paragraph", "To", "footnote"] * 150
    path = dest / ("justified.typ" if justify else "varied.typ")
    with path.open("w") as f:
        if justify:
            f.write("#set par(justify: true)\n")
        for i in range(160):
            if i % 10 == 0:
                f.write(f"== Chapter {1 + i // 10}\n\n")
            row = rng.choices(words, k=rng.randrange(24, 151))
            for j in range(0, len(row), 7):
                row[j] = row[j].capitalize()
                if not justify and j + 2 < len(row):
                    row[j + 2] = f"*{row[j+2]}*"
                if j + 6 < len(row):
                    row[j + 6] += "."
            f.write(" ".join(row) + "\n\n")
    return path


def math_workloads(dest):
    """Vary expression diversity independently of the number of inline/display rows."""
    rng = random.Random(53)
    forms = (
        "a^2 + b^2 = c^2", "x_(n+1) + t >= 2", "a_1^2 + b_1^2= c_1^2", "alpha_i = x + y - z",
        "f(x) = sin(x) + cos(x)", "sqrt(a^2+b^2) = c", "sum_(i=1)^n a_i = n",
        "integral_0^1 x dif x = 1/2", "lim_(t->0) f(x) = f(0)", "y = (a + b)/(c + d)", "k in A",
        "d = 1.23 + 456.78", "f(1) = 123456.789", "g(x) = sin^2(x) + cos^2(x)",
        "sqrt(3-2 sqrt(2)) = sqrt(2)-1",
    )
    for name, options in (
        ("mixed", forms), ("simple", forms[:4]), ("series", forms[6:7]),
        ("numerical", forms[11:13]), ("unique", forms),
    ):
        path = dest / f"math-{name}.typ"
        with path.open("w", encoding="utf-8") as out:
            for i in range(350):
                a, b, c, d = (rng.choice(options) + (f" + {4*i+j}" if name == "unique" else "")
                              for j in range(4))
                out.write(f"Taking ${a}$ from the previous example, we have ${b}$ and ${c}$.\n$ {d} $\n\n")
        yield path, 19


def projects(dest):
    """Held-out examples exercising evaluation, pagination and annotations."""
    report = dest / "index.typ"
    with report.open("w", encoding="utf-8") as out:
        out.write('#set heading(numbering: "1.")\n#set page(numbering: "1")\n'
                  '#outline(depth: 1)\n#pagebreak()\n')
        for i in range(1, 51):
            out.write(f'= Trial {i} <trial-{i}>\n'
                      f'See @trial-{i % 50 + 1} on #ref(<trial-{i % 50 + 1}>, form: "page").\n\n'
                      f'#lorem({60 + i})\n\n')
    yield report, 13

    rows = dest / "rows.typ"
    rows.write_text(
        '#set page(margin: 18mm, numbering: "1 / 1")\n'
        '#let row(i) = ([Sample #i], [#(i * i)], [#(i * i * i)])\n'
        '#table(columns: (1fr, 1fr, 1fr), table.header([Name], [Area], [Volume]),'
        '..range(1, 301).map(row).flatten())\n',
        encoding="utf-8",
    )
    yield rows, 19

    data = dest / "data.typ"
    (dest / "measurements.csv").write_text(
        "".join(f"{i},{(i * 17 + 3) % 101}\n" for i in range(3000)), encoding="utf-8")
    data.write_text(
        '#let rows = csv("measurements.csv")\n'
        '#let values = rows.map(row => int(row.at(1)))\n'
        'Total of #values.len() readings: #values.sum().\n',
        encoding="utf-8",
    )
    yield data, 19


def verify(reference, candidate, pixels):
    """Compare the rendered output before collecting timing samples."""
    from check_math import differences, fitz
    from compare_layout import links_match

    with fitz.open(reference) as expected, fitz.open(candidate) as actual:
        count, rules, drift, error = differences(expected, actual, pixels)
        if expected.get_toc() != actual.get_toc():
            raise ValueError("different PDF bookmarks")
        if not links_match(expected, actual):
            raise ValueError("different links or destinations")
        return dict(glyphs=count, rules=rules, max_drift_pt=drift,
                    max_ink_error=error if pixels else None)


def run(cmd, env):
    start = time.perf_counter_ns()
    p = subprocess.run(cmd, capture_output=True, env=env, timeout=120)
    elapsed = time.perf_counter_ns() - start
    if p.returncode:
        raise SystemExit(f"{cmd} exited {p.returncode}\n{p.stderr.decode(errors='replace')}")
    return elapsed, p


def describe(path, env):
    with path.open("rb") as f:
        data = f.read()
    if not data.startswith(b"%PDF-") or not data.rstrip().endswith(b"%%EOF"):
        raise SystemExit(f"{path} isn't a complete PDF")
    pages = None
    if shutil.which("pdfinfo"):
        _, result = run(["pdfinfo", path], env)
        pages = int(re.search(rb"(?m)^Pages:\s+(\d+)", result.stdout)[1])
    return dict(bytes=len(data), sha256=hashlib.sha256(data).hexdigest(), pages=pages)


def summary(values):
    med = statistics.median(values)
    return dict(median_ns=med, best_ns=min(values),
                mad_ns=statistics.median(abs(x-med) for x in values), samples_ns=values)


def measure(opts, root, src, count, env):
    print(f"{src.name} ({src.stat().st_size:,} source bytes)", flush=True)
    variants = dict(opts.binary)
    if opts.mode != "core" or opts.verify:
        if opts.rust and opts.mode != "core":
            variants["rust"] = opts.rust
        if not opts.no_typst:
            variants["typst"] = opts.typst
            variants.update(opts.reference)
    wall, core, records = {}, {}, {}
    references = {"typst", *dict(opts.reference)}
    for name, executable_path in variants.items():
        out = root / f"{name}.pdf"
        if name in references:
            cmd = [executable_path, "compile", src, out]
        else:
            cmd = [executable_path, "build", src, "-o", out]
        blood = name != "rust" and name not in references
        # Validate successful compilation and renderer outside timed samples.
        _, check = run(cmd + (["--timing"] if blood else []), env)
        record = describe(out, env)
        route = "typst" if name in references else name
        if blood:
            route = re.search(rb"(?m)^engine=(native|typst) ", check.stderr)
            if route is None:
                raise SystemExit(f"no engine reported by {name}")
            route = route[1].decode()
            if route != "native" and not opts.allow_fallback:
                raise SystemExit(f"{src} delegated by {name}, use --allow-fallback for wall timing")
            if route == "native":
                core[name] = [executable_path, "bench", src, "-n", str(count), "--json"]
        record["engine"] = route
        records[name] = record
        wall[name] = cmd

    # Do not accidentally claim a faster build for different output.
    if opts.identical:
        if len({records[n]["sha256"] for n, _ in opts.binary}) > 1:
            raise SystemExit(f"different PDFs from Blood variants for {src}")
    if "typst" in records:
        ref = records["typst"]
        validated = {}
        for name, _ in opts.binary + opts.reference:
            if records[name]["engine"] == "typst" and records[name]["sha256"] != ref["sha256"]:
                raise SystemExit(f"{name} did not reproduce the reference PDF for {src}")
            if opts.verify and records[name]["engine"] == "native":
                digest = records[name]["sha256"]
                if digest not in validated:
                    try:
                        validated[digest] = verify(root / "typst.pdf", root / f"{name}.pdf", opts.pixels)
                    except ValueError as exc:
                        raise SystemExit(f"Verification failed for {name} on {src}: {exc}") from exc
                records[name]["verification"] = validated[digest]
            elif records[name]["pages"] != ref["pages"]:
                print(f"  Page count differs for {name} and typst")

    rng = random.Random(opts.seed)
    modes = [("wall", wall), ("core", core)]
    for mode, commands in modes:
        if opts.mode not in (mode, "both") or not commands:
            continue
        values = collections.defaultdict(list)
        cpu = collections.defaultdict(list)
        for _ in range(opts.rounds):
            order = list(commands)
            rng.shuffle(order)
            for name in order:
                if opts.cpu:
                    before = child_cpu_ns()
                elapsed, result = run(commands[name], env)
                if opts.cpu:
                    charged = child_cpu_ns() - before
                if mode == "core":
                    stages = json.loads(result.stdout)
                    if stages["bytes"] != records[name]["bytes"] or stages["iterations"] != count:
                        raise SystemExit(f"{name} bench and build disagree for {src}")
                    elapsed = stages["total_ns"]
                    records[name].setdefault("stages", []).append(stages)
                if opts.cpu:
                    cpu[name].append(round(charged / count) if mode == "core" else charged)
                values[name].append(elapsed)
        base = "typst" if "typst" in commands else next(iter(commands))
        for name in commands:
            record = records[name]
            data = record[mode] = summary(values[name])
            ratio = statistics.median(values[base]) / data["median_ns"]
            pages = record["pages"] if record["pages"] is not None else "?"
            extra = ""
            if opts.cpu:
                label = "bench_cpu" if mode == "core" else "build_cpu"
                cost = record[label] = summary(cpu[name])
                extra = f"  {label} {cost['median_ns']/1e6:.4f} ms"
            print(f"  {mode:4} {name:<14} {record['engine']:>6} {pages:>4}p "
                  f"{data['median_ns']/1e6:9.4f} ms median  {data['mad_ns']/1e6:7.4f} MAD  "
                  f"{ratio:6.2f}x vs {base}{extra}", flush=True)
    return {"input": src.name, "source_bytes": src.stat().st_size, "results": records}


def main():
    p = argparse.ArgumentParser(description=__doc__)
    p.add_argument("inputs", nargs="*", type=Path)
    p.add_argument("--rounds", type=int, default=11)
    p.add_argument("--seed", type=int, default=1729)
    p.add_argument("--mode", choices=("wall", "core", "both"), default="both")
    p.add_argument("--binary", action="append", type=variant, metavar="NAME=PATH")
    p.add_argument("--rust", type=executable, help="original Rust CLI, wall time only")
    p.add_argument("--typst", default="typst")
    p.add_argument("--reference", action="append", type=variant, metavar="NAME=PATH", default=[],
                   help="also time another Typst executable and require byte-identical PDFs")
    p.add_argument("--cpu", action="store_true",
                   help="also record child-process CPU time per render (POSIX)")
    p.add_argument("--no-typst", action="store_true")
    p.add_argument("--allow-fallback", action="store_true")
    p.add_argument("--identical", action="store_true", help="require matching PDFs from Blood builds")
    p.add_argument("--generated", action="store_true", help="include longer and non-repeating workloads")
    p.add_argument("--math", action="store_true", help="include mixed, repeated and unique equations")
    p.add_argument("--projects", action="store_true", help="include outlines, tables and CSV evaluation")
    p.add_argument("--verify", action="store_true",
                   help="require matching native glyph positions, rules, bookmarks and links (PyMuPDF)")
    p.add_argument("--pixels", action="store_true", help="add a 144 dpi raster check to --verify (NumPy)")
    p.add_argument("--json", type=Path, help="record samples, stages, PDF digests and metadata")
    opts = p.parse_args()
    opts.verify |= opts.pixels
    if opts.no_typst and opts.verify:
        p.error("--verify requires Typst")
    if opts.verify:
        try:
            import check_math
            if opts.pixels:
                import numpy
        except ImportError as exc:
            p.error(f"missing comparison dependency: {exc}")
    if opts.rounds < 1:
        p.error("rounds must be positive")
    if not opts.binary:
        opts.binary = [variant("blood=./typrst")]
    if (opts.math or opts.projects) and opts.rust and opts.mode != "core":
        p.error("the Rust baseline cannot render --math or --projects")
    if opts.reference and (opts.no_typst or opts.mode == "core"):
        p.error("--reference requires wall measurements and a Typst baseline")
    if opts.cpu and os.name != "posix":
        p.error("--cpu requires POSIX child resource accounting")
    if len(dict(opts.binary + opts.reference)) != len(opts.binary) + len(opts.reference):
        p.error("choose a distinct name for each build")
    if not opts.no_typst and (opts.mode != "core" or opts.verify):
        opts.typst = executable(opts.typst)
    with tempfile.TemporaryDirectory() as td:
        root = Path(td)
        env = dict(os.environ, XDG_CACHE_HOME=td, SOURCE_DATE_EPOCH="1700000000",
                   LANG="C", LC_ALL="C", TYPRST_TYPST=opts.typst)
        jobs = [(path, 501 if path.stat().st_size < 1024 else 51)
                for path in (opts.inputs or [Path("fixtures/small.typ"), Path("fixtures/large.typ")])]
        if opts.generated:
            for path, n in synthesize(td):
                if Path(path).parent == root:
                    jobs.append((Path(path), n | 1))
            jobs.extend([(varied(root, False), 23), (varied(root, True), 11)])
        if opts.math:
            jobs.extend(math_workloads(root))
        if opts.projects:
            jobs.extend(projects(root))
        meta = dict(rounds=opts.rounds, seed=opts.seed, platform=platform.platform(),
                    variants=opts.binary, references=opts.reference, rust=opts.rust,
                    cpu=opts.cpu, ignore_system_fonts=env.get("TYPST_IGNORE_SYSTEM_FONTS"),
                    documents=[])
        if not opts.no_typst and (opts.mode != "core" or opts.verify):
            meta["typst"] = run([opts.typst, "--version"], env)[1].stdout.decode().strip()
        for path, n in jobs:
            meta["documents"].append(measure(opts, root, path, n, env))
        if opts.json:
            opts.json.write_text(json.dumps(meta, indent=2) + "\n")


if __name__ == "__main__":
    main()
