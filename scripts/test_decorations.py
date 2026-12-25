"""Native text decoration regressions with optional Typst/PyMuPDF comparison."""
import os
from pathlib import Path
import shutil
import subprocess
import tempfile
import unittest
from xml.etree import ElementTree

try:
    import fitz
except ImportError:
    fitz = None

from oracle import alone, assert_same_pdf

BIN = Path(os.environ.get("TYPRST_BIN", "./typrst")).resolve()
TYPST = shutil.which(os.environ.get("TYPRST_TYPST", "typst"))


def geometry(page):
    for block in page.get_text("rawdict")["blocks"]:
        for line in block.get("lines", ()):
            for span in line["spans"]:
                for ch in span["chars"]:
                    if not ch["c"].isspace():
                        yield ch["c"], (*ch["origin"], span["size"], span["color"])
    for mark in sorted(page.get_drawings(), key=lambda d: tuple(round(v, 2) for v in d["rect"])):
        yield mark["type"], (*mark["rect"], mark["width"] or 0, *(mark["color"] or ()),
                             *(mark["fill"] or ()), mark["fill_opacity"] or 0)


class DecorationTests(unittest.TestCase):
    def setUp(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.source = Path(tmp.name) / "main.typ"
        self.preview = self.source.with_suffix(".svg")
        self.env = {k: v for k, v in os.environ.items()
                    if not k.startswith(("TYPST_", "TYPRST_"))}
        self.env.update(TYPST_IGNORE_SYSTEM_FONTS="true", SOURCE_DATE_EPOCH="1700000000")
        if TYPST:
            self.env["TYPRST_TYPST"] = str(Path(TYPST).resolve())

    def compile(self, engine, status=0, svg=False):
        args = [TYPST, "compile"] if engine == "reference" else [BIN, "compile", "--engine", engine]
        if svg:
            args.extend(["--svg", self.preview])
        env = alone(self.env) if engine == "auto" else self.env
        p = subprocess.run([*args, self.source, "-"], env=env, capture_output=True, timeout=10)
        self.assertEqual(p.returncode, status, p.stderr)
        self.assertNotIn(b"blood trap:", p.stderr)
        if status:
            self.assertFalse(p.stdout)
        else:
            self.assertTrue(p.stdout.startswith(b"%PDF-"))
        return p.stdout

    def test_preview_and_resource(self):
        self.source.write_text("#underline[important] #highlight[Visible] #strike[not]")
        pdf = self.compile("native", svg=True)
        self.assertIn(b"/HL gs", pdf)
        self.assertIn(b"/ExtGState", pdf)
        svg = ElementTree.parse(self.preview)
        self.assertEqual(len(svg.findall(".//{*}line")), 3)
        group, = svg.findall(".//{*}g[@fill-opacity]")
        self.assertAlmostEqual(float(group.get("fill-opacity")), 161 / 255, delta=1e-6)
        self.source.write_text("#highlight(fill:aqua)[Opaque]")
        self.assertNotIn(b"/ExtGState", self.compile("native"))

    def test_rounded_highlight(self):
        self.source.write_text("Listen #highlight(radius:5pt,extent:2pt)[carefully].")
        native = self.compile("native", svg=True)
        path, = ElementTree.parse(self.preview).findall(".//{*}g[@fill-opacity]/{*}path")
        self.assertEqual(path.get("d").count("C"), 4)
        if not (fitz and TYPST):
            return
        with (fitz.open(stream=native, filetype="pdf") as got,
              fitz.open(stream=self.compile("reference"), filetype="pdf") as want):
            a, = got[0].get_drawings()
            b, = want[0].get_drawings()
            for p, q in zip(a["items"], b["items"], strict=True):
                self.assertEqual(p[0], q[0])
                for x, y in zip(p[1:], q[1:], strict=True):
                    self.assertAlmostEqual(x.x, y.x, delta=0.01)
                    self.assertAlmostEqual(x.y, y.y, delta=0.01)

    def test_paint_order(self):
        text = "#highlight(extent:4pt, fill:red)[A]#highlight(extent:4pt, fill:blue)[B]"
        self.source.write_text(text)
        pdf = self.compile("native", svg=True)
        tags = [n.tag.rsplit("}", 1)[1] for n in ElementTree.parse(self.preview).getroot()]
        self.assertEqual(tags[-4:], ["rect", "text", "rect", "text"])
        if fitz:
            with fitz.open(stream=pdf, filetype="pdf") as doc:
                self.assertEqual([event[0] for event in doc[0].get_bboxlog()],
                                 ["fill-path", "fill-text", "fill-path", "fill-text"])

    def test_nested_paint_order(self):
        self.source.write_text("#overline(highlight(fill:blue, underline[ABC]))")
        pdf = self.compile("native", svg=True)
        tags = [n.tag.rsplit("}", 1)[1] for n in ElementTree.parse(self.preview).getroot()]
        self.assertEqual(tags[-4:], ["rect", "text", "line", "line"])
        if fitz:
            with fitz.open(stream=pdf, filetype="pdf") as doc:
                self.assertEqual([e[0] for e in doc[0].get_bboxlog()],
                                 ["fill-path", "fill-text", "stroke-path", "stroke-path"])
                _, over, under = doc[0].get_drawings()
                self.assertLess(over["rect"].y0, under["rect"].y0)

    def test_layout(self):
        for text in (
            "This is #underline[important]. #underline(evade:false)[glyphs]",
            "#align(center, underline(extent:2pt)[Chapter 1])",
            "#set overline(extent:4pt)\n#set underline(extent:4pt)\n#overline(underline[Typography Today])",
            "Before #underline(stroke:0.4pt+navy, background:true, strike[Chapter 1]) after.",
            "#text(blue, overline(stroke:red, background:true, extent:0.5em)[ABC])",
            "#let tag = highlight(underline[Alpha])\n#tag and #tag",
            "#align(center)[#underline[_underlined_ text] #strike(extent:-2pt)[word]]",
            "#set underline(stroke:1pt+navy)\n#underline(stroke:red)[Tag] #underline[Hello]",
            "#overline(offset:-1.2em)[Été] #overline(evade:false, offset:-7pt)[Title]",
            "#set strike(stroke:2pt+red)\n#strike(background:true)[A] #strike[B]",
            "#set highlight(top-edge:\"x-height\")\n#highlight[aib] #highlight(stroke:blue)[ap]",
            "#set highlight(radius:30%)\n#highlight[aib] #highlight(radius:2pt)[ap]",
            "#set page(numbering:\"1\")\nA #highlight[One] B#pagebreak()C #strike[Two] D",
            "#highlight[First] $x^2$ and #pagebreak()#underline[Second] $x / y$.",
        ):
            with self.subTest(text=text):
                self.source.write_text(text, encoding="utf-8")
                native = self.compile("native")
                if not (fitz and TYPST):
                    continue
                with fitz.open(stream=native, filetype="pdf") as got, \
                        fitz.open(stream=self.compile("reference"), filetype="pdf") as want:
                    self.assertEqual(len(got), len(want))
                    for a, b in zip(got, want):
                        for (c, p), (d, q) in zip(geometry(a), geometry(b), strict=True):
                            self.assertEqual(c, d)
                            for x, y in zip(p, q, strict=True):
                                self.assertAlmostEqual(x, y, delta=0.01)

    def test_native_refuses_and_complete_engine_matches_typst(self):
        for text, status in (
            ("#underline(stroke:none)[X]", 1), ("#strike(evade:true)[X]", 1),
            ("#highlight(radius:(top-left:4pt))[X]", 0), ("#underline(offset:0pt)[g]", 0),
            ("#underline[xαx]", 0), ("#set text(weight:\"bold\")\n#underline[x§x]", 0),
            ("#set page(width:55pt,margin:5pt)\n#underline[a long word]", 0),
        ):
            with self.subTest(text=text):
                self.source.write_text(text, encoding="utf-8")
                self.compile("native", 1)
                got = self.compile("auto", status)
                if TYPST:
                    want = self.compile("reference", status)
                    if not status:
                        assert_same_pdf(self, got, want)


if __name__ == "__main__":
    unittest.main()
