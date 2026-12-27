"""Shared parts of the conformance tools: run engines over a manifest, read and
compare dumps (tools/oracle/FORMAT.md), report. Standard library only."""

import collections
import hashlib
import json
import math
import os
import re
import select
import shutil
import signal
import subprocess
import sys
import tempfile
import threading
import time
from pathlib import Path

REPO = Path(__file__).resolve().parents[2]
REF = Path(os.environ.get("TYPRST_REF", Path.home() / ".cache/typrst-conform/ref"))
# Test files and fonts at typst-dev-assets' tag v0.15.1, as locked by typst's Cargo.lock.
ASSETS = Path(os.environ.get("TYPRST_ASSETS", REF / "vendor/typst-dev-assets/files"))
WORK = Path(os.environ.get("TYPRST_CONFORM_WORK", REF.parent / "conform"))
ORACLE = Path(os.environ.get("TYPRST_ORACLE", REF.parent / "tmp/oracle/target/release/typst-oracle"))


# --- running -----------------------------------------------------------------


# Apply the limit to each compiler, including retries. A resident-memory
# poll misses compressed pages and can lose a race with recursive grid layout.
COMPILER_LIMIT_MIB = 1024


def compiler_command(command):
    """On macOS the kernel terminates a worker that exceeds its memory budget."""
    if sys.platform == "darwin":
        return ["/usr/sbin/taskpolicy", "-m", str(COMPILER_LIMIT_MIB), *command]
    return command


def write_manifest(cases, path):
    path.parent.mkdir(parents=True, exist_ok=True)
    keys = lambda c: {k: v for k, v in c.items() if not k.startswith("_")}
    path.write_text("".join(json.dumps(keys(c), ensure_ascii=False) + "\n" for c in cases))


def run_oracle(cases, name, force=False, jobs=6, timeout=60):
    """Dump `cases` with the oracle, reusing cached dumps. Returns the directory."""
    if not ORACLE.exists():
        sys.exit(f"no oracle at {ORACLE}: run tools/oracle/build.sh or set TYPRST_ORACLE")
    out = WORK / "oracle" / name
    out.mkdir(parents=True, exist_ok=True)
    stat = ORACLE.stat()
    version = f"{stat.st_size}:{stat.st_mtime_ns}"
    index_path = out / "index.json"
    index = {}
    if not force and index_path.exists():
        index = json.loads(index_path.read_text())
    key = lambda c: hashlib.sha256(
        (version + json.dumps({k: v for k, v in c.items() if k[0] != "_"}, sort_keys=True)).encode()
    ).hexdigest()[:24]
    todo = [c for c in cases if index.get(c["name"]) != key(c) or not (out / f"{c['name']}.dump").exists()]
    if todo:
        start = time.time()
        # The oracle isolates panics itself and parallelises inside one process.
        # Dumps are moved into the cache only when complete, as others may be reading it.
        fresh = Path(tempfile.mkdtemp(prefix="oracle-", dir=WORK))
        results = run_engine([str(ORACLE), "dump", "--jobs", str(jobs)], todo, fresh, 1, timeout, label="oracle")
        # Several cases run at once, so a crash or a hang may have been a neighbour's fault.
        suspects = [c for c in todo if results[c["name"]]["status"] != "done"]
        if suspects:
            command = [str(ORACLE), "dump", "--jobs", "1"]
            results |= run_engine(command, suspects, fresh, min(4, len(suspects)), timeout, label="oracle")
        for c in todo:
            status = results[c["name"]]["status"]
            if status == "done":
                index[c["name"]] = key(c)
            else:
                index.pop(c["name"], None)
                (fresh / f"{c['name']}.dump").write_text(f"DUMP 1\nCASE {json.dumps(c['name'])} -\nRESULT {status}\n")
            (fresh / f"{c['name']}.dump").replace(out / f"{c['name']}.dump")
        (fresh / "index.json").write_text(json.dumps(index))
        (fresh / "index.json").replace(index_path)
        shutil.rmtree(fresh, ignore_errors=True)
        bad = [n for n, r in results.items() if r["status"] != "done"]
        print(f"oracle: {len(todo)} dumps in {time.time() - start:.1f}s", file=sys.stderr)
        if bad:
            print(f"oracle: no dump for {', '.join(bad[:20])}", file=sys.stderr)
    return out


