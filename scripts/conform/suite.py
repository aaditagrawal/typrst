"""Run typst's own test suite: official crates (tools/oracle) against our engine.

    uv run --no-project python -I scripts/conform/suite.py ENGINE [--filter RE] [--list-failures]
    ... suite.py ENGINE --show NAME      one case, both dumps side by side
    ... suite.py --check-oracle          reference dumps against the suite's // Error: annotations

Set TYPRST_REF to the directory with typst/ (tag v0.15.1) and vendor/.
"""

import argparse
import re
import sys
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
import common

VERSION = "0.15.1"
# Ignored by typst's own runner.
UNSTABLE = ('"html export is under active development and incomplete"', '"bundle export is experimental"')
HEADER = re.compile(r"^--- *(\S+) +(.*?) *---\s*$")
ATTR = re.compile(r"([\w-]+)(?:\(([^)]*)\))?")
NOTE = re.compile(r"^ *// (Error|Warning|Hint): (.*)$")
RANGE = re.compile(r'^(?:"([^"]*)" )?(?:(\d+)(?::(\d+))?(?:-(\d+)(?::(\d+))?)? )?(.*)$')


def tests():
    """All tests of the suite as (name, attrs, file, first line, body, notes)."""
    root = common.REF / "typst"
    for path in sorted((root / "tests/suite").rglob("*.typ")):
        text = path.read_text()
        if text.startswith("// SKIP"):
            continue
        rel = path.relative_to(root).as_posix()
        current = None
        for number, line in enumerate(text.split("\n"), 1):
            if line.startswith("---"):
                if current:
                    yield finish(*current)
                match = HEADER.match(line)
                if not match:
                    sys.exit(f"{rel}:{number}: cannot read test header")
                attrs = {m[1]: m[2] for m in ATTR.finditer(match[2])}
                current = (match[1], attrs, rel, number + 1, [])
            elif current:
                current[4].append(line)
        if current:
            if current[4] and current[4][-1] == "":
                current[4].pop()
            yield finish(*current)


def finish(name, attrs, rel, first, lines):
    body, notes = [], []
    for line in lines:
        match = NOTE.match(line)
        if match:
            notes.append((len(body) + 1, match[1], match[2]))
        else:
            body.append(line)
    return name, attrs, rel, first, "".join(l + "\n" for l in body), notes


def cases():
    root = common.REF / "typst"
    paged = {"paged", "pdf", "pdftags"}
    for name, attrs, rel, first, body, notes in tests():
        targets = []
        if "eval" in attrs:
            targets.append("eval")
        if paged & attrs.keys():
            targets.append("paged")
        targets += [t for t in ("html", "bundle") if t in attrs]
        standards = [s.strip() for s in (attrs.get("pdfstandard") or "").split(",") if s.strip()]
        for target in targets:
            case = {
                "name": name if target == "paged" else f"{name}.{target}",
                "kind": "suite",
                "target": target,
                "root": str(root),
                "assets": str(common.ASSETS),
                "main": rel,
                "source": body,
                "_group": rel.removeprefix("tests/suite/"),
                "_where": f"{rel}:{first}",
                "_test": name,
                "_notes": notes,
            }
            if target == "paged" or (target == "bundle" and standards):
                case["pdf"] = standards
            yield case


def annotations(notes):
    out = set()
    for line, kind, text in notes:
        file, a, b, c, d, message = RANGE.match(text).groups()
        base = 0 if file else line - 1
        if a is None:
            span = "-"
        else:
            if b is None:
                start = (line, int(a))
                end = (line, int(c)) if c else start
            else:
                start = (base + int(a), int(b))
                end = (base + int(c), int(d)) if d else start
            span = f"{start[0]}:{start[1]}-{end[0]}:{end[1]}"
        out.add((kind, (file or "").removeprefix("/"), span, message.strip().replace("VERSION", VERSION)))
    return out


def check_oracle(all_cases, ref_dir):
    """The union of a test's diagnostics over its targets must equal its annotations."""
    import json

    by_test = {}
    for c in all_cases:
        by_test.setdefault(c["_test"], []).append(c)
    bad = crashed = 0
    for name, group in by_test.items():
        seen = set()
        for c in group:
            dump = common.read_dump(ref_dir / f"{c['name']}.dump")
            if dump.result not in ("ok", "error"):
                crashed += 1
                print(f"{c['name']}: {dump.result}")
            for diag in dump.diags + dump.pdf[1:]:
                if diag[0].endswith(UNSTABLE):
                    continue
                parent = ("", "-")
                for line in diag:
                    f = common.FIELD.findall(line)
                    if f[0] == "T0":
                        continue
                    kind = "Hint" if f[0] == "H" else f.pop(1).capitalize()
                    file = "" if f[1] == "-" else json.loads(f[1])
                    if file.startswith("@test/"):
                        file = "tests/packages/" + file[6:].replace(":", "-", 1)
                    message = json.loads(f[3]).replace("\n", "\\n")
                    at = ("" if file == c["main"] else file, f[2])
                    # Hints without a place of their own belong to the diagnostic's.
                    if kind == "Hint":
                        at = parent if f[1] == "-" else at
                    else:
                        parent = at
                    seen.add((kind, *at, message.strip()))
        want = annotations(group[0]["_notes"])
        if seen != want:
            bad += 1
            print(f"{name} ({group[0]['_where']})")
            for x in sorted(want - seen):
                print("  annotated only:", x)
            for x in sorted(seen - want):
                print("  emitted only:  ", x)
    print(f"{len(by_test)} tests, {len(all_cases)} dumps, {crashed} without result, {bad} differ from their annotations")
    return bool(bad or crashed)


def main():
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    common.add_arguments(parser)
    parser.add_argument("--check-oracle", action="store_true")
    args = parser.parse_args()
    all_cases = list(cases())
    if args.check_oracle:
        return check_oracle(all_cases, common.run_oracle(all_cases, "suite", force=args.rebuild))
    return common.main(args, all_cases, "suite")


if __name__ == "__main__":
    sys.exit(main())
