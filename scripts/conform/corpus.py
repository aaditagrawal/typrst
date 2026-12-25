"""Whole documents: typst's documentation examples, Typst Universe templates, package
README examples and standalone documents that public GitHub repositories ship in their package archives.

    uv run --no-project python -I scripts/conform/corpus.py --fetch      download the pinned packages
    ... corpus.py ENGINE [--group templates|docs|readme|samples] [suite.py's options]
    ... corpus.py --select                                               recompute corpus.json
    ... corpus.py ENGINE --dir DIR [--fetch] [--per-project N]           a directory of loose documents

--dir takes any .typ files and Typst code blocks of .md files that are not in the
corpus: a held-out check. Each entry of DIR is one project and the root of its files;
--fetch first downloads the packages they import. Files that official Typst rejects because
something is missing, blank pages and duplicates are left out; the rest are N per
project, chosen by a hash of the path.

corpus.json pins package versions with repository and licence. Nothing of
theirs is stored here: archives go to $TYPRST_PACKAGES (default $TYPRST_REF/../pkgcache),
from https://packages.typst.org only. --select also needs $TYPRST_REF/packages, a
checkout of typst/packages with at least the typst.toml files.
"""

import argparse
import collections
import concurrent.futures
import hashlib
import io
import json
import os
import re
import shutil
import sys
import tarfile
import tempfile
import tomllib
import urllib.error
import urllib.request
from pathlib import Path

HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE))
import common

PACKAGES = Path(os.environ.get("TYPRST_PACKAGES", common.REF.parent / "pkgcache"))
PINS = HERE / "corpus.json"
CAP = 3 << 30
IMPORT = re.compile(r"@preview/([a-z0-9][a-z0-9_-]*):(\d+\.\d+\.\d+)")
NAME = re.compile(r"[a-z0-9][a-z0-9_-]*/\d+\.\d+\.\d+")
FENCE = re.compile(r"^```(?:typ|typst)\s*\n(.*?)^```\s*$", re.S | re.M)
# Known widely used packages, always included in their latest version.
POPULAR = """cetz fletcher touying polylux codly codly-languages tablex showybox lovelace algorithmic
algo ctheorems theorion lemmify great-theorems thmbox physica unify metro zero mitex quill circuiteria
chronos timeliney gentle-clues colorful-boxes octique fontawesome cades tiaoma jogs wrap-it droplet drafting
glossarium glossy acrostiche hydra outrageous i-figured subpar equate tablem rowmantic pinit marge
cheq cmarker diagraph finite cetz-plot cetz-venn lilaq pintorita syntree xarrow whalogen alchemist
chemformula suiji oxifmt valkyrie linguify easytable tada numbly sourcerer zebraw pepentation
diatypst minideck note-me badgery keyle harbinger meander based tidy mantys alexandria pergamon
citegeist wordometer nth numty derive-it curryst truthfy gantty bytefield cartao wicked eqalc oasis-align
in-dexter bookletic umbra conchord sheetstorm scienceicons nulite frame-it fractusist tygre""".split()


def package_dir(name):
    return PACKAGES / "preview" / name


def size_of(path):
    return sum(f.stat().st_size for f in path.rglob("*") if f.is_file() and not f.is_symlink())


def download(name):
    """Fetch and unpack NAME/VERSION. Returns (name, unpacked bytes, error)."""
    target = package_dir(name)
    if target.is_dir():
        return name, 0, None
    if not NAME.fullmatch(name):
        return name, 0, "bad name"
    url = f"https://packages.typst.org/preview/{name.replace('/', '-')}.tar.gz"
    try:
        request = urllib.request.Request(url, headers={"User-Agent": "typst/0.15.1"})
        with urllib.request.urlopen(request, timeout=60) as response:
            data = response.read((100 << 20) + 1)
        if len(data) > 100 << 20:
            return name, 0, "archive over 100 MB"
        target.parent.mkdir(parents=True, exist_ok=True)
        tmp = Path(tempfile.mkdtemp(prefix=".tmp-", dir=target.parent))
        try:
            with tarfile.open(fileobj=io.BytesIO(data), mode="r:gz") as tar:
                total = 0
                for member in tar:
                    total += member.size
                    if total > 300 << 20:
                        return name, 0, "unpacks to over 300 MB"
                    if member.isfile() or member.isdir():
                        # Refuses absolute paths, "..", devices and set-id bits.
                        tar.extract(member, tmp, filter="data")
            tmp.rename(target)
            return name, total, None
        finally:
            shutil.rmtree(tmp, ignore_errors=True)
    except (OSError, tarfile.TarError, urllib.error.URLError, EOFError) as err:
        return name, 0, str(err)