def run_engine(command, cases, out, shards, timeout, label="engine"):
    """Run `command --manifest F --out DIR` over cases, split over `shards` processes.

    Returns {name: {status: done|crash|timeout, ms, message}}. A process that dies is
    blamed on the cases begun but not ended; the shard goes on after them.
    """
    command = compiler_command(command)
    if sys.platform == "darwin":
        shards = min(shards, 2)
    out.mkdir(parents=True, exist_ok=True)
    for c in cases:
        (out / f"{c['name']}.dump").unlink(missing_ok=True)
    results = {}
    lock = threading.Lock()
    tmp = Path(tempfile.mkdtemp(prefix="conform-", dir=WORK))

    def shard(i):
        rest = cases[i::shards]
        run = 0
        stalled = 0
        while rest:
            run += 1
            manifest = tmp / f"{i}-{run}.jsonl"
            errors = tmp / f"{i}-{run}.err"
            write_manifest(rest, manifest)
            with open(errors, "wb") as err:
                proc = subprocess.Popen(
                    [*command, "--manifest", str(manifest), "--out", str(out)],
                    stdout=subprocess.PIPE, stderr=err, stdin=subprocess.DEVNULL, cwd=REPO,
                )
            fd = proc.stdout.fileno()
            begun, ended, buffer, hung = {}, set(), b"", set()
            while True:
                limit = min(begun.values(), default=time.time()) + timeout - time.time()
                ready, _, _ = select.select([fd], [], [], max(0.0, limit))
                if not ready:
                    now = time.time()
                    hung = {k for k, t in begun.items() if now - t >= timeout - 0.01} or set(begun)
                    proc.kill()
                    break
                data = os.read(fd, 1 << 16)
                if not data:
                    break
                buffer += data
                *lines, buffer = buffer.split(b"\n")
                for line in lines:
                    parts = line.decode("utf-8", "replace").split(" ")
                    if parts[0] not in ("BEGIN", "END") or len(parts) < 2 or not parts[1].isdigit():
                        continue
                    k = int(parts[1])
                    if parts[0] == "BEGIN":
                        begun[k] = time.time()
                    elif k in begun:
                        ms = (time.time() - begun.pop(k)) * 1000
                        ended.add(k)
                        with lock:
                            results[rest[k]["name"]] = {"status": "done", "ms": round(ms, 1)}
            proc.stdout.close()
            code = proc.wait()
            tail = errors.read_bytes()[-2000:].decode("utf-8", "replace").strip()
            if code == -signal.SIGKILL and not hung and sys.platform == "darwin":
                tail = f"SIGKILL (compiler limit {COMPILER_LIMIT_MIB} MiB) " + tail[-500:]
            lost = hung or set(begun)
            for k in lost:
                status = "timeout" if hung else "crash"
                message = f"over {timeout}s" if hung else f"exit {code}: {tail[-600:]}"
                with lock:
                    results[rest[k]["name"]] = {"status": status, "ms": 0, "message": message}
            if not lost and not ended:
                stalled += 1
                if stalled > 1 or code == 0:
                    for c in rest:
                        with lock:
                            results[c["name"]] = {"status": "crash", "ms": 0, "message": f"{label} did not start a case (exit {code}): {tail[-600:]}"}
                    return
            rest = [c for k, c in enumerate(rest) if k not in ended and k not in lost]

    threads = [threading.Thread(target=shard, args=(i,)) for i in range(max(1, min(shards, len(cases) or 1)))]
    for t in threads:
        t.start()
    for t in threads:
        t.join()
    shutil.rmtree(tmp, ignore_errors=True)
    return results


