#!/usr/bin/env python3
"""Check native PDF layout against Typst, including tables and page breaks.

Requires PyMuPDF. --pixels also needs numpy. Every comparison invokes the
Blood engine with --engine native, so fallback cannot hide a regression.
"""
import argparse
from dataclasses import dataclass
import random
import re
import os
from pathlib import Path
import subprocess
import tempfile
import unicodedata

try:
    import pymupdf as fitz
except ImportError:
    import fitz

from bench import synthesize
from hillclimb import varied


@dataclass
class Row:
    text: str
    x: float
    y: float


def lines(page):
    """Coalesce text objects for style changes and same-baseline cells."""
    result = []
    for block in page.get_text("rawdict", flags=fitz.TEXTFLAGS_RAWDICT & ~fitz.TEXT_PRESERVE_IMAGES)["blocks"]:
        for line in block.get("lines", ()):
            # One writer can emit a space glyph where another leaves a
            # gap. Compare the origin of the first visible character,
            # including after an inline image. compat.py separately
            # checks whitespace and page separators with Poppler.
            chars = [c for span in line["spans"] for c in span["chars"]]
            text = unicodedata.normalize("NFKC", "".join(c["c"] for c in chars)).replace(" ", "")
            if not text:
                continue
            x, y = next(c["origin"] for c in chars if unicodedata.normalize("NFKC", c["c"]).strip(" "))
            if result and abs(result[-1].y - y) < 0.01:
                result[-1].text += text
            else:
                result.append(Row(text, x, y))
    return result


def vocabulary():
    return [x.strip("*._") for x in Path("fixtures/large.typ").read_text().split()
            if re.fullmatch(r"[*_]?[a-z]+[*_]?\.?", x)]


def stress_documents(root, count, seed):
    """Mix narrow pages, long headings, style changes and unusual glyphs."""
    rng = random.Random(seed)
    words = vocabulary()
    words += ("A f officer offer Quick coffee pretty Wow! free Alfred ff office ffi shirt, X7 ; "
              "Zoë Qv office feeling bold finch ghost AV (office) é Ø Å Ã naïve car box").split() * 300
    for i in range(count):
        width, height = rng.randrange(45, 550), rng.randrange(98, 890)
        text = [f"#set page(width: {width}pt, height: {height}pt, margin: 10pt)",
                f"#set text(size: {rng.randrange(6, 22)}pt)"]
        for _ in range(rng.randrange(1, 7)):
            row = []
            for word in rng.choices(words, k=rng.randrange(5, 60)):
                if word:
                    variants = {1: f"*{word}*", 2: f"_{word}_", 3: f"#text(size: 12pt)[{word}]",
                                4: word + ".", 5: word + ","}
                    row.append(variants.get(rng.randrange(14), word))
            text.append(rng.choice(["", "", "", "- ", "= ", "== "]) + " ".join(row))
        path = root / f"stress-{i}.typ"
        path.write_text("\n\n".join(text))
        yield path