def imports(name):
    found = set()
    for path in package_dir(name).rglob("*"):
        if path.suffix in (".typ", ".md") and path.is_file() and path.stat().st_size < 4 << 20:
            text = path.read_text(errors="replace")
            found |= {f"{a}/{b}" for a, b in IMPORT.findall(text)}
    return found


def fetch(roots):
    """Download roots and everything they import, transitively."""
    cache = PACKAGES / "preview"
    cache.mkdir(parents=True, exist_ok=True)
    total = size_of(cache)
    seen, failed, wave = set(), {}, sorted(set(roots))
    with concurrent.futures.ThreadPoolExecutor(8) as pool:
        while wave:
            seen |= set(wave)
            following = set()
            for start in range(0, len(wave), 64):
                if total > CAP - (200 << 20):
                    print("size cap reached, stopping", file=sys.stderr)
                    return failed
                for name, size, error in pool.map(download, wave[start:start + 64]):
                    total += size
                    if error:
                        failed[name] = error
                    else:
                        following |= imports(name)
            wave = sorted(following - seen)
            print(f"{len(seen)} packages, {total >> 20} MB, {len(wave)} more to fetch", file=sys.stderr)
    return failed


def manifest_of(name):
    return tomllib.loads((package_dir(name) / "typst.toml").read_text())


def slug(text):
    return re.sub(r"[^A-Za-z0-9._-]+", "-", text).strip("-")


def case(name, group, where, root, main, source=None):
    out = {
        "name": name, "kind": "cli", "target": "paged", "root": str(root), "main": main,
        "packages": [str(PACKAGES)], "_group": group, "_where": where,
    }
    if source is not None:
        out["source"] = source
    return out


def template_case(name):
    template = manifest_of(name)["template"]
    root = package_dir(name) / template["path"]
    return case("tpl-" + slug(name), "templates", name, root, template["entrypoint"])


def readme_blocks(name):
    """README code blocks that import the package itself, so that they stand alone."""
    readme = package_dir(name) / "README.md"
    if readme.is_file():
        text = readme.read_text(errors="replace").replace("\r\n", "\n")
        for i, match in enumerate(FENCE.finditer(text)):
            if f"@preview/{name.replace('/', ':')}" in match[1]:
                yield i, match[1]


def readme_cases(name, only=None):
    empty = common.WORK / "empty"
    empty.mkdir(parents=True, exist_ok=True)
    for i, body in readme_blocks(name):
        if only is None or i in only:
            yield case(f"readme-{slug(name)}-{i}", "readme", f"{name} README block {i}", empty, "main.typ", body)


def sample_case(name, path):
    return case(f"sample-{slug(name)}-{slug(path)}", "samples", f"{name}/{path}", package_dir(name), path)


def docs_cases():
    """```example blocks of the documentation, compiled like typst/docs/src/example.rs."""
    typst = common.REF / "typst"
    root = common.WORK / "docs-root"
    root.mkdir(parents=True, exist_ok=True)
    for path in sorted(common.ASSETS.rglob("*")):
        link = root / path.name
        if path.is_file():
            link.unlink(missing_ok=True)
            link.symlink_to(path)
    setup = "#set page(width: 240pt, height: auto, margin: 15pt)\n"
    files = [(p, False) for p in sorted((typst / "docs/content").rglob("*.typ"))]
    files += [(p, True) for p in sorted((typst / "crates/typst-library/src").rglob("*.rs"))]
    for path, rust in files:
        opening = re.compile((r"(\s*/// ?\s*)" if rust else r"(\s*)") + r"```example\s*")
        lines = iter(enumerate(path.read_text().splitlines(), 1))
        rel = path.relative_to(typst).as_posix()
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
                if line.strip() == "```":
                    break
                if not line.startswith("<<< "):
                    body.append(line.removeprefix(">>>") + "\n")
            name = slug(rel.removeprefix("crates/typst-library/src/").removeprefix("docs/content/"))
            out = case(f"docs-{name}-{start}", "docs", f"{rel}:{start}", root, "example.typ", setup + "".join(body))
            out["features"] = ["html", "bundle", "a11y-extras"]
            out["fonts"] = [str(common.ASSETS / "fonts")]
            yield out