# --- comparing ---------------------------------------------------------------

FIELD = re.compile(r'(?:[^\s"]|"(?:[^"\\]|\\.)*")+')
STRING = re.compile(r'"(?:[^"\\]|\\.)*"')
NUMBER = re.compile(r"(?<![\w.#-])-?(?:\d+(?:\.\d+)?|inf|nan)(?![\w.])")
COLOR = re.compile(r"\b(luma|rgb|linear-rgb|oklab|cmyk|oklch|hsl|hsv)\(([^()]*)\)")

FIELDS = {
    "P": ["width", "height", "fill", "bleed", "bleed", "bleed", "bleed", "number", "numbering"],
    "T": ["font", "variations", "size", "fill", "stroke", "lang", "linear", "linear", "linear", "linear", "x", "y"],
    "S": ["fill", "rule", "stroke", "linear", "linear", "linear", "linear"],
    "I": ["kind", "width", "height", "linear", "linear", "linear", "linear", "x", "y", "pixels", "pixels", "scaling", "length", "hash", "alt"],
    "L": ["dest", "width", "height", "linear", "linear", "linear", "linear", "x", "y"],
    "G": ["start/end", "ordinal"],
}
NAMES = {"P": "page", "T": "text", "g": "glyphs", "S": "shape", "I": "image", "L": "link",
         "CB": "clip", "CE": "clip", "TB": "tile", "TE": "tile", "F": "file", "X": "html",
         "E": "eval", "R": "repr", "N": "info", "D": "diagnostics"}


def close(a, b, tol):
    if a == b:
        return True
    x, y = float(a), float(b)
    if math.isnan(x) or math.isnan(y):
        return math.isnan(x) and math.isnan(y)
    return abs(x - y) <= tol + abs(x) * 1e-6


def same_color(a, b):
    if a == b:
        return True
    ma, mb = COLOR.fullmatch(a), COLOR.fullmatch(b)
    if not ma or not mb or ma[1] != mb[1]:
        return False
    xs, ys = ma[2].split(","), mb[2].split(",")
    if len(xs) != len(ys):
        return False
    hue = {"oklch": 2, "hsl": 0, "hsv": 0}.get(ma[1])
    for i, (x, y) in enumerate(zip(xs, ys)):
        if i == hue:
            d = abs(float(x) - float(y)) % 360
            if min(d, 360 - d) > 0.5:
                return False
        elif not close(x, y, 0.004):
            return False
    return True


def same_field(a, b, tol=0.01):
    """Equality of one field: strings exactly, colors by component, numbers within tol."""
    if a == b:
        return True
    if STRING.findall(a) != STRING.findall(b):
        return False
    a, b = STRING.sub("''", a), STRING.sub("''", b)
    ca, cb = [m[0] for m in COLOR.finditer(a)], [m[0] for m in COLOR.finditer(b)]
    if len(ca) != len(cb) or not all(map(same_color, ca, cb)):
        return False
    a, b = COLOR.sub("color", a), COLOR.sub("color", b)
    return NUMBER.sub("0", a) == NUMBER.sub("0", b) and all(
        close(x, y, tol) for x, y in zip(NUMBER.findall(a), NUMBER.findall(b))
    )