def justified_documents(root, count, seed):
    """Exercise ligature breaks, punctuation, style changes and compounds."""
    rng = random.Random(seed)
    words = vocabulary()
    words += ("successful officer coffee Office default Dutch terrestrial fair explain "
              "particular true XIII something perhaps corresponding thought fluffy financial "
              "hyphenation when clever whoever how true history good me beautiful A B Lorem "
              "Yves follow until accompanied another use altogether offered goodbye off Test "
              "waffle soft fiancé difficult stretch everything as box Water Table February "
              "carrot orange café now tomorrow end").split() * 145
    for i in range(count):
        kind = (i // 100) % 6
        width, height = rng.randrange(126, 538), rng.randrange(240, 815)
        text = [f"#set page(width: {width}pt, height: {height}pt, margin: 10pt)",
                f"#set text(size: {rng.randrange(8, 16)}pt)", "#set par(justify: true)"]
        for _ in range(1 + i % 2):
            length = rng.randrange(15, 104)
            row = rng.choices(words, k=length)
            for k in range(length):
                if kind in (1, 2, 3, 5) and k % 7 == 4:
                    row[k] += rng.choice(".,;:?")
                if kind in (2, 3) and k % 9 == 4:
                    row[k] = f"*{row[k]}*"
                if kind == 3 and k % 6 == 3:
                    row[k] = f"#text(size: 12pt)[{row[k]}]"
                if kind == 5 and k % 9 == 5:
                    row[k] += "-" + rng.choice(words)
            text.append(f"#lorem({length})" if kind == 4 else " ".join(row) + ".")
        path = root / f"justified-{i}.typ"
        path.write_text("\n\n".join(text))
        yield path


def links_match(expected, actual):
    def links(doc):
        result = []
        for page in doc:
            for link in page.get_links():
                rect = link["from"]
                if rect.width <= 0:
                    continue
                if link["kind"] == fitz.LINK_URI and "uri" in link:
                    result.append(((page.number, "uri", link["uri"]), tuple(rect)))
                    continue
                target = link.get("page", -1)
                if (link["kind"] not in (fitz.LINK_GOTO, fitz.LINK_NAMED)
                        or not 0 <= target < len(doc) or "to" not in link):
                    return None
                x, y = link["to"]
                # PyMuPDF reports named destinations in bottom-up PDF
                # coordinates and direct destinations in top-down points.
                if link["kind"] == fitz.LINK_NAMED:
                    y = doc[target].rect.height - y
                result.append(((page.number, "page", target), (*rect, x, y)))
        return result

    a, b = links(expected), links(actual)
    return a is not None and b is not None and len(a) == len(b) and all(
        dest == other and all(abs(x - y) <= 0.01 for x, y in zip(points, coords, strict=True))
        for (dest, points), (other, coords) in zip(a, b)
    )


def compare(path, expected, actual, pixels, quiet=False):
    # In a radical with an index or a nested script the glyphs do not
    # share a baseline. PDF readers group them into different "lines"
    # depending on font subsetting. Compare every visible glyph and rule
    # (including its size) instead of the first origin of each inferred row.
    if any("TyprstMath-" in font[3] for page in actual for font in page.get_fonts()):
        from check_math import differences
        try:
            count, rules, worst, error = differences(expected, actual, pixels)
        except ValueError as exc:
            print(f"{path.name}  {exc}", flush=True)
            return False
        if not quiet:
            report = (f"{path.name:26} {len(actual):4} pages {count:6} glyphs {rules:4} rules"
                      f"  max deviation {worst:.4f} pt")
            if pixels:
                report += f"  normalized error {error:.4%}"
            print(report, flush=True)
        return True
    count = changed = total = ink = error = 0
    worst = 0.0
    mismatches = []
    if len(actual) != len(expected):
        mismatches.append(f"expected {len(expected)} pages, got {len(actual)}")
    for i, (ref, got) in enumerate(zip(expected, actual), 1):
        if abs(ref.rect.width - got.rect.width) > 0.01 or abs(ref.rect.height - got.rect.height) > 0.01:
            mismatches.append(f"page {i} size {got.rect} vs {ref.rect}")
        if any(abs(x - y) > 0.01 for x, y in zip(ref.trimbox, got.trimbox, strict=True)):
            mismatches.append(f"page {i} trim box {got.trimbox} vs {ref.trimbox}")
        a, b = lines(ref), lines(got)
        count += len(b)
        if len(a) != len(b):
            mismatches.append(f"page {i} expected {len(a)} baselines, got {len(b)}")
        for j, (x, y) in enumerate(zip(a, b), 1):
            delta = max(abs(x.x - y.x), abs(x.y - y.y))
            worst = max(worst, delta)
            if x.text != y.text or delta > 0.01:
                mismatches.append(f"page {i} line {j} expected {x}, got {y}")
                break
        if pixels:
            import numpy as np
            ref_im, got_im = [np.frombuffer(p.get_pixmap(colorspace=fitz.csGRAY).samples,
                                            dtype=np.uint8).astype(np.int16) for p in (ref, got)]
            if ref_im.shape != got_im.shape:
                mismatches.append(f"page {i} raster sizes differ")
                continue
            total += ref_im.size
            changed += int(np.count_nonzero(ref_im != got_im))
            ink += int(np.sum(255 - ref_im))
            error += int(np.sum(np.abs(ref_im - got_im)))
    report = f"{path.name:26} {len(actual):4} pages {count:6} lines  max origin delta {worst:.4f} pt"
    if pixels:
        report += f"  {changed}/{total} changed pixels  normalized error {error/max(ink, 1):.4%}"
        # Compare integrated absolute grayscale change with the ink of
        # the reference. Tiny quantization changes move antialiased edges.
        if error > 0.01 * max(ink, 1):
            mismatches.append("raster difference exceeds 1% of reference ink")
    if mismatches or not quiet:
        print(report, flush=True)
    for item in mismatches[:3]:
        print("  " + item[:500])
    return not mismatches


def main():
    p = argparse.ArgumentParser(description=__doc__)
    p.add_argument("inputs", nargs="*", type=Path)
    p.add_argument("--generated", action="store_true", help="include all synthesized benchmarks")
    p.add_argument("--pixels", action="store_true", help="also compare grayscale renders (72 dpi, 144 for equations)")
    group = p.add_mutually_exclusive_group()
    group.add_argument("--justified", type=int, default=0, metavar="N", help="add N justified stress cases")
    group.add_argument("--stress", type=int, default=0, metavar="N", help="add N mixed stress cases")
    p.add_argument("--seed", type=int, help="stress generator seed")
    p.add_argument("--binary", type=Path, default=Path("./typrst"))
    p.add_argument("--typst", default="typst")
    opts = p.parse_args()
    count = opts.stress or opts.justified
    if count < 0:
        p.error("case count must be non-negative")
    if opts.seed is None:
        opts.seed = 82935 if opts.justified else 85357
    ok = True
    with tempfile.TemporaryDirectory() as tmp:
        root = Path(tmp)
        env = dict(os.environ, XDG_CACHE_HOME=tmp, SOURCE_DATE_EPOCH="1700000000")
        paths = opts.inputs or ([] if count else sorted(Path("fixtures").glob("*.typ")))
        if opts.generated:
            paths += [Path(f) for f, _ in synthesize(tmp) if Path(f).parent == root]
            paths.extend([varied(root, False), varied(root, True)])
        for path in paths:
            ref, out = root / "typst.pdf", root / "native.pdf"
            subprocess.run([opts.typst, "compile", path, ref], env=env, check=True)
            subprocess.run([opts.binary.resolve(), "build", "--engine", "native", path, "-o", out],
                           env=env, check=True)
            with fitz.open(ref) as expected, fitz.open(out) as actual:
                ok &= compare(path, expected, actual, opts.pixels)
        if count:
            # No external fonts in the generator. Skip system discovery in
            # the reference subprocess, saving several minutes on Linux.
            env.update(TYPST_IGNORE_SYSTEM_FONTS="true")
            matches = pages = 0
            generate = justified_documents if opts.justified else stress_documents
            for path in generate(root, count, opts.seed):
                cmd = [opts.binary.resolve(), "build", "--engine", "native", path, "-o", "-"]
                ref = [opts.typst, "compile", path, "-", "-f", "pdf"]
                source = subprocess.run(ref, env=env, capture_output=True, timeout=15)
                target = subprocess.run(cmd, env=env, capture_output=True, timeout=15)
                if source.returncode or target.returncode:
                    print(path.name, source.stderr.decode(), target.stderr.decode())
                    continue
                with fitz.open(stream=source.stdout, filetype="pdf") as expected, \
                        fitz.open(stream=target.stdout, filetype="pdf") as actual:
                    pages += len(actual)
                    matches += compare(path, expected, actual, opts.pixels, quiet=True)
            print(f"Stress seed {opts.seed} matched {matches}/{count} documents, {pages} pages")
            ok &= matches == count
    return int(not ok)


if __name__ == "__main__":
    raise SystemExit(main())