def select():
    """Choose packages by a fixed rule, then keep the examples the official compiler accepts."""
    index = common.REF / "packages/packages/preview"
    latest, versions = {}, {}
    number = lambda v: tuple(map(int, v.split(".")))
    for toml in index.glob("*/*/typst.toml"):
        name, version = toml.parts[-3], toml.parts[-2]
        versions[name] = versions.get(name, 0) + 1
        if name not in latest or number(version) > number(latest[name]):
            latest[name] = version
    meta = {n: tomllib.loads((index / n / v / "typst.toml").read_text()) for n, v in latest.items()}
    usable = lambda n: number(meta[n]["package"].get("compiler", "0.0.0").split("-")[0]) <= (0, 15, 1)
    # Number of releases stands in for popularity; the index has no download counts.
    ranked = sorted((n for n in latest if usable(n)), key=lambda n: (-versions[n], n))
    pinned = json.loads((common.REPO / "scripts/public_templates.json").read_text())["packages"]
    known = {p.split("/")[0] for p in pinned}
    templates = [n for n in ranked if "template" in meta[n] and n not in known][:180]
    popular = [n for n in POPULAR if n in latest and usable(n)]
    libraries = popular + [n for n in ranked if "template" not in meta[n] and n not in popular][: max(0, 170 - len(popular))]
    full = lambda ns: [f"{n}/{latest[n]}" for n in ns]
    # Most archives leave their examples out, so look through many for documents that stand alone.
    others = [n for n in ranked if "template" not in meta[n] and n not in libraries][:450]
    failed = fetch(pinned + full(templates) + full(libraries) + full(others))
    for name, error in failed.items():
        print(f"not fetched: {name}: {error}", file=sys.stderr)
    have = lambda ns: sorted(n for n in ns if package_dir(n).is_dir())
    templates, libraries = have(pinned + full(templates)), have(full(libraries))

    keep = []
    for name in templates:
        template = manifest_of(name).get("template", {})
        if (package_dir(name) / template.get("path", "?") / template.get("entrypoint", "?")).is_file():
            keep.append(name)
    readme = [c for n in libraries for c in readme_cases(n)]
    samples = []
    likely = re.compile(r"(^|/)(examples?|demos?|gallery|docs?|manual|samples?|showcase)(/|[^/]*\.typ$)", re.I)
    for directory in sorted((PACKAGES / "preview").glob("*/*")):
        name = f"{directory.parent.name}/{directory.name}"
        if directory.parent.name.startswith(".") or latest.get(directory.parent.name) != directory.name:
            continue
        toml = manifest_of(name)
        if "github.com/" not in str(toml["package"].get("repository")):
            continue
        skip = toml.get("template", {}).get("path")
        paths = [p.relative_to(directory).as_posix() for p in sorted(directory.rglob("*.typ"))]
        paths = [p for p in paths if likely.search(p) and not (skip and p.startswith(skip.strip("/") + "/"))]
        samples += [(name, p) for p in paths[:12]]
    probes = readme + [sample_case(*s) for s in samples]
    ref = common.run_oracle(probes, "corpus", timeout=20)

    def good(c):
        dump = common.read_dump(ref / f"{c['name']}.dump")
        # Skip libraries that merely compile to a blank page.
        return dump.result == "ok" and any(l[0] in "TSI" for l in dump.items)

    blocks = {}
    for c in readme:
        if good(c):
            name = c["_where"].split(" ")[0]
            blocks.setdefault(name, []).append(int(c["name"].rsplit("-", 1)[1]))
    chosen, per = [], {}
    for name, path in samples:
        if per.get(name, 0) < 5 and good(sample_case(name, path)):
            per[name] = per.get(name, 0) + 1
            chosen.append({"package": name, "path": path})
    origin = {}
    for name in sorted(set(keep) | set(blocks) | {s["package"] for s in chosen}):
        package = manifest_of(name)["package"]
        origin[name] = {
            "url": f"https://packages.typst.org/preview/{name.replace('/', '-')}.tar.gz",
            "repository": package.get("repository"),
            "license": package.get("license"),
        }
    PINS.write_text(json.dumps({"templates": keep, "readme": blocks, "samples": chosen, "origin": origin}, indent=1) + "\n")
    print(f"{len(keep)} templates, {sum(map(len, blocks.values()))} README examples of {len(blocks)} packages, {len(chosen)} samples")


def cases(groups):
    pins = json.loads(PINS.read_text())
    if "docs" in groups:
        yield from docs_cases()
    missing = 0
    for name in pins["templates"] if "templates" in groups else ():
        if package_dir(name).is_dir():
            yield template_case(name)
        else:
            missing += 1
    for name, blocks in pins["readme"].items() if "readme" in groups else ():
        if package_dir(name).is_dir():
            yield from readme_cases(name, blocks)
        else:
            missing += 1
    for sample in pins["samples"] if "samples" in groups else ():
        if package_dir(sample["package"]).is_dir():
            yield sample_case(sample["package"], sample["path"])
        else:
            missing += 1
    if missing:
        print(f"{missing} packages missing in {PACKAGES}: run corpus.py --fetch", file=sys.stderr)