def diff_line(a, b):
    """None if equal, else the name of the first differing field."""
    if a == b:
        return None
    if a is None or b is None:
        return "missing" if b is None else "extra"
    fa, fb = FIELD.findall(a), FIELD.findall(b)
    if fa[0] != fb[0]:
        return "kind"
    kind = fa[0]
    if kind == "g":
        if len(fa) != len(fb):
            return "glyph count"
        soft = None
        for ga, gb in zip(fa[1:], fb[1:]):
            if ga == gb:
                continue
            xa, xb = ga.split(","), gb.split(",")
            if xa[0] != xb[0]:
                return "glyph id"
            if not all(close(x, y, 0.01) for x, y in zip(xa[1:4], xb[1:4])):
                return "glyph position"
            if xa[4:] != xb[4:]:
                soft = "cluster"
        return soft
    if kind == "X":
        return None if a == b else "html"
    names = FIELDS.get(kind, [])
    for i in range(1, max(len(fa), len(fb))):
        name = names[i - 1] if i <= len(names) else {"S": "path", "CB": "path", "T": "content"}.get(kind, "field")
        if i >= len(fa) or i >= len(fb):
            return name
        if not same_field(fa[i], fb[i], 0.001 if name == "linear" else 0.01):
            return name
    return None


class Dump:
    """A parsed dump: lines sorted into the streams that are compared on their own."""

    def __init__(self, text):
        self.result = "missing"
        self.diags, self.info, self.items, self.tags, self.pdf = [], [], [], [], []
        diags = self.diags
        for line in text.split("\n"):
            key = line.split(" ", 1)[0]
            if key == "RESULT":
                self.result = line[7:]
            elif key == "D":
                diags.append([line])
            elif key in ("H", "T0"):
                if diags:
                    diags[-1].append(line)
            elif key == "N":
                self.info.append(line)
            elif key == "G":
                self.tags.append(line)
            elif key == "PDF":
                self.pdf = diags = [[line]]
            elif key and key not in ("DUMP", "CASE"):
                self.items.append(line)

    @property
    def pages(self):
        return sum(line.startswith("P ") for line in self.items)


def read_dump(path):
    try:
        return Dump(Path(path).read_text(errors="replace"))
    except FileNotFoundError:
        return None


def no_trace(diags):
    return ["\n".join(l for l in d if not l.startswith("T0")) for d in diags]


def compare(ref, got):
    """Returns (category or None, detail, soft differences)."""
    soft = []
    if ref.result.startswith("panic") or ref.result in ("crash", "timeout"):
        return "oracle-" + ref.result, "the reference has no dump", soft
    if got is None:
        return "no-dump", "engine wrote no dump", soft
    if ref.result != got.result:
        first = next(iter(no_trace(got.diags)), "")
        return f"result:{ref.result}->{got.result}", first or "no diagnostics", soft
    a, b = no_trace(ref.diags), no_trace(got.diags)
    if a != b:
        ca, cb = collections.Counter(a), collections.Counter(b)
        if ca == cb:
            soft.append("diagnostic order")
        else:
            lost, extra = list((ca - cb).elements()), list((cb - ca).elements())
            text = "\n".join(["- " + x for x in lost[:3]] + ["+ " + x for x in extra[:3]])
            return "diagnostics", text, soft
    elif ref.diags != got.diags:
        soft.append("trace")
    for x, y in zip_longest(ref.info, got.info):
        if x != y:
            return "info", f"- {x}\n+ {y}", soft
    page = 0
    for n, (x, y) in enumerate(zip_longest(ref.items, got.items)):
        if x == y:
            page += x.startswith("P ")
            continue
        field = diff_line(x, y)
        if x and x.startswith("P "):
            page += 1
        if field is None:
            continue
        if field == "cluster":
            if "cluster" not in soft:
                soft.append("cluster")
            continue
        kind = NAMES.get((x or y).split(" ", 1)[0], "item")
        if kind == "html" and x and y and mask_svg(ref.items) == mask_svg(got.items):
            soft.append("html svg")
            break
        where = f"page {page} item {n}"
        if ref.pages != got.pages:
            where += f" (pages {ref.pages} != {got.pages})"
        return f"{kind}:{field}", f"{where}\n- {x}\n+ {y}", soft
    for x, y in zip_longest(ref.tags, got.tags):
        if diff_line(x, y):
            soft.append("tags")
            break
    if ref.pdf and got.pdf and no_trace(ref.pdf) != no_trace(got.pdf):
        soft.append("pdf diagnostics")
    return None, "", soft


