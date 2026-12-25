"""Differential regressions for markup, including syntax in unused branches."""
import os
from pathlib import Path
import shutil
import subprocess
import tempfile
import unittest

from oracle import alone, assert_same_pdf

BIN = Path(os.environ.get("TYPRST_BIN", "./typrst")).resolve()
TYPST = shutil.which(os.environ.get("TYPRST_TYPST", "typst"))
PDFTOTEXT = shutil.which("pdftotext")


class MarkupFixture(unittest.TestCase):
    def setUp(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.root = Path(tmp.name)
        self.src = self.root / "main.typ"
        self.env = {k: v for k, v in os.environ.items()
                    if not k.startswith(("TYPRST_", "TYPST_"))}
        self.env.update(TYPST_IGNORE_SYSTEM_FONTS="true", SOURCE_DATE_EPOCH="1700000000")
        if TYPST:
            self.env["TYPRST_TYPST"] = str(Path(TYPST).resolve())

    def compile(self, engine, status, svg=False):
        args = [Path(TYPST).resolve(), "compile"] if engine == "reference" else [
            BIN, "compile", "--engine", engine]
        if svg:
            args.extend(["--svg", "preview.svg"])
        result = subprocess.run([*args, "main.typ", "-"], capture_output=True, timeout=10,
                                cwd=self.root, env=alone(self.env) if engine == "auto" else self.env)
        self.assertEqual(result.returncode, status, result.stderr)
        self.assertNotIn(b"blood trap:", result.stderr)
        if status:
            self.assertFalse(result.stdout)
        else:
            self.assertTrue(result.stdout.startswith(b"%PDF-"))
        return result

    def rejected(self, source):
        self.src.write_bytes(source if isinstance(source, bytes) else source.encode())
        self.assertIn(b"unsupported by native engine", self.compile("native", 1).stderr)
        if TYPST:
            ref = self.compile("reference", 1)
            self.assertIn(ref.stderr, self.compile("auto", 1).stderr)


class HighlightTests(MarkupFixture):
    @unittest.skipUnless(TYPST, "requires Typst")
    def test_default_theme(self):
        try:
            import fitz
            import numpy  # noqa: F401
        except ImportError:
            self.skipTest("requires PyMuPDF and NumPy")
        from check_math import differences

        def colors(doc):
            return [(ch["c"], span["color"]) for page in doc
                    for block in page.get_text("rawdict")["blocks"]
                    for line in block.get("lines", []) for span in line["spans"]
                    for ch in span["chars"] if not ch["c"].isspace()]

        for example in (
            '#raw("fn " + "main() {}", lang:"rust")',
            '```rust\nfn add(x: i32, y: i32) -> i32 { x + y }\n'
            'let n = add(1, 2);\nprintln!("sum = {}", n); // print\n```',
            '```html\n<!DOCTYPE html>\n<html lang="en">\n'
            '  <h1 class="title">Hello &amp; welcome!</h1>\n</html>\n```',
            '#set raw(lang:"typc")\n#table(columns:2, `"self"`, `"parent"`)',
            '#set raw(lang:"rust")\n`let x = 42;` #raw("false",lang:none)',
            '#set text(8pt)\n```typc\n(n) => n+2\n(n) => n+2\n"self"\n'
            'if not(x and y) or (a in xs) { return none }\n```',
        ):
            with self.subTest(example=example):
                self.src.write_text('#set page(margin:10pt)\n' + example, encoding="utf-8")
                with (fitz.open(stream=self.compile("reference", 0).stdout, filetype="pdf") as ref,
                      fitz.open(stream=self.compile("native", 0).stdout, filetype="pdf") as got):
                    differences(ref, got, pixels=True)
                    self.assertEqual(colors(ref), colors(got))

    def test_complex_languages_need_the_complete_engine(self):
        for example in ('```rust\n/* two\nlines */\n```', '```html\n<script>foo()</script>\n```',
                        '```typc\nlet body = [*Hi*]\n```', '```c++\nint main() {}\n```', '```python\npass\n```'):
            with self.subTest(example=example):
                self.src.write_text(example, encoding="utf-8")
                self.assertIn(b"unsupported by native engine", self.compile("native", 1).stderr)
                got = self.compile("auto", 0).stdout
                if TYPST:
                    assert_same_pdf(self, got, self.compile("reference", 0).stdout)


class QuoteTests(MarkupFixture):
    def test_strings_plain_content_and_attribution(self):
        from xml.etree import ElementTree

        self.src.write_text(
            '#let title = "The article"\n#let cited = quote(title)\n'
            '#set text(lang:"de")\nAuf Deutsch: #cited\n\n'
            '#set text(lang:"en")\n#quote(attribution:[Invisible])[  Plain    words.  ]\n'
            '#quote(block:true,attribution:"Writer")[A brief sentence.]\n'
            'A #quote(quotes:false)[literal] period.', encoding="utf-8")
        native = self.compile("native", 0, svg=True)
        text = "".join(ElementTree.parse(self.root / "preview.svg").getroot().itertext())
        self.assertIn("„The article“", text)
        self.assertIn("“Plain words.”", text)
        self.assertIn("— Writer", text)
        self.assertNotIn("Invisible", text)
        self.assertNotIn("“literal”", text)
        if TYPST:
            try:
                import fitz
            except ImportError:
                return
            from check_math import differences
            with (fitz.open(stream=self.compile("reference", 0).stdout, filetype="pdf") as ref,
                  fitz.open(stream=native.stdout, filetype="pdf") as got):
                self.assertGreater(differences(ref, got)[0], 40)
                self.assertTrue(ref[0].get_pixmap(dpi=144).samples == got[0].get_pixmap(dpi=144).samples)

    def test_block_quote_rules_and_small_caps_sections(self):
        self.src.write_text(
            '#set page(width:230pt,height:300pt,margin:18pt)\n'
            '#set quote(block:true)\n'
            '#show quote: set align(center)\n#show quote: set pad(x:2em)\n'
            '#quote(attribution:[An editor])[\n'
            '  At first... a few words. Then\n'
            '  a longer sentence for the second line.\n]\n'
            '#show: smallcaps\n\nA small title.', encoding="utf-8")
        native = self.compile("native", 0, svg=True)
        svg = (self.root / "preview.svg").read_text(encoding="utf-8")
        self.assertIn("At first…", svg)
        self.assertIn("— An editor", svg)
        self.assertIn("font-variant-caps:small-caps", svg)
        if TYPST:
            try:
                import fitz
            except ImportError:
                return
            from check_math import differences
            with (fitz.open(stream=self.compile("reference", 0).stdout, filetype="pdf") as ref,
                  fitz.open(stream=native.stdout, filetype="pdf") as got):
                self.assertGreater(differences(ref, got)[0], 70)
                for dpi in (72, 144, 216):
                    self.assertTrue(ref[0].get_pixmap(dpi=dpi).samples == got[0].get_pixmap(dpi=dpi).samples)

    def test_rich_or_invalid_quotations_delegate(self):
        for source in (
            '#quote(quotes:2)[Hi]', '#quote(block:1)[Hi]', '#quote(unknown:true)[Hi]',
            '#quote[One][Two]', '#quote()', '#quote[See *bold*]',
            '#quote(attribution:[#missing])[Title]', '#quote[Outer #quote[Inner]]',
            '#let omitted=quote(quotes:"yes")[Hello]\nBody',
            '#set quote(block:"yes")\nBody', '#show quote: set pad(x:false)\nBody',
            '#show quote: set align(14pt)\nBody', '#show: smallcaps.with(all:"yes")\nText',
        ):
            with self.subTest(source=source):
                self.src.write_text(source, encoding="utf-8")
                self.compile("native", 1)


class TextTransformTests(MarkupFixture):
    def test_hidden_text_and_svg_matrices(self):
        from xml.etree import ElementTree

        self.src.write_text(
            'See #hide[Invisible] this.\n\n'
            '#rotate(90deg, reflow:true)[Up]\n'
            '#scale(x:-100%)[Left]\n'
            '#skew(ax:45deg)[Lean]', encoding="utf-8")
        pdf = self.compile("native", 0, svg=True).stdout
        preview = self.root / "preview.svg"
        self.assertNotIn(b"Invisible", pdf)
        self.assertNotIn("Invisible", preview.read_text(encoding="utf-8"))
        labels = {}
        for node in ElementTree.parse(preview).findall(".//{*}text[@transform]"):
            matrix = node.get("transform")
            self.assertTrue(matrix.startswith("matrix(") and matrix.endswith(")"))
            parts = list(map(float, matrix[7:-1].split()))
            self.assertEqual(len(parts), 6)
            labels[node.text] = parts
        self.assertEqual(set(labels), {"Up", "Left", "Lean"})
        self.assertEqual(labels["Up"][1:3], [1, -1])
        self.assertEqual(labels["Left"][:4], [-1, 0, 0, 1])
        self.assertAlmostEqual(labels["Lean"][2], 1.0)

    @unittest.skipUnless(TYPST, "needs Typst")
    def test_transform_geometry(self):
        try:
            import fitz
        except ImportError:
            self.skipTest("requires PyMuPDF")
        self.src.write_text(
            '#set page(width: 230pt, height: 310pt, margin: 24pt)\n'
            'Hello Jane \\\n#hide[Hello] Joe\n\n'
            '#text(15pt)[#hide[Large]]\n\n'
            'A#hide[8]\' #rotate(10deg)[Hello there!]\n'
            '#rotate(-1.571rad, origin: bottom + left)[Space!]\n'
            'Hello #rotate(90deg, reflow:true)[World]!\n'
            '#set align(center)\nVisible #hide[Period.]\n\n'
            '#scale(x:-100%, reflow:true)[This is mirrored.]\n'
            '#scale(x:20%, y:40%, reflow:true)[World]\n'
            '#skew(ax:-12deg)[\n  Slanted text.\n]\n'
            '#skew(ay:30deg, reflow:true, "World")', encoding="utf-8")
        with (fitz.open(stream=self.compile("reference", 0).stdout, filetype="pdf") as ref,
              fitz.open(stream=self.compile("native", 0).stdout, filetype="pdf") as native):
            from check_math import differences

            self.assertGreater(differences(ref, native)[0], 30)
            for page, actual in zip(ref, native):
                for dpi in (72, 144, 216):
                    self.assertTrue(page.get_pixmap(dpi=dpi).samples ==
                                    actual.get_pixmap(dpi=dpi).samples, (page.number, dpi))

    def test_transforms_in_boxes_and_stacks(self):
        from xml.etree import ElementTree

        self.src.write_text(
            '#set page(width:270pt, height:230pt, margin:12pt)\n'
            '#let mark = scale(75%,origin:bottom+left)[A]\n'
            'A#box(mark)A \\\n'
            'X #box(skew(ax:-30deg)[X]) X \\\n'
            'A #box(skew(ay:37deg,reflow:true)[World]) A\n'
            '#stack(dir:ltr,spacing:1fr,..range(8).map(i=>rotate(24deg*i)[X]))',
            encoding="utf-8")
        data = self.compile("native", 0, svg=True).stdout
        labels = ElementTree.parse(self.root / "preview.svg").findall(".//{*}text[@transform]")
        self.assertEqual([node.text for node in labels], ["A", "X", "World"] + ["X"] * 8)
        if not TYPST:
            return

        # The reference SVG uses groups of glyph outlines with an inverted
        # y-axis. Inline boxes introduce another translated parent group.
        subprocess.run([TYPST, "compile", "main.typ", "ref.svg"], check=True,
                       cwd=self.root, env=self.env, capture_output=True, timeout=10)
        expected = []

        def collect(group, x=0.0, y=0.0):
            transform = group.get("transform", "")
            if transform.startswith("translate("):
                dx, dy = map(float, transform[10:-1].split())
                x += dx
                y += dy
            elif transform.startswith("matrix("):
                a, b, c, d, e, f = map(float, transform[7:-1].split())
                expected.append((a, b, -c, -d, e + x, f + y))
            for child in group.findall("{*}g"):
                collect(child, x, y)

        collect(ElementTree.parse(self.root / "ref.svg").getroot())
        for label in labels:
            actual = tuple(map(float, label.get("transform")[7:-1].split()))
            self.assertEqual(len(actual), 6)
            self.assertTrue(any(all(abs(a - b) < 0.001 for a, b in zip(actual, m, strict=True))
                                for m in expected), actual)
        try:
            import fitz
        except ImportError:
            return
        from check_math import differences
        with (fitz.open(stream=self.compile("reference", 0).stdout, filetype="pdf") as ref,
              fitz.open(stream=data, filetype="pdf") as native):
            differences(ref, native, pixels=True)

    def test_unsupported_transforms_delegate(self):
        for source in (
            '#let unused = rotate("bad")[X]\nUnused',
            '#let unused = scale(50%)[#unknown]\nUnused',
            '#box(rotate(45deg)[A #footnote[Note]])',
            "#hide[*formatted*]", "#hide[#missing]", '#hide[One #image("absent.png")]',
            "#rotate(15deg)[A #footnote[Note]]", "#rotate(15deg, reflow:1)[Label]",
            "#rotate(45deg, origin:3pt)[Label]", "#rotate(45pt)[Label]",
            "#scale(x:2pt)[Resize]", "#scale(x:0%)[Zero]", "#skew(ay:90deg)[Extreme]",
            "#skew(ax:45deg,ay:45deg)[Singular]", "#hide[A][B]",
            '#set page(width:36pt,margin:8pt)\n#rotate(25deg)[Wide text]',
            '#set page(width:36pt,margin:8pt)\n#hide[Wide text]',
        ):
            with self.subTest(source=source):
                self.src.write_text(source, encoding="utf-8")
                self.compile("native", 1)


class MarkupTests(MarkupFixture):
    def test_shared_paragraphs_keep_kerning_across_pages_and_faces(self):
        # Exercise relative moves, ligatures and the adjustment cursor when
        # equal paragraphs refer back across page boundaries. CRLF bypasses
        # the cache, while still yielding identical document content.
        sentence = "A *very* quiet _office_ with AV and WA. To the west we saw a flying fox."
        body = " ".join([sentence] * 5)
        variants = [body.replace("west", side) for side in ("west", "east", "left", "back")]
        chunks = ["= Traffic", body, body, *([*variants, "Other words.", body] * 86),
                  "== Other things", body, body, "To a far off shore."]
        outputs = []
        for sep in ("\n\n", "\r\n\r\n"):
            source = sep.join(chunks).encode()
            self.assertGreater(len(source), 131072)
            self.src.write_bytes(source)
            pdf = self.compile("native", 0, svg=True).stdout
            outputs.append((pdf, (self.root / "preview.svg").read_bytes()))
        self.assertEqual(*outputs)

    def test_repeated_paragraphs_with_style_and_page_changes(self):
        # Identical LF paragraphs qualify for reuse. The CRLF copy
        # takes the ordinary layout path with the same whitespace.
        body = ("A *quiet* village near the _river_, before the sun went down. " * 5).strip()
        variants = [body.replace("river", word) for word in
                    ("river", "trees", "hills", "cliff", "woods", "smoke", "water")]
        block = [body] * 8 + variants * 3
        chunks = ["= Village", *block * 5, "#set text(size: 9pt, fill: red)",
                  *block * 5, "#pagebreak()", *block * 5,
                  "#set par(justify: true)", *block * 5]
        pages = []
        for sep in ("\n\n", "\r\n\r\n"):
            source = sep.join(chunks).encode()
            self.assertGreater(len(source), 131072)
            self.src.write_bytes(source)
            pages.append(self.compile("native", 0).stdout)
        self.assertEqual(pages[0], pages[1])

    @unittest.skipUnless(TYPST and PDFTOTEXT, "needs Typst and pdftotext")
    def test_nested_values_preserve_extracted_indentation(self):
        (self.root / "visits.csv").write_text(
            "Region,Code,Year,Number of visits per destination\n"
            "North,COUNTRY1,2019,1234567\nNorth,COUNTRY1,2020,1234567\n",
            encoding="utf-8")
        self.src.write_text('#csv("visits.csv")', encoding="utf-8")

        def extract(engine):
            return subprocess.check_output(
                [PDFTOTEXT, "-layout", "-", "-"], input=self.compile(engine, 0).stdout, timeout=10)

        self.assertEqual(extract("native"), extract("reference"))

    def test_malformed_markup(self):
        for source in (
            "é*x*", "*x*æ", "œ_x_", "_x_²", "*a\n= heading*", "_a\r\n+ b_",
            "+ / missing colon", "1. /**/ / term", "/\u00a0term",
            "#if false [é*bad*]", "#let f() = [+ / term]", "= H#text[/ term]",
            "/* */ */", r"\u{110000}", r"\u{d800}", b"//\xff\nText",
        ):
            with self.subTest(source=source):
                self.rejected(source)

    def test_comment_line_endings(self):
        for sep in ("\n", "\r\n", "\r", "\v", "\f", "\x85", "\u2028", "\u2029"):
            with self.subTest(sep=sep):
                self.rejected("// ignored" + sep + "#missing")

    @unittest.skipUnless(TYPST, "needs Typst")
    def test_empty_emphasis_preserves_warning(self):
        self.src.write_text("**word**", encoding="utf-8")
        warning = self.compile("reference", 0).stderr
        self.assertIn(b"warning:", warning)
        self.assertIn(warning, self.compile("auto", 0).stderr)

    def test_imported_markup(self):
        (self.root / "lib.typ").write_text("#let x = 1\n// comment\u2028#missing", encoding="utf-8")
        for source in ('#include "lib.typ"', '#import "lib.typ": x\n#x'):
            with self.subTest(source=source):
                self.rejected(source)

    @unittest.skipUnless(TYPST and PDFTOTEXT, "needs Typst and pdftotext")
    def test_visible_text(self):
        def words(engine):
            result = self.compile(engine, 0)
            return subprocess.check_output([PDFTOTEXT, "-", "-"], input=result.stdout,
                                           timeout=10).decode().split()

        for engine, source in (
            ("native", "*Café* _Été_ Café_au_lait René*e œ_ß ½_x"),
            ("native", '-1 starts. Test -1, (-1), x-1, *bold*-1 and -½. "Hello" -- day---night.'),
            ("native", "+/**/One\n+ Two\n003. Three"),
            ("native", "A/* outer /* inner */ */B//comment\vC\fD\r\nE"),
            ("native", r"Escaped \* \_ \# \[ \] \\"),
            ("auto", "A// comment\u2028B// more\u2029C"),
            ("auto", "#[+] #[-] #[=]"),
            ("auto", "+ + Nested"),
            ("auto", "+ Parent#text[+ Nested]"),
        ):
            with self.subTest(engine=engine, source=source):
                self.src.write_text(source, encoding="utf-8")
                self.assertEqual(words(engine), words("reference"))


if __name__ == "__main__":
    unittest.main()
