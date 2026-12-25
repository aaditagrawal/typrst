#!/usr/bin/env python3
"""Native font regressions. Run from the project root with TYPRST_BIN set if needed.

Tests use private font and cache directories. fontTools and Poppler extend the
checks when present. Missing test fonts skip their corresponding tests.
"""
import io
import os
from pathlib import Path
import re
import shutil
import struct
import subprocess
import tempfile
import unittest

try:
    from fontTools.cffLib import CFFFontSet
    from fontTools.pens.recordingPen import DecomposingRecordingPen, RecordingPen
    from fontTools.ttLib import TTCollection, TTFont
except ImportError:
    TTFont = None

BINARY = Path(os.environ.get("TYPRST_BIN", "./typrst")).resolve()
FONT_DIR = Path(os.environ.get("TYPRST_TEST_FONT_DIR", "/usr/share/fonts/truetype/dejavu"))
REGULAR = FONT_DIR / "DejaVuSans.ttf"
BOLD = FONT_DIR / "DejaVuSans-Bold.ttf"
SERIF = FONT_DIR / "DejaVuSerif.ttf"
SAMPLE = "AVATAR To WAVE café façade Ångström ff fi fl ffi ffl − ′ ″"


def programs(pdf):
    streams = re.finditer(rb"/Length (\d+) /Length1 \1 >>\nstream\n", pdf)
    return [pdf[s.end():s.end() + int(s[1])] for s in streams]


def checksum(data):
    padded = data + bytes(-len(data) % 4)
    return sum(word for word, in struct.iter_unpack(">I", padded)) & 0xFFFFFFFF


def outlines(font, codepoint):
    glyphs = font.getGlyphSet()
    pen = DecomposingRecordingPen(glyphs)
    name = font.getBestCmap()[codepoint]
    glyphs[name].draw(pen)
    return font["hmtx"][name], pen.value


def check_pdffonts(test, pdf, count):
    if shutil.which("pdffonts"):
        listing = subprocess.check_output(["pdffonts", pdf])
        # Each embedded subset should also expose a ToUnicode map.
        tags = re.findall(rb"^[A-Z]{6}\+\S+.*?\byes\s+yes\s+yes\s+\d+\s+\d+\s*$", listing, re.M)
        test.assertEqual(len(tags), count, listing)