def mask_svg(items):
    text = "\n".join(json.loads(l[2:]) if l.startswith("X ") else l for l in items)
    return re.sub(r"<svg\b.*?</svg>", "<svg/>", text, flags=re.S)


def zip_longest(a, b):
    for i in range(max(len(a), len(b))):
        yield (a[i] if i < len(a) else None), (b[i] if i < len(b) else None)


# --- reporting ---------------------------------------------------------------


def evaluate(cases, ref_dir, out_dir, runs, strict=False):
    report = {}
    for c in cases:
        name = c["name"]
        run = runs.get(name, {"status": "crash", "message": "not run", "ms": 0})
        entry = {"group": c["_group"], "where": c["_where"], "ms": run["ms"]}
        if run["status"] != "done":
            entry.update(status="fail", category=run["status"], detail=run.get("message", ""), soft=[])
        else:
            category, detail, soft = compare(read_dump(ref_dir / f"{name}.dump"), read_dump(out_dir / f"{name}.dump"))
            if strict and not category and soft:
                category, detail = f"soft:{soft[0]}", ", ".join(soft)
            entry.update(status="fail" if category else "pass", category=category, detail=detail, soft=soft)
        report[name] = entry
    return report


def summary(report, elapsed=None, list_failures=False, baseline=None, limit=0):
    groups = collections.OrderedDict()
    for entry in report.values():
        g = groups.setdefault(entry["group"], [0, 0])
        g[0] += entry["status"] == "pass"
        g[1] += 1
    width = max(map(len, groups), default=0)
    for group, (ok, total) in sorted(groups.items()):
        print(f"{group:<{width}}  {ok:>4}/{total:<4} {'#' * round(20 * ok / total):<20}")
    failures = {n: e for n, e in report.items() if e["status"] != "pass"}
    if list_failures:
        print()
        for i, (name, e) in enumerate(failures.items()):
            if limit and i == limit:
                print(f"... {len(failures) - limit} more")
                break
            print(f"FAIL {name}  [{e['category']}]  {e['where']}")
            for line in e["detail"].split("\n")[:8]:
                print("     " + (line if len(line) < 300 else line[:300] + "..."))
    counts = collections.Counter(e["category"] for e in failures.values())
    if counts:
        print("\nfailures by category")
        for category, n in counts.most_common():
            print(f"  {n:>5}  {category}")
    soft = collections.Counter(s for e in report.values() if e["status"] == "pass" for s in e["soft"])
    if soft:
        print("soft differences in passing cases: " + ", ".join(f"{k} {n}" for k, n in soft.most_common()))
    if baseline and Path(baseline).exists():
        old = json.loads(Path(baseline).read_text())["cases"]
        both = [n for n in report if n in old]
        lost = [n for n in both if old[n]["status"] == "pass" and report[n]["status"] != "pass"]
        won = [n for n in both if old[n]["status"] != "pass" and report[n]["status"] == "pass"]
        print(f"against {baseline}: {len(won)} newly passing, {len(lost)} regressed")
        for n in lost:
            print(f"  REGRESSED {n}  [{report[n]['category']}]")
    ok = len(report) - len(failures)
    note = f" in {elapsed:.1f}s" if elapsed is not None else ""
    print(f"\n{ok}/{len(report)} passed ({100 * ok / max(1, len(report)):.2f}%){note}")
    return not failures


