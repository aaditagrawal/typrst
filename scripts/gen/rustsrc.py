"""Minimal reader for the #[elem] structs and #[func] functions in Typst's sources."""
import re
from pathlib import Path


# math elements whose struct names exist elsewhere, too
MATH_TWINS = ("AttachElem", "UnderlineElem", "OverlineElem")


def strip_comments(s):
    s = re.sub(r"(?m)^\s*//[^\n]*\n", "", s)
    return re.sub(r"(?m)[ \t]+// [^\n\"]*$", "", s)


def matching(s, i):
    """Index after the bracket that closes s[i], skipping strings and chars."""
    pairs = {"(": ")", "[": "]", "{": "}"}
    stack = [pairs[s[i]]]
    i += 1
    while stack:
        c = s[i]
        if c == '"':
            i += 1
            while s[i] != '"':
                i += 2 if s[i] == "\\" else 1
        elif c == "'" and (s[i + 1] == "\\" or s[i + 2] == "'"):
            i = s.index("'", i + 2 + (s[i + 1] == "\\"))
        elif c in pairs:
            stack.append(pairs[c])
        elif c == stack[-1]:
            stack.pop()
        i += 1
    return i


def split_top(s):
    out, depth, start, i = [], 0, 0, 0
    while i < len(s):
        c = s[i]
        if c in "([{":
            i = matching(s, i)
            continue
        if c == "<":
            depth += 1
        elif c == ">" and s[i - 1] not in "-=":
            depth -= 1
        elif c == "," and depth == 0:
            out.append(s[start:i])
            start = i + 1
        i += 1
    out.append(s[start:])
    return [x.strip() for x in out if x.strip()]


def attrs(s):
    """Split leading attributes off an item: ({name: arg}, rest)."""
    found = {}
    s = s.strip()
    while s.startswith("#["):
        end = matching(s, 1)
        body = s[2:end - 1].strip()
        m = re.match(r"([\w:]+)\s*(.*)", body, re.S)
        arg = m[2].strip()
        if arg.startswith("("):
            arg = arg[1:-1].strip()
        found.setdefault(m[1], arg)
        s = s[end:].strip()
    return found, s


def scan(root):
    elems, funcs = {}, {}
    for crate in ("typst-library", "typst-html", "typst-layout"):
        for path in sorted((Path(root) / "crates" / crate / "src").rglob("*.rs")):
            src = strip_comments(path.read_text())
            for m in re.finditer(r"#\[(?:\w+::)*elem\b", src):
                end = matching(src, m.start() + 1)
                meta, rest = attrs(src[m.start():end + 400])
                k = re.search(r"struct (\w+)\s*([{;])", src[end:])
                if not k:
                    print("no struct after", path, src[m.start():end][:80])
                    continue
                if k[2] == ";":
                    src = src[:end + k.end() - 1] + "{}" + src[end + k.end():]
                between = src[end:end + k.start()]
                body_at = end + k.end() - 1
                body = src[body_at + 1:matching(src, body_at) - 1]
                fields = []
                for part in split_top(body):
                    a, rest = attrs(part)
                    fm = re.match(r"(?:pub(?:\([^)]*\))?\s+)?(?:r#)?(\w+)\s*:\s*(.*)", rest, re.S)
                    if not fm:
                        raise SystemExit(f"{path}: {k[1]}: {part!r}")
                    fields.append({"ident": fm[1], "ty": " ".join(fm[2].split()), "attrs": a})
                fields.sort(key=lambda f: "internal" in f["attrs"])
                elem_meta = src[m.start():end]
                caps = [c for c in split_top(elem_meta[elem_meta.index("elem") + 4:-1].strip().strip("()")) if re.fullmatch(r"[A-Z]\w*", c)]
                key = "Math" + k[1] if k[1] in MATH_TWINS and "/math/" in str(path) else k[1]
                elems[key] = {"file": str(path.relative_to(root)), "caps": caps, "fields": fields, "derive": between.strip()}
            for m in re.finditer(r"#\[func\b", src):
                rest = src[m.start():]
                fa = {}
                while rest.lstrip().startswith("#["):
                    a, _ = attrs(rest[:0] or rest.lstrip()[:matching(rest.lstrip(), 1)])
                    fa.update(a)
                    rest = rest.lstrip()[matching(rest.lstrip(), 1):]
                fm = re.match(r"\s*(?:pub(?:\([^)]*\))?\s+)?(?:const\s+)?fn (?:r#)?(\w+)\s*(?:<[^(]*>)?\s*\(", rest)
                if not fm:
                    continue
                start = fm.end() - 1
                stop = matching(rest, start)
                params = []
                for part in split_top(rest[start + 1:stop - 1]):
                    a, p = attrs(part)
                    if re.fullmatch(r"(?:&\s*)?(?:mut\s+)?self", p):
                        params.append({"ident": "self", "ty": "Self", "attrs": a})
                        continue
                    pm = re.match(r"(?:mut\s+)?(?:r#)?(\w+)\s*:\s*(.*)", p, re.S)
                    params.append({"ident": pm[1], "ty": " ".join(pm[2].split()), "attrs": a})
                impl = re.findall(r"(?m)^impl(?:<[^>]*>)?\s+(\w+)\s*\{", src[:m.start()])
                # A free function starts in column 0.
                line = src.rfind("\n", 0, m.start()) + 1
                owner = impl[-1] if impl and src[line] in " \t" else ""
                funcs.setdefault((str(path.relative_to(root)), owner, fm[1]), {"params": params, "attrs": fa, "ret": " ".join(rest[stop:].split("{")[0].split())})
    return elems, funcs


if __name__ == "__main__":
    import sys
    e, f = scan(sys.argv[1])
    print(len(e), len(f))
    tys = {}
    for x in list(e.values()) + list(f.values()):
        for p in x.get("fields", x.get("params")):
            tys[p["ty"]] = tys.get(p["ty"], 0) + 1
    print(len(tys))
    print("\n".join(f"{n} {t}" for t, n in sorted(tys.items(), key=lambda x: -x[1])))
