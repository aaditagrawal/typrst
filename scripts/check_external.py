#!/usr/bin/env python3
"""Compare English and French paragraph layout and optional 144 dpi rasters.

Libertinus Serif needs no local file. Set TYPRST_TEST_NEWCM_DIR for the
pinned NewCM10 files, or TYPRST_TEST_FONT_DIR for a DejaVu TTF directory.
Each included family must render natively. All cases use private font caches.
"""
import argparse
import os
from pathlib import Path
import subprocess
import tempfile

from check_math import differences, fitz


def paragraphs(family, lang):
    if lang == "fr":
        yield ("Une équipe scientifique étudie la configuration nécessaire pour distribuer "
               "les opérations mathématiques et les expérimentations pédagogiques.")
        yield ("Les réunions d’organisation, la collaboration, l’économie et les échanges "
               "d’expériences sont importants. Aujourd’hui, l’agglomération réforme le quartier.")
        yield ("École supérieure, organisation, hypothèses, cœur, œuvre, août, pâtisserie, poésie, "
               "intérêt, éléphant, nécessaire. À Paris, une bibliothèque extraordinaire ouvre demain.")
        if family == "New Computer Modern":
            yield ('La plupart de nos "meilleures applications" sont disponibles depuis plusieurs mois. '
                   'Le système permet une "composition" automatique des paragraphes et des lettres.')
    else:
        yield ("Office affairs differ officially: sufficient, affirming, afflicted, affable, unforgettable. "
               "Artificial intelligence offloads difficult data efficiently. Typography and experience.")
        yield ("The *study* of _computational typography_ requires #text(15pt)[considerable] "
               "experimentation and *careful* analysis. The quick *brown fox* jumps over a _lazy_ dog.")
        yield ("A simple equation $x + y = 3$ works well in paragraphs. We can combine terms "
               "$f(x) = x^2 + 1$ with the $x$ variable and exercise the typography engine.")
        yield "#lorem(35)"