def show(name, ref_dir, out_dir, source=None, context=8):
    if source:
        print("--- source")
        for i, line in enumerate(source.rstrip("\n").split("\n"), 1):
            print(f"{i:>4} {line}")
    a = (ref_dir / f"{name}.dump").read_text().rstrip("\n").split("\n")
    path = out_dir / f"{name}.dump"
    b = path.read_text(errors="replace").rstrip("\n").split("\n") if path.exists() else []
    cols = shutil.get_terminal_size((200, 40)).columns
    half = max(40, (cols - 5) // 2)
    rows = [(x, y, diff_line(x, y) if (x or "") != (y or "") else None) for x, y in zip_longest(a, b)]
    marked = [i for i, r in enumerate(rows) if r[2]]
    print(f"--- {name}: official | ours, {len(marked)} of {len(rows)} lines differ")
    first = marked[0] if marked else 0
    for i, (x, y, field) in enumerate(rows):
        if i < first - context or i > first + 4 * context:
            continue
        x, y = x or "", y or ""
        for k in range(0, max(len(x), len(y), 1), half):
            mark = "|" if not field else "*"
            print(f"{x[k:k + half]:<{half}} {mark} {y[k:k + half]}")
        if field:
            print(f"{'':<{half}} ^ {field}")


def add_arguments(parser):
    parser.add_argument("engine", nargs="?", help="engine binary (typrst-dev); without it only the reference is made")
    parser.add_argument("--shards", type=int, default=6)
    parser.add_argument("--timeout", type=float, default=10, help="seconds per case")
    parser.add_argument("--filter", help="regex over case names and files")
    parser.add_argument("--list-failures", action="store_true")
    parser.add_argument("--limit", type=int, default=0, help="at most this many listed failures")
    parser.add_argument("--show", metavar="NAME", help="run one case and show both dumps side by side")
    parser.add_argument("--json", metavar="FILE", help="write the full report")
    parser.add_argument("--baseline", metavar="FILE", help="earlier --json report to compare with")
    parser.add_argument("--strict", action="store_true", help="tags, clusters, traces and pdf diagnostics must match too")
    parser.add_argument("--out", help="directory for our dumps")
    parser.add_argument("--rebuild", action="store_true", help="ignore cached reference dumps")
    parser.add_argument("--manifest-only", metavar="FILE", help="write the manifest and stop")
    parser.add_argument("--self", action="store_true", help="compare the oracle with itself (tests the tools)")


def main(args, cases, name):
    WORK.mkdir(parents=True, exist_ok=True)
    if args.show:
        cases = [c for c in cases if c["name"] == args.show] or sys.exit(f"no case {args.show}")
    elif args.filter:
        rx = re.compile(args.filter)
        cases = [c for c in cases if rx.search(c["name"]) or rx.search(c["_where"])]
    if args.manifest_only:
        write_manifest(cases, Path(args.manifest_only))
        print(f"{len(cases)} cases")
        return 0
    if not cases:
        sys.exit("no cases")
    ref_dir = run_oracle(cases, name, force=args.rebuild)
    if args.self:
        command = [str(ORACLE), "dump", "--jobs", "1"]
    elif args.engine:
        command = [str(Path(args.engine).resolve()), "dump"]
    else:
        print(f"{len(cases)} reference dumps in {ref_dir}")
        return 0
    # One directory per run, so that several people can use the tool at once.
    out_dir = Path(args.out) if args.out else Path(tempfile.mkdtemp(prefix=f"{name}-", dir=WORK))
    try:
        start = time.time()
        runs = run_engine(command, cases, out_dir, args.shards, args.timeout)
        report = evaluate(cases, ref_dir, out_dir, runs, args.strict)
        if args.show:
            entry = report[args.show]
            if entry["status"] == "fail":
                print(f"[{entry['category']}] {entry['where']}\n{entry['detail']}")
            show(args.show, ref_dir, out_dir, cases[0].get("source"))
            return entry["status"] != "pass"
        ok = summary(report, time.time() - start, args.list_failures, args.baseline, args.limit)
        if args.json:
            passed = sum(e["status"] == "pass" for e in report.values())
            Path(args.json).write_text(json.dumps({"passed": passed, "total": len(report), "cases": report}, indent=1))
        return 0 if ok else 1
    finally:
        if not args.out:
            shutil.rmtree(out_dir, ignore_errors=True)
