"""Page geometry, repeated margins and numbering against Typst 0.15.1."""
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
PAGE = "#set page(width:240pt,height:165pt,margin:(left:15pt,right:25pt,top:35pt,bottom:45pt))\n"


def geometry(pdf):
    for page in pdf:
        yield "page", tuple(page.rect)
        for block in page.get_text("rawdict")["blocks"]:
            for line in block.get("lines", ()):
                for span in line["spans"]:
                    for ch in span["chars"]:
                        if not ch["c"].isspace():
                            yield ch["c"], (*ch["origin"], span["size"], span["color"])
        for link in page.get_links():
            if link["from"].width > 0:
                yield link.get("uri"), tuple(link["from"])


class PageTests(unittest.TestCase):
    def setUp(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.src = Path(tmp.name, "main.typ")
        self.env = {k: v for k, v in os.environ.items()
                    if not k.startswith(("TYPST_", "TYPRST_"))}
        self.env.update(TYPST_IGNORE_SYSTEM_FONTS="true", SOURCE_DATE_EPOCH="1700000000")
        if TYPST:
            self.env["TYPRST_TYPST"] = str(Path(TYPST).resolve())

    def compile(self, engine, status=0, output="-", *options):
        cmd = [TYPST, "compile"] if engine == "reference" else [BIN, "compile", "--engine", engine]
        env = alone(self.env) if engine == "auto" else self.env
        p = subprocess.run([*cmd, self.src, output, *options], env=env, timeout=10,
                           capture_output=True)
        self.assertEqual(p.returncode, status, p.stderr)
        self.assertNotIn(b"blood trap:", p.stderr)
        if status or output != "-":
            self.assertFalse(p.stdout)
        else:
            self.assertTrue(p.stdout.startswith(b"%PDF-"))
        return p.stdout

    @unittest.skipUnless(fitz and TYPST, "requires Typst and PyMuPDF")
    def test_calibrated_page_fills(self):
        # Equal RGB and luma values can round differently. Sample the
        # unpainted corner in both target color spaces at all 256 levels.
        colors = [f"luma({n})" for n in range(256)] + [f"rgb({n},{n},{n})" for n in range(256)]
        self.src.write_text(
            "#set page(width:24pt,height:24pt,margin:0pt)\n" +
            "".join(f"#set page(fill:{color})\nA\n" for color in colors),
            encoding="utf-8",
        )
        data = self.compile("native")
        self.assertEqual(data.count(b"/DefaultGray "), 1)
        self.assertEqual(data.count(b"/DefaultRGB "), 1)
        with fitz.open(stream=data, filetype="pdf") as native, \
             fitz.open(stream=self.compile("reference"), filetype="pdf") as ref:
            self.assertEqual(len(native), len(colors))
            self.assertEqual(len(ref), len(colors))
            for color, left, right in zip(colors, native, ref):
                for space in (fitz.csGRAY, fitz.csRGB):
                    self.assertEqual(left.get_pixmap(colorspace=space).pixel(22, 22),
                                     right.get_pixmap(colorspace=space).pixel(22, 22), color)

    @unittest.skipUnless(fitz and TYPST, "requires Typst and PyMuPDF")
    def test_print_bleed_and_trimmed_preview(self):
        self.src.write_text(
            PAGE + '#set page(bleed:(x:4pt, top:8pt, bottom:6pt), numbering:"i")\n'
            '= Introduction <start>\n#link(<start>)[Start]\n'
            '#set page(bleed:(left:2%, top:0.5em))\n'
            'The destination is on #link(<start>)[the first page].\n',
            encoding="utf-8",
        )
        svg = self.src.with_suffix(".svg")
        pdf = self.compile("native", 0, "-", "--svg", svg)
        self.assertEqual(pdf.count(b"/TrimBox "), 2)
        xml = ElementTree.parse(svg)
        self.assertEqual(xml.getroot().get("viewBox"), "0 0 240 340")
        frames = xml.findall("{*}svg")
        self.assertEqual(len(frames), 2)
        self.assertEqual(frames[0].get("viewBox"), "4 8 240 165")
        self.assertEqual(frames[1].get("viewBox"), "4.8 180.5 240 165")
        with fitz.open(stream=pdf, filetype="pdf") as native, \
             fitz.open(stream=self.compile("reference"), filetype="pdf") as ref:
            self.assertEqual(len(ref), 2)
            self.assertEqual(native.get_toc(), ref.get_toc())
            for a, b in zip(native, ref, strict=True):
                for box in ("mediabox", "trimbox"):
                    for x, y in zip(getattr(a, box), getattr(b, box), strict=True):
                        self.assertAlmostEqual(x, y, delta=0.001)
                self.assertEqual(a.get_pixmap(dpi=144).samples, b.get_pixmap(dpi=144).samples)
                left, right = a.get_links()[0], b.get_links()[0]
                self.assertEqual(left["page"], right["page"])
                x, y = right["to"]
                if right["kind"] == fitz.LINK_NAMED:
                    y = ref[right["page"]].rect.height - y
                self.assertAlmostEqual(left["to"][0], x, delta=0.001)
                self.assertAlmostEqual(left["to"][1], y, delta=0.001)

    def test_bleed_limits(self):
        for setting in ("-1pt", "auto", "(inside: 3pt)", "(left: auto)", "1pt, width: auto"):
            with self.subTest(setting=setting):
                self.src.write_text(f'#set page(bleed: {setting})\nBody.', encoding="utf-8")
                self.compile("native", 1)

    def test_footnote_preview(self):
        svg = self.src.with_suffix(".svg")
        self.src.write_text(
            PAGE + "Body#footnote[Note.]<f>\n#pagebreak()\nAgain @f.",
            encoding="utf-8",
        )
        data = self.compile("native", 0, "-", "--svg", svg)
        self.assertEqual(data.count(b"/Subtype /Link"), 3)
        xml = ElementTree.parse(svg)
        views = {v.get("id") for v in xml.findall(".//{*}view")}
        links = [a.get("href") for a in xml.findall(".//{*}a")]
        self.assertEqual(len(links), 3)
        self.assertEqual(links[0], links[2])
        self.assertNotEqual(links[0], links[1])
        self.assertEqual({link[1:] for link in links}, views)

    def test_weak_horizontal_spacing(self):
        examples = (
            '#h(10pt,weak:true)\nAlpha #h(5pt,weak:true) Beta #h(4pt,weak:true)',
            'Case #h(0pt,weak:true) closed. T#h(0pt,weak:true)o.',
            'A #h(0pt,weak:true) #"" B',
            'Left #h(weak:true,4pt) #h(10pt,weak:true) *right*',
            'Top #h(1em,weak:true)\\ Bottom',
            'One #h(7pt,weak:true) two #h(7pt,weak:true) three and four.',
            'First #h(4%,weak:true) word. #h(0pt) Two.',
            'A #h(6pt,weak:false) B',
        )
        for body in examples:
            with self.subTest(body=body):
                self.src.write_text('#set page(width:108pt,height:140pt,margin:10pt)\n' + body,
                                    encoding="utf-8")
                pdf = self.compile("native")
                if TYPST and fitz:
                    from check_math import differences
                    with (fitz.open(stream=self.compile("reference"), filetype="pdf") as ref,
                          fitz.open(stream=pdf, filetype="pdf") as native):
                        differences(ref, native, pixels=True)

    def test_weak_horizontal_limits(self):
        for arg in ("-3pt,weak:true", "10pt,weak:1", "weak:true", "1fr,weak:true"):
            with self.subTest(arg=arg):
                self.src.write_text(PAGE + f"Left #h({arg}) right", encoding="utf-8")
                self.compile("native", 1)

    @unittest.skipUnless(fitz and TYPST, "requires Typst and PyMuPDF")
    def test_weak_vertical_spacing(self):
        from check_math import differences

        for body in (
            'A\n#v(5pt,weak:true)\nB',
            '#v(14pt,weak:true)\nA\n#v(0pt,weak:true)\nB\n#v(14pt,weak:true)',
            '#set block(spacing:22pt)\n#rect(height:12pt)\n#v(5pt,weak:true)\n#rect(height:12pt)',
            'A\n#v(7pt,weak:true)\n#v(3pt,weak:true)\nB',
            'A\n#v(10%,weak:true)\n#pagebreak()\nB',
            '#align(center+horizon)[#text(2em)[*Title*]\n#v(2em,weak:true)\n#text(1.6em,[Author])]',
        ):
            with self.subTest(body=body):
                self.src.write_text(PAGE + body, encoding="utf-8")
                with (fitz.open(stream=self.compile("reference"), filetype="pdf") as ref,
                      fitz.open(stream=self.compile("native"), filetype="pdf") as native):
                    differences(ref, native, pixels=True)

    @unittest.skipUnless(fitz and TYPST, "requires Typst and PyMuPDF")
    def test_footnotes_and_backlinks(self):
        def records(doc):
            yield from geometry(doc)
            for page in doc:
                for link in page.get_links():
                    if "to" in link:
                        yield (page.number, "destination", link["page"]), tuple(link["to"])
                for rule in page.get_drawings():
                    yield (page.number, "rule"), (*rule["rect"], rule["width"])

        for body in (
            '#set page(numbering:"1 / 1", header:[Report])\n'
            'One #footnote[\n  First _entry_ with #link("https://example.org")[a link].\n] <f>\n'
            '#pagebreak()\nAgain @f. Second#footnote[Another entry.].',
            '#set footnote.entry(separator:repeat[.])\n'
            'A#footnote[First.]\n#pagebreak()\nB#footnote[Second.]',
            'See @fn and #footnote(<fn>). Here#footnote[Note.]<fn> and #ref(<fn>).',
            '#let who = "Earlier"\nOne#footnote[By #who.]\n'
            '#let who = "Later"\nTwo#footnote[By #who.]',
            'Before.\n\n#pad(top:2pt,left:3pt,align(left)[#footnote[At the frame.]<a> '
            'and #footnote[On the line.].])\n@a',
            '#pad(top:3pt,align(left)[#h(0pt)#footnote[After a spacer.] Body])',
            '#let cite = [*Stored* title]\nHere#footnote[See #cite.].',
            '#set footnote(numbering:"*")\n'
            '#show footnote: set text(red)\n#show footnote.entry: set text(8pt, blue)\n'
            '#set footnote.entry(indent:2em, gap:3pt, separator:line(length:50%,stroke:1pt))\n'
            'Alpha#footnote[First.]<a> Beta#footnote[Second. See @a.].',
            '#set footnote.entry(separator:none)\n#set par(first-line-indent:1em)\n'
            'Body#footnote[First paragraph.\n\nSecond paragraph.].',
            # Inserting the second entry leaves too little space for the
            # paragraph. Its marker moves but the entry remains on page one.
            '#set page(width:156pt,height:110pt,margin:10pt)\nA#footnote[First.]\n\n'
            + 'Example text. ' * 3 + 'Also here#footnote[Second.] and there.',
        ):
            with self.subTest(body=body):
                self.src.write_text(PAGE + body, encoding="utf-8")
                with fitz.open(stream=self.compile("native"), filetype="pdf") as actual, \
                        fitz.open(stream=self.compile("reference"), filetype="pdf") as expected:
                    self.assertFalse(actual.is_repaired)
                    for (c, a), (d, b) in zip(records(actual), records(expected), strict=True):
                        self.assertEqual(c, d)
                        for x, y in zip(a, b, strict=True):
                            self.assertAlmostEqual(x, y, delta=0.01)

    def test_footnote_fallback(self):
        for body in (
            "Body#footnote[Entry#footnote[Nested.]]",
            "#set page(columns:2)\nBody#footnote[Entry.]",
            "Body#footnote[" + "Long entry. " * 50 + "]",
        ):
            with self.subTest(body=body):
                self.src.write_text(PAGE + body, encoding="utf-8")
                self.compile("native", 1)
                got = self.compile("auto")
                if TYPST:
                    assert_same_pdf(self, got, self.compile("reference"))
        for body in (
            "#footnote(<unknown>)",
            "Body#footnote[#unknown]",
            "#let unused = [Body#footnote[#unknown]]\nVisible",
        ):
            with self.subTest(body=body):
                self.src.write_text(PAGE + body, encoding="utf-8")
                self.compile("native", 1)
                if TYPST:
                    self.compile("auto", 1)

    def test_numbered_preview(self):
        svg = self.src.with_suffix(".svg")
        self.src.write_text(PAGE + '#set page(header:[Résumé AV], numbering:"1 / 1")\n'
                            + "#pagebreak()".join(["Body"] * 12), encoding="utf-8")
        self.compile("native", 0, "-", "--svg", svg)
        labels = ElementTree.parse(svg).findall("{http://www.w3.org/2000/svg}text")
        for i in range(12):
            header, body, footer = labels[3 * i:3 * i + 3]
            self.assertEqual([header.text, body.text, footer.text],
                             ["Résumé AV", "Body", f"{i + 1} / 12"])
            self.assertAlmostEqual(float(header.get("y")), i * 175 + 24.5, delta=0.01)
            self.assertAlmostEqual(float(footer.get("y")), i * 175 + 140.738, delta=0.01)

    @unittest.skipUnless(TYPST and fitz, "requires Typst and PyMuPDF")
    def test_line_numbers(self):
        page = '#set page(width:250pt,height:239pt,margin:33pt)\n'
        for body in [
            '#set par.line(numbering:"1")\n#place(bottom)[Line 4]\n\n'
            'Line 1\\\nLine 2\\\nLine 3\n#v(1cm)',
            '#set par.line(numbering:"1")\n#place(top + right)[Also]\n'
            '#place(horizon)[Middle]\n\nFirst.\n\nSecond.',
            '#set par.line(numbering:"I", number-align:left, number-clearance:4pt)\n'
            'First \\ second \\ third.\n\nNext.\n$ x + 1 $\nLast.',
            '#set par.line(numbering:"1", numbering-scope:"page", number-margin:right)\n'
            '= Report\n- A line\n- Another\n#pagebreak()\nReset here.',
            '#set par.line(numbering:n => if n == 1 or calc.rem(n, 5) == 0 { n })\n#lorem(50)',
            '#set par.line(numbering:n => text(red)[#n])\n'
            '#show figure: set par.line(numbering:none)\n'
            'Body.\n#figure(caption:[Caption])[Image]\nAfter.',
            '#let par = [Word.]\n#let special(text) = { set std.text(style:"italic"); '
            'set std.par.line(numbering:"1"); text }\n#special(par)\n\nPlain.',
            '#set par.line(numbering:"1")\n'
            'Body#footnote[First note.] here.\n\nSecond#footnote[Second note.] here.',
            '#set par.line(numbering:"A")\nFirst#footnote[Footnote line.]\n\n'
            '#set par.line(numbering:none)\nSecond#footnote[Also numbered.]',
        ]:
            with self.subTest(body=body):
                self.src.write_text(page + body, encoding="utf-8")
                with fitz.open(stream=self.compile("native"), filetype="pdf") as actual, \
                        fitz.open(stream=self.compile("reference"), filetype="pdf") as expected:
                    for (c, a), (d, b) in zip(geometry(actual), geometry(expected), strict=True):
                        self.assertEqual(c, d)
                        for x, y in zip(a, b, strict=True):
                            self.assertAlmostEqual(x, y, delta=0.01)

    def test_line_number_preview(self):
        svg = self.src.with_suffix(".svg")
        self.src.write_text(PAGE + '#set par.line(numbering:"1")\nOne \\ two\n#pagebreak()\nThree',
                            encoding="utf-8")
        self.compile("native", 0, "-", "--svg", svg)
        labels = ElementTree.parse(svg).findall("{http://www.w3.org/2000/svg}text")
        self.assertEqual([tag.text for tag in labels], ["One", "two", "1", "2", "Three", "3"])

    def test_column_preview(self):
        svg = self.src.with_suffix(".svg")
        self.src.write_text(PAGE + '#set page(columns:2, numbering:"1 / 1")\n'
                            '#set columns(gutter:12pt)\nA\n#colbreak()\nB\n#pagebreak()\nC',
                            encoding="utf-8")
        self.compile("native", 0, "-", "--svg", svg)
        labels = ElementTree.parse(svg).findall("{http://www.w3.org/2000/svg}text")
        self.assertEqual([r.text for r in labels], ["A", "B", "1 / 2", "C", "2 / 2"])
        self.assertEqual([float(labels[i].get("x")) for i in (0, 1, 3)], [15, 121, 15])
        self.assertEqual(labels[0].get("y"), labels[1].get("y"))

    @unittest.skipUnless(fitz, "PyMuPDF required for link and outline destinations")
    def test_destinations_in_second_column(self):
        self.src.write_text(PAGE + '#set page(columns:2)\n#set heading(numbering:"1.")\n'
                            'See @sec.\n#colbreak()\n= Name <sec>\nBody.', encoding="utf-8")
        with fitz.open(stream=self.compile("native"), filetype="pdf") as pdf:
            link, = pdf[0].get_links()
            entry, = pdf.get_toc(False)
            # 200 pt of usable width with an 8 pt default gutter.
            for destination in (link, entry[3]):
                self.assertEqual(destination["page"], 0)
                self.assertAlmostEqual(destination["to"].x, 119, delta=0.01)
                self.assertAlmostEqual(destination["to"].y, 25, delta=0.01)

    @unittest.skipUnless(fitz and TYPST, "requires PyMuPDF and Typst")
    def test_subpixel_column_margin(self):
        # This automatic margin rounds across a 1/8 pt boundary.
        self.src.write_text('#set page(width:170pt,height:1cm,columns:2)\nA\n#colbreak()\nB')
        with (fitz.open(stream=self.compile("native"), filetype="pdf") as got,
              fitz.open(stream=self.compile("reference"), filetype="pdf") as want):
            self.assertTrue(got[0].get_pixmap().samples == want[0].get_pixmap().samples)

    def test_column_fallback(self):
        for body in (
            "- #colbreak()First words",
            "- Last words#colbreak()\nAfter.",
            "#columns(2)[#lorem(100)]",
            "#columns(2)[#set text(14pt)\nA.\\ B.\\ C.]",
            "#set page(columns:2)\n#table(columns:2," + "[A],[B]," * 12 + ")",
        ):
            with self.subTest(body=body):
                self.src.write_text(PAGE + body, encoding="utf-8")
                self.compile("native", 1)
                got = self.compile("auto")
                if TYPST:
                    assert_same_pdf(self, got, self.compile("reference"))

    def test_transformed_heading_smallcaps(self):
        rules = ('#set par(justify:true)\n'
                 '#show heading: set text(weight:"regular")\n'
                 '#show heading: it => {\n'
                 '  pad(top:0pt,bottom:-10pt,[#smallcaps[#it.body]])\n'
                 '  line(length:100%,stroke:0.5pt)\n'
                 '}\n')
        self.src.write_text(PAGE + rules + '== Summary\nBody.', encoding="utf-8")
        native = self.compile("native")
        if fitz and TYPST:
            with (fitz.open(stream=native, filetype="pdf") as got,
                  fitz.open(stream=self.compile("reference"), filetype="pdf") as want):
                self.assertEqual(got.get_toc(), want.get_toc())
                self.assertTrue(got[0].get_pixmap(dpi=144).samples == want[0].get_pixmap(dpi=144).samples)
        self.src.write_text(PAGE + rules + '== ' + 'Words ' * 20, encoding="utf-8")
        self.compile("native", 1)

    def test_layout(self):
        for options, body in [
            ('width:367pt, height:342pt, margin:35pt, columns:2, '
             'header:align(right+horizon)[Quarterly report], footer:align(left+bottom)[Internal]',
             '#set par(justify:true)\n'
             '#show heading.where(level:1): set text(weight:"regular")\n'
             '#show heading.where(level:1): smallcaps\n'
             '#show heading.where(level:2): set text(size:11pt, weight:"regular", style:"italic")\n'
             '#show heading.where(level:2): it => it.body + [.]\n'
             '= Overview\n#lorem(35)\n\n== Motivation\n#lorem(50)\n\n= Conclusions\n#lorem(60)'),
            ('width:240pt, height:185pt, margin:13pt',
             '#show link: set text(blue)\n#show link: underline\n'
             '#pad(left:3pt, right:5pt, top:2pt, align(center)['
             '#link("mailto:a@example.org")[Mail] | #link("https://example.org")[Web]])\n'
             'Hello.'),
            ('width:171pt, height:200pt, margin:8pt',
             '#set text(12pt)\n#let who = "Hello world"\n'
             '#show heading: it => [#pad(it.body) #line(length:100%)]\n'
             '#show heading: set text(green)\n'
             '==== #who\n\nHello, world.\n\n= A few words here\n\nOne *word* and two.\n\n'
             '=== Tests here\n\nSome words and some more words.'),
            ('width:250pt, height:190pt, margin:12pt',
             '#let title-size = 17pt\n#show heading.where(level:1): it => ['
             '#set align(center)\n#set text(title-size)\n#pad(it.body)]\n'
             '#show heading.where(level:2): it => [#pad(bottom:-5pt, it.body)\n#line(length:100%)]\n'
             '= Title\n\nHello.\n\n== Section\n\nBody.'),
            ('width:235pt, height:180pt, margin:10pt',
             '#let template(body) = { pad(top:2pt, align(center)[Hello]); set par(justify:true); body }\n'
             '#show: template\nThis is a paragraph following a title line.'),
            ('width:270pt, height:auto, margin:18pt',
             'Before #par(justify:true)[One\n\nTwo \\ three.] After.'),
            ('width:260pt, height:auto, margin:14pt',
             '#set par(justify:true)\n#align(center)['
             '#text(17pt)[Title] #linebreak() #box(width:50%, par(justify:false)[Authors])'
             ']\n#par(hanging-indent:1em)[#lorem(20)]'),
            ('width:235pt, height:auto, margin:16pt',
             'First\n\n#par(leading:1em)[#text(18pt)[Second]]\n\nThird.'),
            ('columns:2', '- First words\n  #colbreak()\n  Further words\n  #colbreak()\n  Last.'),
            ('columns:1', '+ First#colbreak()Second\n+ Next'),
            ('width:auto, height:auto, margin:5pt',
             'Hello.\n\n#align(center)[The next *bold* line.]\n$ a/b = sqrt(x+1) $'),
            ('width:auto, height:auto, margin:(x:10%,y:1em)',
             '#list[one][two]\n'
             '#pagebreak()\n#set align(right)\n#table(columns:2,[A],[B])\n#pagebreak()\n#rect(width:52pt,height:19pt)'),
            ('width:auto, height:83pt, margin:15pt',
             '#set text(12pt)\n- a\n  - b\n  - c\n- d'),
            ('height:auto, margin:12pt, numbering:"1 / 1", header:[Notes]',
             'One.#pagebreak()Two.\n\nThree.\n\nFour.#pagebreak()'),
            ('width:auto, flipped:true, margin:5pt, footer:[AV]',
             '#set align(right)\nFirst.\n#pagebreak()\nSecond.\n\nThird.'),
            ('width:auto,height:auto,margin:0pt,fill:red',
             '#pagebreak()X#pagebreak()'),
            ('numbering:"1 / 1",header:[Report]',
             'First.\n#page(flipped:true,numbering:"i / i")[Landscape]\nNext.\n'
             '#set page(width:230pt,margin:(x:20pt),header:none)\nLast.'),
            ('width:auto,height:auto,margin:5pt',
             '#page(height:110pt)[Title]\n#pagebreak(weak:true)\nAV.\n'
             '#set page(width:145pt)\nA paragraph.\n\nAnd another.'),
            ('margin:10pt', 'First.#pagebreak()#page[]#pagebreak(weak:true)'
             '#page(flipped:true)[Inner#page[More]Outer#pagebreak()]'),
            ('margin:10pt', 'First.\n#set page(columns:2, width:215pt)\n#colbreak() Second column.\n'
             '#page(columns:1)[Full width.]\nA. #colbreak() B.'),
            ('margin:10pt', 'A.\n#set page(margin:15pt)\nB.\n#set page(width:198pt)'),
            ('margin:1em, height:auto, header:[Page]',
             '#page(width:170pt)[#set text(14pt)\n#pagebreak()A]\n'
             '#page(margin:2em)[#set text(9pt)\nB#pagebreak()]'),
            ('margin:1em, width:12em',
             'A#pagebreak()\n#set text(9pt)\nTwo.\n#set text(15pt)\n#pagebreak() Three.'),
            ('margin:1em, width:12em,columns:2',
             '#page[#set text(15pt)\n#pagebreak()]\n#colbreak() Here.'),
            ('margin:10pt', '#page[Outer\n#set page(width:180pt)\nNested.]\nRestored.'),
            ('margin:10pt, numbering:"1 / 1"',
             'First.\n#pagebreak(to:"odd")\nThird.\n'
             '#pagebreak(weak:true,to:"even")\nFourth.'),
            ('margin:10pt, columns:2',
             '#pagebreak(to:"even",weak:true)\nLeft. #colbreak() Right.\n'
             '#pagebreak(to:"even")\nNext.'),
            ('margin:10pt, width:auto, height:auto',
             '#page(width:140pt)[First.#pagebreak(to:"odd")]\nNext.'),
            ('numbering:"— 1 —"', "A#pagebreak()B"),
            ('columns:2, numbering:"1 / 1"', '#set columns(gutter:1em)\n#lorem(65)'),
            ('columns:3', "A. #colbreak() B. #pagebreak() C. #colbreak() D."),
            ('columns:2, header:[Title], footer:[Footer]', '#set align(right)\n#lorem(17)'),
            ('columns:2', 'A. #colbreak() #rect[Body]\n#link("https://example.org")[AV]'),
            ('columns:2', 'A. #colbreak() B. #colbreak()'),
            ('columns:1', 'Start.\n\n#columns(2, gutter:10pt)[Left. #colbreak() Right.]\n\nEnd.'),
            ('columns:1', '#rect(width:170pt,height:70pt, columns(2, gutter:8pt)[#lorem(12)])'),
            ('header:[_Thesis_ #h(1fr) Academy.], footer:[*A* #h(2fr) _Right._]',
             "First#pagebreak()Next"),
            ('header:[#h(4pt)], footer:[_A_ #h(1fr) _B_]', "First#pagebreak()Next"),
            ('header:[#set text(8pt)\n#smallcaps[Academy] #h(1fr) _Exercise 3_], '
             'footer:[#align(right)[#smallcaps(all:true)[Draft]]]', 'First#pagebreak()Next'),
            ('header:[#set text(20pt)\n], numbering:"1 / 1"', "A#pagebreak()B"),
            ('numbering:"i / i", number-align:top + right, footer:[#align(center)[Tail AV]]',
             "#pagebreak()".join(["Body."] * 12)),
            ('numbering:"1 of 1", number-align:left, footer:none, header:[*Résumé*]', "A"),
            ('numbering:"A.", number-align:top, header-ascent:15%, footer-descent:4pt, '
             'footer:[#text(9pt,red)[To be continued.]]', "A#pagebreak()B"),
            ('numbering:"1", header:[#align(right)[Café.]]',
             '#set text(14pt)\n#link("https://example.org")[AV]#pagebreak()To.'),
            ('numbering:"1", margin:(x:5%+1em), flipped:true',
             '#set page(width:250pt,margin:(left:20pt))\n#set text(12pt)\nOne'),
            ('numbering:"(1)", header:[AV]', '#table(columns:2,' + '[AV],[To],' * 14 + ')'),
            ('numbering:"1", header:[To]', 'Math $x/2$#pagebreak()Next $y$'),
            ('margin:17pt',
             '#let next-chapter()={[#metadata(none)<lo>]; pagebreak(to:"odd"); [#metadata(none)<hi>]}\n'
             '#set par(leading:0.78em,spacing:0.78em,first-line-indent:12pt,justify:true)\n'
             '#outline(title:[Chapters])\n#pagebreak(to:"odd",weak:true)\n'
             '#show heading.where(level:1):it=>{\n'
             '  next-chapter()\n  let number=if it.numbering!=none {[Chapter]}\n'
             '  v(5%)\n  text(2em,weight:700,block([#number #it.body]))\n  v(1.25em)\n}\n'
             '#show heading:set text(11pt,weight:400)\n= Monday\nNotes\n\n= Friday\nDiary'),
            ('margin:18pt', 'Start\n#pagebreak(weak:true)\n#v(5pt)\n#pad(2pt,[Padded])\n'
             '#set page(width:210pt)\n#v(9pt)\n#rect[Box]\n'
             '#pagebreak(to:"odd",weak:true)\n#v(0.75em)\n#table(columns:2,[A],[B])'),
            ('margin:14pt', 'Act one\n#divider()\nAct two'),
            ('margin:17pt', '#show divider:set align(center)\n'
             '#show divider:set line(length:50%,stroke:1pt+blue)\n'
             '#show divider:set block(above:6pt,below:8pt)\nA\n#divider()\nB'),
            ('margin:15pt', '#show divider:set align(center)\n#show divider:block[∗ ∗ ∗]\nA\n#divider()\nB'),
            ('margin:20pt', '#let end=linebreak(justify:true)\nShort _line._ #end\nA B C ! #end\nLast.'),
            ('margin:23pt', '#show heading:it=>it.body\n= X\n\nNew paragraph.\n'
             '#show heading: it=>block(it.body)\n= Blocky\nMore text.'),
            ('margin:20pt', '#page(width:220pt,height:250pt,margin:15pt)[\n'
             '#set text(10pt)\n#set par(justify:true)\n#lorem(35)\n]'),
            ('margin:20pt', '#show heading:it=>it.body\n= Title\nWords on the same line.'),
            ('header:context {let i=here().page(); '
             'if query(heading).any(h=>h.location().page()==i) {[Chapter]} else {[Body]}}',
             '#pagebreak()\n'.join(f'= Part {i}\nText\n' for i in range(9))+'#pagebreak()Last page'),
            ('header:context [Page #here().page() / #query(heading).len()], '
             'footer:context [#query(selector(heading).before(here())).len()]',
             '= Intro\nA#pagebreak() B#pagebreak()\n= End\nC'),
            ('header:context {let i=here().page(); '
             'if query(heading).any(it=>it.location().page()==i) {return}; '
             'let prev=query(selector(heading).before(here())); if prev!=() {prev.last().body}}',
             '= First\nA\n#pagebreak()\nB\n#pagebreak()\n= Last\nC'),
            ('footer:context {set text(size:8pt); grid(columns:(1fr,1fr,1fr),[],'
             'align(center)[Team],align(right)[#counter(page).display("1 of 1",both:true)])}',
             'Hello#pagebreak()Second'),
            ('header:context {let i=here().page(); grid(columns:(1fr,10fr,1fr),'
             'align:(left,center,right),if calc.even(i) [#i],'
             'if calc.even(i) {text(style:"italic",[Name])} else {smallcaps[Title]},'
             'if calc.odd(i) [#i])}', 'Hello#pagebreak()Second'),
            ('margin:20pt',
             '#let blank()={let i=here().page(); query(<lo>).zip(query(<hi>)).any('
             '((a,b))=>a.location().page() < i and i < b.location().page())}\n'
             '#set page(header:context {if blank(){return}; let i=here().page(); [Page #i]})\n'
             'A\n\n#metadata(none)<lo>\n#pagebreak(to:"odd")\n#metadata(none)<hi>\nB'),
            ('margin:20pt',
             '#let main(body)={set page(header:[Start]); [Cover]; pagebreak(to:"odd"); body}\n'
             '#show: main\nBody'),
            ('header:context if here().page() == 1 { text(size: 9pt, [Sender]) }, '
             'footer:context if calc.even(here().page()) [Left] else [Right]',
             'A#pagebreak() B#pagebreak(to:"odd") C#pagebreak() D'),
            ('numbering:"1 / 1", header:context { if here().page() >= 2 [More] }',
             'A#pagebreak() B#pagebreak()\n#counter(page).update(1)\nC#pagebreak() D'),
            ('numbering:"1", header:context if (counter(page).get().at(0)==1) [First] else [Next], '
             'footer:context if calc.even(counter(page).get().first()) [Even] else [Odd]',
             'A#pagebreak()\n#counter(page).update(1)\nB#pagebreak()C'),
            ('numbering:"1 / 1", footer:context if here().page() > 1 [Page #counter(page).display("1")]',
             '#let skip = 5\n#counter(page).update(n => n + skip)\n'
             'Sheet #context here().page()\n#pagebreak()A#pagebreak()B#pagebreak()\n'
             '#counter(page).step()\nC'),
            ('numbering:"i / i"', 'First#pagebreak()\n#counter(page).update(n => (n * 2,))\n'
             '#set page(numbering:"1 / 1")\nSecond#pagebreak()Third'),
            ('numbering:"i / i"', 'A#pagebreak()\n#set page(numbering:"1 / 1")\n'
             '#counter(page).update(8)\nB#pagebreak() C'),
            ('numbering:"1", number-align:top+center', '#counter(page).update(5)'),
            ('numbering:"1 / 1", number-align:top+center',
             'A#pagebreak()\n#counter(page).update(8)\nB#pagebreak() C'),
            ('numbering:"1 / 1", number-align:top+center',
             '#counter(page).update(8)\n#set page(margin:28pt)\n#counter(page).update(5)\nB#pagebreak() C'),
            ('width:208pt', '#par[Hello #parbreak() World]\n\n#par[#parbreak() Again]'),
            ('numbering:"1"', '#let name = [First]\n'
             '#set page(header:context if here().page() != 2 { text(size:9pt, name) })\n'
             '#let name = [Second]\nA#pagebreak() B\n#set page(width:210pt)\nC'),
            ('margin:12pt', 'One.\n\n#v(1fr)\n\nTwo.\n\n#v(2fr)\n\nThree.'),
            ('margin:12pt', 'First.\n#align(center + horizon)[Middle.]\n'
             '#align(right + bottom)[Last.]'),
            ('numbering:"1 / 1"', 'A#pagebreak()\n#v(1fr)\n#set page(width:200pt)\nB'),
            ('margin:12pt', '#set par(first-line-indent: 1em)\n'
             'First.\n\nSecond *bold* paragraph.\n\n= Heading\nThird.\n\nFourth.'),
            ('margin:12pt', '#set par(justify:true, first-line-indent:(amount:12pt, all:true))\n'
             '#lorem(35)\n\nText with $x/2$ and *bold* words.'),
            ('margin:12pt', '#set par(hanging-indent:0.6em + 4pt)\n'
             'Here are some words. A fox jumps over a fence and runs out of sight.\n\n'
             '#set par(justify:true, first-line-indent:(amount:8pt, all:true))\n'
             'A sentence with *bold* words, a formula $x^2$ and more text.\n\n#lorem(35)'),
            ('width:207pt, height:233pt, margin:17pt',
             '#set par(linebreaks:"simple", justify:true)\n#lorem(25)\n\n'
             '#set par(linebreaks:"optimized", justify:false)\n#lorem(25)\n\n'
             '#set par(linebreaks:auto, justify:true)\n#lorem(25)'),
            ('width:164pt, height:117pt, margin:12pt',
             '#set par(justify:true)\n#lorem(35)\n\n'
             '#set text(costs:(hyphenation:1000%, runt:0%))\n#lorem(35)\n\n'
             '#set text(costs:(widow:0%, orphan:0%))\n#lorem(35)'),
            ('width:205pt, height:199pt, margin:16pt',
             '#set par(justify:true, justification-limits:(spacing:(min:90%, max:110%)))\n'
             'Some small words #text(15pt)[in a different size] and more text.\n\n#lorem(38)'),
            ('margin:12pt', '#set block(above:1em + 3pt, below:0.5em)\n'
             'Above.\n\n#block[Inside.]\n\n#raw("data", block:true)\n\n'
             '#block(above:auto)[Next.]\n\n$ x+y $\n\nEnd.'),
            ('margin:12pt', '#set block(spacing:7pt)\n'
             'First.\n\n1. Item\n  - Nested\n  - More\n2. Last\n\n'
             '#[#set block(above:2em, below:3pt)\n#line(length:100%)]\n\nEnd.'),
            # The explicit gap was consumed on the old page. Moving the
            # whole paragraph must not insert the gap again at the top.
            ('width:227pt, height:151pt, margin:13pt',
             '#set text(size:11pt)\n#set par(justify:true, first-line-indent:1em)\n'
             '- First\n- Second\n\nThis first paragraph is sufficient.\n\n$ x+y=z $\n\n'
             '- First\n- Second\n\n#v(2pt)\n#lorem(9)'),
        ]:
            with self.subTest(options=options):
                self.src.write_text(PAGE + f"#set page({options})\n" + body, encoding="utf-8")
                data = self.compile("native")
                if not (TYPST and fitz):
                    continue
                with fitz.open(stream=data, filetype="pdf") as actual, \
                        fitz.open(stream=self.compile("reference"), filetype="pdf") as expected:
                    for (c, a), (d, b) in zip(geometry(actual), geometry(expected), strict=True):
                        self.assertEqual(c, d)
                        for x, y in zip(a, b, strict=True):
                            self.assertAlmostEqual(x, y, delta=0.01)

    @unittest.skipUnless(fitz and TYPST, "requires Typst and PyMuPDF")
    def test_automatic_page_destinations_and_preview(self):
        self.src.write_text(
            '#set page(width:auto,height:auto,margin:16pt)\n#set heading(numbering:"1.")\n'
            '= First <top>\n#link(<end>)[Continue]\n#pagebreak()\n'
            '= A longer heading <end>\nBack to @top.\n\nMore text.',
            encoding="utf-8")
        svg = self.src.with_suffix(".svg")
        self.compile("native", 0, "-", "--svg", svg)
        root = ElementTree.parse(svg).getroot()
        with fitz.open(stream=self.compile("native"), filetype="pdf") as got, \
                fitz.open(stream=self.compile("reference"), filetype="pdf") as want:
            self.assertEqual(got.get_toc(), want.get_toc())
            self.assertEqual(len(got), 2)
            self.assertNotEqual(got[0].rect.height, got[1].rect.height)
            self.assertAlmostEqual(float(root.attrib["width"]), max(p.rect.width for p in want), delta=.01)
            self.assertAlmostEqual(float(root.attrib["height"]), sum(p.rect.height for p in want) + 10, delta=.01)
            backgrounds = root.findall("{http://www.w3.org/2000/svg}rect")
            for i, page in enumerate(want):
                self.assertAlmostEqual(float(backgrounds[i].get("width")), page.rect.width, delta=.01)
                self.assertAlmostEqual(float(backgrounds[i].get("height")), page.rect.height, delta=.01)
                link = got[i].get_links()[0]
                self.assertEqual(link["page"], 1 - i)
                self.assertAlmostEqual(link["to"].y, 6.0, delta=.01)

    @unittest.skipUnless(fitz, "PyMuPDF required for links, labels and page geometry")
    def test_mixed_sections(self):
        self.src.write_text(
            PAGE + '#set page(numbering:"1 / 1")\n#set heading(numbering:"1.")\n'
            '= Start <first>\nSee @next.\n'
            '#page(numbering:"i",flipped:true,margin:22pt,fill:red)[\n'
            '= Detail <next>\nSee @first.\n]\n'
            'More text.', encoding="utf-8")
        svg = self.src.with_suffix(".svg")
        with fitz.open(stream=self.compile("native", 0, "-", "--svg", svg), filetype="pdf") as pdf:
            self.assertEqual([p.get_label() for p in pdf], ["1", "ii", "3"])
            self.assertEqual([(p.rect.width, p.rect.height) for p in pdf],
                             [(240, 165), (165, 240), (240, 165)])
            for i, entry in enumerate(pdf.get_toc(False)):
                link, = pdf[1-i].get_links()
                for dest in (link, entry[3]):
                    self.assertEqual(dest["page"], i)
                    self.assertAlmostEqual(dest["to"].x, [15, 22][i], delta=.01)
                    self.assertAlmostEqual(dest["to"].y, [25, 12][i], delta=.01)
        backgrounds = ElementTree.parse(svg).findall("{http://www.w3.org/2000/svg}rect")
        self.assertEqual([float(item.attrib["y"]) for item in backgrounds], [0, 175, 425])
        self.assertEqual([item.attrib["fill"].lower() for item in backgrounds],
                         ["white", "rgb(255,65,54)", "white"])

    @unittest.skipUnless(fitz, "PyMuPDF required for PDF labels and outlines")
    def test_pdf_labels_and_bookmarks(self):
        self.src.write_text('#set page(numbering:"i / i")\n#set heading(numbering:"— 1 —")\n'
                            '= Café\nText.#pagebreak()\n= Été', encoding="utf-8")
        with fitz.open(stream=self.compile("native"), filetype="pdf") as pdf:
            self.assertEqual([p.get_label() for p in pdf], ["i", "ii"])
            self.assertEqual([entry[1] for entry in pdf.get_toc()], ["— 1 — Café", "— 2 — Été"])
        self.src.write_text('#set page(numbering:"i")\nFirst.#pagebreak()\n'
                            '#counter(page).update(4)\nNext.#pagebreak()Last.')
        with fitz.open(stream=self.compile("native"), filetype="pdf") as pdf:
            self.assertEqual([p.get_label() for p in pdf], ["i", "iv", "v"])

    def test_unicode_label_prefix_and_suffix(self):
        for pattern, label in (("— 1 —", "— 1 —"), ("– 1", "– ")):
            self.src.write_text(f'#set page(numbering:"{pattern}")\nBody', encoding="utf-8")
            self.assertIn(b"/P (\xfe\xff" + label.encode("utf-16-be") + b")", self.compile("native"))

    @unittest.skipUnless(TYPST and shutil.which("pdftotext"), "requires Typst and Poppler")
    def test_rotated_watermark_extraction(self):
        self.src.write_text(
            '#set page(background:rotate(24deg,text(18pt,fill:red)[*CONFIDENTIAL*]))\nX',
            encoding="utf-8")

        def extract(engine):
            return subprocess.run(
                ["pdftotext", "-layout", "-", "-"], input=self.compile(engine),
                check=True, timeout=10, capture_output=True).stdout

        self.assertEqual(extract("reference"), extract("native"))

    def test_centered_page_layers(self):
        self.src.with_name("mark.svg").write_text(
            '<svg xmlns="http://www.w3.org/2000/svg" width="40" height="12">'
            '<rect width="40" height="12" fill="#335577"/></svg>', encoding="utf-8")
        self.src.write_text(
            '#set page(width:221pt,height:197pt,margin:(left:27pt,right:13pt,y:35pt),\n'
            ' header:[Header], footer:[Footer], foreground:[End],\n'
            ' background:rotate(24deg,text(18pt,fill:rgb("FFCBC4"))[*DRAFT*]))\n'
            'AV WA\n#pagebreak()\n#rect(fill:red,width:100%,height:90pt)\n'
            '#set page(width:260pt,foreground:none,background:image("mark.svg",width:50%))\n'
            'Text', encoding="utf-8")
        svg = self.src.with_suffix(".svg")
        data = self.compile("native", 0, "-", "--svg", svg)
        doc = ElementTree.parse(svg)
        labels = doc.findall(".//{*}text[@transform]")
        self.assertEqual([node.text for node in labels], ["DRAFT", "DRAFT"])
        image, = doc.findall(".//{*}image")
        self.assertEqual(float(image.get("x")), 65)
        self.assertEqual(float(image.get("width")), 130)
        if fitz and TYPST:
            from check_math import differences
            with (fitz.open(stream=data, filetype="pdf") as actual,
                  fitz.open(stream=self.compile("reference"), filetype="pdf") as expected):
                self.assertEqual(len(actual), 3)
                differences(expected, actual, pixels=True)

    def test_invalid_page_layer(self):
        for side in ("background", "foreground"):
            with self.subTest(side=side):
                self.src.write_text(f"#set page({side}:auto)\nText", encoding="utf-8")
                self.compile("native", 1)
                if TYPST:
                    self.compile("auto", 1)

    def test_page_sized_blocks(self):
        # The title grid, its centered column and the frame labels use the
        # actual page, including the counter reset after the unnumbered cover.
        self.src.write_text("""#set page(width:320pt,height:190pt,margin:12pt)
#set text(size:14pt)
#set par(leading:0.72em)
#show strong:set text(fill:navy)
#show link:set text(fill:teal)
#show link:underline
#block(width:100%,height:100%)[
  #align(left+horizon)[
    #block(width:260pt)[
      #rect(width:36pt,height:5pt,fill:teal,radius:2pt)
      #v(4pt)
      #text(26pt,weight:"bold")[Field Notes]
      #v(9pt)
      #grid(columns:(1fr,1fr),gutter:8pt,
        [#text(9pt)[AUTHOR] #v(2pt) #text(11pt,weight:"medium")[Sam]],
        [#text(9pt)[YEAR] #v(2pt) #text(11pt)[2026]],
      )
    ]
  ]
  #place(bottom+left)[#text(9pt)[North]]
]
#counter(page).update(0)
#pagebreak()
#block(width:100%,height:100%)[
  *Read* #link("https://example.org")[the notes].
  #place(bottom+right)[#context counter(page).display("01")]
]
#pagebreak(weak:true)
#block(width:100%,height:100%)[
  #align(center+horizon)[#block(width:170pt)[#rect(width:75pt,height:22pt)[End]]]
  #place(bottom+right)[#context counter(page).display("01")]
]
""", encoding="utf-8")
        data = self.compile("native")
        if TYPST and fitz:
            from check_math import differences
            with (fitz.open(stream=self.compile("reference"), filetype="pdf") as ref,
                  fitz.open(stream=data, filetype="pdf") as actual):
                self.assertEqual(len(actual), 3)
                differences(ref, actual, pixels=True)
                for i, label in ((1, "01"), (2, "02")):
                    self.assertIn(label, actual[i].get_text())
                self.assertEqual(actual[1].get_links()[0]["uri"], "https://example.org")

    def test_placed_counter_after_an_inserted_page(self):
        self.src.write_text("""#set page(width:184pt,height:135pt,margin:9pt)
#block(width:100%,height:100%)[Title]
#pagebreak()
An inserted sheet.
#pagebreak()
#block(width:100%,height:100%)[Body
#place(bottom+right)[#context counter(page).display("01")]]
""", encoding="utf-8")
        data = self.compile("native")
        if fitz:
            with fitz.open(stream=data, filetype="pdf") as actual:
                self.assertEqual(len(actual), 3)
                self.assertIn("03", actual[2].get_text())
                if TYPST:
                    from check_math import differences
                    with fitz.open(stream=self.compile("reference"), filetype="pdf") as ref:
                        differences(ref, actual, pixels=True)

    def test_page_block_limits(self):
        cover = "#block(width:100%,height:100%)[#align(horizon)[Cover]]\n"
        for suffix in ("#v(4pt)", "Trailing text", "#counter(page).update(0)",
                       "#counter(page).update(0)\nMore text\n#pagebreak()\nBody"):
            with self.subTest(suffix=suffix):
                self.src.write_text(PAGE + cover + suffix, encoding="utf-8")
                self.compile("native", 1)
                got = self.compile("auto")
                if TYPST:
                    assert_same_pdf(self, got, self.compile("reference"))

    def test_metadata_filtered_margins(self):
        helper = ('#let marked(name) = query(metadata.where(value:name))'
                  '.any(el => el.location().page() == here().page())\n')
        for src in (
            helper + '#set page(footer:context {if not marked("cover") {'
                     'align(center,counter(page).display("1 / 1",both:true))}})\n'
                     '#metadata("cover")\nOpening.\n#pagebreak()\nSecond.\n#pagebreak()\nThird.',
            helper + '#set page(header:context {if marked("intro") {[First]} else {[Later]}})\n'
                     '#let intro-page() = context { metadata("intro"); [Title] }\n'
                     '#intro-page()\n#pagebreak()\nBody.',
            '#set page(footer:context align(right,counter(page).display("I")))\n'
            'Sheet one.\n#pagebreak()\nSheet two.',
            '#let mark = metadata("green")\n'
            '#set page(header:context query(metadata.where(value:"green")).len())\n'
            '#mark\nA.\n#pagebreak()\n#mark\nB.',
        ):
            with self.subTest(src=src):
                self.src.write_text(PAGE + src, encoding="utf-8")
                data = self.compile("native")
                if TYPST and fitz:
                    from check_math import differences
                    with (fitz.open(stream=data, filetype="pdf") as actual,
                          fitz.open(stream=self.compile("reference"), filetype="pdf") as expected):
                        differences(expected, actual, pixels=True)
        for expr in ('query(metadata.where(other:"x")).len()',
                     'query(metadata.where(value:2)).len()',
                     'align(center,counter(page).display(both:1))'):
            with self.subTest(expr=expr):
                self.src.write_text(PAGE + "#set page(footer:context " + expr + ")\nBody.",
                                    encoding="utf-8")
                self.compile("native", status=1)

    def test_framed_margins(self):
        self.src.write_text(
            '#set text(6pt)\n#set page("iso-b7",margin:auto,header:rect(fill:aqua)[Header],'
            'footer:rect(fill:aqua)[Footer])\n#set rect(width:100%,height:100%,inset:4pt)\n'
            '#rect(fill:aqua.lighten(40%))', encoding="utf-8")
        svg = self.src.with_suffix(".svg")
        data = self.compile("native", 0, "-", "--svg", svg)
        labels = ElementTree.parse(svg).findall(".//{*}text")
        self.assertEqual([node.text for node in labels], ["Header", "Footer"])
        if fitz and TYPST:
            with (fitz.open(stream=data, filetype="pdf") as actual,
                  fitz.open(stream=self.compile("reference"), filetype="pdf") as expected):
                for dpi in (72, 144, 216):
                    self.assertTrue(actual[0].get_pixmap(dpi=dpi).samples ==
                                    expected[0].get_pixmap(dpi=dpi).samples, dpi)

    def test_conditional_image_header(self):
        self.src.with_name("logo.svg").write_text(
            '<svg xmlns="http://www.w3.org/2000/svg" width="40" height="12">'
            '<rect width="40" height="12" fill="#335577"/></svg>', encoding="utf-8")
        self.src.write_text(
            '#let logo = image("logo.svg",width:35%,alt:"Logo")\n'
            '#set par(spacing:0.55em,justify:true)\n'
            '#set page(width:275pt,height:245pt,margin:(x:20pt,y:56pt),columns:2,\n'
            ' header:context {if counter(page).get().first() == 1 {align(center,logo)} else [\n'
            '  #pad(right:-1em)[#align(end,image("logo.svg",width:page.width/5,alt:"Mark"))]\n'
            '  #line(length:100%,stroke:0.4pt)\n'
            ' ]})\n'
            'First.\n#pagebreak()\nNext.\n#pagebreak()\nLast.', encoding="utf-8")
        svg = self.src.with_suffix(".svg")
        data = self.compile("native", 0, "-", "--svg", svg)
        images = ElementTree.parse(svg).findall(".//{*}image")
        self.assertEqual([node.get("aria-label") for node in images], ["Logo", "Mark", "Mark"])
        if TYPST and fitz:
            with fitz.open(stream=data, filetype="pdf") as actual, \
                    fitz.open(stream=self.compile("reference"), filetype="pdf") as expected:
                self.assertEqual(len(actual), 3)
                for a, b in zip(actual, expected, strict=True):
                    self.assertTrue(a.get_pixmap(dpi=144).samples == b.get_pixmap(dpi=144).samples)

    def test_stack_letterhead(self):
        # A reusable header is measured against the actual margin,
        # including after an inherited page-width change.
        self.src.with_name("logo.svg").write_text(
            '<svg xmlns="http://www.w3.org/2000/svg" width="20" height="13">'
            '<rect width="20" height="13" fill="#c23555"/></svg>', encoding="utf-8",
        )
        self.src.write_text(
            '#set page(width:255pt,height:255pt,margin:(x:15pt,y:56pt))\n'
            '#let mark = move(dy:2pt,image("logo.svg",height:19pt,alt:"Red logo"))\n'
            '#let head = [\n'
            '  #stack(dir:ltr,align(bottom+left,stack(spacing:2pt,"École","Office")),\n'
            '    align(bottom+right,mark))\n'
            '  #v(-4pt)\n'
            '  #line(length:100%,stroke:0.4pt)\n'
            ']\n'
            '#set page(header:head,footer:[#stack(dir:ltr,[AV],align(right,"End"))])\n'
            '#set heading(numbering:"P1.")\n= One <a>\n== Two <b>\n'
            'See @a, @b and #numbering("P1.",3,2).\n#pagebreak()\n= New\nText.\n'
            '#set page(width:275pt)\n= Other\n#stack(dir:ltr,[AV],align(bottom+right,mark))',
            encoding="utf-8",
        )
        svg = self.src.with_suffix(".svg")
        data = self.compile("native", 0, "-", "--svg", svg)
        images = ElementTree.parse(svg).findall(".//{*}image")
        self.assertEqual([node.get("aria-label") for node in images], ["Red logo"] * 4)
        if TYPST and fitz:
            with fitz.open(stream=data, filetype="pdf") as actual, \
                    fitz.open(stream=self.compile("reference"), filetype="pdf") as expected:
                self.assertEqual(len(actual), 3)
                for a, b in zip(actual, expected, strict=True):
                    self.assertTrue(a.get_pixmap(dpi=144).samples == b.get_pixmap(dpi=144).samples)

    def test_stack_validation_and_source_protection(self):
        logo = self.src.with_name("logo.svg")
        picture = b'<svg xmlns="http://www.w3.org/2000/svg" width="6" height="6"><rect width="6" height="6"/></svg>'
        logo.write_bytes(picture)
        self.src.write_text(PAGE + '#set page(header:[#stack(image("logo.svg"))])\nBody.', encoding="utf-8")
        self.compile("native", 2, "-", "--svg", logo)
        self.assertEqual(logo.read_bytes(), picture)
        for source in (
            '#let unused = stack(move(image("logo.svg"),image("logo.svg")))\nX',
            '#let unused = stack(align(left, image("missing.svg")))\nX',
            '#let unused = [#stack(image("logo.svg",height:-1pt))]\nX',
            '#stack(dir:ltr,[AV],move(dx:-6pt,image("logo.svg")))',
            '#set line(stroke:red)\n#set page(header:[#stack([AV]) #line()])\nBody.',
            '#set page(header:[#stack([AV]) #line()])\n#set line(stroke:red)\nBody.',
            '#set page(header:[#stack(align(left,align(right,"Conflict")))])\nBody.',
        ):
            with self.subTest(source=source):
                self.src.write_text(PAGE + source, encoding="utf-8")
                self.compile("native", 1)
        # Stored image values require an existing file. Unused content
        # does not need to decode the bytes or load a PDF resource.
        logo.write_bytes(b"invalid")
        self.src.write_text(PAGE + '#let unused = [#stack(image("logo.svg"))]\nBody.', encoding="utf-8")
        self.assertNotIn(b"/Subtype /Image", self.compile("native"))

    def test_refusal_before_writing(self):
        # A wrapped header can only be detected after body pagination.
        self.src.write_text(PAGE + '#set page(numbering:"1",header:[A\\ B])\nBody', encoding="utf-8")
        target = self.src.with_suffix(".pdf")
        target.write_bytes(b"old")
        self.compile("native", 1, target)
        svg = target.with_suffix(".svg")
        svg.write_bytes(b"old")
        self.compile("typst", 1, target, "--svg", svg, "--typst", self.src.with_suffix(".missing"))
        self.assertEqual(svg.read_bytes(), b"old")
        self.assertEqual(target.read_bytes(), b"old")
        got = self.compile("auto")
        if TYPST:
            assert_same_pdf(self, got, self.compile("reference"))
        self.src.write_text('#set page(numbering:"1",number-align:top+bottom)\nA', encoding="utf-8")
        self.compile("native", 1, target)
        self.compile("auto", 1, target)
        if TYPST:
            self.compile("reference", 1)
        self.assertEqual(target.read_bytes(), b"old")


if __name__ == "__main__":
    unittest.main()