def sources(family, lang):
    for width in (151, 191, 252):
        for index, body in enumerate(paragraphs(family, lang)):
            yield f"{family}/{lang}/{width}/{index}", (
                f'#set page(width: {width+20}pt, height: 450pt, margin: 10pt)\n'
                f'#set text(font: "{family}", lang: "{lang}", size: 11pt)\n'
                f'#set par(justify: true)\n{body}\n'
            )
    if family == "New Computer Modern" and lang == "en":
        prefix = ('#set page(width: 400pt, height: auto, margin: 10pt)\n'
                  '#set text(font: "New Computer Modern", size: 10pt, ligatures: false)\n')
        for i, opts in enumerate(("", "weight: \"bold\"", "style: \"italic\"",
                                  "weight: \"bold\", style: \"italic\"")):
            text = prefix + (f"#set text({opts})\n" if opts else "")
            yield f"newcm/caps/{i}", (text + "Official office. #smallcaps[Education] "
                                     "#smallcaps(all: true)[Capital Letters AVATAR]\n")
            yield f"newcm/links/{i}", (
                text + '#show link: underline\n#show link: set text(fill: navy)\n'
                '#link("tel:+1 (xxx) xxx-xxxx")[+1 (xxx) xxx-xxxx] '
                '#link("mailto:ada@example.org")[ada\\@example.org] '
                '#link("https://example.org/graph")[example.org/graph]'
            )
        yield "newcm/semibold-tracking", (
            prefix + '#set align(center)\n'
            '#text(weight: "semibold", tracking: 0.8pt, upper("Avatar profile"))\n\n'
            '#text(ligatures: true, tracking: 0.08em)[Official office staff.]\n\n'
            '#text(weight: 600, style: "italic", tracking: 0.75pt)[A Very Fine Line]'
        )
        yield "newcm/list", (prefix + '#set par(justify: true)\n- ' + next(paragraphs(family, lang)) +
                             '\n- #lorem(45)')
        yield "newcm/line", (
            prefix + '#set par(justify: true)\n#show link: underline\n'
            '*Research group* #h(1fr) #link("https://example.org")[example.org]'
        )
        yield "newcm/list-link", (
            '#set page(width: 238pt, height: auto, margin: 10pt)\n'
            '#set text(font: "New Computer Modern", size: 10pt, ligatures: false)\n'
            '#set par(justify: true)\n#show link: underline\n'
            '- Our team assembled project information with a spreadsheet and published a report '
            'through #link("https://example.org")[example.org] in the spring.\n'
            '  - The archive also has earlier editions.'
        )
        yield "newcm/hanging", (
            '#set page(width: 379pt, height: auto, margin: 16pt)\n'
            '#set text(font: "New Computer Modern", size: 8pt)\n'
            '#set par(justify: true)\n#set align(center)\n'
            '#par(hanging-indent: 4pt)[#lorem(20)]\n'
        )


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--binary", type=Path, default=os.environ.get("TYPRST_BIN", "./typrst"))
    parser.add_argument("--typst", default=os.environ.get("TYPRST_TYPST", "typst"))
    parser.add_argument("--pixels", action="store_true")
    args = parser.parse_args()
    families = [("Libertinus Serif", "fr", None)]
    if path := os.environ.get("TYPRST_TEST_NEWCM_DIR"):
        families.extend(("New Computer Modern", lang, Path(path)) for lang in ("en", "fr"))
    dejavu = Path(os.environ.get("TYPRST_TEST_FONT_DIR", "/usr/share/fonts/truetype/dejavu"))
    for name in ("Sans", "Serif"):
        if all((dejavu / f"DejaVu{name}{suffix}.ttf").is_file()
               for suffix in ("", "-Bold", "-Oblique" if name == "Sans" else "-Italic")):
            families.append((f"DejaVu {name}", "en", dejavu))
    with tempfile.TemporaryDirectory() as tmp:
        base = Path(tmp)
        src, ref, out = (base / name for name in ("in.typ", "ref.pdf", "out.pdf"))
        for family, lang, fonts in families:
            env = {k: v for k, v in os.environ.items() if not k.startswith(("TYPRST_", "TYPST_"))}
            env.update(TYPST_IGNORE_SYSTEM_FONTS="true", XDG_CACHE_HOME=str(base / "cache"),
                       SOURCE_DATE_EPOCH="1700000000")
            if fonts:
                env["TYPRST_FONT_PATHS"] = str(fonts.resolve())
                if family.startswith("DejaVu"):
                    env["TYPST_FONT_PATHS"] = str(fonts.resolve())
            count, glyphs, drift, error = 0, 0, 0.0, 0.0
            for label, text in sources(family, lang):
                src.write_text(text, encoding="utf-8")
                for command in ([args.typst, "compile", "--no-pdf-tags", src, ref],
                                [args.binary.resolve(), "build", src, "--engine", "native", "-o", out]):
                    result = subprocess.run(command, env=env, capture_output=True, timeout=30)
                    if result.returncode or b"warning:" in result.stderr:
                        raise RuntimeError(f"{label}\n{result.stderr.decode(errors='replace')}")
                try:
                    with fitz.open(ref) as a, fitz.open(out) as b:
                        n, _, d, e = differences(a, b, args.pixels)
                        for left, right in zip(a, b, strict=True):
                            for expected, actual in zip(left.get_links(), right.get_links(), strict=True):
                                if expected.get("uri") != actual.get("uri"):
                                    raise ValueError("link target differs")
                                for x, y in zip(expected["from"], actual["from"], strict=True):
                                    if abs(x - y) > 0.01:
                                        raise ValueError("link rectangle differs")
                                    d = max(d, abs(x - y))
                except ValueError as exc:
                    raise ValueError(f"{label}\n{text}\n{exc}") from exc
                count += 1
                glyphs += n
                drift, error = max(drift, d), max(error, e)
            raster = f", worst ink error {error:.3%}" if args.pixels else ""
            print(f"{family} ({lang})  {count} documents, {glyphs} glyphs, worst drift {drift:.6f} pt{raster}")


if __name__ == "__main__":
    main()