class BundledFontTests(unittest.TestCase):
    def test_no_break_space_width_and_justified_references(self):
        families = ["Libertinus Serif"]
        if os.environ.get("TYPRST_TEST_NEWCM_DIR"):
            families.append("New Computer Modern")
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            src, pdf, svg, ref = (root / f"spaces.{ext}" for ext in ("typ", "pdf", "svg", "ref.pdf"))
            env = dict(os.environ, XDG_CACHE_HOME=str(root / "cache"), TYPST_IGNORE_SYSTEM_FONTS="true")
            for key in ("TYPRST_NEWCM_DIR", "TYPST_FONT_PATHS", "TYPRST_FONT_PATHS", "TYPST_IGNORE_EMBEDDED_FONTS"):
                env.pop(key, None)
            typst = shutil.which(os.environ.get("TYPRST_TYPST", "typst"))
            for family in families:
                with self.subTest(family=family):
                    if family == "New Computer Modern":
                        env["TYPRST_NEWCM_DIR"] = os.environ["TYPRST_TEST_NEWCM_DIR"]
                    header = ('#set page(width:187pt,height:370pt,margin:12pt)\n'
                              f'#set text(font:"{family}")\n#set par(justify:true)\n')
                    body = ('@tab shows values in *20~mm* and _24~hours_. Compare the next '
                            'table\u00a01 with @tab.\n\n#figure(table(columns:1,stroke:none,[A]),'
                            'caption:[Sample.]) <tab>\n\n')
                    if family == "Libertinus Serif":
                        body += '#set par(justify:false)\n#set text(weight:"semibold",style:"italic")\nA~B X\u00a0Y.'
                    src.write_text(header + body, encoding="utf-8")
                    args = [BINARY, "build", src, "--engine", "native", "-o", pdf, "--svg", svg]
                    subprocess.run(args, env=env, check=True, capture_output=True, timeout=15)
                    self.assertEqual(pdf.read_bytes().count(b"/Subtype /Link "), 2)
                    self.assertIn("20\u00a0mm", svg.read_text(encoding="utf-8"))
                    self.assertIn("Table\u00a01", svg.read_text(encoding="utf-8"))
                    if typst:
                        try:
                            import fitz
                        except ImportError:
                            pass
                        else:
                            from check_math import differences
                            from check_public import links_match
                            subprocess.run([typst, "compile", "--no-pdf-tags", src, ref],
                                           env=env, check=True, capture_output=True, timeout=15)
                            with fitz.open(ref) as reference, fitz.open(pdf) as actual:
                                differences(reference, actual)
                                self.assertTrue(links_match(reference, actual))
                                self.assertEqual(reference[0].get_pixmap(dpi=144).samples,
                                                 actual[0].get_pixmap(dpi=144).samples)
                    src.write_text(header + 'A#h(5pt) small~word and more body after a space. A longer phrase.',
                                   encoding="utf-8")
                    result = subprocess.run(args, env=env, capture_output=True, timeout=15)
                    self.assertEqual(result.returncode, 1)
                    self.assertIn(b"unsupported paragraph wrapping", result.stderr)

    def test_justified_paragraph_with_repeated_line_widths(self):
        import xml.etree.ElementTree as xml

        # Several orders of the same line widths have the same real-valued
        # cost. Typst 0.15.1 resolves them by its line-local accumulation.
        cases = [("Libertinus Serif", 209, 10.5, [10, 9, 9, 8]),
                 ("New Computer Modern", 236, 11, [9, 9, 10, 8]),
                 ("New Computer Modern", 231, 12, [9, 8, 8, 8, 3])]
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            src, pdf, svg = (root / f"lines.{ext}" for ext in ("typ", "pdf", "svg"))
            env = dict(os.environ, XDG_CACHE_HOME=str(root / "cache"), TYPST_IGNORE_SYSTEM_FONTS="true")
            for family, width, size, expected in cases:
                with self.subTest(font=family, width=width):
                    if family == "New Computer Modern":
                        if not os.environ.get("TYPRST_TEST_NEWCM_DIR"):
                            self.skipTest("requires TYPRST_TEST_NEWCM_DIR")
                        env["TYPRST_NEWCM_DIR"] = os.environ["TYPRST_TEST_NEWCM_DIR"]
                    src.write_text(f'#set page(width:{width + 22}pt,height:320pt,margin:11pt)\n'
                                   f'#set text({size}pt,font:"{family}")\n#set par(justify:true)\n'
                                   + "The quick brown fox jumps over the lazy dog. " * 4, encoding="utf-8")
                    result = subprocess.run([BINARY, "build", src, "--engine", "native", "-o", pdf, "--svg", svg],
                                            env=env, capture_output=True, timeout=15)
                    self.assertEqual(result.returncode, 0, result.stderr)
                    lines = xml.parse(svg).findall("{*}text")
                    self.assertEqual([len(line.text.split()) for line in lines], expected)

    def test_alphabetic_dash_breaks(self):
        import xml.etree.ElementTree as xml

        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            src, pdf, svg = (root / f"dash.{ext}" for ext in ("typ", "pdf", "svg"))
            env = dict(os.environ, XDG_CACHE_HOME=str(root / "cache"), TYPST_IGNORE_SYSTEM_FONTS="true")
            examples = [("Libertinus Serif", "E—o", ["E", "E—", "E—o", "and"]),
                        ("Libertinus Serif", "E---o", ["E", "E—", "E—o", "and"]),
                        ("Libertinus Serif", "E\u0301—o\u0308", ["E\u0301", "E\u0301—", "E\u0301—o\u0308", "and"])]
            if "TYPRST_TEST_NEWCM_DIR" in os.environ:
                env["TYPRST_NEWCM_DIR"] = os.environ["TYPRST_TEST_NEWCM_DIR"]
                examples.append(("New Computer Modern", "E—o", ["E—", "and", "E—o", "and"]))
            for family, text, expected in examples:
                with self.subTest(family=family, text=text):
                    src.write_text('#set page(width:240pt,height:360pt,margin:8pt)\n'
                                   f'#set text(font:"{family}")\n#set par(linebreaks:"optimized")\n' +
                                   (text + ' and ') * 17, encoding="utf-8")
                    result = subprocess.run([BINARY, "build", src, "--engine", "native", "-o", pdf, "--svg", svg],
                                            env=env, capture_output=True)
                    self.assertEqual(result.returncode, 0, result.stderr)
                    words = [t.text.split()[-1] for t in xml.parse(svg).iter() if t.tag.endswith("}text")]
                    self.assertEqual(words, expected)

    def test_unknown_family_with_only_bundled_fonts(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            env = dict(os.environ, XDG_CACHE_HOME=str(root / "cache"), TYPST_IGNORE_SYSTEM_FONTS="true")
            for key in ("TYPST_IGNORE_EMBEDDED_FONTS", "TYPST_FONT_PATHS", "TYPRST_FONT_PATHS"):
                env.pop(key, None)
            env.pop("TYPRST_NEWCM_DIR", None)
            src, pdf = root / "letter.typ", root / "letter.pdf"
            cmd = [BINARY, "build", src, "--engine", "native", "-o", pdf]

            def render(name, **settings):
                src.write_text('#set text(font:"DejaVu Sans Mono")\n'
                               f'#text(font:"{name}",size:11pt)[Letter *bold* _italic_]\n', encoding="utf-8")
                return subprocess.run(cmd, env=dict(env, **settings), capture_output=True, timeout=15)

            result = render("Libertinus Serif")
            self.assertEqual(result.returncode, 0, result.stderr)
            expected = pdf.read_bytes()
            for name in ("PT Sans", "Calluna", "Missing Example 57"):
                result = render(name)
                self.assertEqual(result.returncode, 0, result.stderr)
                self.assertIn(f"warning: unknown font family: {name.lower()}\n".encode(), result.stderr)
                self.assertEqual(pdf.read_bytes(), expected)
            for name, settings in (("PT Sans", {"TYPRST_FONT_PATHS": str(root)}),
                                   ("PT Sans", {"TYPST_FONT_PATHS": str(root)}),
                                   ("New Computer Modern", {}), ("New Computer Modern Math", {})):
                result = render(name, **settings)
                self.assertEqual(result.returncode, 1, result.stderr)
                self.assertIn(b"unsupported by native", result.stderr)
                self.assertEqual(pdf.read_bytes(), expected)

    def test_smallcaps_variants_in_text_and_cells(self):
        import xml.etree.ElementTree as xml

        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            src, pdf, svg = (root / f"caps.{ext}" for ext in ("typ", "pdf", "svg"))
            env = dict(os.environ, XDG_CACHE_HOME=str(root / "cache"))
            src.write_text('#table(columns:(auto,1fr), '
                           'table.header(strong(smallcaps[Trainset]), [Speed]), '
                           'smallcaps[TGV Réseau], [320 km/h])\n'
                           '#grid(columns:2, smallcaps[*Bold*], smallcaps(text(style:"italic",[Italic])))\n'
                           '#smallcaps[Quiet *_École_*] #smallcaps(all:true)[QUARK] ◆ $a/b$',
                           encoding="utf-8")
            cmd = [BINARY, "build", src, "--engine", "native", "-o", pdf, "--svg", svg]
            result = subprocess.run(cmd, env=env, capture_output=True, timeout=20)
            self.assertEqual(result.returncode, 0, result.stderr)
            self.assertEqual(re.findall(rb"/F(9[6-9]) \d+ 0 R", pdf.read_bytes()),
                             [b"96", b"97", b"98", b"99"])
            preview = xml.parse(svg)
            outputs = ["".join(preview.getroot().itertext())]
            if shutil.which("pdftotext"):
                outputs.append(subprocess.check_output(["pdftotext", pdf, "-"]).decode())
            for text in outputs:
                for word in ("Trainset", "Réseau", "Bold", "Italic", "Quiet", "École", "QUARK", "◆"):
                    self.assertIn(word, text)
            labels = {element.text: element for element in preview.iter() if element.text}
            self.assertEqual(labels["Trainset"].get("font-weight"), "bold")
            self.assertEqual(labels["École"].get("font-style"), "italic")
            self.assertEqual(labels["École"].get("font-weight"), "bold")

    def test_cell_smallcaps_and_missing_family_warnings(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            env = dict(os.environ, XDG_CACHE_HOME=str(root / "cache"), TYPST_IGNORE_SYSTEM_FONTS="true")
            for key in ("TYPST_IGNORE_EMBEDDED_FONTS", "TYPST_FONT_PATHS", "TYPRST_FONT_PATHS"):
                env.pop(key, None)
            src, pdf, svg = (root / f"cells.{ext}" for ext in ("typ", "pdf", "svg"))
            cmd = [BINARY, "build", src, "--engine", "native", "-o", pdf, "--svg", svg]

            def render(body, **settings):
                src.write_text(body, encoding="utf-8")
                return subprocess.run(cmd, env=dict(env, **settings), capture_output=True, timeout=20)

            heading = ('#grid(columns:(1fr,auto),align:(left+bottom,right+bottom),'
                       'smallcaps[#text(font:"Calluna",size:30pt)[Title] #h(1em) '
                       '#text(font:"Calluna",size:14.5pt)[Ph.D.]],'
                       'text(font:"Missing", [Contact]))')
            section = ('#let section(name) = grid(columns:2, '
                       'smallcaps(text(font:"Cronos Pro",size:14.5pt,name)), [Details])\n'
                       '#section([First])\n#section([Second])')
            duplicate = '#grid(columns:2,' + ','.join(['smallcaps[#text(font:"Absent")[Test]]'] * 2) + ')'
            for body, warnings in (
                (heading, [b"calluna", b"calluna", b"missing"]),
                (section, [b"cronos pro"]),
                (duplicate, [b"absent", b"absent"]),
            ):
                with self.subTest(body=body):
                    result = render(re.sub(r'font:"[^"]+"', 'font:"Libertinus Serif"', body))
                    self.assertEqual(result.returncode, 0, result.stderr)
                    expected = pdf.read_bytes(), svg.read_bytes()
                    result = render(body)
                    self.assertEqual(result.returncode, 0, result.stderr)
                    self.assertEqual(re.findall(rb"warning: unknown font family: (.*)", result.stderr), warnings)
                    self.assertEqual((pdf.read_bytes(), svg.read_bytes()), expected)
                    self.assertIn(b"small-caps", expected[1])

            for body, options in (
                (heading, {"TYPST_FONT_PATHS": str(root)}),
                (heading, {"TYPRST_FONT_PATHS": str(root)}),
                ('#grid(smallcaps[*Ж*])', {}),
                ('#table(smallcaps[#smallcaps[Nested]])', {}),
                ('#grid(smallcaps(text(font:"DejaVu Sans Mono",[Italic])))', {}),
                ('#table(super[abc])', {}),
            ):
                result = render(body, **options)
                self.assertEqual(result.returncode, 1, result.stderr)
                self.assertIn(b"unsupported by native", result.stderr)
                self.assertEqual((pdf.read_bytes(), svg.read_bytes()), expected)

    def test_bundled_font_lists_select_first_available_and_warn(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            env = dict(os.environ, XDG_CACHE_HOME=str(root / "cache"), TYPST_IGNORE_SYSTEM_FONTS="true")
            for key in ("TYPST_IGNORE_EMBEDDED_FONTS", "TYPST_FONT_PATHS", "TYPRST_FONT_PATHS"):
                env.pop(key, None)
            src, pdf = root / "names.typ", root / "names.pdf"
            cmd = [BINARY, "build", src, "--engine", "native", "-o", pdf]

            def render(value, **settings):
                src.write_text(f'#set text(font: {value})\nText *bold* _italic_.\n', encoding="utf-8")
                return subprocess.run(cmd, env=dict(env, **settings), capture_output=True, timeout=15)

            serif, mono = '"Libertinus Serif"', '"DejaVu Sans Mono"'
            for value, family, warnings in (
                (f'("Palatino Linotype","Palatino","TeX Gyre Pagella",{serif})', serif,
                 [b"palatino linotype", b"palatino", b"tex gyre pagella"]),
                (f'("Fira Code","Fira Mono",{mono})', mono, [b"fira code", b"fira mono"]),
                (f'({mono},"PT Sans",{serif},"pt sans")', mono, [b"pt sans"]),
                ('("Missing", "Other")', serif, [b"missing", b"other"]),
            ):
                result = render(family)
                self.assertEqual(result.returncode, 0, result.stderr)
                expected = pdf.read_bytes()
                result = render(value)
                self.assertEqual(result.returncode, 0, result.stderr)
                self.assertEqual(pdf.read_bytes(), expected)
                self.assertEqual(re.findall(rb"warning: unknown font family: (.*)", result.stderr), warnings)

            for value, settings in (("()", {}), ('("PT Sans", 1)', {}), ('(name: "Fira Code")', {}),
                                    ('("New Computer Modern",)', {}), ('("New Computer Modern Math",)', {}),
                                    (f'("PT Sans",{serif})', {"TYPRST_FONT_PATHS": str(root)}),
                                    (f'("PT Sans",{serif})', {"TYPST_FONT_PATHS": str(root)})):
                result = render(value, **settings)
                self.assertEqual(result.returncode, 1, result.stderr)
                self.assertIn(b"unsupported by native", result.stderr)
                self.assertEqual(pdf.read_bytes(), expected)

    def test_pdf_subset_names_and_embedding(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            env = dict(os.environ, XDG_CACHE_HOME=str(root / "cache"), TYPST_IGNORE_SYSTEM_FONTS="true")
            for key in ("TYPST_IGNORE_EMBEDDED_FONTS", "TYPST_FONT_PATHS", "TYPRST_FONT_PATHS"):
                env.pop(key, None)
            src = root / "styles.typ"
            pdf = root / "styles.pdf"
            src.write_text(
                'Regular *bold* _italic_ #text(weight: "bold", style: "italic")[both]\n\n'
                '#set text(font: "DejaVu Sans Mono")\nMono *bold* _oblique_ *_both_*\n',
                encoding="utf-8",
            )
            subprocess.run([BINARY, "build", src, "--engine", "native", "-o", pdf],
                           env=env, check=True, capture_output=True)
            data = pdf.read_bytes()
            names = re.findall(rb"/BaseFont /(\S+)", data)
            self.assertEqual(len(names), 8)
            self.assertEqual(len({n[:6] for n in names}), 8)
            self.assertEqual(names, re.findall(rb"/FontName /(\S+)", data))
            for name in names:
                self.assertRegex(name, rb"^[A-Z]{6}\+(LibertinusSerif|DejaVuSansMono)")
            check_pdffonts(self, pdf, 8)

    def test_semibold_weights_share_the_primary_map(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            env = dict(os.environ, XDG_CACHE_HOME=str(root / "cache"), TYPST_IGNORE_SYSTEM_FONTS="true")
            for key in ("TYPST_IGNORE_EMBEDDED_FONTS", "TYPST_FONT_PATHS", "TYPRST_FONT_PATHS"):
                env.pop(key, None)
            src, pdf, svg = (root / f"weights.{ext}" for ext in ("typ", "pdf", "svg"))
            src.write_text(
                '#text(weight:500)[Regular] #text(weight:501)[Middle] '
                '#text(weight:649, style:"italic")[Slanted] #text(weight:650)[Bold] '
                '#text(weight:"light")[*Stronger*] #text(weight:"semibold")[X V]',
                encoding="utf-8",
            )
            cmd = [BINARY, "build", src, "--engine", "native", "-o", pdf, "--svg", svg]
            subprocess.run(cmd, env=env, check=True, capture_output=True)
            data = pdf.read_bytes()
            check_pdffonts(self, pdf, 4)
            for variant in (b"Regular", b"Bold", b"Semibold", b"SemiboldItalic"):
                self.assertIn(b"+LibertinusSerif-" + variant + b" ", data)
            maps = re.findall(rb"/ToUnicode (\d+) 0 R", data)
            self.assertEqual(len(maps), 4)
            self.assertEqual(len(set(maps)), 1)
            preview = svg.read_text(encoding="utf-8")
            self.assertIn('font-weight="600">Middle', preview)
            self.assertIn('font-weight="600" font-style="italic">Slanted', preview)
            self.assertIn('font-weight="bold">Bold', preview)
            self.assertIn('font-weight="600">Stronger', preview)
            for bad in ('#text(weight:"unknown")[Test]', '#text(weight:600)[Жизнь]',
                        '#text(weight:600, font:"DejaVu Sans Mono")[Test]'):
                src.write_text(bad, encoding="utf-8")
                result = subprocess.run(cmd, env=env, capture_output=True)
                self.assertEqual(result.returncode, 1, result.stderr)
                self.assertIn(b"unsupported by native", result.stderr)
                self.assertEqual(pdf.read_bytes(), data)

    def test_text_features_preserve_copyable_source(self):
        import xml.etree.ElementTree as xml

        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            env = dict(os.environ, XDG_CACHE_HOME=str(root / "cache"), TYPST_IGNORE_SYSTEM_FONTS="true")
            for key in ("TYPST_IGNORE_EMBEDDED_FONTS", "TYPST_FONT_PATHS", "TYPRST_FONT_PATHS"):
                env.pop(key, None)
            src, pdf, svg = (root / f"forms.{ext}" for ext in ("typ", "pdf", "svg"))
            src.write_text(
                'A #smallcaps[Quiet] #smallcaps(all:true)[QUARK] #sub[yearly] #super[st] '
                '#text(slashed-zero:true)[office010] #text(kerning:false, ligatures:false)[fine] '
                '#sub(typographic:false)[123] #super[AB] #text(baseline:2pt)[lowered] #super[2]"',
                encoding="utf-8",
            )
            cmd = [BINARY, "build", src, "--engine", "native", "-o", pdf, "--svg", svg]
            subprocess.run(cmd, env=env, check=True, capture_output=True)
            data = pdf.read_bytes()
            check_pdffonts(self, pdf, 3)
            self.assertEqual(len(set(re.findall(rb"/ToUnicode (\d+) 0 R", data))), 3)
            preview = svg.read_text(encoding="utf-8")
            for fragment in ('font-variant-caps:small-caps', 'font-variant-caps:all-small-caps',
                             'font-variant-position:sub', 'font-variant-position:super',
                             'font-variant-numeric:slashed-zero', 'font-kerning="none"',
                             'font-variant-ligatures:none'):
                self.assertIn(fragment, preview)
            sources = ["".join(xml.fromstring(preview).itertext())]
            if shutil.which("pdftotext"):
                sources.append(subprocess.check_output(["pdftotext", pdf, "-"]).decode())
            for text in sources:
                for word in ("Quiet", "QUARK", "yearly", "office010", "fine", "lowered", "″"):
                    self.assertIn(word, text)
            for bad in ('#super[1 #text[2]]', '#smallcaps[Жизнь]', '#text(baseline:1)[x]',
                        '#text(ligatures:"off")[x]', '#text(slashed-zero:true)[人]'):
                src.write_text(bad, encoding="utf-8")
                result = subprocess.run(cmd, env=env, capture_output=True)
                self.assertEqual(result.returncode, 1, result.stderr)
                self.assertIn(b"unsupported by native", result.stderr)
                self.assertEqual(pdf.read_bytes(), data)
                self.assertEqual(svg.read_text(encoding="utf-8"), preview)

    def test_author_lines_with_local_font_size(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            src, pdf = root / "authors.typ", root / "authors.pdf"
            src.write_text('#show: doc => [\n'
                           '  #set par(justify:true, leading:0.4em, spacing:0.8em)\n'
                           '  #align(center)[\n'
                           '    *Rivera#super[1,2], Chen#super[2]*\n\n'
                           '    #if true [\n'
                           '      #set text(size:10pt, weight:"bold")\n'
                           '      #super[1] First affiliation #linebreak()\n'
                           '      #super[2] Second affiliation #linebreak()\n'
                           '    ]\n'
                           '  ]\n'
                           '  #v(1em)\n'
                           '  #doc\n'
                           ']\n'
                           'Background.',
                           encoding="utf-8")
            cmd = [BINARY, "build", src, "--engine", "native", "-o", pdf]
            result = subprocess.run(cmd, capture_output=True, timeout=20)
            self.assertEqual(result.returncode, 0, result.stderr)
            if shutil.which("pdftotext"):
                text = subprocess.check_output(["pdftotext", pdf, "-"]).decode()
                for word in ("Rivera", "Chen", "First", "Second", "Background"):
                    self.assertIn(word, text)

    def test_script_variants_and_interpolated_markers(self):
        import xml.etree.ElementTree as xml

        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            src, pdf, svg = (root / f"markers.{ext}" for ext in ("typ", "pdf", "svg"))
            env = dict(os.environ, XDG_CACHE_HOME=str(root / "cache"))
            src.write_text('#let a = (names: ("1", "2"), id: "3")\n'
                           '#set par(justify:true)\n'
                           '*First#super[#a.names.join(",")], Second#super[#a.id]*\n\n'
                           'X#sub[11] _Y#super[29]_ *_Z#sub[#(8+1)]_*'
                           '\n\n#set par(justify:false)\n'
                           '#text(slashed-zero:true)[*Bold010* _Italic001_ *_Both101_*]',
                           encoding="utf-8")
            cmd = [BINARY, "build", src, "--engine", "native", "-o", pdf, "--svg", svg]
            result = subprocess.run(cmd, env=env, capture_output=True, timeout=20)
            self.assertEqual(result.returncode, 0, result.stderr)
            data = pdf.read_bytes()
            self.assertEqual(re.findall(rb"/F(65|10[1-3]) \d+ 0 R", data),
                             [b"65", b"101", b"102", b"103"])
            labels = {element.text: element for element in xml.parse(svg).iter() if element.text}
            self.assertEqual(labels["1,2"].get("font-size"), "6.6")
            self.assertEqual(labels["3"].get("font-size"), "11")
            self.assertEqual(labels["3"].get("font-weight"), "bold")
            self.assertEqual(labels["29"].get("font-style"), "italic")
            self.assertEqual(labels["9"].get("font-weight"), "bold")
            self.assertEqual(labels["9"].get("font-style"), "italic")
            for word in ("Bold010", "Italic001", "Both101"):
                self.assertIn("font-variant-numeric:slashed-zero", labels[word].get("style", ""))
            if shutil.which("pdftotext"):
                output = subprocess.check_output(["pdftotext", pdf, "-"]).decode()
                for word in ("First", "1,2", "Second", "3", "11", "29", "9"):
                    self.assertIn(word, output)
            for bad in ('#super[#(1) + 2]', '#super[#text[2]]', '#super[#("hello")]',
                        '_#super[1 #sub[2]]_', '#set page(width:50pt)\n#set par(justify:true)\n'
                        'First#super[1] second third fourth.'):
                src.write_text(bad, encoding="utf-8")
                result = subprocess.run(cmd, env=env, capture_output=True, timeout=20)
                self.assertEqual(result.returncode, 1, result.stderr)
                self.assertIn(b"unsupported by native", result.stderr)
                self.assertEqual(pdf.read_bytes(), data)

    def test_stroke_and_justified_overhang(self):
        import xml.etree.ElementTree as xml

        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            env = {k: v for k, v in os.environ.items() if not k.startswith(("TYPST_", "TYPRST_"))}
            env.update(XDG_CACHE_HOME=str(root / "cache"), TYPST_IGNORE_SYSTEM_FONTS="true")
            src, pdf, svg = (root / f"stroke.{ext}" for ext in ("typ", "pdf", "svg"))
            sentence = 'Study this sentence carefully, then finish it with two other words.'
            src.write_text(
                '#set page(width:149pt, height:196pt, margin:10pt)\n'
                '#set par(justify:true)\n#set text(size:10pt)\n'
                f'{sentence}\n\n#set text(overhang:false)\n{sentence}\n\n'
                '#set text(stroke:0.05em + red)\n'
                '#text(16pt)[Stroked] #text(stroke:none)[Normal]',
                encoding="utf-8",
            )
            cmd = [BINARY, "build", src, "--engine", "native", "-o", pdf, "--svg", svg]
            subprocess.run(cmd, env=env, check=True, capture_output=True)
            data = pdf.read_bytes()
            self.assertEqual(data.count(b"0.8 w 4 M 2 Tr "), 1)
            preview = svg.read_bytes()
            lines = list(xml.fromstring(preview).iter("{http://www.w3.org/2000/svg}text"))
            self.assertEqual(len(lines), 8)
            self.assertEqual([line.text for line in lines[:3]], [line.text for line in lines[3:6]])
            self.assertEqual(lines[0].text, "Study this sentence carefully,")
            # With overhang disabled the comma's width is no longer
            # partially available to the three spaces on this line.
            self.assertEqual(lines[0].get("word-spacing"), "3.86")
            self.assertEqual(lines[3].get("word-spacing"), "3.273")
            self.assertEqual(lines[6].get("stroke"), "rgb(255,65,54)")
            self.assertEqual(lines[6].get("stroke-width"), "0.8")
            self.assertIsNone(lines[7].get("stroke"))
            for option in ("stroke:-1pt", "stroke:(dash:\"dotted\")", "stroke:20%",
                           "stroke:(paint:1pt)", "stroke:(thickness:blue)", "overhang:1"):
                src.write_text(f"#text({option})[Test]", encoding="utf-8")
                result = subprocess.run(cmd, env=env, capture_output=True)
                self.assertEqual(result.returncode, 1, option)
                self.assertIn(b"unsupported by native", result.stderr)
                self.assertEqual(pdf.read_bytes(), data)
                self.assertEqual(svg.read_bytes(), preview)

    def test_text_edges_inside_and_outside_shapes(self):
        import xml.etree.ElementTree as xml

        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            env = {k: v for k, v in os.environ.items() if not k.startswith(("TYPST_", "TYPRST_"))}
            env.update(XDG_CACHE_HOME=str(root / "cache"), TYPST_IGNORE_SYSTEM_FONTS="true")
            src, pdf, svg = (root / f"edges.{ext}" for ext in ("typ", "pdf", "svg"))
            src.write_text(
                '#set page(width:194pt,height:256pt,margin:8pt)\n'
                '#set rect(inset:0pt)\n#set text(size:20pt)\n'
                '#rect(fill:aqua)[#set text(top-edge:"ascender")\nTypst]\n'
                '#rect(fill:aqua)[#set text(bottom-edge:"descender")\nTypst]\n'
                '#rect(fill:aqua)[#set text(top-edge:"bounds",bottom-edge:"bounds")\njÁ]\n'
                '#rect(fill:green)[#set text(top-edge:0.75em,bottom-edge:-0.25em)\n'
                '#text(16pt)[Small]]\n#set text(top-edge:"x-height",bottom-edge:-2pt)\n'
                '#rect(fill:aqua)[Typst]',
                encoding="utf-8",
            )
            cmd = [BINARY, "build", src, "--engine", "native", "-o", pdf, "--svg", svg]
            subprocess.run(cmd, env=env, check=True, capture_output=True)
            data = pdf.read_bytes()
            preview = svg.read_bytes()
            tree = xml.fromstring(preview)
            ns = "{http://www.w3.org/2000/svg}"
            # Dimensions from the pinned Libertinus faces. The 16pt
            # child resolves em edges against its own text size.
            heights = [float(r.get("height")) for r in tree.iter(ns + "rect")]
            self.assertEqual(heights[1:], [17.88, 18.08, 20.86, 16.0, 10.58])
            origins = [float(t.get("y")) for t in tree.iter(ns + "text")]
            self.assertEqual(origins, [25.88, 63.04, 108.36, 148.82, 185.4])
            for bad in ('#text(top-edge:"descender")[Test]', '#text(bottom-edge:"x-height")[Test]',
                        '#text(top-edge:50%)[Test]', '#text(bottom-edge:1)[Test]',
                        '#text(top-edge:"bounds", font:"DejaVu Sans Mono")[Test]',
                        '#text(stroke:red)[$1+1$]', '#text(top-edge:4pt)[$x$]',
                        '#text(tracking:1pt)[#raw("word")]', '#text(baseline:2pt)[#(1,2)]'):
                src.write_text(bad, encoding="utf-8")
                result = subprocess.run(cmd, env=env, capture_output=True)
                self.assertEqual(result.returncode, 1, bad)
                self.assertIn(b"unsupported by native", result.stderr)
                self.assertEqual(pdf.read_bytes(), data)
                self.assertEqual(svg.read_bytes(), preview)

    def test_repeated_shape_edges_and_mono_inheritance(self):
        import xml.etree.ElementTree as xml

        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            env = {k: v for k, v in os.environ.items() if not k.startswith(("TYPST_", "TYPRST_"))}
            env.update(XDG_CACHE_HOME=str(root / "cache"), TYPST_IGNORE_SYSTEM_FONTS="true")
            src, pdf, svg = (root / f"reuse.{ext}" for ext in ("typ", "pdf", "svg"))
            src.write_text(
                '#set page(width:230pt,height:224pt,margin:8pt)\n#set text(size:10pt)\n'
                '#let card(t, b) = rect(inset:0pt,fill:yellow)[\n'
                '  #set text(font:"Unavailable Example Mono", top-edge:t, bottom-edge:b)\n'
                '  From #t to #b\n]\n'
                '#card(4pt,-2pt)\n#card(1pt + 0.3em,-0.15em)\n#card("ascender","descender")\n'
                '#text(stroke:0.2pt + red)[#raw("Mono")]\n'
                '#text(size:15pt, tracking:0.08em)[Every word]\n'
                '#text(size:15pt, tracking:1pt)[Track]',
                encoding="utf-8",
            )
            cmd = [BINARY, "build", src, "--engine", "native", "-o", pdf, "--svg", svg]
            run = subprocess.run(cmd, env=env, check=True, capture_output=True)
            self.assertEqual(run.stderr.count(b"warning: unknown font family: unavailable example mono"), 1)
            data = pdf.read_bytes()
            self.assertIn(b"0.2 w 4 M 2 Tr (Mono)", data)
            self.assertIn(b"[(E)-80(v)-72(e)-80(r)-95(y)", data)
            self.assertIn(b"1 Tc\n", data)
            tree = xml.parse(svg)
            ns = "{http://www.w3.org/2000/svg}"
            self.assertEqual([r.get("height") for r in tree.iter(ns + "rect")][1:], ["6", "5.5", "11.4"])
            labels = {t.text: t for t in tree.iter(ns + "text")}
            self.assertEqual(labels["Mono"].get("stroke-width"), "0.2")
            self.assertEqual(labels["Every word"].get("letter-spacing"), "1.2")
            self.assertEqual(labels["Track"].get("letter-spacing"), "1")

    def test_numerals_and_stylistic_alternates(self):
        import xml.etree.ElementTree as xml

        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            env = {k: v for k, v in os.environ.items() if not k.startswith(("TYPST_", "TYPRST_"))}
            env.update(XDG_CACHE_HOME=str(root / "cache"), TYPST_IGNORE_SYSTEM_FONTS="true")
            src, pdf, svg = (root / f"numbers.{ext}" for ext in ("typ", "pdf", "svg"))
            src.write_text(
                '#text(number-width:"proportional", number-type:"old-style")[0123456789] '
                '#text(fractions:true)[1/2 33/44] #text(alternates:true)[J&K fW ffW] '
                '#text(stylistic-set:(1,2,3))[Äß] #text(alternates:2)[ß] '
                '#text(stretch:75%)[width] #text(style:"oblique")[sloped]',
                encoding="utf-8",
            )
            cmd = [BINARY, "build", src, "--engine", "native", "-o", pdf, "--svg", svg]
            subprocess.run(cmd, env=env, check=True, capture_output=True)
            data = pdf.read_bytes()
            check_pdffonts(self, pdf, 3)
            self.assertEqual(len(set(re.findall(rb"/ToUnicode (\d+) 0 R", data))), 2)
            preview = svg.read_text(encoding="utf-8")
            for feature in ("'onum' 1", "'pnum' 1", "'frac' 1", "'salt' 1", "'salt' 2", "'ss01' 1", "'ss03' 1"):
                self.assertIn(feature, preview)
            sources = ["".join(xml.fromstring(preview).itertext())]
            if shutil.which("pdftotext"):
                sources.append(subprocess.check_output(["pdftotext", pdf, "-"]).decode())
            for text in sources:
                for word in ("0123456789", "1/2", "33/44", "J&K", "fW", "ffW", "Äß", "sloped"):
                    self.assertIn(word, text)
            for bad in ('#text(number-width:"fixed")[1]', '#text(number-type:"normal")[1]',
                        '#text(stylistic-set:0)[x]', '#text(stylistic-set:(1,21))[x]',
                        '#text(alternates:-1)[x]', '#text(fractions:true)[1/2/3]',
                        '#text(fractions:true, slashed-zero:true)[0/1]', '#text(stretch:25pt)[x]',
                        '#set text(number-width:"tabular")\n#text(font:"DejaVu Sans Mono")[1]'):
                src.write_text(bad, encoding="utf-8")
                result = subprocess.run(cmd, env=env, capture_output=True)
                self.assertEqual(result.returncode, 1, result.stderr)
                self.assertIn(b"unsupported by native", result.stderr)
                self.assertEqual(pdf.read_bytes(), data)
                self.assertEqual(svg.read_text(encoding="utf-8"), preview)

    def test_supplemental_serif_encodings(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            env = dict(os.environ, XDG_CACHE_HOME=str(root / "cache"), TYPST_IGNORE_SYSTEM_FONTS="true")
            for key in ("TYPST_IGNORE_EMBEDDED_FONTS", "TYPST_FONT_PATHS", "TYPRST_FONT_PATHS"):
                env.pop(key, None)
            src, pdf, svg = (root / f"letters.{ext}" for ext in ("typ", "pdf", "svg"))
            text = "Żółć Žluťoučký Łódź Жизнь Пример"
            src.write_text(
                f'"Ābele" {text} *{text}* _{text}_ *_{text}_*\n\n'
                "П'ять, об'єкт. Україна, ґанок. № 3. Тест (landscape).\n\n"
                "Pijamalı hasta yağız şoföre çabuk güvendi.\n",
                encoding="utf-8",
            )
            cmd = [BINARY, "build", src, "--engine", "native", "-o", pdf, "--svg", svg]
            subprocess.run(cmd, env=env, check=True, capture_output=True)
            data = pdf.read_bytes()
            tags = re.findall(rb"/BaseFont /([A-Z]{6})\+LibertinusSerif", data)
            self.assertEqual(len(set(tags)), 9)  # Regular + four variants in each text encoding
            self.assertEqual(data.count(b"/ToUnicode "), 9)
            check_pdffonts(self, pdf, 9)
            strings = [svg.read_text(encoding="utf-8")]
            if shutil.which("pdftotext"):
                strings.append(subprocess.check_output(["pdftotext", pdf, "-"]).decode())
            for output in strings:
                for word in text.split():
                    self.assertEqual(output.count(word), 4)
                for word in ("Ābele", "П’ять", "об’єкт", "ґанок", "№", "şoföre"):
                    self.assertIn(word, output)
            for unsupported in ('#set par(justify: true)\nЖизнь', '`Жизнь`', '*_Ґ_*', 'ŁЖ'):
                src.write_text(unsupported, encoding="utf-8")
                result = subprocess.run(cmd, env=env, capture_output=True)
                self.assertEqual(result.returncode, 1, result.stderr)
                self.assertIn(b"unsupported by native", result.stderr)
                self.assertEqual(pdf.read_bytes(), data)

    def test_language_and_smart_quotes(self):
        import xml.etree.ElementTree as xml

        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            env = dict(os.environ, XDG_CACHE_HOME=str(root / "cache"), TYPST_IGNORE_SYSTEM_FONTS="true")
            for key in ("TYPST_IGNORE_EMBEDDED_FONTS", "TYPST_FONT_PATHS", "TYPRST_FONT_PATHS"):
                env.pop(key, None)
            src, pdf, svg = (root / f"quotes.{ext}" for ext in ("typ", "pdf", "svg"))
            src.write_text(
                '#set text(lang:"de")\n"Grüße" \'Tag\'\n\n#context text.lang\n\n'
                '#set smartquote(alternative:true)\n"Hallo"\n\n'
                '#set smartquote(alternative:false)\n#set text(lang:"fr")\n"L\'été"\n\n'
                '#set text(lang:"es")\n"uno"\n\n'
                '#set smartquote(quotes:(single:("[[","]]"),double:"()"))\n\'word\' "Test"\n\n'
                '#set smartquote(enabled:false)\n"plain" 5\' 10"\n',
                encoding="utf-8",
            )
            cmd = [BINARY, "build", src, "--engine", "native", "-o", pdf, "--svg", svg]
            subprocess.run(cmd, env=env, check=True, capture_output=True)
            data = pdf.read_bytes()
            expected = ['„Grüße“ ‚Tag‘', 'de', '»Hallo«', '«\u202fL’été\u202f»', '«uno»',
                        '[[word]] (Test)', '"plain" 5\' 10"']
            visible = ''.join(xml.parse(svg).getroot().itertext()).strip().splitlines()
            self.assertEqual(visible, expected)
            if shutil.which("pdftotext"):
                output = subprocess.check_output(["pdftotext", pdf, "-"]).decode()
                self.assertEqual(output.split(), ' '.join(expected).split())
            for unsupported in ('#set text(lang:"tr")\nfigure', '#set text(lang:"de")\n#set par(justify:true)\nHi',
                                '#set smartquote(quotes:"abcd")\nHi', '#set smartquote(quotes:"e\u0301")\nHi',
                                '#set smartquote(enabled:1)\nHi', '#context text.lang.invalid()'):
                src.write_text(unsupported, encoding="utf-8")
                result = subprocess.run(cmd, env=env, capture_output=True)
                self.assertEqual(result.returncode, 1, result.stderr)
                self.assertIn(b"unsupported by native", result.stderr)
                self.assertEqual(pdf.read_bytes(), data)

    def test_greek_and_symbol_text_encodings(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            env = dict(os.environ, XDG_CACHE_HOME=str(root / "cache"), TYPST_IGNORE_SYSTEM_FONTS="true")
            for key in ("TYPST_IGNORE_EMBEDDED_FONTS", "TYPST_FONT_PATHS", "TYPRST_FONT_PATHS"):
                env.pop(key, None)
            src, pdf, svg = (root / f"marks.{ext}" for ext in ("typ", "pdf", "svg"))
            cmd = [BINARY, "build", src, "--engine", "native", "-o", pdf, "--svg", svg]

            def render(body):
                src.write_text(body, encoding="utf-8")
                return subprocess.run(cmd, env=env, capture_output=True, timeout=20)

            body = ("◆ Ένα *Γειά* _γλώσσα_ *_Θεός_* Ελλάδα(A) Ελλάδα.V\n\n"
                    "Office #smallcaps[Quiet] #text(weight:600)[Medium] Привет Łódź\n\n"
                    "$a/b$ Γραφή ∫ ← → ■ ◆ ≱")
            result = render(body)
            self.assertEqual(result.returncode, 0, result.stderr)
            data = pdf.read_bytes()
            check_pdffonts(self, pdf, 10)
            styles = re.findall(rb"/F(9[2-5]) (\d+) 0 R", data)
            self.assertEqual([int(i) for i, _ in styles], [92, 93, 94, 95])
            maps = [re.search(rb"\n" + obj + rb" 0 obj\s*<<[^\n]*?/ToUnicode (\d+) 0 R", data)
                    for _, obj in styles]
            self.assertTrue(all(maps))
            self.assertEqual(len({m[1] for m in maps}), 1)
            outputs = [svg.read_text(encoding="utf-8")]
            if shutil.which("pdftotext"):
                outputs.append(subprocess.check_output(["pdftotext", pdf, "-"]).decode())
            for text in outputs:
                for word in ("◆", "Γειά", "γλώσσα", "Θεός", "Ελλάδα.V", "Привет", "Łódź", "∫", "≱"):
                    self.assertIn(word, text)
            result = render('#set text(font:"Missing Example 57")\n' + body)
            self.assertEqual(result.returncode, 0, result.stderr)
            self.assertIn(b"warning: unknown font family: missing example 57", result.stderr)
            self.assertEqual(pdf.read_bytes(), data)
            result = render('#set par(justify:true)\n#align(center)[One#h(0.45em)◆#h(0.45em)Two]')
            self.assertEqual(result.returncode, 0, result.stderr)
            for unsupported in ('#set text(weight:600)\n◆', '#set text(font:"DejaVu Sans Mono")\n◆',
                                '#set page(width:53pt,height:150pt,margin:5pt)\n'
                                '#set par(justify:true)\nΓειά σου κόσμε!', 'α\u0301'):
                result = render(unsupported)
                self.assertEqual(result.returncode, 1, result.stderr)
                self.assertIn(b"unsupported by native", result.stderr)

            body = ('#set page(width:240pt,height:130pt,margin:8pt)\n#set text(size:10pt)\n'
                    '#box[X]#sym.space.en ◆ #sym.space.en#box[Y]\n\n'
                    'A\u2002V *A\u2002V* _A\u2002V_ *_A\u2002V_*\n\n'
                    'X#sym.space.thin;Y A#sym.space.hair;B')
            result = render(body)
            self.assertEqual(result.returncode, 0, result.stderr)
            for space in ('\u2002', '\u2009', '\u200a'):
                self.assertIn(space, svg.read_text(encoding="utf-8"))
            # Code zero is a real space in each supplementary encoding.
            self.assertGreaterEqual(pdf.read_bytes().count(b"/FirstChar 0 /LastChar 255"), 6)
            typst = shutil.which(os.environ.get("TYPRST_TYPST", "typst"))
            if typst:
                try:
                    import fitz
                except ImportError:
                    pass
                else:
                    ref = root / "spaces.pdf"
                    subprocess.run([typst, "compile", src, ref], env=env, check=True, timeout=15)
                    with fitz.open(pdf) as a, fitz.open(ref) as b:
                        def trace(page):
                            return [(chr(ch), x) for s in page.get_texttrace()
                                    for ch, _, (x, _), _ in s["chars"] if ch != 32]
                        got, want = trace(a[0]), trace(b[0])
                        self.assertEqual([c for c, _ in got], [c for c, _ in want])
                        for (_, x), (_, y) in zip(got, want):
                            self.assertAlmostEqual(x, y, delta=0.001)
            for bad in ("A\u2002\u2003B", "A\u2009\u200bB", "A\u200a\u200bB", "A\x00B",
                        '#set page(width:40pt,height:90pt,margin:5pt)\nA\u2002VeryLongText'):
                self.assertEqual(render(bad).returncode, 1)

    def test_explicit_script_on_bundled_latin(self):
        import xml.etree.ElementTree as xml

        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            env = dict(os.environ, XDG_CACHE_HOME=str(root / "cache"), TYPST_IGNORE_SYSTEM_FONTS="true")
            for key in ("TYPST_IGNORE_EMBEDDED_FONTS", "TYPST_FONT_PATHS", "TYPRST_FONT_PATHS"):
                env.pop(key, None)
            src, pdf, svg = (root / f"script.{ext}" for ext in ("typ", "pdf", "svg"))
            cmd = [BINARY, "build", src, "--engine", "native", "-o", pdf, "--svg", svg]

            def render(text):
                src.write_text(text, encoding="utf-8")
                return subprocess.run(cmd, env=env, capture_output=True, timeout=15)

            rule = '#set text(lang:"ro", script:"{}")\n'
            body = ('#set text(font:"IBM Plex Sans",size:20pt)\n#let letter = [Ş]\n#letter\n\n'
                    + rule.format("latn") + '#letter\n\n' + rule.format("grek") + '#letter')
            result = render(body)
            self.assertEqual(result.returncode, 0, result.stderr)
            self.assertIn(b"unknown font family: ibm plex sans", result.stderr)
            self.assertEqual([n.text for n in xml.parse(svg).findall("{*}text")], ["Ş"] * 3)
            expected = pdf.read_bytes()
            self.assertEqual(render(body.replace('"grek"', '"latn"')).returncode, 0)
            self.assertEqual(pdf.read_bytes(), expected)
            self.assertEqual(render(rule.format("latn") + 'Și țara.\n\n#set text(script:auto)\nEnd.').returncode, 0)
            for text in (rule.format("grek") + "Αθήνα", rule.format("latn") + "кириллица",
                         rule.format("latn") + 'ب', rule.format("arab") + "A",
                         '#text(script:"latn")[A]', '#set text(script:none)\nA',
                         '#set text(font:"DejaVu Sans Mono",script:"grek")\nABC'):
                with self.subTest(text=text):
                    rejected = render(text)
                    self.assertEqual(rejected.returncode, 1, rejected.stderr)
                    self.assertIn(b"unsupported by native", rejected.stderr)

    def test_unmarked_arabic_with_only_bundled_fonts(self):
        import xml.etree.ElementTree as xml

        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            env = dict(os.environ, XDG_CACHE_HOME=str(root / "cache"), TYPST_IGNORE_SYSTEM_FONTS="true")
            for key in ("TYPST_IGNORE_EMBEDDED_FONTS", "TYPST_FONT_PATHS", "TYPRST_FONT_PATHS"):
                env.pop(key, None)
            src, pdf, svg = (root / f"arabic.{ext}" for ext in ("typ", "pdf", "svg"))
            cmd = [BINARY, "build", src, "--engine", "native", "-o", pdf, "--svg", svg]

            def render(text, **options):
                src.write_text(text, encoding="utf-8")
                return subprocess.run(cmd, env=dict(env, **options), capture_output=True, timeout=15)

            def preview():
                return "".join(node.text or "" for node in xml.parse(svg).findall("{*}text"))

            result = render('#set page(width:44pt,margin:4pt)\n#set text(lang:"ar")\nهذا عربي')
            self.assertEqual(result.returncode, 0, result.stderr)
            self.assertEqual(preview(), "هذا عربي")
            words = [node for node in xml.parse(svg).findall("{*}text") if node.get("direction") == "rtl"]
            self.assertEqual(len(words), 2)
            self.assertLess(float(words[0].get("y")), float(words[1].get("y")))

            source = '#set text(font:"Inria Serif")\nهذا عربي\n\n#set text(fallback:false)\nهذا عربي'
            result = render(source)
            self.assertEqual(result.returncode, 0, result.stderr)
            self.assertIn(b"unknown font family: inria serif", result.stderr)
            self.assertEqual(preview(), "هذا عربي")
            self.assertEqual(pdf.read_bytes().count(b"/ReversedChars BMC"), 2)
            check_pdffonts(self, pdf, 2)
            if shutil.which("pdftotext"):
                text = subprocess.check_output(["pdftotext", "-layout", pdf, "-"]).decode()
                self.assertEqual(text.count("هذا عربي"), 1)
            line = "هذا عربي."
            ligatures = "لا لأ لإ لآ بلا بلأ بلإ بلآ"
            result = render("#set text(dir:rtl)\n" + line + "\n\n" + ligatures)
            self.assertEqual(result.returncode, 0, result.stderr)
            self.assertEqual(preview(), line + ligatures)
            self.assertTrue(all(node.get("direction") == "rtl" for node in xml.parse(svg).findall("{*}text")
                                if node.text and node.text[0] > "\u0600"))
            data = pdf.read_bytes()
            self.assertIn(b"/F124 ", data)
            self.assertEqual(data.count(b"/ReversedChars BMC"), 10)

            for axis in ("end + horizon", "start + bottom", "right"):
                label = ('#set page(width:184pt,height:128pt,margin:8pt)\n#set text(lang:"ar")\n'
                         'مثال\n#align(' + axis + ',rect(inset:12pt)[ركن])')
                result = render(label)
                self.assertEqual(result.returncode, 0, result.stderr)
                self.assertEqual(preview(), "مثالركن")
                data = pdf.read_bytes()
                self.assertEqual(data.count(b"/ReversedChars BMC"), 2)
                try:
                    import fitz
                except ImportError:
                    continue
                typst = shutil.which(os.environ.get("TYPRST_TYPST") or "typst")
                if typst:
                    ref = root / "label.pdf"
                    subprocess.run([typst, "compile", "--no-pdf-tags", src, ref], env=env,
                                   check=True, capture_output=True, timeout=15)
                    with fitz.open(ref) as want, fitz.open(pdf) as got:
                        self.assertEqual(len(got), len(want))
                        self.assertTrue(got[0].get_pixmap(dpi=144).samples == want[0].get_pixmap(dpi=144).samples)

            for text, options in [
                *((body, {}) for body in ("هذا 42", "هذا عربي abc", "abc عربي", "عربي\nEnglish", "بـاب",
                                          "مَرْحَبًا", "عربي\u200f", "ل\u200dا", "عدد ١٢٣", "هذا *عربي*",
                                          "هذا\nعربي", "عربي#sym.dot", "#text[عربي]", "= عربي", "- عربي",
                                          "#set text(dir:rtl)\n*هذا*", "#set text(dir:rtl)\nHello",
                                          "#set text(fallback:false)\nعربي",
                                          '#set text(lang:"ar")\n#align(end,rect()[ركن2])',
                                          '#set text(lang:"ar")\n#align(start,rect()[رُكْن])',
                                          '#set text(lang:"ar")\n#align(end,rect()[   ])',
                                          '#set text(lang:"ar")\n#align(center)[مثال]',
                                          '#set text(lang:"ar")\n#align(end,rect()[مرحبا *هنا*])',
                                          '#set text(lang:"ar")\n#align(end,rect(width:27pt)[مثال عربي])',
                                          '#set text(lang:"ar")\nEnglish', '#set text(font:"DejaVu Sans Mono")\nعربي',
                                          '#set text(font:"Inria Serif",fallback:false)\nGood day.',
                                          "#set page(width:14pt,margin:1pt)\nهذا عربي")),
                ("هذا عربي", {"TYPST_IGNORE_SYSTEM_FONTS": "false"}),
                ("هذا عربي", {"TYPST_FONT_PATHS": str(root)}),
                ("هذا عربي", {"TYPRST_FONT_PATHS": str(root)}),
            ]:
                with self.subTest(text=text, options=options):
                    result = render(text, **options)
                    self.assertEqual(result.returncode, 1, result.stderr)
                    self.assertIn(b"unsupported by native", result.stderr)
                    self.assertEqual(pdf.read_bytes(), data)

    @unittest.skipUnless(os.environ.get("TYPRST_TEST_ARABIC") == "1", "opt-in comparison of 36³ Arabic triples")
    def test_arabic_contextual_forms(self):
        import itertools

        try:
            import fitz
        except ImportError:
            self.skipTest("requires PyMuPDF")
        typst = shutil.which(os.environ.get("TYPRST_TYPST") or "typst")
        if not typst:
            self.skipTest("requires Typst")
        alphabet = "".join(chr(n) for n in (*range(0x621, 0x63b), *range(0x641, 0x64b)))
        header = "#set page(width:288pt,height:900pt,margin:5pt)\n#set text(size:6pt,dir:rtl)\n"
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            env = dict(os.environ, XDG_CACHE_HOME=str(root / "cache"), TYPST_IGNORE_SYSTEM_FONTS="true")
            for key in ("TYPST_IGNORE_EMBEDDED_FONTS", "TYPST_FONT_PATHS", "TYPRST_FONT_PATHS"):
                env.pop(key, None)
            src, ref, pdf = (root / f"forms.{ext}" for ext in ("typ", "ref.pdf", "pdf"))
            # One short document per initial letter. Each short word
            # exercises both joining transitions, including lam with alif.
            for first in alphabet:
                with self.subTest(first=first):
                    words = [first + b + c for b, c in itertools.product(alphabet, repeat=2)]
                    lines = [" ".join(words[i:i + 18]) for i in range(0, len(words), 18)]
                    src.write_text(header + "\n\n".join(lines), encoding="utf-8")
                    subprocess.run([typst, "compile", "--no-pdf-tags", src, ref], env=env, check=True, timeout=30)
                    subprocess.run([BINARY, "build", src, "--engine", "native", "-o", pdf],
                                   env=env, check=True, timeout=30, stdout=subprocess.DEVNULL)
                    with fitz.open(ref) as expected, fitz.open(pdf) as actual:
                        self.assertEqual(len(actual), len(expected))
                        for page, oracle in zip(actual, expected):
                            self.assertEqual(page.get_text(), oracle.get_text())
                            for dpi in (72, 144, 216):
                                self.assertTrue(page.get_pixmap(dpi=dpi).samples == oracle.get_pixmap(dpi=dpi).samples,
                                                f"different Arabic pixels at {dpi} dpi")

    def test_bundled_marker_fallback(self):
        import xml.etree.ElementTree as xml

        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            env = dict(os.environ, XDG_CACHE_HOME=str(root / "cache"), TYPST_IGNORE_SYSTEM_FONTS="true")
            for key in ("TYPST_IGNORE_EMBEDDED_FONTS", "TYPST_FONT_PATHS", "TYPRST_FONT_PATHS"):
                env.pop(key, None)
            src, pdf, svg = (root / f"marks.{ext}" for ext in ("typ", "pdf", "svg"))
            cmd = [BINARY, "build", src, "--engine", "native", "-o", pdf, "--svg", svg]

            def render(text, **options):
                src.write_text(text, encoding="utf-8")
                return subprocess.run(cmd, env=dict(env, **options), capture_output=True)

            table = '#table(columns:2,stroke:(x:none),align:horizon,[☒],[Closed],[☐],[Start])'
            result = render(table + "\n\nA ✓ B ⚠ C ☑ ☐ ☒")
            self.assertEqual(result.returncode, 0, result.stderr)
            data = pdf.read_bytes()
            check_pdffonts(self, pdf, 3)
            self.assertIn(b"+TyprstMathRegular-Symbols", data)
            self.assertIn(b"+DejaVuSansMono", data)
            self.assertIn(b"/F125 ", data)
            self.assertIn(b"/F126 ", data)
            outputs = ["".join(xml.parse(svg).getroot().itertext())]
            if shutil.which("pdftotext"):
                outputs.append(subprocess.check_output(["pdftotext", pdf, "-"]).decode())
            for text in outputs:
                self.assertEqual("".join(text.split()), "☒Closed☐StartA✓B⚠C☑☐☒")
            for text, options in (
                (table, {"TYPST_IGNORE_SYSTEM_FONTS": "false"}),
                (table, {"TYPST_FONT_PATHS": str(root)}),
                (table, {"TYPRST_FONT_PATHS": str(root)}),
                ('#set text(font:("Libertinus Serif","DejaVu Sans Mono"))\n☒', {}),
                ("*☑*", {}), ("☑️", {}), ("☒☐", {}),
            ):
                result = render(text, **options)
                self.assertEqual(result.returncode, 1, result.stderr)
                self.assertIn(b"unsupported by native", result.stderr)
                self.assertEqual(pdf.read_bytes(), data)

    def test_decomposed_latin(self):
        import unicodedata
        import xml.etree.ElementTree as xml

        letters = "".join(map(chr, range(192, 256))) + "ŠŽŸšž"
        pairs = [unicodedata.normalize("NFD", ch) for ch in letters]
        pairs = "".join(pair for pair in pairs if len(pair) == 2)
        self.assertEqual(len(pairs), 116)
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            env = dict(os.environ, XDG_CACHE_HOME=str(root / "cache"), TYPST_IGNORE_SYSTEM_FONTS="true")
            src, pdf, svg = (root / f"latin.{ext}" for ext in ("typ", "pdf", "svg"))
            cmd = [BINARY, "build", src, "--engine", "native", "-o", pdf, "--svg", svg]

            def render(text):
                src.write_text(text, encoding="utf-8")
                return subprocess.run(cmd, env=env, capture_output=True)

            # Use a different byte range for the last five letters. The
            # original Latin-1 glyphs in those slots must still round-trip.
            row = pairs + " ÆÐ×æð office Ω"
            rows = [mark + row + mark[::-1] for mark in ("", "*", "_", "*_")]
            source = "#set page(width:820pt,height:220pt,margin:8pt)\n" + "\n\n".join(rows)
            result = render(source)
            self.assertEqual(result.returncode, 0, result.stderr)
            outputs = ["".join(xml.parse(svg).getroot().itertext())]
            if shutil.which("pdftotext"):
                outputs.append(subprocess.check_output(["pdftotext", pdf, "-"]).decode())
            for text in outputs:
                self.assertEqual("".join(text.split()), "".join(row.split()) * 4)

            result = render('#set text(lang:"fr")\n"Façade" Façade')
            self.assertEqual(result.returncode, 0, result.stderr)
            self.assertEqual("".join(xml.parse(svg).getroot().itertext()).count("Façade"), 2)
            if shutil.which("pdftotext"):
                self.assertEqual(subprocess.check_output(["pdftotext", pdf, "-"]).decode().count("Façade"), 2)
            for text in ("#let label = [cafe\u0301]\n#label #label", 'Stra\u0308ße',
                         '#set align(center)\nCafe\u0301-cafe\u0301', 'a\u0300' * 120):
                result = render(text)
                self.assertEqual(result.returncode, 0, result.stderr)
            for text in ("é e\u0301", "e\u0301é", "a\u0301\u0308", "q\u0301",
                         "#set par(justify:true)\nCafe\u0301", "#box[e\u0301]"):
                result = render(text)
                self.assertEqual(result.returncode, 1, result.stderr)
                self.assertIn(b"unsupported by native", result.stderr)

    def test_raw_emphasis_unicode_and_math(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            env = dict(os.environ, XDG_CACHE_HOME=str(root / "cache"), TYPST_IGNORE_SYSTEM_FONTS="true")
            for key in ("TYPST_IGNORE_EMBEDDED_FONTS", "TYPST_FONT_PATHS", "TYPRST_FONT_PATHS"):
                env.pop(key, None)
            src, pdf, svg = (root / f"raw.{ext}" for ext in ("typ", "pdf", "svg"))
            text = "ɪəαβγδεθλμπσφωΔΩ→≤≥−′″"
            src.write_text(f"{text}\n\n_`{text}`_ *_`taɪpst`_* $x^2$", encoding="utf-8")
            cmd = [BINARY, "build", src, "--engine", "native", "-o", pdf, "--svg", svg]
            subprocess.run(cmd, env=env, check=True, capture_output=True)
            data = pdf.read_bytes()
            for name in (b"DejaVuSansMono-Oblique", b"DejaVuSansMono-BoldOblique",
                         b"TyprstMath-Text", b"TyprstMath-Script"):
                self.assertIn(b"+" + name, data)
            check_pdffonts(self, pdf, 5)
            self.assertEqual(svg.read_text(encoding="utf-8").count(text), 2)
            if shutil.which("pdftotext"):
                output = subprocess.check_output(["pdftotext", pdf, "-"]).decode()
                self.assertEqual(output.count(text), 2)
                self.assertIn("taɪpst", output)
            for invalid in ('#text(weight: "bold", style: "italic")[ɪ]', 'مَرْحَبًا', 'x\u0301'):
                src.write_text(invalid, encoding="utf-8")
                result = subprocess.run(cmd, env=env, capture_output=True)
                self.assertEqual(result.returncode, 1, result.stderr)
                self.assertIn(b"unsupported by native", result.stderr)
                self.assertEqual(pdf.read_bytes(), data)


class ModernTests(unittest.TestCase):
    """Only the optional positive tests require user-supplied font files."""

    def setUp(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.root = Path(tmp.name)
        self.fonts = self.root / "fonts"
        self.fonts.mkdir()
        self.src = self.root / "main.typ"
        self.pdf = self.root / "out.pdf"
        self.svg = self.root / "out.svg"
        self.env = dict(os.environ, TYPRST_FONT_PATHS=str(self.fonts), XDG_CACHE_HOME=str(self.root / "cache"),
                        TYPST_IGNORE_SYSTEM_FONTS="true", SOURCE_DATE_EPOCH="1700000000")
        for key in ("TYPST_IGNORE_EMBEDDED_FONTS", "TYPST_FONT_PATHS", "TYPRST_NEWCM_DIR"):
            self.env.pop(key, None)

    def build(self, text, status=0):
        self.src.write_text('#set text(font: "New Computer Modern")\n' + text, encoding="utf-8")
        result = subprocess.run([BINARY, "build", self.src, "--engine", "native",
                                 "-o", self.pdf, "--svg", self.svg],
                                env=self.env, capture_output=True, timeout=15)
        self.assertEqual(result.returncode, status, result.stderr.decode(errors="replace"))
        self.assertNotIn(b"blood trap", result.stderr)

    def test_absent_family_needs_the_complete_engine(self):
        self.build("Missing locally.", 1)
        from oracle import alone, assert_same_pdf

        result = subprocess.run([BINARY, "build", self.src, "--engine", "auto", "--timing", "-o", self.pdf],
                                env=alone(self.env), capture_output=True, timeout=20, check=True)
        self.assertIn(b"engine=blood", result.stderr)
        self.assertIn(b"NewCM10-Regular", self.pdf.read_bytes())
        typst = shutil.which(os.environ.get("TYPRST_TYPST", "typst"))
        if typst:
            reference = subprocess.run([typst, "compile", self.src, "-"], env=self.env, capture_output=True, timeout=20, check=True)
            assert_same_pdf(self, self.pdf.read_bytes(), reference.stdout)

    @unittest.skipUnless(REGULAR.is_file() and os.environ.get("TYPRST_TEST_NEWCM_DIR"),
                         "requires DejaVu Sans and TYPRST_TEST_NEWCM_DIR")
    def test_newcm_replay_with_warm_catalog(self):
        self.env["TYPRST_NEWCM_DIR"] = os.environ["TYPRST_TEST_NEWCM_DIR"]
        shutil.copyfile(REGULAR, self.fonts / REGULAR.name)
        body = '#outline()\n#pagebreak()\n= Chapter\n#text(font:"DejaVu Sans")[Other] *Bold*'
        self.build(body)
        cold = self.pdf.read_bytes()
        self.assertIn(b"+NewCM10-Regular", cold)
        self.assertIn(b"+NewCM10-Bold", cold)
        self.assertIn(b"+DejaVuSans", cold)
        self.build(body)
        self.assertEqual(self.pdf.read_bytes(), cold)

    @unittest.skipUnless(os.environ.get("TYPRST_TEST_NEWCM_DIR"), "set TYPRST_TEST_NEWCM_DIR for NewCM10")
    def test_newcm_directory_is_not_a_general_font_path(self):
        base = Path(os.environ["TYPRST_TEST_NEWCM_DIR"])
        self.env.pop("TYPRST_FONT_PATHS")
        self.env["TYPRST_NEWCM_DIR"] = str(self.fonts)
        regular = self.fonts / "NewCM10-Regular.otf"
        shutil.copyfile(base / regular.name, regular)
        self.build('Office.\n\n#text(font:"Missing Here")[Fallback.]')
        original = self.pdf.read_bytes()
        self.assertIn(b"NewCM10-Regular", original)
        self.assertIn(b"Libertinus", original)
        # Each requested style is checked against its own expected file.
        shutil.copyfile(regular, self.fonts / "NewCM10-Bold.otf")
        self.build("*Invalid.*", 1)
        regular.write_bytes(regular.read_bytes() + b"!")
        self.build("Changed.", 1)
        self.assertEqual(self.pdf.read_bytes(), original)

    @unittest.skipUnless(os.environ.get("TYPRST_TEST_NEWCM_DIR"), "set TYPRST_TEST_NEWCM_DIR for NewCM10")
    def test_french_text_and_optimized_breaks(self):
        base = Path(os.environ["TYPRST_TEST_NEWCM_DIR"])
        for style in ("Regular", "Bold"):
            name = f"NewCM10-{style}.otf"
            shutil.copyfile(base / name, self.fonts / name)
        french = '#set text(lang: "fr")\n'
        justified = '#set par(justify: true)\n'
        self.build(french + justified + '"Étude" et *école*.')
        self.assertIn("«\u202fÉtude\u202f»", self.svg.read_text(encoding="utf-8"))
        self.assertIn(b"+NewCM10-Bold", self.pdf.read_bytes())
        self.build(french + '#set page(width: 90pt, margin: 8pt)\nLe porte-monnaie est perdu.')
        self.assertIn("porte-", self.svg.read_text(encoding="utf-8"))
        self.build(french + "π", 1)  # The Greek encoding must not alias a ligature.
        for language in ("", french):
            self.build(language + '#set page(width: 379pt, height: auto, margin: 16pt)\n'
                       '#set text(size: 8pt)\n' + justified + '#set align(center)\n'
                       '#par(hanging-indent: 4pt)[#lorem(20)]')
            self.assertGreater(self.svg.read_text(encoding="utf-8").count("<text "), 1)

    @unittest.skipUnless(os.environ.get("TYPRST_TEST_NEWCM_DIR"), "set TYPRST_TEST_NEWCM_DIR for NewCM10")
    def test_medium_weight_and_parent_title(self):
        self.env["TYPRST_NEWCM_DIR"] = os.environ["TYPRST_TEST_NEWCM_DIR"]
        body = (
            '#set page(columns:2)\n#set par(justify:true)\n'
            '#place(top+center, float:true, scope:"parent", clearance:2em)[\n'
            '  #text(size:20pt)[Field notes]\n'
            '  #v(0.5em)\n'
            '  #grid(columns:(1fr,1fr), [One], [Two])\n'
            '  #v(1em)\n'
            '  #text(weight:"medium")[A *strong* title. #lorem(100)]\n'
            ']\n#counter(page).update(1)\n#lorem(180)'
        )
        self.build(body)
        pdf = self.pdf.read_bytes()
        self.assertIn(b"NewCM10-Regular", pdf)
        self.assertIn(b"NewCM10-Bold", pdf)
        typst = shutil.which(os.environ.get("TYPRST_TYPST", "typst"))
        if typst:
            try:
                import fitz
            except ImportError:
                return
            from check_math import differences
            ref = subprocess.run([typst, "compile", self.src, "-", "-f", "pdf", "--no-pdf-tags"],
                                 env=self.env, capture_output=True, timeout=15, check=True)
            with (fitz.open(stream=ref.stdout, filetype="pdf") as expected, fitz.open(self.pdf) as actual):
                differences(expected, actual, pixels=True)

    @unittest.skipUnless(os.environ.get("TYPRST_TEST_NEWCM_DIR"), "set TYPRST_TEST_NEWCM_DIR for NewCM10")
    def test_small_caps_and_unligated_text(self):
        self.env["TYPRST_NEWCM_DIR"] = os.environ["TYPRST_TEST_NEWCM_DIR"]
        body = ('#set text(ligatures: false)\n'
                'Office staff. #smallcaps[Education] #smallcaps(all: true)[Capital] '
                '#smallcaps[Science] #text(ligatures: true)[Office]')
        self.build(body)
        svg = self.svg.read_text(encoding="utf-8")
        self.assertIn("font-variant-ligatures:none", svg)
        self.assertIn("font-variant-caps:small-caps", svg)
        self.assertIn("font-variant-caps:all-small-caps", svg)
        tags = re.findall(rb"/BaseFont /([A-Z]{6})\+NewCM10-Regular", self.pdf.read_bytes())
        self.assertEqual((len(tags), len(set(tags))), (3, 3))
        self.build('#smallcaps[Outer #smallcaps[Inner]]', 1)
        self.build('#set text(kerning: false, ligatures: false)\nOffice', 1)

    @unittest.skipUnless(os.environ.get("TYPRST_TEST_NEWCM_DIR"), "set TYPRST_TEST_NEWCM_DIR for NewCM10")
    def test_newcm_small_caps_in_blocks_and_cells(self):
        self.env["TYPRST_NEWCM_DIR"] = os.environ["TYPRST_TEST_NEWCM_DIR"]
        self.build('#set text(ligatures:false)\n#let author = "Office Affinity"\n'
                   '#align(center)[#block(text(weight:700,2.5em,[#smallcaps(author)]))]\n'
                   '#box[Profile #smallcaps[Staff]]\n'
                   '#grid(columns:2,[#smallcaps[*École*]],[#smallcaps(all:true)[FI]])')
        pdf = self.pdf.read_bytes()
        self.assertIn(b"+NewCM10-Bold", pdf)
        self.assertIn(b"+NewCM10-Regular", pdf)
        spans = re.findall(r"<text [^>]*>", self.svg.read_text(encoding="utf-8"))
        self.assertEqual(len(spans), 5)
        self.assertTrue(all("font-variant-ligatures:none" in span for span in spans))
        self.assertIn("font-variant-caps:small-caps", spans[0])
        self.assertIn("font-variant-caps:all-small-caps", spans[-1])
        self.build('#box[#smallcaps[#smallcaps[Inner]]]', 1)
        self.build('#set text(tracking:1pt)\n#block[#smallcaps[Unsupported]]', 1)

    @unittest.skipUnless(os.environ.get("TYPRST_TEST_NEWCM_DIR"), "set TYPRST_TEST_NEWCM_DIR for NewCM10")
    def test_newcm_ligatures_at_expression_boundaries(self):
        self.env["TYPRST_NEWCM_DIR"] = os.environ["TYPRST_TEST_NEWCM_DIR"]
        self.build("Tite!‘ office file IJ")
        expected = self.pdf.read_bytes()
        self.build("Tite!' " + 'of#("fi")ce f#("i")le I#("J")')
        self.assertEqual(self.pdf.read_bytes(), expected)
        self.assertIn("Tite!‘ office file IJ", self.svg.read_text(encoding="utf-8"))
        self.build('#("---")')
        expected = self.pdf.read_bytes()
        self.build('#("--")#("-")')
        self.assertEqual(self.pdf.read_bytes(), expected)

    @unittest.skipUnless(os.environ.get("TYPRST_TEST_NEWCM_DIR"), "set TYPRST_TEST_NEWCM_DIR for NewCM10")
    def test_newcm_all_styles_use_distinct_subsets(self):
        self.env["TYPRST_NEWCM_DIR"] = os.environ["TYPRST_TEST_NEWCM_DIR"]
        body = 'Plain *Bold* _Italic_ *_Both_*'
        self.build(f'#smallcaps[{body}] {body} #smallcaps(all:true)[{body}]')
        data = self.pdf.read_bytes()
        for style in (b"Regular", b"Bold", b"Italic", b"BoldItalic"):
            tags = re.findall(rb"/BaseFont /([A-Z]{6})\+NewCM10-" + style + rb" ", data)
            self.assertEqual((len(tags), len(set(tags))), (3, 3))
        self.build(f'{body} #smallcaps(all:true)[{body}] #smallcaps[{body}]')
        self.assertEqual(self.pdf.read_bytes().count(b"/Subtype /Type1 "), 12)

    @unittest.skipUnless(os.environ.get("TYPRST_TEST_NEWCM_DIR"), "set TYPRST_TEST_NEWCM_DIR for NewCM10")
    def test_newcm_style_switches_and_subsets(self):
        base = Path(os.environ["TYPRST_TEST_NEWCM_DIR"])
        self.env["TYPRST_NEWCM_DIR"] = str(self.fonts)
        for style in ("Regular", "Bold", "Italic"):
            filename = f"NewCM10-{style}.otf"
            shutil.copyfile(base / filename, self.fonts / filename)
        body = ('Plain *Bold #smallcaps(all:true)[Heading]* _Italic_ '
                '#smallcaps[Regular] *#smallcaps[Bold]*')
        self.build(body)
        data = self.pdf.read_bytes()
        for style, count in ((b"Regular", 2), (b"Bold", 3), (b"Italic", 1)):
            tags = re.findall(rb"/BaseFont /([A-Z]{6})\+NewCM10-" + style, data)
            self.assertEqual((len(tags), len(set(tags))), (count, count))
        # A fresh composition must reject edited bytes, even at the same path.
        italic = self.fonts / "NewCM10-Italic.otf"
        raw = italic.read_bytes()
        italic.write_bytes(raw[:-1] + bytes([raw[-1] ^ 1]))
        self.build(body, 1)
        self.assertEqual(self.pdf.read_bytes(), data)

    @unittest.skipUnless(os.environ.get("TYPRST_TEST_NEWCM_DIR"), "set TYPRST_TEST_NEWCM_DIR for NewCM10")
    def test_contact_links(self):
        self.env["TYPRST_NEWCM_DIR"] = os.environ["TYPRST_TEST_NEWCM_DIR"]
        prefix = '#set text(size: 10pt, ligatures: false)\n#show link: underline\n'
        self.build(prefix + '#link("tel:+1 (xxx) xxx-xxxx")[+1 (xxx) xxx-xxxx] '
                   '#link("mailto:hello@example.com")[hello\\@example.com] '
                   '#link("https://example.com/profile")[example.com/profile]')
        self.assertEqual(self.pdf.read_bytes().count(b"/Subtype /Link "), 3)
        self.assertIn('tel:+1 (xxx) xxx-xxxx', self.svg.read_text(encoding="utf-8"))
        self.build("Visit https://example.org for the docs.")
        self.assertIn(b"/Subtype /Link ", self.pdf.read_bytes())
        self.assertIn("https://example.org", self.svg.read_text(encoding="utf-8"))
        self.build(prefix + '#set page(width: 55pt, margin: 8pt)\n'
                   '#link("https://example.com")[example.com/profile]', 1)
        self.build(prefix + '#link("https://example.com")[A *mixed* label]', 1)

    @unittest.skipUnless(os.environ.get("TYPRST_TEST_NEWCM_DIR"), "set TYPRST_TEST_NEWCM_DIR for NewCM10")
    def test_newcm_length_edges(self):
        import xml.etree.ElementTree as ET

        self.env["TYPRST_NEWCM_DIR"] = os.environ["TYPRST_TEST_NEWCM_DIR"]
        prefix = ('#set page(width:248pt,height:238pt,margin:12pt)\n'
                  '#set text(size:10pt,hyphenate:true,top-edge:.7em,bottom-edge:.2em)\n'
                  '#set par(justify:true,leading:3pt,spacing:3pt)\n')
        for body, expected in (
            ('A line.\n\nMore text.', [19, 29]),
            ('#set math.equation(numbering:"(1)")\n$ a+b=c $', [19, 19]),
            ('#grid(columns:2,[Test],[More])', [19, 19]),
            ('#set page(numbering:"1")\nA page.', [19, 236.6]),
            ('#figure(table(columns:2,stroke:none,[Test],[More]),'
             'caption:[Water balance for an empty tank.])', [24, 24, 42.5]),
        ):
            with self.subTest(body=body):
                self.build(prefix + body)
                lines = ET.parse(self.svg).findall(".//{http://www.w3.org/2000/svg}text")
                self.assertEqual([float(el.get("y")) for el in lines], expected)
        for args in ('top-edge:"bounds"', 'top-edge:"x-height"', 'bottom-edge:-.25em',
                     'top-edge:0pt', 'tracking:.1em'):
            self.build(prefix + f"#text({args})[Alternate]", 1)

    @unittest.skipUnless(os.environ.get("TYPRST_TEST_NEWCM_DIR"), "set TYPRST_TEST_NEWCM_DIR for NewCM10")
    def test_semibold_tracking(self):
        self.env["TYPRST_NEWCM_DIR"] = os.environ["TYPRST_TEST_NEWCM_DIR"]
        prefix = '#set text(ligatures: false, hyphenate: false)\n'
        label = '#text(size: 10pt, weight: "semibold", tracking: 0.8pt, upper("Avatar profile"))'
        self.build(prefix + label + '\n\n#text(ligatures: true, tracking: 0.08em)[Office staff.]')
        svg = self.svg.read_text(encoding="utf-8")
        self.assertIn('font-weight="bold"', svg)
        self.assertIn('letter-spacing="0.8"', svg)
        self.assertIn("AVATAR PROFILE", svg)
        self.assertIn(b"+NewCM10-Bold", self.pdf.read_bytes())
        for args in ("tracking: -1pt", "tracking: 0.5pt, kerning: false", "spacing: 120%"):
            self.build(prefix + f"#text({args})[Bad]", 1)

    @unittest.skipUnless(os.environ.get("TYPRST_TEST_NEWCM_DIR"), "set TYPRST_TEST_NEWCM_DIR for NewCM10")
    def test_justified_links_and_nested_markers(self):
        self.env["TYPRST_NEWCM_DIR"] = os.environ["TYPRST_TEST_NEWCM_DIR"]
        prefix = ('#set page(width: 238pt, height: auto, margin: 10pt)\n'
                  '#set text(size: 10pt, ligatures: false)\n'
                  '#set par(justify: true)\n#show link: underline\n')
        link = '#link("https://example.org")[example.org]'
        self.build(prefix + '*Project* #h(1fr) ' + link + '\n\n- A list.\n  - Read ' + link + '.')
        self.assertEqual(self.pdf.read_bytes().count(b"/Subtype /Link "), 2)
        self.assertIn("‣", self.svg.read_text(encoding="utf-8"))
        self.build(prefix + '- See #link("https://example.org")[two words].', 1)
        self.build(prefix + 'Project #h(1fr) ' + 'long label ' * 12, 1)

    @unittest.skipUnless(os.environ.get("TYPRST_TEST_NEWCM_DIR"), "set TYPRST_TEST_NEWCM_DIR for NewCM10")
    def test_quote_pair_aliases_and_wrapped_labels(self):
        self.env["TYPRST_NEWCM_DIR"] = os.environ["TYPRST_TEST_NEWCM_DIR"]
        self.build('#set page(width:280pt,height:400pt,margin:14pt)\n'
                   '#set text(ligatures:false)\n#show link: set text(fill:blue)\n'
                   'A #quote[Hello there.] and #smallcaps[“Hello.”]\n\n'
                   '#set par(justify:true)\n'
                   '- Finalist in #link("https://example.org")[*SpaceBot 2023 Challenge*].\n\n'
                   '#pad(bottom:-0.3em,align(left)[A writer, '
                   '#link("https://example.org/article")[#quote("A Fine View of Speech Tasks on '
                   'Low-Power Devices")], _A Journal_, 2024.])')
        self.assertGreaterEqual(self.pdf.read_bytes().count(b"/Subtype /Link "), 3)
        self.assertIn("“Hello there.”", self.svg.read_text(encoding="utf-8"))
        typst = shutil.which(os.environ.get("TYPRST_TYPST", "typst"))
        if not typst:
            return
        try:
            import fitz
        except ImportError:
            return
        from check_math import differences
        from check_public import links_match

        ref = self.root / "ref.pdf"
        subprocess.run([typst, "compile", "--ignore-system-fonts", self.src, ref],
                       env=self.env, capture_output=True, timeout=20, check=True)
        with fitz.open(ref) as oracle, fitz.open(self.pdf) as actual:
            self.assertTrue(links_match(oracle, actual))
            self.assertGreater(differences(oracle, actual)[0], 100)
            for a, b in zip(actual, oracle):
                self.assertTrue(a.get_pixmap(dpi=144).samples == b.get_pixmap(dpi=144).samples)

    @unittest.skipUnless(os.environ.get("TYPRST_TEST_NEWCM_DIR"), "set TYPRST_TEST_NEWCM_DIR for NewCM10")
    def test_variants_ligatures_and_math(self):
        base = Path(os.environ["TYPRST_TEST_NEWCM_DIR"])
        regular = self.fonts / "NewCM10-Regular.otf"
        shutil.copyfile(base / regular.name, regular)
        self.build("Regular only.")
        original = self.pdf.read_bytes()
        self.build("Missing *bold*.", 1)
        self.build("Unknown 日本語", 1)
        self.build("Primes 10′ 11″", 1)
        self.assertEqual(self.pdf.read_bytes(), original)
        for style in ("Bold", "Italic", "BoldItalic"):
            name = f"NewCM10-{style}.otf"
            shutil.copyfile(base / name, self.fonts / name)
        word = "ff fi fl ft fh fj fk ffi ffl ffh ffj ffk IJ ij fb ffb fft"
        self.build(f"{word}\n\n*{word}*\n\n_{word}_\n\n*_{word}_*\n\n$x^2$ and $x^(y^z)$.")
        self.assertEqual(self.svg.read_text(encoding="utf-8").count(word), 4)
        data = self.pdf.read_bytes()
        for style in ("Regular", "Bold", "Italic", "BoldItalic"):
            self.assertIn(f"+NewCM10-{style}".encode(), data)
        typst = shutil.which(os.environ.get("TYPRST_TYPST", "typst"))
        if typst:
            try:
                import fitz
            except ImportError:
                fitz = None
            if fitz:
                ref = self.root / "ref.pdf"
                subprocess.run([typst, "compile", "--ignore-system-fonts", self.src, ref],
                               env=self.env, capture_output=True, timeout=20, check=True)
                with fitz.open(ref) as oracle, fitz.open(self.pdf) as actual:
                    self.assertFalse(actual.is_repaired)
                    self.assertEqual(len(actual), len(oracle))
                    for a, b in zip(actual, oracle):
                        self.assertEqual(a.get_pixmap(dpi=144).samples, b.get_pixmap(dpi=144).samples)
        regular.write_bytes(regular.read_bytes() + b"changed")
        self.build("Modified.", 1)


@unittest.skipUnless(REGULAR.is_file(), "DejaVu Sans is not installed")
class FontTests(unittest.TestCase):
    def setUp(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.work = Path(tmp.name)
        self.fonts = self.work / "local fonts"
        self.fonts.mkdir()
        self.cache = self.work / "cache"
        self.env = dict(os.environ, XDG_CACHE_HOME=str(self.cache),
                        TYPST_IGNORE_SYSTEM_FONTS="true",
                        TYPRST_FONT_PATHS=str(self.fonts))
        self.env.pop("TYPST_IGNORE_EMBEDDED_FONTS", None)
        self.env.pop("TYPST_FONT_PATHS", None)
        self.src = self.work / "document.typ"
        self.pdf = self.work / "result.pdf"
        self.write(SAMPLE)

    def write(self, text):
        self.src.write_text(f'#set text(font: "DejaVu Sans")\n{text}\n', encoding="utf-8")

    def run_cli(self, *args, status=0):
        result = subprocess.run([BINARY, *args], env=self.env, capture_output=True, timeout=10)
        self.assertEqual(result.returncode, status, result.stderr.decode(errors="replace"))
        self.assertNotIn(b"blood trap", result.stderr)
        return result

    def compile(self, status=0):
        return self.run_cli("build", self.src, "--engine", "native", "-o", self.pdf, status=status)

    def test_justified_custom_fonts(self):
        shutil.copyfile(REGULAR, self.fonts / "regular.ttf")
        header = '#set page(width: 171pt, height: auto, margin: 10pt)\n#set par(justify: true)\n'
        self.write(header + "Office affairs differ officially: sufficient, affirming and efficient.")
        self.compile()
        self.assertIn(b" 0 Td (\xad) Tj", self.pdf.read_bytes())
        # A hard hyphen mixed with discretionary ones needs independent
        # PDF placement for a font with fractional thousandths of an em.
        self.write(header + "A speaker can manage an AVATAR in a high-quality user-interface.")
        self.compile(status=1)
        self.write(header + '#set text(lang: "fr")\nUn texte avec une police non vérifiée.')
        self.compile(status=1)

    def test_embedded_subset_and_pdf_text(self):
        shutil.copyfile(REGULAR, self.fonts / "regular.TTF")
        self.compile()
        pdf = self.pdf.read_bytes()
        self.assertRegex(pdf, rb"/BaseFont /[A-Z]{6}\+DejaVuSans\b")
        self.assertIn(b")] TJ", pdf)
        check_pdffonts(self, self.pdf, 1)
        embedded, = programs(pdf)
        self.assertLess(len(embedded), REGULAR.stat().st_size)
        self.assertEqual(checksum(embedded), 0xB1B0AFBA)
        count, = struct.unpack_from(">H", embedded, 4)
        for n in range(count):
            tag, expected, offset, size = struct.unpack_from(">4sIII", embedded, 12 + 16 * n)
            self.assertEqual(offset % 4, 0)
            self.assertLessEqual(offset + size, len(embedded))
            data = embedded[offset:offset + size]
            if tag == b"head":
                data = data[:8] + bytes(4) + data[12:]
            self.assertEqual(checksum(data), expected, tag)
        if TTFont:
            with TTFont(REGULAR) as original, TTFont(io.BytesIO(embedded)) as subset:
                for cp in subset.getBestCmap():
                    self.assertEqual(outlines(original, cp), outlines(subset, cp), hex(cp))
        if shutil.which("pdftotext"):
            actual = subprocess.check_output(["pdftotext", self.pdf, "-"]).decode()
            self.assertEqual(" ".join(actual.split()), SAMPLE)

    @unittest.skipUnless(TTFont, "requires fontTools")
    def test_ligatures_respect_lookup_order(self):
        from fontTools.feaLib.builder import addOpenTypeFeaturesFromString

        # DejaVu Serif applies ff in a lookup before its direct ffi rule.
        # Recreate that order independently of the installed font version.
        for chained in (False, True):
            with TTFont(REGULAR, recalcTimestamp=False) as font:
                names = font.getBestCmap()
                if not {0xfb00, 0xfb03} <= names.keys():
                    self.skipTest("sample font lacks the ff and ffi glyphs")
                if "GSUB" in font:
                    del font["GSUB"]
                ff, ffi = names[0xfb00], names[0xfb03]
                first = ff if chained else "f f"
                addOpenTypeFeaturesFromString(font, f"""
                    languagesystem latn dflt;
                    feature liga {{
                        lookup Early {{ sub f f by {ff}; }} Early;
                        lookup Later {{ sub {first} i by {ffi}; }} Later;
                    }} liga;
                """)
                font.save(self.fonts / "face.ttf")
            self.write("ffi")
            self.compile()
            expected = b"(\x08) Tj" if chained else b"(\x01i) Tj"
            self.assertTrue(expected in self.pdf.read_bytes(), expected)

        # A lone triple rule cannot be repaired by rewriting only the
        # last glyph of an earlier span.
        with TTFont(REGULAR, recalcTimestamp=False) as font:
            if "GSUB" in font:
                del font["GSUB"]
            addOpenTypeFeaturesFromString(font, f"""
                languagesystem latn dflt;
                feature liga {{ sub f f i by {ffi}; }} liga;
            """)
            font.save(self.fonts / "face.ttf")
        self.write("ffi")
        self.compile()
        self.assertIn(b"(\x08) Tj", self.pdf.read_bytes())
        self.write('ff#("i")')
        self.compile(status=1)

    def spacing_font(self, left, right, gpos=False):
        with TTFont(REGULAR, recalcTimestamp=False) as font:
            if "kern" not in font:
                self.skipTest("sample face lacks a legacy kern table")
            if "GPOS" in font:
                del font["GPOS"]
            pairs = font["kern"].kernTables[0].kernTable
            pairs[("A", "space")] = left
            pairs[("space", "A")] = right
            if gpos:
                from fontTools.feaLib.builder import addOpenTypeFeaturesFromString
                addOpenTypeFeaturesFromString(font, f"""
                    languagesystem latn dflt;
                    feature kern {{
                        pos A space {left};
                        pos space A {right};
                    }} kern;
                """)
            font.save(self.fonts / "spacing.ttf")
            return font["hmtx"]["A"][0], font["hmtx"]["space"][0], 10 / font["head"].unitsPerEm

    @unittest.skipUnless(TTFont, "requires fontTools")
    def test_each_edge_of_a_styled_space_kerns_independently(self):
        glyph, space, unit = self.spacing_font(-200, -100)
        for body, kerning, extra in (
            ('A #text(fill: red)[A]', -200, 0),
            ('#text(fill: red)[A] A', -100, 0),
            ('#text(fill: red)[A] #text(fill: red)[A]', 0, 0),
            ('A #text(size: 10pt)[A]', -200, 0),
            ('A #h(5pt)A', -200, 5),
            ('A#h(5pt) A', -100, 5),
        ):
            with self.subTest(body=body):
                self.write('#set text(size: 10pt)\n' + body)
                self.compile()
                text = self.pdf.read_bytes().split(b"BT\n", 1)[1].split(b"ET\n", 1)[0]
                offset, = re.findall(rb"([0-9.]+) 0 Td \(A\)", text)
                self.assertAlmostEqual(float(offset), (glyph + space + kerning) * unit + extra, delta=0.002)

    @unittest.skipUnless(TTFont, "requires fontTools")
    def test_trimmed_space_retains_the_left_glyph_advance(self):
        for gpos, retained in ((True, -201), (False, -101)):
            glyph, _, unit = self.spacing_font(-201, -100, gpos)
            for body in ("A A", "A #text(fill: red)[A]"):
                with self.subTest(body=body, gpos=gpos):
                    self.src.write_text(
                        '#set page(width: 30pt, height: 80pt, margin: 10pt)\n'
                        '#set text(font: "DejaVu Sans", size: 10pt)\n'
                        f'#align(right)[{body}]\n', encoding="utf-8",
                    )
                    self.compile()
                    text = self.pdf.read_bytes().split(b"BT\n", 1)[1].split(b"ET\n", 1)[0]
                    x, y = re.findall(rb"1 0 0 1 ([0-9.]+) [0-9.]+ (?:Tm|cm)", text)
                    self.assertAlmostEqual(float(x), 20 - (glyph + retained) * unit, delta=0.001)
                    self.assertAlmostEqual(float(y), 20 - glyph * unit, delta=0.001)

    @unittest.skipUnless(TTFont, "requires fontTools")
    def test_spacing_kerning_and_wrapping(self):
        # The trimmed space retains only the left adjustment when
        # testing a candidate break.
        glyph, space, unit = self.spacing_font(-100, -100)
        width = (3 * glyph + 2 * space - 450) * unit
        self.src.write_text(
            f'#set page(width: {width}pt, height: 100pt, margin: 0pt)\n'
            '#set text(font: "DejaVu Sans", size: 10pt)\nA A A A A A A A A\n',
            encoding="utf-8",
        )
        self.compile()
        text = self.pdf.read_bytes().split(b"BT\n", 1)[1].split(b"ET\n", 1)[0]
        rows = [line for line in text.splitlines() if b"(A)" in line]
        self.assertEqual([line.count(b"(A)") for line in rows], [3, 3, 2, 1])
        self.assertEqual([line.count(b"( )") for line in rows], [2, 2, 1, 0])

    @unittest.skipUnless(TTFont, "requires fontTools")
    def test_inline_math_keeps_the_preceding_space_pair(self):
        glyph, space, unit = self.spacing_font(-200, -100, gpos=True)
        self.write('#set text(size: 10pt)\nA $x$ A')
        self.compile()
        text = self.pdf.read_bytes().split(b"BT\n", 1)[1].split(b"ET\n", 1)[0]
        # Consecutive runs on one baseline may use a relative Td.
        origins = re.findall(rb"(-?[0-9.]+) -?[0-9.]+ (Tm|Td)", text)
        self.assertGreaterEqual(len(origins), 2, text)
        (text_x, first), (math_x, second) = origins[:2]
        self.assertEqual(first, b"Tm", text)
        offset = float(math_x) - (float(text_x) if second == b"Tm" else 0.0)
        self.assertAlmostEqual(offset, (glyph + space - 200) * unit, delta=0.002)

    def test_external_prefix_space_and_late_wrap(self):
        import xml.etree.ElementTree as xml

        # The 2048-unit space rounds to 318 in PDF. Retain it with the
        # following word unless that word moves to the next line.
        shutil.copyfile(REGULAR, self.fonts / "regular.ttf")
        svg = self.work / "result.svg"
        for width, suffix, attached in ((200, "B", True), (26, "B", False),
                                        (31, "B#text(fill:blue)[D]", False)):
            with self.subTest(width=width):
                self.write(f'#set text(size:10pt)\n#set page(width:{width}pt,height:80pt,margin:5pt)\n'
                           '#text(fill:red)[A] ' + suffix)
                self.run_cli("build", self.src, "--engine", "native", "--svg", svg, "-o", self.pdf)
                a, b, *_ = xml.parse(svg).findall(".//{*}text")
                self.assertEqual(b.text, " B" if attached else "B")
                self.assertEqual(b.get("y") == a.get("y"), attached)
                self.assertEqual(b"( B) Tj" in self.pdf.read_bytes(), attached)
                if not attached:
                    self.assertEqual(b.get("x"), a.get("x"))

    def test_optimized_prefix_space_and_reused_breaks(self):
        import xml.etree.ElementTree as xml

        shutil.copyfile(REGULAR, self.fonts / "regular.ttf")
        svg = self.work / "result.svg"
        for justify in ('justify:true', 'linebreaks:"optimized"'):
            for width, attached in ((200, True), (24, False)):
                with self.subTest(par=justify, width=width):
                    self.write(f'#set text(size:10pt)\n#set par({justify})\n'
                               f'#set page(width:{width}pt,height:auto,margin:5pt)\n'
                               '#text(fill:red)[A] B\n\nA B C\n\n#text(fill:blue)[D] E')
                    self.run_cli("build", self.src, "--engine", "native", "--svg", svg, "-o", self.pdf)
                    nodes = xml.parse(svg).findall(".//{*}text")
                    for left, right, word in [(nodes[0], nodes[1], "B"), (nodes[-2], nodes[-1], "E")]:
                        self.assertEqual(right.text, (" " if attached else "") + word)
                        self.assertEqual(left.get("y") == right.get("y"), attached)
                        self.assertEqual(f"( {word}) Tj".encode() in self.pdf.read_bytes(), attached)
                        if not attached:
                            self.assertEqual(left.get("x"), right.get("x"))

    def test_installed_ligatures_at_expression_boundaries(self):
        shutil.copyfile(REGULAR, self.fonts / "regular.ttf")
        prefix = '#set page(width:95pt,margin:5pt)\n'
        self.write(prefix + "A file office offload fluff office file")
        self.compile()
        expected = self.pdf.read_bytes()
        self.write(prefix + 'A f#("i")le of#("fi")ce off#("l")oad f#("l")uff of#("f")ice f#text[i]le')
        self.compile()
        self.assertEqual(self.pdf.read_bytes(), expected)

    def test_explicit_breaks_in_installed_latin_faces(self):
        import xml.etree.ElementTree as xml

        shutil.copyfile(REGULAR, self.fonts / "regular.ttf")
        for text in ("AA AA-BB", "AA AA/BB"):
            for body in (text, f'#str("{text}")'):
                self.write('#set text(size:10pt)\n#set page(width:47pt, margin:5pt)\n' + body)
                preview = self.work / "breaks.svg"
                self.run_cli("build", self.src, "--engine", "native", "-o", self.pdf, "--svg", preview)
                lines = [node.text for node in xml.parse(preview).iter()
                         if node.tag.endswith("text") and node.text]
                self.assertEqual(lines, [text[:-2], "BB"])

    @unittest.skipUnless(BOLD.is_file(), "DejaVu Sans Bold is not installed")
    def test_external_emphasis_preserves_wrapped_runs(self):
        shutil.copyfile(REGULAR, self.fonts / "regular.ttf")
        shutil.copyfile(BOLD, self.fonts / "bold.ttf")
        body = ("*Bold* _Slant_ plain words *AVATAR* _Way_ *Shape* To *WA* _A_ "
                "_B_ and *office* before _fi_ *end*.")
        prefix = '#set page(width:135pt, margin:5pt)\n'
        self.write(prefix + body)
        self.compile()
        expected = self.pdf.read_bytes()

        def wrapper(marker):
            name = "strong" if marker[1] == "*" else "emph"
            return f"#{name}[{marker[2]}]"

        self.write(prefix + re.sub(r"([*_])([^*_]+)\1", wrapper, body))
        self.compile()
        self.assertEqual(self.pdf.read_bytes(), expected)

    def test_multiple_styles_share_a_single_available_face(self):
        shutil.copyfile(REGULAR, self.fonts / "regular.ttf")
        self.write('Regular *bold* _italic_ #text(weight: "bold", style: "italic")[both]')
        self.compile()
        self.assertEqual(len(programs(self.pdf.read_bytes())), 1)
        check_pdffonts(self, self.pdf, 1)
        if shutil.which("pdftotext"):
            actual = subprocess.check_output(["pdftotext", self.pdf, "-"]).decode()
            self.assertEqual(" ".join(actual.split()), "Regular bold italic both")

    @unittest.skipUnless(BOLD.is_file(), "requires DejaVu Sans Bold")
    def test_only_selected_variants_must_permit_embedding(self):
        shutil.copyfile(REGULAR, self.fonts / "regular.ttf")
        data = bytearray(BOLD.read_bytes())
        count, = struct.unpack_from(">H", data, 4)
        tables = struct.iter_unpack(">4sIII", data[12:12 + 16 * count])
        os2 = next(start for tag, _, start, _ in tables if tag == b"OS/2")
        struct.pack_into(">H", data, os2 + 8, 2)
        (self.fonts / "bold.ttf").write_bytes(data)
        self.compile()
        old = self.pdf.read_bytes()
        self.assertNotIn(b"DejaVuSans-Bold", old)
        for text in ('*bold*', '#strong[bold]', '= Heading', '#text(weight:"bold")[bold]'):
            with self.subTest(text=text):
                self.write(text)
                self.compile(status=1)
                self.assertEqual(self.pdf.read_bytes(), old)

    @unittest.skipUnless(BOLD.is_file() and SERIF.is_file(), "requires DejaVu Sans Bold and Serif")
    def test_delayed_style_after_another_family(self):
        for path in (REGULAR, BOLD, SERIF):
            shutil.copyfile(path, self.fonts / path.name)
        self.write('First #text(font: "DejaVu Serif")[second] *late bold* '
                   '#emph[italic] #strong[bold] #text(font: "DEJAVU SANS")[first again]')
        self.compile()
        cold = self.pdf.read_bytes()
        self.compile()
        self.assertEqual(cold, self.pdf.read_bytes())
        self.assertCountEqual(re.findall(rb"/BaseFont /[A-Z]{6}\+(\S+)", cold),
                              [b"DejaVuSans", b"DejaVuSans-Bold", b"DejaVuSerif"])

    def test_index_tracks_updates_and_recovers_from_corruption(self):
        path = self.fonts / "replacement.ttf"
        path.write_bytes(b"not a font")
        self.assertNotIn(b"DejaVu Sans\t", self.run_cli("fonts", "-v").stdout)
        # Replace contents in place, preserving the directory entry.
        shutil.copyfile(REGULAR, path)
        rows = self.run_cli("fonts", "-v").stdout
        self.assertIn(b"DejaVu Sans\t", rows)
        cache, = (self.cache / "typrst").glob("blood-fonts-v*.bin")
        cache.write_bytes(cache.read_bytes()[:27])
        self.assertEqual(self.run_cli("fonts", "-v").stdout, rows)
        path.unlink()
        self.assertNotIn(b"DejaVu Sans\t", self.run_cli("fonts", "-v").stdout)

    @unittest.skipUnless(SERIF.is_file(), "DejaVu Serif is not installed")
    def test_index_tracks_intermediate_symlink_changes(self):
        for directory in (False, True):
            with self.subTest(directory=directory):
                try:
                    first, second = REGULAR.resolve(), SERIF.resolve()
                    if directory:
                        for name, font in (("first", first), ("second", second)):
                            folder = self.work / name
                            folder.mkdir()
                            (folder / "test.ttf").symlink_to(font)
                        first, second = self.work / "first", self.work / "second"
                    via = self.work / f"outside-{directory}"
                    via.symlink_to(first, target_is_directory=directory)
                    link = self.fonts / ("nested" if directory else "linked.ttf")
                    link.symlink_to(via, target_is_directory=directory)
                except (NotImplementedError, OSError):
                    self.skipTest("creation of symbolic links unavailable")
                self.assertIn(b"DejaVu Sans\t", self.run_cli("fonts", "-v").stdout)
                other = self.work / "replacement"
                other.symlink_to(second, target_is_directory=directory)
                other.replace(via)
                listed = self.run_cli("fonts", "-v").stdout
                self.assertIn(b"DejaVu Serif\t", listed)
                self.assertNotIn(b"DejaVu Sans\t", listed)
                self.assertEqual(self.run_cli("fonts", "-v").stdout, listed)
                link.unlink()

    def test_symlinks_are_followed_without_loops(self):
        try:
            (self.fonts / "loop").symlink_to(self.fonts, target_is_directory=True)
            (self.fonts / "font.ttf").symlink_to(REGULAR.resolve())
        except (NotImplementedError, OSError):
            self.skipTest("creation of symbolic links unavailable")
        self.assertEqual(self.run_cli("fonts", "-v").stdout.count(b"DejaVu Sans\t"), 1)
        self.compile()

    @unittest.skipUnless(TTFont and BOLD.is_file(), "requires fontTools and DejaVu Sans Bold")
    def test_collection_preserves_face_selection(self):
        with TTFont(BOLD, recalcTimestamp=False) as bold, TTFont(REGULAR, recalcTimestamp=False) as regular:
            collection = TTCollection()
            collection.fonts = [bold, regular]
            collection.save(self.fonts / "faces.ttc")
        self.write("ordinary *bold*")
        self.compile()
        names = set()
        for program in programs(self.pdf.read_bytes()):
            self.assertEqual(checksum(program), 0xB1B0AFBA)
            with TTFont(io.BytesIO(program)) as face:
                names.add(face["name"].getDebugName(6))
        self.assertEqual(names, {"DejaVuSans", "DejaVuSans-Bold"})

    @unittest.skipUnless(TTFont, "requires fontTools")
    def test_embedding_restrictions(self):
        path = self.fonts / "permitted.ttf"
        with TTFont(REGULAR, recalcTimestamp=False) as face:
            face["OS/2"].fsType = 0x100  # no subsetting
            face.save(path)
            self.compile()
            self.assertEqual(programs(self.pdf.read_bytes()), [path.read_bytes()])
            for restriction in (0x2, 0x200):  # restricted or bitmap-only
                face["OS/2"].fsType = restriction
                face.save(path)
                self.pdf.write_bytes(b"existing")
                self.compile(status=1)
                self.assertEqual(self.pdf.read_bytes(), b"existing")


NIMBUS = Path(os.environ.get("TYPRST_TEST_OTF", "/usr/share/fonts/opentype/urw-base35/NimbusRoman-Regular.otf"))


@unittest.skipUnless(NIMBUS.is_file(), "Nimbus Roman Regular OTF is not installed")
class OpenTypeTests(unittest.TestCase):
    def setUp(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        root = Path(tmp.name)
        fonts = root / "fonts"
        fonts.mkdir()
        self.env = dict(os.environ, XDG_CACHE_HOME=str(root / "cache"),
                        TYPST_IGNORE_SYSTEM_FONTS="true", TYPRST_FONT_PATHS=str(fonts))
        self.env.pop("TYPST_IGNORE_EMBEDDED_FONTS", None)
        self.env.pop("TYPST_FONT_PATHS", None)
        self.src = root / "document.typ"
        self.src.write_text(f'#set text(font: "Nimbus Roman")\n{SAMPLE}\n', encoding="utf-8")
        self.pdf = root / "result.pdf"
        self.path = fonts / "test.otf"
        self.data = bytearray(NIMBUS.read_bytes())
        n, = struct.unpack_from(">H", self.data, 4)
        tables = [struct.unpack_from(">4sIII", self.data, 12 + 16 * i) for i in range(n)]
        self.cff, self.length = next((pos, size) for tag, _, pos, size in tables if tag == b"CFF ")
        self.flags = next(pos + 8 for tag, _, pos, _ in tables if tag == b"OS/2")

    def render(self, status=0):
        self.path.write_bytes(self.data)
        result = subprocess.run([BINARY, "build", self.src, "--engine", "native", "-o", self.pdf],
                                env=self.env, capture_output=True)
        self.assertEqual(result.returncode, status, result.stderr.decode(errors="replace"))
        self.assertNotIn(b"blood trap", result.stderr)
        if not status:
            data = self.pdf.read_bytes()
            stream = re.search(rb"/Length (\d+) /Subtype /Type1C >>\nstream\n", data)
            self.assertIsNotNone(stream)
            return data[stream.end():stream.end() + int(stream[1])]

    def test_cff_subset_keeps_mapped_programs(self):
        program = self.render()
        data = self.pdf.read_bytes()
        self.assertLess(len(program), self.length)
        self.assertRegex(data, rb"/BaseFont /[A-Z]{6}\+NimbusRoman-Regular\b")
        check_pdffonts(self, self.pdf, 1)
        if TTFont:
            names = re.search(rb"/Differences \[([^]]+)\]", data)[1]
            names = re.findall(rb"/([^ ]+)", names)
            self.assertGreater(len(names), 100)
            cff = CFFFontSet()
            cff.decompile(io.BytesIO(program), None)
            actual = cff.topDictIndex[0]
            with TTFont(NIMBUS) as original:
                expected = original["CFF "].cff.topDictIndex[0]
                self.assertEqual(expected.charset, actual.charset)
                for name in names:
                    left, right = RecordingPen(), RecordingPen()
                    old = expected.CharStrings[name.decode()]
                    new = actual.CharStrings[name.decode()]
                    old.draw(left)
                    new.draw(right)
                    self.assertEqual((left.value, old.width), (right.value, new.width), name)
        if shutil.which("pdftotext"):
            actual = subprocess.check_output(["pdftotext", self.pdf, "-"]).decode()
            self.assertEqual(" ".join(actual.split()), SAMPLE)

    def test_cff_restrictions_and_invalid_header(self):
        struct.pack_into(">H", self.data, self.flags, 0x100)
        self.assertEqual(self.render(), self.data[self.cff:self.cff + self.length])
        self.pdf.write_bytes(b"existing")
        for mode in (0x2, 0x200):
            struct.pack_into(">H", self.data, self.flags, mode)
            self.render(status=1)
        struct.pack_into(">H", self.data, self.flags, 0)
        self.data[self.cff + 3] = 0
        self.render(status=1)
        self.assertEqual(self.pdf.read_bytes(), b"existing")


EMOJI_FONT = Path(os.environ.get("TYPRST_TEST_EMOJI_FONT", "/usr/share/fonts/truetype/noto/NotoColorEmoji.ttf"))


@unittest.skipUnless(EMOJI_FONT.is_file(), "needs Noto Color Emoji 2.051")
class EmojiTests(unittest.TestCase):
    def setUp(self):
        import hashlib

        digest = hashlib.sha256(EMOJI_FONT.read_bytes()).hexdigest()
        self.upstream = digest == "72a635cb3d2f3524c51620cdde406b217204e8a6a06c6a096ff8ed4b5fd6e27b"
        if not self.upstream and digest != "dac5c27651082d6c53dab5081f50d2022ddf6877d730fa919cf6a4fc2af22de0":
            self.skipTest("requires Noto Color Emoji 2.051")
        temp = tempfile.TemporaryDirectory()
        self.addCleanup(temp.cleanup)
        root = Path(temp.name)
        fonts = root / "fonts"
        fonts.mkdir()
        self.font = fonts / "NotoColorEmoji.ttf"
        shutil.copyfile(EMOJI_FONT, self.font)
        self.env = dict(os.environ, XDG_CACHE_HOME=str(root / "cache"), TYPST_IGNORE_SYSTEM_FONTS="true",
                        TYPST_FONT_PATHS=str(fonts))
        for key in ("TYPRST_FONT_PATHS", "TYPST_IGNORE_EMBEDDED_FONTS"):
            self.env.pop(key, None)
        self.src, self.pdf, self.svg = (root / f"emoji.{ext}" for ext in ("typ", "pdf", "svg"))
        self.command = [BINARY, "build", self.src, "--engine", "native", "-o", self.pdf, "--svg", self.svg]

    def render(self, body, valid=True):
        self.src.write_text('#set page(width:200pt,height:160pt,margin:12pt)\n' + body, encoding="utf-8")
        if not valid:
            self.pdf.write_bytes(b"prior PDF")
            self.svg.write_bytes(b"prior SVG")
        result = subprocess.run(self.command, env=self.env, capture_output=True, timeout=20)
        self.assertEqual(result.returncode, 0 if valid else 1, result.stderr)
        self.assertNotIn(b"blood trap", result.stderr)
        if not valid:
            self.assertEqual(self.pdf.read_bytes(), b"prior PDF")
            self.assertEqual(self.svg.read_bytes(), b"prior SVG")

    def test_named_fallback_and_repeated_transparent_glyphs(self):
        import xml.etree.ElementTree as ET

        self.render('#import emoji: face as f, apple\n#let amazed(x) = box[✨ #x ✨]\n'
                    'You are #amazed[brilliant]!\n\n#f.grin #apple.red #emoji.face.halo\n'
                    '- #("🍎" + "😋")\n- 🍌😋\n- 🥦😋')
        data = self.pdf.read_bytes()
        self.assertEqual(data.count(b"/Subtype /Type3 "), 1)
        self.assertEqual(data.count(b"/SMask "), 7)
        self.assertEqual(data.count(b"/Subtype /Image "), 14)
        self.assertIn(b"<2728>", data)
        self.assertIn(b"<d83dde00>", data)
        svg = ET.parse(self.svg).getroot()
        glyphs = "".join(el.text or "" for el in svg.iter() if el.get("font-family") == "Noto Color Emoji")
        self.assertEqual(glyphs, "✨✨😀🍎😇🍎😋🍌😋🥦😋")
        self.compare_reference()

    def test_unicode_escapes_and_emoji_in_page_layers(self):
        import xml.etree.ElementTree as ET

        self.render('#set page(foreground:text(24pt)[🤓], background:[🍌])\n'
                    'Price \\$1.50! \\u{1f600}\n#pagebreak()\nMore 🍌')
        data = self.pdf.read_bytes()
        self.assertEqual(data.count(b"/Subtype /Type3 "), 1)
        self.assertEqual(data.count(b"/SMask "), 3)
        marks = [el.text for el in ET.parse(self.svg).iter()
                 if el.get("font-family") == "Noto Color Emoji"]
        self.assertEqual(marks, ["🍌", "😀", "🤓", "🍌", "🍌", "🤓"])
        self.compare_reference()
        self.render("#set page(foreground:[🏝️️])\nBody", False)

    def test_unicode_bindings_with_emoji_values(self):
        self.render('#let _schön = "😊"\n#let 始料不及 = "😱"\n#let π = calc.pi\n'
                    '#if -π < 0 { _schön } else { 始料不及 }')
        self.assertIn("😊", self.svg.read_text(encoding="utf-8"))
        self.assertNotIn("😱", self.svg.read_text(encoding="utf-8"))
        self.compare_reference()

    def test_table_emoji_selectors_survive_extraction(self):
        import xml.etree.ElementTree as ET

        self.render('🏝\n\n#table(columns:2, align:center, [🚗], [Trip], '
                    '[🌴🚗], text(1.62em)[🏝️🌅🌊])\n\n🚗')
        marks = "".join(el.text or "" for el in ET.parse(self.svg).iter()
                        if el.get("font-family") == "Noto Color Emoji")
        self.assertEqual(marks, "🏝🚗🌴🚗🏝️🌅🌊🚗")
        self.assertIn(b"<d83cdfddfe0f>", self.pdf.read_bytes())
        self.assertIn(b"<d83cdfdd>", self.pdf.read_bytes())
        self.compare_reference()
        self.render("#table([🏝︎])", False)

    def compare_reference(self):
        typst = shutil.which(os.environ.get("TYPRST_TYPST", "typst"))
        try:
            import fitz
        except ImportError:
            return
        if typst:
            ref = self.src.with_suffix(".ref.pdf")
            subprocess.run([typst, "compile", self.src, ref], env=self.env, timeout=20,
                           check=True, capture_output=True)
            with fitz.open(ref) as expected, fitz.open(self.pdf) as actual:
                self.assertFalse(actual.is_repaired)
                self.assertEqual(len(expected), len(actual))
                for p, q in zip(expected, actual):
                    for dpi in (72, 144, 216):
                        self.assertEqual(p.get_pixmap(dpi=dpi).samples, q.get_pixmap(dpi=dpi).samples)

    def test_emoji_presentation_matches_the_selected_build(self):
        self.render("✨️", self.upstream)
        if self.upstream:
            self.assertIn("✨️", self.svg.read_text(encoding="utf-8"))
            self.compare_reference()

    def test_one_glyph_per_supported_emoji_cluster(self):
        body = "🇯🇵🇫🇷 👍🏽👩🏽‍💻 👩‍👧 🏳️‍🌈"
        self.render(body + '\n\n#"Pirate flag: 🏴‍☠️".rev()')
        data = self.pdf.read_bytes()
        self.assertEqual(data.count(b"/SMask "), 7)
        svg = self.svg.read_text(encoding="utf-8")
        for s in (*body.split(), "🏴‍☠️"):
            self.assertIn(s, svg)
        for s in ("🇯🇵", "🇫🇷", "👍🏽", "👩🏽‍💻", "👩‍👧", "🏳️‍🌈", "🏴‍☠️"):
            self.assertIn(b"<" + s.encode("utf-16-be").hex().encode() + b">", data)
        self.compare_reference()

    def test_emoji_code_capacity_and_unsupported_sequences(self):
        rows = ["".join(chr(0x1f600 + row * 8 + i) for i in range(8)) for row in range(8)]
        body = " \\\n".join(rows)
        self.render(body)
        self.assertIn(b"/LastChar 255", self.pdf.read_bytes())
        for text in (body + " \\\n🥦", "😀🏻", "👩‍🥸", "😀️", "A😀B", "🇿🇿", "🇯", "🇺🇸🇫",
                     "🏃‍♂️", "👩‍⚕️", "🏴‍☠🏴‍☠️", "🏴‍", "👍🏾🏽", "👨🏽‍💻‍😀", "🏳️‍🌈️", "👩‍" * 300 + "💻",
                     '#"a‍b".clusters().len()',
                     "*😀*", '#import emoji: *\n#face', '#emoji.face.unknown'):
            with self.subTest(text=text):
                self.render(text, False)

    def test_emoji_font_identity_and_ambiguity(self):
        self.render("😀")
        second = self.font.with_name("other.ttf")
        shutil.copyfile(self.font, second)
        self.render("😀", False)
        second.unlink()
        with self.font.open("r+b") as f:
            f.seek(352)
            f.write(b"\0\2")  # OS/2 restricted-license embedding flag
        self.render("😀", False)
        self.env.pop("TYPST_FONT_PATHS")
        self.render("😀", False)

    @unittest.skipUnless(TTFont, "needs fontTools")
    def test_emoji_corrupt_bitmap_is_not_embedded(self):
        with TTFont(self.font, lazy=True) as f:
            image = f["CBDT"].strikeData[0][f.getBestCmap()[ord("✨")]].imageData
        offset = self.font.read_bytes().index(image)
        with self.font.open("r+b") as f:
            f.seek(offset + len(image) - 1)
            f.write(bytes([image[-1] ^ 1]))  # IEND CRC
        self.render("✨", False)


CJK_DIR = Path(os.environ.get("TYPRST_TEST_CJK_DIR", "/usr/share/fonts/opentype/noto"))
CJK = CJK_DIR / "NotoSansCJK-Regular.ttc"


@unittest.skipUnless(TTFont and CJK.is_file(), "needs fontTools and a Noto Sans CJK collection")
class HanFontTests(unittest.TestCase):
    def setUp(self):
        with TTFont(CJK, fontNumber=2, lazy=True) as font:
            if font["name"].getDebugName(6) != "NotoSansCJKsc-Regular" or \
                    font.reader.tables["GSUB"].checkSum != 0xA310A948:
                self.skipTest("requires Noto Sans CJK 2.004 with the SC face at index 2")
        temp = tempfile.TemporaryDirectory()
        self.addCleanup(temp.cleanup)
        path = Path(temp.name)
        fonts = path / "fonts"
        fonts.mkdir()
        self.font = fonts / CJK.name
        shutil.copyfile(CJK, self.font)
        self.src, self.pdf, self.svg = (path / f"han.{ext}" for ext in ("typ", "pdf", "svg"))
        self.command = [BINARY, "build", self.src, "--engine", "native", "-o", self.pdf, "--svg", self.svg]
        self.env = dict(os.environ, XDG_CACHE_HOME=str(path / "cache"), TYPST_IGNORE_SYSTEM_FONTS="true",
                        TYPST_FONT_PATHS=str(fonts), TYPRST_FONT_PATHS=str(fonts))
        self.env.pop("TYPST_IGNORE_EMBEDDED_FONTS", None)

    def render(self, body, valid=True):
        self.src.write_text('#set text(font:"Noto Sans CJK SC", lang:"zh")\n' + body, encoding="utf-8")
        if not valid:
            self.pdf.write_bytes(b"prior PDF")
            self.svg.write_bytes(b"prior SVG")
        result = subprocess.run(self.command, capture_output=True, env=self.env)
        self.assertEqual(result.returncode, 0 if valid else 1, result.stderr)
        if not valid:
            self.assertIn(b"unsupported by native", result.stderr)
            self.assertEqual(self.pdf.read_bytes(), b"prior PDF")
            self.assertEqual(self.svg.read_bytes(), b"prior SVG")

    def test_one_collection_shared_with_typst_can_supply_implicit_han(self):
        # No language or explicit font. The shared path supplies the same
        # fallback as Typst, leaving ASCII with the bundled Libertinus.
        text = "第4章介绍了基本的API。"
        body = "#set text(cjk-latin-spacing:auto)\n" + text + "\n\n#set text(cjk-latin-spacing:none)\n" + text
        self.src.write_text(body, encoding="utf-8")
        env = self.env.copy()
        env.pop("TYPRST_FONT_PATHS", None)
        result = subprocess.run(self.command, capture_output=True, env=env, timeout=15)
        self.assertEqual(result.returncode, 0, result.stderr)
        data = self.pdf.read_bytes()
        self.assertIn(b"NotoSansCJKjp-Regular", data)
        self.assertIn(b"LibertinusSerif", data)
        try:
            import fitz
        except ImportError:
            fitz = None
        typst = shutil.which(os.environ.get("TYPRST_TYPST") or "typst")
        if typst and fitz:
            ref = self.src.with_suffix(".ref.pdf")
            subprocess.run([typst, "compile", "--no-pdf-tags", self.src, ref], env=env,
                           capture_output=True, check=True, timeout=15)
            with fitz.open(ref) as want, fitz.open(self.pdf) as got:
                self.assertEqual(len(got), len(want))
                self.assertTrue(got[0].get_pixmap(dpi=144).samples == want[0].get_pixmap(dpi=144).samples)

        # Do not infer font ordering or silently use a native-only path.
        for options in ({"TYPRST_FONT_PATHS": str(self.font.parent)},
                        {"TYPST_IGNORE_SYSTEM_FONTS": "false"}, {"TYPST_FONT_PATHS": ""}):
            with self.subTest(options=options):
                result = subprocess.run(self.command, capture_output=True, env=dict(env, **options), timeout=15)
                self.assertEqual(result.returncode, 1)
                self.assertEqual(self.pdf.read_bytes(), data)
        for source in ('#set text(lang:"zh")\n' + text, "第4章 *API*", "第4章\nASCII", "漢字あい"):
            with self.subTest(source=source):
                self.src.write_text(source, encoding="utf-8")
                result = subprocess.run(self.command, capture_output=True, env=env, timeout=15)
                self.assertEqual(result.returncode, 1)
                self.assertEqual(self.pdf.read_bytes(), data)
        self.src.write_text(body, encoding="utf-8")
        (self.font.parent / "other.ttc").symlink_to(self.font)
        result = subprocess.run(self.command, capture_output=True, env=env, timeout=15)
        self.assertEqual(result.returncode, 1)
        self.assertEqual(self.pdf.read_bytes(), data)

    def test_regional_outlines_and_distinct_unicode_aliases(self):
        source = "中文《图书》。墫壿。"
        self.render(source)
        check_pdffonts(self, self.pdf, 1)
        data = self.pdf.read_bytes()
        self.assertIn(b"/Encoding /Identity-H", data)
        self.assertLess(len(data), 32768)
        self.assertIn(source, self.svg.read_text(encoding="utf-8"))
        if shutil.which("pdftotext"):
            self.assertEqual(subprocess.check_output(["pdftotext", self.pdf, "-"]).decode().strip(), source)
        match = re.search(rb"/Length (\d+) /Subtype /CIDFontType0C >>\nstream\n", data)
        self.assertIsNotNone(match)
        cff = CFFFontSet()
        cff.decompile(io.BytesIO(data[match.end():match.end() + int(match[1])]), None)
        subset = cff.topDictIndex[0]
        self.assertEqual(len(subset.charset), len(set(source)) + 1)
        with TTFont(self.font, fontNumber=2) as original:
            cmap = original.getBestCmap()
            programs = original["CFF "].cff.topDictIndex[0].CharStrings
            for ch in source:
                left, right = RecordingPen(), RecordingPen()
                src, dst = programs[cmap[ord(ch)]], subset.CharStrings[f"cid{ord(ch):05d}"]
                src.draw(left)
                dst.draw(right)
                self.assertEqual((src.width, left.value), (dst.width, right.value), ch)

    def test_regional_members_and_kana_pairs(self):
        for member, settings, source in (
            ("TC", 'lang:"zh",region:"TW"', "臺灣。「圖書」"),
            ("HK", 'lang:"zh",region:"HK"', "香港。中文！"),
            ("JP", 'lang:"ja"', "日本語、あて。ハッピー"),
        ):
            with self.subTest(member=member):
                self.render(f'#set text(font:"Noto Sans CJK {member}",{settings})\n' + source)
                data = self.pdf.read_bytes()
                self.assertIn(f"NotoSansCJK{member.lower()}-Regular".encode(), data)
                self.assertIn(source, self.svg.read_text(encoding="utf-8"))
                if member == "JP":
                    # The あて pair reduces the advance by 20 font units.
                    self.assertIn(b")20(", data)
        # At a wrap before an opener, the preceding middle dot still
        # gives up a quarter em on its right.
        self.render('#set page(width:44pt,height:80pt,margin:8pt)\n'
                    '#set text(10pt,font:"Noto Sans CJK JP",lang:"ja")\n'
                    '#set align(right)\n日本・「本。」東京')
        self.assertIn("日本・</text>", self.svg.read_text(encoding="utf-8"))
        for extra in ('lang:"zh"', 'lang:"ja",region:"CN"', 'lang:"ja",style:"italic"'):
            self.render(f'#set text(font:"Noto Sans CJK JP",{extra})\n日本語', valid=False)
        for body in ("カ\u3099", "連続・・・", "漢字とoffice", "漢字と#text(red)[かな]"):
            self.render('#set text(font:"Noto Sans CJK JP",lang:"ja")\n' + body, valid=False)

    def test_mixed_words_and_quarter_em_gaps(self):
        self.render("中文ABC\n\n中 文\n\n中文1\n\n文Typst字")
        data = self.pdf.read_bytes()
        self.assertIn(b"/DW 1000 /W [32 [224]", data)
        self.assertIn(b")-250(\x00A\x00B\x00C", data)
        self.assertIn(b")-250(\x001", data)
        self.assertIn(b")-250(\x00T)37(\x00y", data)
        self.assertIn(b"\x00 ", data)
        self.assertIn("中文ABC", self.svg.read_text(encoding="utf-8"))
        self.render('#set text(lang:"en")\n中文ABC', valid=False)

    def test_cjk_latin_spacing_between_paragraphs(self):
        self.render('#set text(cjk-latin-spacing:auto)\n中文ABC中文\n\n'
                    '#set text(cjk-latin-spacing:none)\n中文ABC中文\n\n'
                    '#set text(cjk-latin-spacing:auto)\n中文ABC中文')
        self.assertEqual(self.pdf.read_bytes().count(b")-250("), 4)
        self.render('#set text(font:("Libertinus Serif","Noto Sans CJK SC"))\n'
                    '#set text(cjk-latin-spacing:none)\n第4章介绍了基本的API。')
        self.assertIn("API", self.svg.read_text(encoding="utf-8"))
        for arg in ('true', '"auto"', '1em'):
            self.render(f'#set text(cjk-latin-spacing:{arg})\n中文ABC', valid=False)
        self.render('中文#text(cjk-latin-spacing:none)[ABC]', valid=False)

    def test_reshaped_kana_around_latin(self):
        self.render('#set page(width:117pt,height:80pt,margin:8pt)\n'
                    '#set text(10pt,font:"Noto Sans CJK JP",lang:"ja")\n'
                    'サーバーAからサーバーBへ。')
        data = self.pdf.read_bytes()
        # The first ー stays with A. A line break in the second バー
        # run recomputes its positions, dropping the extra gap before B.
        self.assertIn(b"\x30\xfc)-250(\x00A", data)
        self.assertIn(b"\x30\xfc\x00B", data)
        self.assertIn("バーBへ。", self.svg.read_text(encoding="utf-8"))

    def test_headings_and_default_list_markers(self):
        self.render('#set page(width:115pt,margin:8pt)\n'
                    '= 中文ABC\n\n中文\n\n== 文 Typst 字\n\n'
                    '- 中文\n- 「你好」世界\n\n' + '\n'.join(['+ 项目内容'] * 11))
        data = self.pdf.read_bytes()
        for title in ("中文ABC", "文 Typst 字"):
            self.assertIn(b"/Title (\xfe\xff" + title.encode("utf-16be") + b")", data)
        self.assertIn(b"] 8226 [", data)
        preview = self.svg.read_text(encoding="utf-8")
        for text in ("•", "10.", "11.", "「你好」世界"):
            self.assertIn(f">{text}</text>", preview)
        for body in ('- 一级\n  - 二级', '#set list(marker:"+")\n- 中文',
                     '#set heading(numbering:"i.")\n= 中文'):
            self.render(body, valid=False)

    def test_percent_breaks_and_numbered_headings(self):
        self.render('#set page(width:91pt,margin:8pt)\n#set text(10pt)\n'
                    '样本占全体30%（可测值）\n\n'
                    '#set heading(numbering:"1.1")\n= 中文\n\n== 进度\n\n'
                    '时间减少了23.5%。')
        data = self.pdf.read_bytes()
        for title in ("1 中文", "1.1 进度"):
            self.assertIn(b"/Title (\xfe\xff" + title.encode("utf-16be") + b")", data)
        preview = self.svg.read_text(encoding="utf-8")
        for text in (">样本占全体</text>", ">30%（可测值）</text>", "23.5%"):
            self.assertIn(text, preview)
        self.render('#set text(font:"Noto Sans CJK JP",lang:"ja")\n'
                    '= 1. 概要\n\n== 1.2 シミュレーション')
        for body in ("中文.英文", "A%中文", "中文15%abc", "中文2."):
            self.render(body, valid=False)

    def test_units_hyphens_and_ranges(self):
        sample = "反应时间50-100μs，粒径20µm，温度5.2℃，负载35％，节点×24。"
        self.render(sample)
        self.assertIn(sample, self.svg.read_text(encoding="utf-8"))
        if shutil.which("pdftotext"):
            text = subprocess.check_output(["pdftotext", self.pdf, "-"]).decode()
            self.assertEqual("".join(text.split()), sample)
        # A hyphen can hang at the right edge. The low byte of 中
        # happens to be the ASCII hyphen but the glyph must stay put.
        self.render('#set page(width:129pt,margin:8pt)\n#set text(10pt)\n'
                    '#set align(center)\n本本本本本本本本量子-古典。\n\n中文中')
        svg = self.svg.read_text(encoding="utf-8")
        self.assertRegex(svg, r'x="13\.719" [^>]*>本本本本本本本本量子-</text>')
        self.assertRegex(svg, r'x="49\.5" [^>]*>中文中</text>')
        for body in ("中文×英文", "中文20μ3", "温度℃", "中文5-x", "中文µm"):
            self.render(body, valid=False)

    def test_explicit_libertinus_cjk_pair(self):
        pair = '#set text(font:("Libertinus Serif","Noto Sans CJK SC"))\n'
        self.render(pair + '文 Typst 文字，office办公效率增加了15.2%。')
        check_pdffonts(self, self.pdf, 2)
        svg = self.svg.read_text(encoding="utf-8")
        self.assertIn('font-family="Libertinus Serif, serif"', svg)
        self.assertIn('font-family="Noto Sans CJK SC"', svg)
        self.assertIn('office', svg)
        self.render(pair + '時間50-100μs。距離20µm。計算機×24。進度35％。')
        for token in ('50-100μs', '20µm', '×24'):
            self.assertIn(token, self.svg.read_text(encoding="utf-8"))
        self.render(pair + '温度15℃。', valid=False)
        self.render(pair + '= 中文 ABC\n\n- 文字\n- AV\n\n+ 文字\n+ 中文')
        data = self.pdf.read_bytes()
        self.assertIn(b"/Title (\xfe\xff" + "中文 ABC".encode("utf-16be") + b")", data)
        self.render('#set text(font:("Noto Sans CJK SC","Libertinus Serif"))\n文ABC字')
        check_pdffonts(self, self.pdf, 1)
        for names in ('"Unknown","Noto Sans CJK SC"', '"Libertinus Serif","Noto Serif CJK SC"',
                      '"Libertinus Serif","Unknown","Noto Sans CJK SC"'):
            self.render(f'#set text(font:({names}))\n中文', valid=False)

    @unittest.skipUnless(REGULAR.is_file(), "requires a sample TrueType font")
    def test_conflicting_primary_font_prevents_pair(self):
        with TTFont(REGULAR) as font:
            for name in font["name"].names:
                if name.nameID in (1, 16):
                    name.string = "Libertinus Serif".encode(name.getEncoding())
            font.save(self.font.parent / "override.ttf")
        # Repeat from the lazy cache, which initially decodes only Noto.
        for _ in range(2):
            self.render('#set text(font:("Libertinus Serif","Noto Sans CJK SC"))\n中文ABC', valid=False)

    def test_unsupported_text_and_font_programs(self):
        for source in ("中文office", "中文， ABC", "中文ë", "漢字かな", "中文$x$", '#text(region:"TW")[中文]',
                       '#text(lang:"ja")[中文]', "#set par(justify:true)\n中文"):
            self.render(source, valid=False)
        with TTFont(self.font, fontNumber=2, lazy=True) as font:
            flags = font.reader.tables["OS/2"].offset + 8
            cff = font.reader.tables["CFF "].offset
            top = font["CFF "].cff.topDictIndex[0]
            index = top.CharStrings.charStringsIndex
            glyph = font.getGlyphID(font.getBestCmap()[ord("中")])
            first = cff + index.offsetBase + index.offsets[glyph]
            select = cff + top.rawDict["FDSelect"]
            highest = max(glyph, font.getGlyphID(font.getBestCmap()[ord("文")]))
        # The final source range is beyond both selected glyphs. A sparse
        # subset must still validate its FD index and the end sentinel.
        with self.font.open("rb") as f:
            f.seek(select)
            fmt, count = struct.unpack(">BH", f.read(3))
            self.assertEqual(fmt, 3)
            last = select + 3 * count
            f.seek(last)
            self.assertGreater(struct.unpack(">H", f.read(2))[0], highest)
        for offset, value in [(flags, b"\x00\x02"), (flags, b"\x01\x00"), (flags, b"\x02\x00"),
                              (select, b"\x00"), (last + 2, b"\xff"), (last + 3, b"\xff\xfe"),
                              (first, b"\x00")]:
            with self.font.open("r+b") as f:
                f.seek(offset)
                old = f.read(len(value))
                f.seek(offset)
                f.write(value)
            self.render("中文", valid=False)
            with self.font.open("r+b") as f:
                f.seek(offset)
                f.write(old)
        self.render("中文")


if __name__ == "__main__":
    unittest.main()