MISSING = re.compile(r"file not found|package not found|failed to (load|download)|unknown package|cannot read file|is a directory|failed to access")


def loose_probes(directory, limit):
    """Up to `limit` .typ files and code blocks of every project in `directory`, without what the corpus has."""
    digest = lambda text: hashlib.sha256(" ".join(text.split()).encode()).hexdigest()
    seen, names = set(), set()
    for c in cases(["templates", "docs", "readme", "samples"]):
        path = Path(c["root"]) / c["main"]
        seen.add(digest(c.get("source") or (path.read_text(errors="replace") if path.is_file() else "")))
    for project in sorted(directory.iterdir()):
        root = project if project.is_dir() else directory
        paths = [p for p in (project.rglob("*") if project.is_dir() else [project]) if p.suffix in (".typ", ".md") and p.is_file()]
        found = []
        for path in paths:
            text = path.read_text(errors="replace").replace("\r\n", "\n")
            rel = path.relative_to(root).as_posix()
            if path.suffix == ".typ":
                found.append((rel, rel, None))
            else:
                found += [(f"{rel}:{i}", f"{rel}.{i}.typ", m[1]) for i, m in enumerate(FENCE.finditer(text))]
        found.sort(key=lambda f: digest(f"{project.name}/{f[0]}"))
        count = 0
        for where, main, source in found:
            key = digest(source if source is not None else (root / main).read_text(errors="replace"))
            if key in seen or count == limit:
                continue
            seen.add(key)
            count += 1
            name = slug(f"{project.name}-{where}")[:120]
            if name.lower() in names:
                name += "-" + digest(where)[:8]
            names.add(name.lower())
            out = case(name, "snippets" if source is not None else "documents", f"{project.name}/{where}", root, main, source)
            out["_project"] = project.name
            yield out


def loose_cases(directory, per, download):
    """The probes that official Typst can judge, at most `per` of each project."""
    directory = directory.resolve()
    probes = list(loose_probes(directory, 8 * per))
    if download:
        texts = [c["source"] for c in probes if c.get("source")]
        texts += [p.read_text(errors="replace") for p in directory.rglob("*.typ") if p.is_file()]
        roots = {f"{a}/{b}" for text in texts for a, b in IMPORT.findall(text)}
        for name, error in fetch(roots).items():
            print(f"not fetched: {name}: {error}", file=sys.stderr)
    label = "loose-" + slug(str(directory))[-60:]
    ref = common.run_oracle(probes, label, timeout=30)
    kept, why = [], collections.Counter()
    per_project = collections.Counter()
    for c in probes:
        dump = common.read_dump(ref / f"{c['name']}.dump")
        if dump.result not in ("ok", "error"):
            why["official Typst did not finish"] += 1
        elif dump.result == "error" and any(MISSING.search(line) for d in dump.diags for line in d):
            why["missing files"] += 1
        elif dump.result == "ok" and not any(l[0] in "TSI" for l in dump.items):
            why["blank"] += 1
        elif per_project[c["_project"], dump.result] >= per:
            why["over the limit per project"] += 1
        else:
            per_project[c["_project"], dump.result] += 1
            if dump.result == "error":
                c["_group"] = "rejected"
            kept.append(c)
    print(f"{len(probes)} files of {len({c['_project'] for c in probes})} projects; left out: "
          + ", ".join(f"{n} {k}" for k, n in why.most_common()), file=sys.stderr)
    return kept, label


def main():
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    common.add_arguments(parser)
    parser.set_defaults(timeout=30)
    groups = ["templates", "docs", "readme", "samples"]
    parser.add_argument("--group", action="append", choices=groups, help="only these (default: all)")
    parser.add_argument("--fetch", action="store_true")
    parser.add_argument("--select", action="store_true")
    parser.add_argument("--dir", type=Path, help="run the loose documents below this directory instead")
    parser.add_argument("--per-project", type=int, default=5, metavar="N", help="with --dir (default: 5)")
    parser.add_argument("--fetch-roots", nargs="*", metavar="NAME/VERSION", help=argparse.SUPPRESS)
    args = parser.parse_args()
    common.WORK.mkdir(parents=True, exist_ok=True)
    if args.select:
        return select()
    if args.dir:
        found, label = loose_cases(args.dir, args.per_project, args.fetch)
        return common.main(args, found, label)
    if args.fetch:
        failed = fetch(json.loads(PINS.read_text())["origin"])
        for name, error in failed.items():
            print(f"{name}: {error}")
        return 0
    return common.main(args, list(cases(args.group or groups)), "corpus")


if __name__ == "__main__":
    sys.exit(main())
