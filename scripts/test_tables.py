"""Table, grid and shape regressions. Optional Typst and PyMuPDF check cells and rules."""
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
PAGE = "#set page(width:200pt, height:160pt, margin:8pt)\n"


CALLOUT = """#block(fill:navy, stroke:2pt + navy, radius:5pt, breakable:false)[
  #block(width:100%, inset:(x:1em,y:0.5em), fill:navy, radius:(top:5pt))[
    #text(fill:white, weight:"bold")[Receipt]
  ]
  #v(-1.1em)
  #block(width:100%, inset:1em, fill:white, radius:(bottom:5pt))[
    First #h(1fr) 12
    #line(start:(-1em,0pt), end:(100% + 1em,0pt), stroke:(paint:navy,dash:"dashed"))
    Total #h(1fr) 12
  ]
]"""


def geometry(page):
    # Reading a single origin per line would miss shifts between columns.
    for block in page.get_text("rawdict")["blocks"]:
        for line in block.get("lines", ()):
            for span in line["spans"]:
                for ch in span["chars"]:
                    if not ch["c"].isspace():
                        yield ch["c"], (*ch["origin"], span["size"], span["color"], span["flags"])
    # Compare rules separately. Writers can emit them in different orders.
    rules, fills, curves = [], [], set()
    for shape in page.get_drawings():
        if shape["fill"]:
            fills.append((*shape["rect"], *shape["fill"]))
        for kind, *points in shape["items"]:
            if kind == "c":
                # A filled outline may appear as two coincident paths.
                curves.add(tuple(v for point in points for v in point))
            elif kind == "l" and shape["color"] is not None:
                (x, y), (u, v) = points
                rules.append((min(x, u), min(y, v), max(x, u), max(y, v),
                              shape["width"], *shape["color"]))
            elif kind == "re" and shape["color"]:
                rules.append((*shape["rect"], shape["width"], *shape["color"]))
    for curve in sorted(curves, key=lambda c: tuple(round(x, 2) for x in c)):
        yield "curve", curve
    for rule in sorted(rules, key=lambda r: tuple(round(x, 2) for x in r)):
        yield "rule", rule
    for fill in sorted(fills, key=lambda r: tuple(round(x, 2) for x in r)):
        yield "fill", fill


class TableTests(unittest.TestCase):
    def setUp(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.src = Path(tmp.name, "main.typ")
        self.env = {k: v for k, v in os.environ.items()
                    if not k.startswith(("TYPST_", "TYPRST_"))}
        self.env.update(TYPST_IGNORE_SYSTEM_FONTS="true", SOURCE_DATE_EPOCH="1700000000")
        if TYPST:
            self.env["TYPRST_TYPST"] = str(Path(TYPST).resolve())

    def compile(self, engine, status=0, preview=None):
        args = [TYPST, "compile"] if engine == "reference" else [BIN, "compile", "--engine", engine]
        if preview:
            args.extend(["--svg", preview])
        env = alone(self.env) if engine == "auto" else self.env
        p = subprocess.run([*args, self.src, "-"], capture_output=True, timeout=10, env=env)
        self.assertEqual(p.returncode, status, p.stderr)
        self.assertNotIn(b"blood trap:", p.stderr)
        if status:
            self.assertFalse(p.stdout)
        else:
            self.assertTrue(p.stdout.startswith(b"%PDF-"))
        return p.stdout

    def test_fractional_column_gutter_and_cell_gaps(self):
        for src in (
            '#grid(columns:6,rows:3cm,gutter:1fr,[A #parbreak() B],[A #v(0pt) B],'
            '[A #v(10pt) B],[A #v(0pt,weak:true) B],[A #v(40%,weak:true) B],[A #v(1fr) B])',
            '#set table(column-gutter:2fr)\n'
            '#table(columns:(1fr,2fr,1fr),rows:64pt,inset:3pt,fill:(aqua,yellow),'
            '[A #v(1fr) B #v(2fr) C],[#v(1fr) X],[Y #v(1fr)],[AA],[BB],[CC])',
            '#set grid(gutter:1fr)\n#grid(columns:3,rows:54pt,align:center+bottom,'
            '[A #v(1fr) #v(0pt,weak:true) B],[C],[D])',
            '#grid(columns:(110pt,120pt), column-gutter:1fr, [A], [B])',
        ):
            with self.subTest(src=src):
                self.src.write_text(PAGE + src + '\nAfter.', encoding="utf-8")
                preview = self.src.with_suffix(".svg")
                pdf = self.compile("native", preview=preview)
                words = [e.text for e in ElementTree.parse(preview).findall(".//{*}text")]
                self.assertIn("A", words)
                self.assertIn("After.", words)
                if TYPST and fitz:
                    from check_math import differences
                    with (fitz.open(stream=self.compile("reference"), filetype="pdf") as ref,
                          fitz.open(stream=pdf, filetype="pdf") as native):
                        differences(ref, native, pixels=True)
        for src in ('#grid(columns:2,gutter:1fr,[A],[B],[C])',
                    '#grid(columns:2,[A #v(1fr) B],[C])',
                    '#table(columns:2,rows:14pt,[A #v(1fr) B],[C])'):
            self.src.write_text(PAGE + src, encoding="utf-8")
            self.compile("native", status=1)

    def test_full_width_block_text(self):
        for src in (
            'Before.\n#block(width:100%,breakable:false,context {'
            'block(width:100%,spacing:0pt,inset:0pt,stroke:black,radius:5pt,fill:white)['
            '#block(width:100%,spacing:0pt,inset:(x:1em,y:0.65em),'
            'align(start,text(black,block(spacing:0pt,width:100%,[Hello]))))]})\nAfter.',
            '#show heading: set text(13pt)\n'
            '#block(width:100%,above:1.5em,below:1.5em)[#set par(justify:false,leading:0.6em)\n'
            '#align(center)[#text(14pt)[Notes]]\n#v(1em)\n#align(center)[Author]]\nAfter.',
            'Before.\n#block(width:100%)[#set par(justify:true,leading:0.6em)\n'
            'A simple paragraph with enough words to occupy several short lines on this page.]\nAfter.',
            '#block(width:100%,above:1em,below:1.2em)[#set text(size:10pt)\n'
            '#align(center)[*Summary*]\n#v(0.4em)\n'
            '#pad(x:2em)[#set par(justify:true,first-line-indent:1.5em,leading:0.58em)\n'
            'A short opening paragraph sets the context for this example.]]\nFollowing.',
        ):
            with self.subTest(src=src):
                self.src.write_text(PAGE + src, encoding="utf-8")
                data = self.compile("native")
                if TYPST and fitz:
                    from check_math import differences
                    with (fitz.open(stream=data, filetype="pdf") as actual,
                          fitz.open(stream=self.compile("reference"), filetype="pdf") as expected):
                        differences(expected, actual, pixels=True)

    def test_inline_placed_mark(self):
        helper = '#let mark(..args) = {box(place(..args));sym.wj;h(0pt,weak:true)}\n'
        for body in (
            "A placed #mark(square(),dy:2pt)\nsquare in my text.",
            "AV #mark(circle(radius:5pt,fill:blue),dy:-4pt) AV to test.",
            "#set align(right)\nA #mark(rect(width:6pt,height:8pt),dx:4pt) Wa.",
            "An overlay #box(place(square(size:7pt),dy:1pt)) here.",
        ):
            with self.subTest(body=body):
                self.src.write_text(PAGE + helper + body, encoding="utf-8")
                preview = self.src.with_suffix(".svg")
                pdf = self.compile("native", preview=preview)
                text = "".join(ElementTree.parse(preview).getroot().itertext())
                self.assertEqual(text.count("\u2060"), int("#mark(" in body))
                if TYPST and fitz:
                    from check_math import differences
                    official = self.compile("reference")
                    with (fitz.open(stream=official, filetype="pdf") as ref,
                          fitz.open(stream=pdf, filetype="pdf") as native):
                        differences(ref, native, pixels=True)
                    if shutil.which("pdftotext"):
                        command = ["pdftotext", "-layout", "-", "-"]
                        self.assertEqual(subprocess.check_output(command, input=official),
                                         subprocess.check_output(command, input=pdf))
        for body in ("A #mark(square())", "A #mark(square()) *Style*",
                     "A #mark(circle()) #text(11pt)[Word]", "A #sym.wj B",
                     "A #box(place([Words])) here.", "A #box(place(dx:10%,square())) B"):
            with self.subTest(body=body):
                self.src.write_text(PAGE + helper + body, encoding="utf-8")
                self.compile("native", status=1)

    def test_inset_panels_and_math(self):
        for src in (
            """#set page(width:340pt,height:218pt,margin:10pt)
#set par(leading:0.72em)
#grid(columns:(1fr,1fr),gutter:8pt,
  [
   - One
   - Two],
  [#block(width:100%,radius:6pt,stroke:(left:3pt+teal,rest:1pt+silver),inset:8pt,fill:white)[
     #text(15pt,weight:"bold")[A note]
     #v(5pt)
     The shelf has two books.
  ]],
)
#block(width:100%,radius:7pt,stroke:(top:4pt+orange,rest:1pt+navy),inset:6pt,fill:white)[
  #text(16pt)[Balance]
  #v(3pt)
  $ y = a + b x $
]
""",
            '#set page(width:13.333in,height:7.5in,margin:(x:0.8in,y:0.6in))\n'
            '#set text(size:18pt)\n#set par(leading:0.72em)\n'
            '#block(width:100%, inset:(x:0.28in,y:0.22in), fill:white, radius:8pt,'
            'stroke:(left:5pt+teal,rest:1pt+red))[#text(15pt)[Example]\n'
            '#v(0.08in)\n$ y = beta_0 + beta_1 x $]\n'
            'Independent values $beta_0$ and $beta_1$ follow.',
            PAGE + '$ x_1 = 5 $\n#block(width:120pt, inset:3pt, fill:silver)['
            '$ x^2 + frac(a, b) $]\nAfter $x^2$.',
        ):
            with self.subTest(src=src):
                self.src.write_text(src, encoding="utf-8")
                preview = self.src.with_suffix(".svg")
                data = self.compile("native", preview=preview)
                ElementTree.parse(preview)
                if TYPST and fitz:
                    from check_math import differences
                    expected = self.compile("reference")
                    with (fitz.open(stream=expected, filetype="pdf") as ref,
                          fitz.open(stream=data, filetype="pdf") as actual):
                        differences(ref, actual, pixels=True)
                    if shutil.which("pdftotext"):
                        def text(pdf):
                            return subprocess.run(["pdftotext", "-layout", "-", "-"], input=pdf,
                                                  capture_output=True, check=True, timeout=10).stdout
                        self.assertEqual(text(expected), text(data))

    def test_per_side_borders(self):
        for count, src in (
            (2, '#rect(stroke:(right:2pt,left:red))[Two sides]'),
            (1, '#rect(width:40pt,height:40pt,radius:20pt,stroke:(x:1pt,y:1.5pt))'),
            (4, '#rect(width:75pt,height:35pt,radius:8pt,'
                'stroke:(left:5pt+blue,right:1pt+teal,rest:1pt+red))'),
            (4, '#set rect(stroke:4pt)\n'
                '#rect(radius:(left:5pt,top-right:20pt,bottom-right:10pt),'
                'stroke:(left:red,top:yellow,right:green,bottom:blue))'),
            (4, '#set rect(stroke:(x:navy,y:teal))\n#rect(stroke:2pt,radius:4pt)'),
            (2, '#block(stroke:(left:(paint:navy,thickness:2pt,dash:"solid"),'
                'rest:(paint:olive,thickness:2pt,dash:"solid")),radius:6pt)[Body]'),
        ):
            with self.subTest(src=src):
                self.src.write_text(PAGE + src, encoding="utf-8")
                preview = self.src.with_suffix(".svg")
                pdf = self.compile("native", preview=preview)
                paths = ElementTree.parse(preview).findall(".//{*}path")
                self.assertEqual(len(paths), count)
                if TYPST and fitz:
                    from check_math import differences
                    with (fitz.open(stream=self.compile("reference"), filetype="pdf") as ref,
                          fitz.open(stream=pdf, filetype="pdf") as native):
                        differences(ref, native, pixels=True)
        for src in ('#rect(stroke:(right:2pt,left:red),radius:4pt)[Mixed]',
                    '#rect(stroke:(left:red,right:blue,unknown:red))',
                    '#rect(stroke:(left:(dash:"dashed"),right:teal))'):
            self.src.write_text(PAGE + src, encoding="utf-8")
            self.compile("native", status=1)

    def test_transformed_box_order(self):
        # The upper half of the second row covers part of the preceding line.
        mark = '#box(rotate(-90deg, origin:left+top, circle(radius:8pt,fill:teal)))'
        for src in (
            f'A {mark} B\n\n{mark} {mark}\n\nAfter.',
            '#set text(spacing:8pt)\n#let sq = square.with(width:8pt)\n'
            '#box(sq()) #box(rotate(30deg,origin:center,sq())) '
            '#box(rotate(30deg,origin:top+left,sq())) #box(scale(x:130%,y:80%,sq()))',
            'A #box(skew(ax:17deg,ellipse(width:15pt,height:8pt,fill:yellow))) '
            '#box(rotate(45deg,reflow:true,square(size:15pt,fill:blue))) '
            '#box(rotate(30deg,rect(width:12pt,height:9pt,stroke:navy))) B',
        ):
            with self.subTest(src=src):
                self.src.write_text(PAGE + src, encoding="utf-8")
                preview = self.src.with_suffix(".svg")
                pdf = self.compile("native", preview=preview)
                root = ElementTree.parse(preview)
                self.assertEqual(len(root.findall(".//*[@transform]")), 3)
                if mark in src:
                    elements = [e.tag.split("}")[-1] for e in root.getroot()]
                    self.assertLess(elements.index("text"), elements.index("path"))
                if TYPST and fitz:
                    from check_math import differences
                    with (fitz.open(stream=self.compile("reference"), filetype="pdf") as ref,
                          fitz.open(stream=pdf, filetype="pdf") as native):
                        differences(ref, native, pixels=True)
        for src in ('#box(rotate(20deg,rect[Words]))', mark + ' #box[Words]'):
            self.src.write_text(PAGE + src, encoding="utf-8")
            self.compile("native", status=1)

    def test_repeated_table_footer(self):
        page = '#set page(width:245pt,height:110pt,margin:10pt)\n'
        rows = ''.join(f'[n{n}],[{n}],' for n in range(1, 8))
        table = ('table(columns:2,fill:(_,y)=>if y==0 {yellow},'
                 'table.header([Item],[AV]),' + rows + 'table.footer([_Total_],[TW]))')
        # Each fragment uses the original column widths. Header, body and
        # footer can all have independent kerning adjustments.
        for source, headers, footers in (
            ('#show figure:set block(breakable:true)\n#figure(' + table + ',caption:[Results])', 3, 3),
            ('#import table: footer\n#' + table.replace('table.footer(', 'footer('), 3, 3),
            ('#' + table.replace('table.footer(', 'table.footer(repeat:false,'), 2, 1),
            ('#' + table.replace('table.header(', 'table.header(repeat:false,'), 1, 2),
            ('#' + table.replace('table.footer([_Total_],[TW])', 'table.footer([Total],[$a/b$])'), 3, 3),
            ('#' + table.replace('table', 'grid').replace('columns:2,', 'columns:2,inset:5pt,'), 3, 3),
        ):
            with self.subTest(source=source):
                self.src.write_text(page + source + '\nTail.', encoding="utf-8")
                preview = self.src.with_suffix(".svg")
                pdf = self.compile("native", preview=preview)
                words = [e.text for e in ElementTree.parse(preview).findall(".//{*}text")]
                self.assertEqual(words.count("Item"), headers)
                self.assertEqual(words.count("Total"), footers)
                self.assertEqual(words.count("n7"), 1)
                if TYPST and fitz:
                    from check_math import differences
                    with (fitz.open(stream=self.compile("reference"), filetype="pdf") as ref,
                          fitz.open(stream=pdf, filetype="pdf") as native):
                        differences(ref, native, pixels=True)

    @unittest.skipUnless(TYPST and fitz, "requires Typst and PyMuPDF")
    def test_table_caption_starts_its_own_page(self):
        from check_math import differences
        self.src.write_text(
            '#set page(width:245pt,height:110pt,margin:10pt)\n'
            '#show figure.where(kind:table):set block(breakable:true)\n'
            '#figure(table(columns:1,table.header[Item],[A],[B],[C],table.footer[Total]),'
            'caption:[Totals])', encoding="utf-8")
        with (fitz.open(stream=self.compile("reference"), filetype="pdf") as ref,
              fitz.open(stream=self.compile("native"), filetype="pdf") as native):
            self.assertEqual(len(native), 2)
            self.assertNotIn("Item", native[1].get_text())
            self.assertIn("Totals", native[1].get_text())
            differences(ref, native, pixels=True)

    def test_footer_limits(self):
        for body in (
            '#table(columns:2,[A],[B],table.footer[X])',
            '#table(columns:1,table.footer[X],[A])',
            '#table(columns:1,[A],table.footer[X],table.footer[Y])',
            '#table(columns:1,[A],grid.footer[X])',
            '#table(columns:1,[A],table.footer(repeat:1,[X]))',
            '#table(columns:1,[A],table.footer([X],[Y]))',
            '#table(columns:1,[A],table.footer[#link("https://example.org")[X]])',
            '#set page(height:45pt,margin:6pt)\n#table(table.header[A],[X],table.footer[Y])',
            '#show figure:set block(breakable:true)\n#figure([Body],caption:[X])',
        ):
            with self.subTest(body=body):
                self.src.write_text(PAGE + body, encoding="utf-8")
                self.compile("native", 1)

    def test_rotated_table(self):
        preview = self.src.with_suffix(".svg")
        for body in (
            '#show table.cell.where(y:0): set text(weight:"bold")\n'
            '#rotate(-90deg,reflow:true,table(columns:(1fr,auto),'
            'table.header([Head],[Date]),[Hello],[April]))',
            '#align(center)[#rotate(90deg,reflow:true,table(columns:2,'
            'fill:(x,y)=>if x==y {yellow},[X],[Y],[Z],[A]))]',
            '#rotate(90deg,reflow:true,grid(columns:(auto,auto),inset:4pt,'
            'stroke:navy,[Item],[AV],[Book],[CK]))',
        ):
            with self.subTest(body=body):
                self.src.write_text(PAGE + body, encoding="utf-8")
                pdf = self.compile("native", preview=preview)
                doc = ElementTree.parse(preview)
                self.assertEqual(len(doc.findall(".//{*}text[@transform]")), 4)
                self.assertTrue(doc.findall(".//{*}path[@transform]"))
                if TYPST and fitz:
                    from check_math import differences
                    with (fitz.open(stream=self.compile("reference"), filetype="pdf") as ref,
                          fitz.open(stream=pdf, filetype="pdf") as native):
                        differences(ref, native, pixels=True)

    def test_table_turn_limits(self):
        for body in (
            '#rotate(45deg,reflow:true,table(columns:2,[A],[B]))',
            '#rotate(90deg,reflow:true,table(columns:1,[$x$]))',
            '#rotate(90deg,reflow:true,table(columns:1,[#link("https://example.org")[X]]))',
            '#rotate(90deg,reflow:true,table(columns:400pt,[Too wide]))',
        ):
            with self.subTest(body=body):
                self.src.write_text(PAGE + body, encoding="utf-8")
                self.compile("native", 1)

    @unittest.skipUnless(TYPST and fitz, "requires Typst and PyMuPDF")
    def test_padded_heading_destinations(self):
        from check_math import differences
        from check_public import links_match

        for body in (
            '#page(flipped:true)[#pad(x:8%,y:3pt)[= Report\nBody]]',
            '#set heading(numbering:"1.")\n#pad(left:9pt,top:4pt)[= Memo <a>\nSummary.]\nSee @a.',
        ):
            with self.subTest(body=body):
                self.src.write_text(PAGE + body, encoding="utf-8")
                with (fitz.open(stream=self.compile("reference"), filetype="pdf") as ref,
                      fitz.open(stream=self.compile("native"), filetype="pdf") as native):
                    self.assertTrue(links_match(ref, native))
                    differences(ref, native, pixels=True)
                    self.assertEqual(ref.get_toc(), native.get_toc())
                    for doc in (ref, native):
                        self.assertEqual(len(doc.get_toc()), 1)
                    for a, b in zip(ref.get_toc(False)[0][3]["to"], native.get_toc(False)[0][3]["to"]):
                        self.assertAlmostEqual(a, b, delta=0.01)

    @unittest.skipUnless(TYPST and fitz, "requires Typst and PyMuPDF")
    def test_padded_grid(self):
        from check_math import differences
        from check_public import links_match

        for body in (
            '#pad(bottom:-0.3em, grid(columns:(auto,1fr), '
            'align(left)[*Project* \\ _Office_], align(right)[Today \\ _Town_]))',
            '#let entry(name, office:"", date:"") = pad(bottom:-0.3em, '
            'grid(columns:(auto,1fr), align(left)[#strong[#name] \\ #emph[#office]], '
            'align(right)[#emph[#date]]))\n#entry("Title")\n- A detail',
            '#let e = ""\n#grid(columns:(auto,1fr), [Head \\ #emph[#e]\\ Next], [#strong[#e]])',
            '#let e = ""\n#grid(columns:(auto,1fr), [Head \\ #emph[#e]], [#strong[#e]\n\nPost])',
            '#pad(x:4pt, y:3pt, grid(columns:(1fr,auto), align:(center,right), '
            '[Alpha], [#link("https://example.org")[Bravo]]))',
            '#pad(x:4pt, y:3pt, grid(columns:(1fr,1fr), [First], '
            'rect(width:25pt,height:10pt,fill:aqua), circle(radius:7pt,fill:navy), [Last]))',
            '#pad(bottom:-3pt, grid(columns:(auto,1fr), align(left)[Title], align(right)[Date]))\n'
            '- One\n- Two\n',
        ):
            with self.subTest(body=body):
                self.src.write_text(
                    '#set page(width:210pt,height:170pt,margin:9.2pt)\nAbove.\n' + body + '\nAfter.',
                    encoding="utf-8")
                with (fitz.open(stream=self.compile("reference"), filetype="pdf") as ref,
                      fitz.open(stream=self.compile("native"), filetype="pdf") as native):
                    self.assertTrue(links_match(ref, native))
                    differences(ref, native, pixels=True)

    def test_padded_grid_limits(self):
        for body in (
            '#pad(top:3pt, grid(columns:2,stroke:1pt,[A],[B]))',
            '#pad(bottom:-2pt, grid(columns:2,fill:red,[A],[B]))',
            '#pad(bottom:-3pt, grid(columns:2,grid.header([A],[B]),[C],[D]))',
            '#pad(bottom:-300pt, grid(columns:2,[A],[B]))',
            '#pad(top:2pt, grid(columns:2,rows:110pt,[A],[B],[C],[D]))',
        ):
            with self.subTest(body=body):
                self.src.write_text(
                    '#set page(width:210pt,height:170pt,margin:9.2pt)\n' + body, encoding="utf-8")
                self.compile("native", 1)

    @unittest.skipUnless(TYPST and fitz, "requires Typst and PyMuPDF")
    def test_cell_alignment_and_weights(self):
        from check_math import differences
        from check_public import links_match

        for body in (
            '#grid(columns:(1fr, auto), align:(left+top, right+top),\n'
            '  { text(weight:"semibold", "Title"); text(fill: blue, " and subtitle") },\n'
            '  text(size:8pt)[Today], [First line \\ second], [Last])',
            '#grid(columns:(1fr, auto), column-gutter:6pt, align:(left+horizon, right+horizon),\n'
            '  [English], text(size:8pt)[Native], [German], text(size:8pt)[Fluent])',
            '#grid(columns:(1fr, auto), column-gutter:6pt, align:(left+top, right+top),\n'
            '  [Only the first column has text], [])',
            '#table(columns:(1fr, 1fr), align:(x, y) => if x == 0 { center+bottom } else { end+horizon },\n'
            '  [A \\ B \\ C], [$a/b$], [#link("https://example.org")[Label]], [X \\ Y])',
            '#set text(weight: 600)\n#grid(columns:(auto, 1fr), align:(right+bottom, center+top),\n'
            '  [First World], [*A* \\ Longer words], [More], [Details])',
        ):
            with self.subTest(body=body):
                self.src.write_text(
                    '#set page(width:315pt,height:174pt,margin:13pt)\n' + body, encoding="utf-8")
                with (fitz.open(stream=self.compile("reference"), filetype="pdf") as ref,
                      fitz.open(stream=self.compile("native"), filetype="pdf") as native):
                    self.assertTrue(links_match(ref, native))
                    self.assertGreater(differences(ref, native, pixels=True)[0], 0)

    def test_row_spans(self):
        preview = self.src.with_suffix(".svg")
        cases = (
            '#set page(width:220pt,height:126.5pt,margin:15pt)\n'
            '#set table(align:right,fill:(_,y)=>if y==0 {luma(220)})\n'
            '#show table.cell.where(x:0): strong\n'
            '#table(columns:3,table.header([],[City],[Count]),'
            'table.cell(rowspan:6,align:horizon,fill:rgb("7ce8"),'
            'rotate(-90deg,reflow:true)[*Daily*]),'
            + ','.join(f'[A],[{n}]' for n in range(6)) + ')',
            PAGE + '#grid(columns:3,inset:4pt,stroke:0.5pt,[X],'
            'grid.cell(rowspan:2,align:horizon)[A],'
            'grid.cell(rowspan:2,align:bottom)[B],[Y])',
            PAGE + '#table(columns:2,table.cell(rowspan:2)[Merged],[A],[B])',
        )
        for i, body in enumerate(cases):
            with self.subTest(i=i):
                self.src.write_text(body, encoding="utf-8")
                pdf = self.compile("native", preview=preview)
                if i == 0:
                    doc = ElementTree.parse(preview)
                    mark, = doc.findall(".//{*}text[@transform]")
                    self.assertEqual(mark.text, "Daily")
                    self.assertEqual(len(doc.findall(".//{*}rect[@fill-opacity]")), 2)
                    self.assertIn(b"/A136 ", pdf)
                if TYPST and fitz:
                    from check_math import differences
                    with (fitz.open(stream=self.compile("reference"), filetype="pdf") as ref,
                          fitz.open(stream=pdf, filetype="pdf") as native):
                        self.assertEqual(len(native), 2 if i == 0 else 1)
                        differences(ref, native, pixels=True)

    def test_invalid_row_spans(self):
        for body in (
            PAGE + "#table(columns:2,table.cell(rowspan:0)[Invalid],[A],[B])",
            PAGE + "#grid(columns:2,grid.cell(rowspan:2)[One],grid.cell(x:0,y:1)[Two])",
        ):
            with self.subTest(body=body):
                self.src.write_text(body, encoding="utf-8")
                self.compile("native", 1)
                if TYPST:
                    self.compile("auto", 1)
                    self.compile("reference", 1)

    def test_transparent_cell_fills(self):
        self.src.write_text(
            PAGE + '#set grid(fill:(rgb("239dad50"),none))\n'
            '#grid(columns:3,inset:4pt,stroke:(x,y)=>if calc.rem(x+y,3)==0 {0.5pt},'
            '[Left],[Mid],[Right],grid.cell(fill:rgb("be3b"))[A],[B],[C])',
            encoding="utf-8")
        preview = self.src.with_suffix(".svg")
        data = self.compile("native", preview=preview)
        self.assertIn(b"/A80 ", data)
        self.assertIn(b"/A187 ", data)
        fills = ElementTree.parse(preview).findall(".//{*}rect[@fill-opacity]")
        self.assertEqual(len(fills), 4)
        self.assertEqual(sorted(round(float(x.get("fill-opacity")) * 255) for x in fills),
                         [80, 80, 80, 187])
        if TYPST and fitz:
            with (fitz.open(stream=self.compile("reference"), filetype="pdf") as ref,
                  fitz.open(stream=data, filetype="pdf") as native):
                self.assertTrue(native[0].get_pixmap(dpi=144).samples ==
                                ref[0].get_pixmap(dpi=144).samples)

    @unittest.skipUnless(TYPST and fitz, "requires Typst and PyMuPDF")
    def test_merged_cells(self):
        from check_math import differences
        from check_public import links_match

        cases = (
            '#let title = "Original"\n#let span = grid.cell(colspan:2,align:right)[#title]\n'
            '#let title = "Next"\n#grid(columns:(1fr,1fr),span,[#title],[Other])',
            '#let make(name) = table.cell(colspan:2)[#name]\n'
            '#table(columns:2,table.header(make("Stored")),[A],[B])',
            '#grid(columns:(auto, auto, auto), gutter:2pt,\n'
            '  grid.cell(colspan:3)[Title to be measured], [A], [B], [C])',
            '#table(columns:3, table.cell(colspan:2)[Title], table.vline(x:1), [C], [A], [B], [C])',
            '#grid(columns:(1fr, 2fr), fill:(x,y)=>if y==0 { yellow },\n'
            '  grid.cell(colspan:2, fill:teal)[#link("https://example.org")[Title]], [A], [B])',
            '#table(columns:(1fr, 1fr, 1fr), align:center+horizon,\n'
            '  table.cell(colspan:2,align:right)[First], [A \\ B],\n'
            '  table.cell(colspan:2,align:top)[Second], [C \\ D])',
            '#table(columns:2, table.header(table.cell(colspan:2, fill:orange)[Heading]),'
            + ','.join(['[One],[Two]'] * 18) + ')',
        )
        for body in cases:
            with self.subTest(body=body):
                self.src.write_text(PAGE + body, encoding="utf-8")
                with (fitz.open(stream=self.compile("reference"), filetype="pdf") as ref,
                      fitz.open(stream=self.compile("native"), filetype="pdf") as native):
                    self.assertTrue(links_match(ref, native))
                    self.assertGreater(differences(ref, native, pixels=True)[0], 0)

    @unittest.skipUnless(TYPST and fitz, "requires Typst and PyMuPDF")
    def test_nested_grids(self):
        from check_math import differences
        from check_public import links_match

        for body in (
            '#grid(columns:auto, fill:silver, [#set par(justify:true)\n'
            '- One two three four five six seven eight nine ten eleven twelve.\n- Last])',
            '#table(columns:1, [+ Eight nine ten.\n'
            '+ This is a longer sentence about paragraphs for a *document*.\n+ First.])',
            '#grid(columns:(1fr, 1fr), [#set par(leading:4pt)\nLonger wrapping text], [B])',
            '#grid(columns:2,[#set text(size:22pt)\nSome big words here],[Y])',
            '#table(columns:(1fr,1fr),[#text(22pt)[Some big words here]],[Y])',
            '#set par(first-line-indent:(amount:8pt,all:true))\n'
            '#grid(columns:(1fr,1fr), [First line], [First line\n\nSecond one])',
            '#set par(hanging-indent:8pt)\n#grid(columns:(1fr,1fr),'
            '[One two three four five six seven.],[One two three four five six seven.\n\nTwo.])',
            '#grid(columns:(1fr,3fr),[Side],[#grid(columns:(3fr,1fr),align:(left,right),\n'
            '  grid.cell(colspan:2)[*Title*], row-gutter:4pt, [Here], [Now])\n- One\n- Two])',
            '#set grid(gutter:3pt)\n#grid(columns:(1fr,1fr),align:(left+horizon,right),\n'
            '  [#grid(columns:(1fr,1fr),[One \\ Two],[Three])], [Last])',
            '#table(columns:(56pt,1fr),[Side],[#grid(columns:(1fr,1fr),[A $x^2$ B],'
            ' [#link("https://example.org")[Link]])])',
            '#set enum(numbering:"i.",start:2)\n'
            '#grid(columns:(1fr,1fr), [#set enum(spacing:8pt)\n+ One\n+ Two], [+ First\n+ Next])\n\n+ Last',
            '#grid(columns:(85pt,1fr), [#text(14pt)[A long title on two lines]],\n'
            '  [#set par(justify:true)\n/ Role: A\n/ #hide[Role]: B])',
        ):
            with self.subTest(body=body):
                self.src.write_text(PAGE + body, encoding="utf-8")
                with (fitz.open(stream=self.compile("reference"), filetype="pdf") as ref,
                      fitz.open(stream=self.compile("native"), filetype="pdf") as native):
                    self.assertTrue(links_match(ref, native))
                    self.assertGreater(differences(ref, native, pixels=True)[0], 0)

    @unittest.skipUnless(TYPST and fitz, "requires Typst and PyMuPDF")
    def test_cell_strokes_and_transforms(self):
        from check_math import differences

        for body in (
            '#table(columns:2,stroke:(x:none), table.header[A][B],'
            ' table.cell(stroke:orange+2pt)[First], [Second])',
            '#grid(columns:3, stroke:(rest:blue,x:1pt+red,left:0pt),'
            ' grid.cell(colspan:2,stroke:(bottom:green))[A], [B], grid.hline(stroke:1.5pt+navy),'
            ' [C], [D], [E])',
            '#set table(stroke:(x,y)=>if y==0 {(bottom:1pt)})\n'
            '#table(columns:2, [A],[B],table.cell(stroke:(left:blue))[C],[D])',
            '#table(columns:2,stroke:((left:navy), (right:teal)),[A],[B],[C],[D])',
            '#show table.cell: it => if it.x == 0 and it.y > 0 {\n'
            '  set text(style:"italic")\n  it\n} else { it }\n'
            '#show table.cell.where(y:0): strong\n'
            '#table(columns:2,stroke:(x,y)=>(top:if y>0{1pt},left:if x>0{0.8pt}),'
            ' table.header[A][B],[Cost],[Total])',
            '#show grid.cell: v => if v.x >= 1 {set text(weight:"bold"); v} else {v}\n'
            '#show grid.cell: it => if it.x == 1 {set text(weight:"medium"); it} else {it}\n'
            '#grid(columns:2,[One],[Two],[Three],[Four])',
            '#show table.cell.where(x:0): smallcaps\n#table(columns:2,[First],[Second])',
        ):
            with self.subTest(body=body):
                self.src.write_text(PAGE + body, encoding="utf-8")
                with (fitz.open(stream=self.compile("reference"), filetype="pdf") as ref,
                      fitz.open(stream=self.compile("native"), filetype="pdf") as native):
                    self.assertGreater(differences(ref, native, pixels=True)[0], 0)

    @unittest.skipUnless(TYPST and fitz, "requires Typst and PyMuPDF")
    def test_row_tracks_and_cell_positions(self):
        from check_math import differences

        for body in (
            '#set table(rows:(18pt,auto,24pt),row-gutter:(2.2pt,auto))\n'
            '#table(columns:3,stroke:(x:none),table.header[A][B][C],'
            ' [1],[2],[3],[4],[5],[6],[7],[8],[9])',
            '#grid(columns:3, rows:4, row-gutter:(2pt,auto), column-gutter:4pt,'
            ' stroke:navy, grid.cell(colspan:3)[Title], grid.cell(colspan:2)[AB],'
            ' [C], grid.cell(stroke:2pt+green)[X],grid.cell(colspan:2)[YZ])',
            '#table(columns:2,rows:19pt,align:center+horizon,row-gutter:0pt,'
            ' table.cell(x:1,y:1,stroke:red)[Last], [A],table.cell(x:1)[B],[C])',
            '#table(columns:5,table.cell(x:2,colspan:2)[One])',
            '#show table.cell.where(y:1): strong\n'
            '#table(columns:4,rows:32pt,stroke:none,'
            ' table.cell(x:1,y:1,align:center)[Two],[D \\ E],table.cell(y:1)[A],'
            ' table.cell(x:3)[D \\ E],table.cell(y:0,colspan:2)[123])',
            '#grid(columns:(1fr,1fr,1fr),fill:(x,y)=>if x==1{yellow} else if y==2{teal},'
            ' grid.cell(y:3)[One],grid.cell(y:0,colspan:2)[Hi])',
        ):
            with self.subTest(body=body):
                self.src.write_text(PAGE + body + "\n\nTail.", encoding="utf-8")
                with (fitz.open(stream=self.compile("reference"), filetype="pdf") as ref,
                      fitz.open(stream=self.compile("native"), filetype="pdf") as native):
                    self.assertGreater(differences(ref, native, pixels=True)[0], 0)

    @unittest.skipUnless(TYPST and fitz, "requires Typst and PyMuPDF")
    def test_grid_graphics(self):
        from check_math import differences

        for body in (
            '#grid(columns:4, rows:7mm, inset:1mm, stroke:.5pt+blue, align:center+horizon,'
            ' grid.cell(x:2,y:2,circle(width:5mm,fill:teal)), circle(width:5mm,fill:red),'
            ' grid.cell(x:3,polygon.regular(size:5mm,fill:orange,vertices:3)))',
            '#table(columns:2,align:center+horizon,rows:(30pt,auto),inset:1mm,'
            ' circle(fill:blue,width:12pt),rect(width:70%,fill:teal)[Word],'
            ' [More text.],rect(fill:silver,inset:1pt)[More text.])',
            '#set text(10pt)\n#table(columns:(1fr,),align:top+right,inset:2pt,'
            ' [Hello],polygon.regular(size:15pt,vertices:4,fill:navy),[Strong *word*])',
            '#grid(columns:(48pt,32pt), rows:24pt,align:bottom,'
            ' [OversizedLongWord],rect(width:100%,height:100%,fill:orange))',
            '#grid(rows:40pt, [A #rect(fill:silver)[Body] End.],square(size:8mm,fill:lime))',
            '#table(columns:2,align:right+bottom,fill:lime,rows:36pt,'
            ' [Text #block[Block]],[One],box(fill:orange,inset:1pt)[Inline],[A #box[Box] B])',
            '#table(columns:(1fr,),rows:18pt,align:horizon,'
            ' [A #block(stroke:.55pt+navy,inset:2pt)[Hi] #block(fill:blue)[Hi]],'
            ' [Text #block(fill:gray,breakable:false)[Hello]])',
            '#table(rows:10pt,align:right+bottom,[#block(stroke:.55pt+navy,inset:2pt)[Hi]])',
            '#grid(columns:(1fr,1fr),rows:35pt,align:center+horizon,'
            ' line(start:(0%,0%),end:(100%,85%),stroke:blue),[A #line(length:75%) B])',
            '#table(columns:2,line(length:65%),[B #line(angle:35deg,length:22pt)])',
            '#grid(columns:2,stroke:(x:none),inset:2pt,'
            ' [First],rect(width:26pt,height:19pt,stroke:(paint:blue,dash:"dashed")),'
            ' [Next], $ sqrt(2) / 12 a^3 $)',
        ):
            with self.subTest(body=body):
                self.src.write_text(PAGE + body + "\n\nTail.", encoding="utf-8")
                with (fitz.open(stream=self.compile("reference"), filetype="pdf") as ref,
                      fitz.open(stream=self.compile("native"), filetype="pdf") as native):
                    differences(ref, native, pixels=True)

    def test_grid_paint_order_and_image(self):
        from test_images import png

        self.src.with_name("sample.png").write_bytes(png())
        preview = self.src.with_suffix(".svg")
        self.src.write_text(PAGE + '#grid(columns:(1fr,1fr),rows:32pt,align:center+horizon,'
                            ' [Before],rect(width:20pt,height:8pt,fill:red),'
                            ' image("sample.png",width:16pt),[After])', encoding="utf-8")
        pdf = self.compile("native", preview=preview)
        svg = preview.read_text(encoding="utf-8")
        self.assertLess(svg.index("Before"), svg.index("rgb(255,65,54)"))
        self.assertLess(svg.index("rgb(255,65,54)"), svg.index("<image"))
        self.assertLess(svg.index("<image"), svg.index("After"))
        if TYPST and fitz:
            from check_math import differences
            with (fitz.open(stream=self.compile("reference"), filetype="pdf") as ref,
                  fitz.open(stream=pdf, filetype="pdf") as native):
                differences(ref, native, pixels=True)
                self.assertEqual(ref[0].get_image_info()[0]["bbox"], native[0].get_image_info()[0]["bbox"])

    def test_invalid_cells(self):
        for body in (
            "#grid(columns:2, grid.cell(colspan:0)[X])",
            "#grid(columns:2, [A], grid.cell(colspan:2)[X])",
            "#table(columns:2, grid.cell[Wrong parent])",
            "#table(columns:2, table.cell(colspan:3)[X])",
            "#table(columns:2,table.cell(x:2)[Outside])",
            "#grid(columns:3,grid.cell(x:1,y:0)[A],grid.cell(x:0,y:0,colspan:2)[B])",
            "#grid(columns:2,[A],[B],grid.cell(y:0)[No room])",
            "#let discarded = grid.cell(y:-1)[X]\nBody.",
            "#let discarded = table.cell(colspan:0)[X]\nBody.",
            "#let discarded = table.cell[#unknown]\nBody.",
            "#table(stroke:(x:none, other:blue),[A])",
            "#table(stroke:(x,y)=>if y==0 {true},[A])",
            "#table(columns:2,stroke:(x,y)=>if x==1 {true},[Implicit cell])",
            "#let unused = table.cell(stroke:(x:true))[Cell]\nBody.",
        ):
            with self.subTest(body=body):
                self.src.write_text(body, encoding="utf-8")
                self.compile("native", 1)
                if TYPST:
                    self.compile("reference", 1)
                    self.compile("auto", 1)

    def test_cell_types(self):
        for kind in ("table", "grid"):
            for value in ("1", "2.5", "true", "auto", "15pt", "30%"):
                with self.subTest(kind=kind, value=value):
                    self.src.write_text(f"#{kind}({value})", encoding="utf-8")
                    self.compile("native", 1)
                    if TYPST:
                        self.compile("reference", 1)
                        self.compile("auto", 1)

    def test_fill_on_an_implicit_cell(self):
        # The missing fourth cell still calls the fill function.
        self.src.write_text("#table(columns:2, fill:(x,y)=>if x==1 and y==1 {1}, [A],[B],[C])",
                            encoding="utf-8")
        self.compile("native", 1)
        if TYPST:
            self.compile("reference", 1)
            self.compile("auto", 1)

    def test_align_on_an_implicit_cell(self):
        for rule in ("x=>right", "(x,y)=>if x==1 and y==1{none}else{right}"):
            with self.subTest(rule=rule):
                self.src.write_text(f"#table(columns:2,align:{rule},[A],[B],[C])", encoding="utf-8")
                self.compile("native", 1)
                if TYPST:
                    self.compile("reference", 1)
                    self.compile("auto", 1)

    @unittest.skipUnless(fitz and TYPST, "requires PyMuPDF and Typst")
    def test_grid_fill_intersections(self):
        # Several neighboring cells meet between pixels. A different paint
        # order can change the color even with matching rectangles.
        self.src.write_text("#set page(width:160pt,height:110pt,margin:4pt)\n"
                            "#grid(columns:3,fill:(x,y)=>if x==1 or y==0 {luma(127)} else {green},"
                            "[X],[Y],[Z],[W1],[Q2])", encoding="utf-8")
        with fitz.open(stream=self.compile("native"), filetype="pdf") as got, \
                fitz.open(stream=self.compile("reference"), filetype="pdf") as want:
            self.assertTrue(got[0].get_pixmap(dpi=144).samples == want[0].get_pixmap(dpi=144).samples)

    def test_tint_across_page_breaks(self):
        preview = self.src.with_suffix(".svg")
        self.src.write_text(PAGE + '#table(columns:2, fill:(_,y)=>if y==0 {rgb("#dce8ff")},'
                            + "[A], [B]," * 20 + ")", encoding="utf-8")
        self.compile("native", preview=preview)
        rects = ElementTree.parse(preview).findall("{http://www.w3.org/2000/svg}rect")
        self.assertGreater(sum(r.get("stroke") == "#bbb" for r in rects), 1)
        self.assertEqual(sum(r.get("fill") == "rgb(220,232,255)" for r in rects), 2)

    def test_spot_color_separations_and_preview(self):
        inks = '#let p = color.spot("PANTONE 2221 C", rgb("#239dad"))\n'
        bodies = (
            '#square(fill:p.tint(100%))\n#square(fill:p.tint(70%))\n#square(fill:p.tint(40%))',
            '#let q = color.spot("PANTONE 2221 C", rgb("#239dad"))\n'
            '#set rect(fill:p.tint(20%))\n#rect()\n#rect(fill:q.tint(70%))\n#rect(fill:none)',
            '#rect(fill:color.spot("DefaultRGB",aqua).tint(50%))\n'
            '#rect(fill:color.spot("Ink1",red).tint(45%))\n'
            '#rect(fill:color.spot("A /100% (B)#<>[]",blue).tint(80%))',
            '#square(fill:p.tint(0%))\n#pagebreak()\n#circle(fill:p.tint(13.4%),stroke:blue)',
            '#rect(fill:p.tint(40%))\n#rect(fill:gradient.linear(red,blue))\n#rect(fill:red)',
        )
        preview = self.src.with_suffix(".svg")
        for i, body in enumerate(bodies):
            with self.subTest(body=body):
                self.src.write_text(PAGE + inks + body, encoding="utf-8")
                pdf = self.compile("native", preview=preview)
                self.assertEqual(pdf.count(b"[/Separation "), 3 if i == 2 else 1)
                self.assertIn(b"/DefaultRGB [/ICCBased ", pdf)
                if i == 0:
                    self.assertIn(b"/Ink1 [/Separation /PANTONE#202221#20C ", pdf)
                    self.assertIn(b"/Ink1 cs 0.7019608 scn", pdf)
                    fills = [r.get("fill") for r in ElementTree.parse(preview).findall("{*}rect")
                             if r.get("stroke") != "#bbb"]
                    self.assertEqual(fills, ["rgb(35,157,173)", "rgb(101,186,198)", "rgb(167,216,222)"])
                if i == 2:
                    self.assertIn(b"/Ink1 [/Separation /DefaultRGB ", pdf)
                    self.assertIn(b"/Ink2 [/Separation /Ink1 ", pdf)
                    self.assertIn(b"/A#20#2F100#25#20#28B#29#23#3C#3E#5B#5D ", pdf)
                if TYPST and fitz:
                    with (fitz.open(stream=pdf, filetype="pdf") as got,
                          fitz.open(stream=self.compile("reference"), filetype="pdf") as want):
                        self.assertEqual(len(got), len(want))
                        for a, b in zip(got, want):
                            self.assertTrue(a.get_pixmap(dpi=144).samples == b.get_pixmap(dpi=144).samples)

    def test_spot_color_invalid_and_unverified(self):
        inks = '#let p = color.spot("Blue", rgb("#239dad"))\n'
        for paint in ('p', 'p.tint(-1%)', 'p.tint(101%)', 'p.tint(0.4)', 'p.tint(20)',
                      'p.tint(value:40%)', 'p.tint(20%,5%)', 'p.tint(1%).tint(1%)',
                      'color.spot("X", cmyk(0%,20%,30%,0%)).tint(5%)',
                      'color.spot("X", luma(80)).tint(5%)', 'color.spot("X", rgb("#1112")).tint(5%)',
                      'color.spot("All", red).tint(80%)', 'color.spot("", red).tint(80%)',
                      'color.spot("Blue", red).tint(80%)'):
            with self.subTest(paint=paint):
                self.src.write_text(PAGE + inks + '#square(fill:p.tint(25%))\n#square(fill:' +
                                    paint + ')', encoding="utf-8")
                self.compile("native", 1)

    def test_process_paint(self):
        # The PDF keeps each process component. Only the preview passes
        # through the pinned profile. Exercise 0, 255 and rounding ties.
        inks = ('#let sky = cmyk(27%,0%,3%,5%)\n'
                '#let dark = cmyk(10%,30%,50%,70%)\n')
        bodies = (
            '#square(fill:sky,stroke:2pt+dark)',
            '#circle(fill:sky,stroke:(paint:dark,dash:"dashed"))',
            '#rect(fill:dark,stroke:2pt+sky,radius:(top:3pt))',
            '#line(length:70%,stroke:2pt+sky)',
            '#set rect(fill:dark)\n#rect()\n#rect(fill:sky,radius:4pt)',
            '#polygon(fill:sky,stroke:2pt+dark,(0pt,0pt),(12pt,20pt),(36pt,15pt))',
            '#grid(columns:2,[#circle(fill:sky)], [#square(fill:dark)])',
            '#block(fill:sky,stroke:dark,inset:1pt)[Process]',
            '#square(fill:cmyk(100%,100%,100%,100%),stroke:cmyk(0%,0%,0%,0%))',
        )
        preview = self.src.with_suffix(".svg")
        for body in bodies:
            with self.subTest(body=body):
                self.src.write_text(PAGE + inks + body, encoding="utf-8")
                pdf = self.compile("native", preview=preview)
                if body == bodies[0]:
                    self.assertIn(b"0.27058825 0 0.03137255 0.050980393 k", pdf)
                    self.assertIn(b"0.101960786 0.3019608 0.5019608 0.7019608 K", pdf)
                    rect, = [r for r in ElementTree.parse(preview).findall("{*}rect")
                             if r.get("stroke") != "#bbb"]
                    self.assertEqual(rect.get("fill"), "rgb(172,216,231)")
                    self.assertEqual(rect.get("stroke"), "rgb(96,76,54)")
                if body == bodies[-1]:
                    self.assertIn(b"1 1 1 1 k", pdf)
                    self.assertIn(b"0 0 0 0 K", pdf)
                if TYPST and fitz:
                    with (fitz.open(stream=pdf, filetype="pdf") as got,
                          fitz.open(stream=self.compile("reference"), filetype="pdf") as want):
                        for dpi in (72, 144, 216):
                            self.assertTrue(got[0].get_pixmap(dpi=dpi).samples ==
                                            want[0].get_pixmap(dpi=dpi).samples)
        for body in (
            '#rect(stroke:(left:sky,right:dark))',
            '#rect(fill:gradient.linear(sky,red))',
            '#rect(fill:sky,stroke:gradient.linear(red,blue))',
            '#table(fill:sky,[Ink])',
            '#rect(fill:cmyk(-1%,0%,0%,0%))',
            '#line(stroke:-2pt+sky)',
        ):
            with self.subTest(body=body):
                self.src.write_text(PAGE + inks + body, encoding="utf-8")
                self.compile("native", 1)

    def test_rectangle_preview(self):
        preview = self.src.with_suffix(".svg")
        self.src.write_text(PAGE + "#rect(width:50%, height:24pt, fill:luma(240), stroke:2pt+blue)"
                            "A #box(fill:red, inset:2pt)[B]", encoding="utf-8")
        self.compile("native", preview=preview)
        rects = ElementTree.parse(preview).findall("{http://www.w3.org/2000/svg}rect")
        block, = [r for r in rects if r.get("fill") == "rgb(240,240,240)"]
        self.assertEqual(block.get("stroke"), "rgb(0,116,217)")
        self.assertEqual(float(block.get("stroke-width")), 2.0)
        self.assertEqual(float(block.get("width")), 92.0)
        self.assertTrue(any(r.get("fill") == "rgb(255,65,54)" for r in rects))

    def test_placement_paint_order(self):
        # The placed shape should paint over A and under the fraction bar.
        self.src.write_text(PAGE + "A\n#place(top+center,dx:3pt,dy:1pt,"
                            "rect(width:36pt,height:18pt,fill:aqua))\n$a/b$")
        preview = self.src.with_suffix(".svg")
        pdf = self.compile("native", preview=preview)
        rect, = [r for r in ElementTree.parse(preview).findall("{*}rect")
                 if r.get("fill") == "rgb(127,219,255)"]
        self.assertEqual((float(rect.get("x")), float(rect.get("y"))), (85.0, 9.0))
        if fitz:
            with fitz.open(stream=pdf, filetype="pdf") as doc:
                order = [item[0] for item in doc[0].get_bboxlog()]
                self.assertLess(order.index("fill-text"), order.index("fill-path"))
                self.assertLess(order.index("fill-path"), order.index("stroke-path"))

    @unittest.skipUnless(TYPST and fitz, "requires Typst and PyMuPDF")
    def test_float_placement(self):
        from check_math import differences
        from check_public import links_match
        from test_images import png

        self.src.with_name("sample.png").write_bytes(png())
        for body in (
            '#place(top+left,float:true)[Body]\nHi',
            '#set page(columns:2)\n#place(top+center,float:true,scope:"parent")[Title]\n'
            '#figure(table(columns:(1fr,1fr),table.header([A],[B]),[x],[y]),'
            'caption:[Values])\nAfter',
            '#lorem(42)\n#figure(placement:auto,caption:[Automatic],rect[Z])\n'
            '#place.flush()\nAfter',
            'A\n#place(auto,float:true)[Auto]\n#lorem(42)',
            '#set page(width:280pt,height:190pt,margin:12pt,columns:2)\n'
            '= Start\n#figure(placement:bottom,scope:"parent",caption:[Title],'
            'rect(width:80pt,height:166pt,fill:navy))\n#lorem(45)',
            '= Heading\n#figure(rect[Body], placement:bottom, caption:[Floating])\nText',
            '#set page(header:[Header], footer:[Footer])\n'
            '#place(right+top,float:true,clearance:5pt)[AV]\n'
            '#place(left+bottom,float:true,clearance:1em,rect[WA])\nFirst\n#lorem(25)',
            '#let note(y,body)=place(center+y,float:true,clearance:6pt,rect(body))\n'
            '#lorem(10)\n#note(bottom)[Bottom 1]\n#note(bottom)[Bottom 2]\n'
            '#lorem(40)\n#note(top)[Top]\n#lorem(10)',
            '#show figure: set place(clearance:1em)\n'
            '#figure(placement:bottom, image("sample.png", width:80pt), caption:[Title]) <fig>\n'
            'See @fig.\n#lorem(20)',
            '#set figure(placement:top)\n#lorem(42)\n'
            '#figure(caption:[Title])[Z] <note>\n#pagebreak()\nSee @note.',
            'A\n#place(left)[Label]\n#figure(placement:bottom,caption:[Title],rect[Body])\nZ',
            '#lorem(42)\n#figure(placement:bottom,caption:[Title],rect[Body])',
            '#set page(width:310pt, height:177pt, margin:12pt, columns:2)\n'
            '#place(top+center,float:true,scope:"parent",clearance:4pt)[*Title*]\n'
            '#counter(page).update(1)\n#lorem(100)',
        ):
            with self.subTest(body=body):
                self.src.write_text(
                    '#set page(width:210pt,height:140pt,margin:10pt)\n' + body, encoding="utf-8")
                preview = self.src.with_suffix(".svg")
                with (fitz.open(stream=self.compile("reference"), filetype="pdf") as ref,
                      fitz.open(stream=self.compile("native", preview=preview), filetype="pdf") as native):
                    self.assertTrue(links_match(ref, native))
                    differences(ref, native, pixels=True)
                ElementTree.parse(preview)

    def test_float_limits(self):
        for body in (
            '#place(center, float:true)[No vertical alignment yet]',
            '#place(horizon, float:true)[Center]',
            '#place(top, float:true, clearance:-2pt)[Overlap]',
            '#place(top, scope:"parent")[Missing float]',
            '#set page(columns:2)\nLater\n#place(top,float:true,scope:"parent")[Title]',
            '#set page(columns:2)\n#place(top,float:true)[Column]',
            '#set page(width:210pt,height:140pt,margin:10pt,columns:2)\n'
            '#place(top,float:true,scope:"parent")[Title]\n'
            '#figure(table(columns:2,table.header([A],[B]),[x],[y],[x],[y],[x],[y],'
            '[x],[y]),caption:[Table])',
            '#place(top,float:true)[Body]\nText #footnote[Note]',
            '#block(width:100pt,height:50pt,place(top,float:true)[Inside])',
            '#figure(placement:bottom,caption:[Caption], [#link("https://example.org")[Text]])',
        ):
            with self.subTest(body=body):
                self.src.write_text(PAGE + body, encoding="utf-8")
                self.compile("native", 1)

    def test_placement_image(self):
        from test_images import png

        self.src.with_name("sample.png").write_bytes(png())
        self.src.write_text(PAGE + '#place(top+right, dx:-4pt, dy:2pt,'
                            'image("sample.png",width:32pt))\nUnmoved')
        preview = self.src.with_suffix(".svg")
        pdf = self.compile("native", preview=preview)
        image, = ElementTree.parse(preview).findall("{*}image")
        self.assertEqual((float(image.get("x")), float(image.get("y"))), (156.0, 10.0))
        if fitz and TYPST:
            with (fitz.open(stream=pdf, filetype="pdf") as got,
                  fitz.open(stream=self.compile("reference"), filetype="pdf") as want):
                self.assertEqual(got[0].get_image_info()[0]["bbox"], want[0].get_image_info()[0]["bbox"])
                self.assertEqual(got[0].search_for("Unmoved"), want[0].search_for("Unmoved"))

    def test_padded_and_moved_image(self):
        from test_images import png

        self.src.with_name("sample.png").write_bytes(png())
        self.src.write_text(PAGE + '#set align(right)\n#pad(right:3pt, y:4pt,'
                            'image("sample.png",width:32pt))\n'
                            '#move(dx:-5pt,dy:1pt,image("sample.png",width:32pt))\nAfter')
        preview = self.src.with_suffix(".svg")
        pdf = self.compile("native", preview=preview)
        images = ElementTree.parse(preview).findall("{*}image")
        self.assertEqual([float(i.get("height")) for i in images], [16.0, 16.0])
        self.assertEqual([float(i.get("x")) for i in images], [157.0, 155.0])
        self.assertEqual(float(images[0].get("y")), 12.0)
        if fitz and TYPST:
            with (fitz.open(stream=pdf, filetype="pdf") as got,
                  fitz.open(stream=self.compile("reference"), filetype="pdf") as want):
                for a, b in zip(got[0].get_image_info(), want[0].get_image_info(), strict=True):
                    for x, y in zip(a["bbox"], b["bbox"]):
                        self.assertAlmostEqual(x, y, delta=0.01)
                self.assertEqual(got[0].search_for("After"), want[0].search_for("After"))

    def test_line_shadowing(self):
        self.src.write_text("#let line(x) = [#underline[#x]]\n#line[Text]")
        self.compile("native")
        # A genuine recursive reference can also follow a different word.
        self.src.write_text("#let line(x) = [#underline[#x] #line(x)]\n#line[Text]")
        self.compile("native", 1)

    def test_repeated_gradient_functions(self):
        self.src.write_text(
            PAGE + '#set rect(width:5em, height:9pt, fill:gradient.linear(red,blue))\n'
            '#rect()\n#set text(size:9pt)\n#rect()\n'
            '#rect(fill:gradient.radial(red,blue))\n#rect(width:70pt)\n'
            '#rect(fill:gradient.linear(red,green))\n'
            '#rect(fill:gradient.linear(blue,red))\n#rect()'
        )
        preview = self.src.with_suffix(".svg")
        pdf = self.compile("native", preview=preview)
        ramps = ElementTree.parse(preview).findall("{*}defs/*")
        self.assertEqual(len(ramps), 7)
        stops = [[(e.get("offset"), e.get("stop-color"))
                  for e in ramp.findall("{*}stop")] for ramp in ramps]
        self.assertTrue(stops[0])
        self.assertEqual(stops[:4], [stops[0]] * 4)
        self.assertNotEqual(stops[0], stops[4])
        self.assertNotEqual(stops[4], stops[5])
        self.assertEqual(stops[6], stops[0])
        self.assertEqual(pdf.count(b"/FunctionType 3 "), 3)
        self.assertEqual(pdf.count(b"/ShadingType 2 "), 6)
        self.assertEqual(pdf.count(b"/ShadingType 3 "), 1)
        if TYPST and fitz:
            from check_math import differences

            with (fitz.open(stream=self.compile("reference"), filetype="pdf") as ref,
                  fitz.open(stream=pdf, filetype="pdf") as native):
                self.assertFalse(native.is_repaired)
                differences(ref, native, pixels=True)

    def test_repeated_sweep_domains(self):
        self.src.write_text(
            PAGE + '#set rect(width:40pt, height:12pt, fill:gradient.conic(red,blue))\n'
            '#rect()\n#rect()\n#rect(width:70pt)\n#rect(width:70pt)'
        )
        pdf = self.compile("native")
        self.assertEqual(pdf.count(b"/ShadingType 1 "), 4)
        self.assertEqual(pdf.count(b"/FunctionType 4 "), 2)
        if TYPST and fitz:
            from check_math import differences

            with (fitz.open(stream=self.compile("reference"), filetype="pdf") as ref,
                  fitz.open(stream=pdf, filetype="pdf") as native):
                self.assertFalse(native.is_repaired)
                differences(ref, native, pixels=True)

    def test_tiling_pattern(self):
        self.src.write_text(PAGE +
            '#let pattern = tiling(size:(20pt,20pt), spacing:(4pt,0pt), '
            'relative:"parent", offset:(25%,2pt), place(dx:5pt, dy:5pt, '
            'rotate(45deg, square(size:5pt, fill:black))))\n'
            '#rect(width:100%, height:60pt, fill:pattern)\n'
            '#pagebreak()\n'
            '#circle(radius:26pt, fill:tiling(size:(8pt,8pt),circle(radius:2pt,fill:blue)))')
        preview = self.src.with_suffix(".svg")
        pdf = self.compile("native", preview=preview)
        self.assertEqual(pdf.count(b"/PatternType 1 "), 2)
        self.assertIn(b"/XStep 24 /YStep 20 /Matrix [1 0 0 -1 6 158]", pdf)
        tree = ElementTree.parse(preview)
        tiles = tree.findall(".//{*}pattern")
        self.assertEqual(len(tiles), 2)
        self.assertEqual([tiles[0].get(key) for key in ("patternUnits", "viewBox", "x", "y")],
                         ["userSpaceOnUse", "0 0 24 20", "6", "2"])
        matrix = tiles[0].find("{*}path").get("transform")
        expected = (2**-0.5, 2**-0.5, -(2**-0.5), 2**-0.5, 7.5, 7.5 - 5 * 2**-0.5)
        for num, want in zip(matrix.removeprefix("matrix(")[:-1].split(), expected, strict=True):
            self.assertAlmostEqual(float(num), want, delta=0.00001)
        for pattern in tiles:
            fill = f"url(#{pattern.get('id')})"
            self.assertEqual(sum(node.get("fill") == fill for node in tree.iter()), 1)
        if TYPST and fitz:
            from check_math import differences
            with (fitz.open(stream=self.compile("reference"), filetype="pdf") as ref,
                  fitz.open(stream=pdf, filetype="pdf") as actual):
                self.assertFalse(actual.is_repaired)
                differences(ref, actual, pixels=True)

    @unittest.skipUnless(TYPST and fitz, "requires Typst and PyMuPDF")
    def test_transformed_shapes(self):
        from check_math import differences

        for body in (
            '#rotate(45deg, origin: top + left, square(size:15pt, fill:green))',
            '#align(right)[#rotate(-32deg, reflow:true, rect(width:20pt,height:10pt,stroke:blue))]',
            '#stack(dir:ltr, [A], scale(x:-120%, y:50%, ellipse(fill:red)), [B])',
            '#place(dx:40pt, dy:3pt, skew(ax:15deg, circle(radius:6pt, fill:yellow)))',
        ):
            with self.subTest(body=body):
                self.src.write_text(PAGE + 'Above\n' + body + '\nBelow')
                with (fitz.open(stream=self.compile("reference"), filetype="pdf") as ref,
                      fitz.open(stream=self.compile("native"), filetype="pdf") as actual):
                    differences(ref, actual, pixels=True)

    def test_shared_tiles(self):
        self.src.write_text(PAGE +
            '#let lines = tiling(size:(17pt,13pt), relative:"parent", {\n'
            '  place(line(start:(0%,0%), end:(100%,100%)))\n'
            '  place(line(start:(0%,100%), end:(100%,0%)))\n'
            '})\n'
            '#let stamp(color) = tiling(size:(17pt,13pt), relative:"parent", '
            'square(size:12pt,fill:gradient.linear(color,blue)))\n'
            '#grid(columns:(1fr,1fr), rows:32pt, grid.cell(fill:lines,none),'
            'grid.cell(fill:lines,none), grid.cell(fill:stamp(red),none),'
            'grid.cell(fill:stamp(yellow),none), grid.cell(fill:stamp(red),none),'
            'rect(width:100%,height:32pt,fill:lines))')
        preview = self.src.with_suffix(".svg")
        pdf = self.compile("native", preview=preview)
        self.assertEqual(pdf.count(b"/PatternType 1 "), 3)
        self.assertEqual(pdf.count(b"/ShadingType 2 "), 2)
        tree = ElementTree.parse(preview)
        tiles = tree.findall(".//{*}pattern")
        self.assertEqual(len(tiles), 6)
        self.assertEqual(len(tiles[0].findall("{*}path")), 2)
        ids = [e.attrib["id"] for e in tree.iter() if "id" in e.attrib]
        self.assertEqual(len(set(ids)), len(ids))
        for node in tree.iter():
            fill = node.get("fill", "")
            if fill.startswith("url(#"):
                self.assertIn(fill[5:-1], ids)
        if TYPST and fitz:
            from check_math import differences
            with (fitz.open(stream=self.compile("reference"), filetype="pdf") as ref,
                  fitz.open(stream=pdf, filetype="pdf") as actual):
                self.assertFalse(actual.is_repaired)
                differences(ref, actual, pixels=True)

    def test_text_and_conic_tiles(self):
        self.src.write_text(PAGE +
            '#let tile = tiling(size:(14pt,14pt), relative:"parent", '
            'square(size:14pt,fill:gradient.conic(red,blue,red)))\n'
            '#set text(fill:tile)\nRepeating colors\n'
            '#rect(width:100%,height:30pt,fill:tile)')
        pdf = self.compile("native")
        self.assertIn(b"/FunctionType 4 ", pdf)
        self.assertIn(b"/PatternType 1 ", pdf)
        preview = self.src.with_suffix(".svg")
        self.compile("native", 1, preview=preview)
        self.assertFalse(preview.exists())
        if TYPST and fitz:
            from check_math import differences
            with (fitz.open(stream=self.compile("reference"), filetype="pdf") as ref,
                  fitz.open(stream=pdf, filetype="pdf") as actual):
                self.assertFalse(actual.is_repaired)
                differences(ref, actual, pixels=True)

    def test_tiling_limits(self):
        for body in (
            '#let unused = tiling(size:(0pt,5pt),square())\nOK',
            '#let unused = tiling(size:(1em,5pt),square())\nOK',
            '#let unused = tiling(size:(10pt,5pt),place(dx:5pt,rect()[#missing]))\nOK',
            '#let unused = tiling(size:(8pt,9pt),relative:"unknown",circle())\nOK',
            '#rect(fill:tiling(size:(9pt,8pt),[A]))',
            '#rect(fill:tiling(size:(1pt,1pt),rect(fill:tiling(size:(1pt,1pt),square()))))',
            '#rect(fill:tiling(size:(0.01pt,0.01pt), square()))',
            '#let tile=tiling(size:(12pt,12pt),circle())\n#table(table.header(table.cell(fill:tile)[A]), [B])',
            '#set text(fill:tiling(size:(10pt,10pt),relative:"self",circle()))\nABC',
            '#box(rotate(10deg, square(fill:tiling(size:(8pt,8pt),circle(radius:3pt)))))',
            '#scale(50%, rect()[Mixed])',
        ):
            with self.subTest(body=body):
                self.src.write_text(PAGE + body)
                self.compile("native", 1)

    def test_gradient_resources(self):
        self.src.write_text(
            PAGE + '#let g = gradient.linear(red, blue, angle: 45deg)\n'
            '#rect(width:40pt, height:20pt, fill:g)\n'
            '#circle(radius:16pt, fill:gradient.radial(aqua,white).repeat(3))\n'
            '#pagebreak()\n#box(width:60pt, height:30pt, fill:g)[Next]'
        )
        preview = self.src.with_suffix(".svg")
        pdf = self.compile("native", preview=preview)
        tree = ElementTree.parse(preview)
        ramps = [e for e in tree.findall("{*}defs/*") if e.tag.endswith("Gradient")]
        self.assertEqual(len(ramps), 3)
        self.assertEqual(sum(e.tag.endswith("radialGradient") for e in ramps), 1)
        self.assertIn(b"/ShadingType 2", pdf)
        self.assertIn(b"/ShadingType 3", pdf)
        for ramp in ramps:
            offsets = [float(e.get("offset")) for e in ramp.findall("{*}stop")]
            self.assertEqual(offsets, sorted(offsets))
            self.assertEqual((offsets[0], offsets[-1]), (0, 1))
            self.assertGreater(len(offsets), 3)
            self.assertEqual(sum(e.get("fill") == f"url(#{ramp.get('id')})" for e in tree.iter()), 1)

    @unittest.skipUnless(fitz and TYPST, "requires PyMuPDF and Typst")
    def test_gradient_layout_and_color(self):
        from check_math import differences

        for body in (
            "#let g = gradient.linear(red,blue,angle:29deg)\n"
            "#curve(stroke:4pt + g,curve.line((40pt,40pt)),curve.line((80pt,0pt)))\n"
            "#line(start:(15pt,4pt),end:(75pt,19pt),stroke:g + 3pt)",
            "#let g = gradient.radial(white,aqua)\n"
            "#rect(width:80pt,height:20pt,stroke:g + 4pt,radius:6pt,fill:orange)\n"
            "#polygon((12pt,16pt),(84pt,0pt),(66pt,40pt),fill:g,stroke:blue)",
            "#set text(fill:gradient.linear(red,blue))\n"
            "#let mark(word)={set text(fill:gradient.linear(..color.map.rainbow));box(word)}\n"
            "An inline #mark[example] in color.",
            "#set text(fill:gradient.radial(aqua,white))\n"
            "First #box(inset:2pt)[label] after.\n#pagebreak()\nLast page.",
            "#text(fill:gradient.linear(red,blue,angle:40deg))[Several words can span two lines.]",
            "#set square(size:28pt)\n#stack(dir:ltr,spacing:1fr,"
            "square(fill:gradient.linear(red,blue)),square(fill:gradient.linear(red,blue,dir:btt)),"
            "square(fill:gradient.linear(red,blue,angle:180deg)))",
            "#let palette = color.map.viridis\n#rect(width:93%,height:12pt,fill:gradient.linear(..palette))\n"
            "#circle(radius:31pt,fill:gradient.radial(..palette,focal-center:(10%,40%),focal-radius:5%))",
            "#let g = gradient.linear(..color.map.rainbow)\n#set rect(width:86pt,height:18pt)\n"
            "#rect(fill:g)\n#rect(fill:g.sharp(5))\n#rect(fill:g.sharp(5,smoothness:20%))",
            "#set rect(fill:gradient.radial(aqua,white).repeat(4),radius:5pt)\n"
            "#rect(width:50%,height:31pt)\n#rect(width:68%,height:38pt)",
            "#set box(fill:gradient.linear(red,blue,angle:31deg).repeat(3,mirror:true))\n"
            "This #box(inset:5pt)[label] is inline.",
            "#block(width:80%,height:30pt,fill:gradient.linear((red,0%),(green,25%),"
            "(blue,100%),space:rgb),stroke:orange)[Body]",
        ):
            with self.subTest(body=body):
                self.src.write_text(PAGE + body)
                with (fitz.open(stream=self.compile("reference"), filetype="pdf") as want,
                      fitz.open(stream=self.compile("native"), filetype="pdf") as got):
                    differences(want, got, pixels=True)

    def test_gradient_stroke_preview(self):
        self.src.write_text(
            PAGE + '#let g = gradient.linear(red, blue)\n'
            '#curve(stroke:4pt + g,curve.line((40pt,40pt)),curve.line((80pt,0pt)))\n'
            '#line(length:60pt,stroke:g+3pt)'
        )
        preview = self.src.with_suffix(".svg")
        pdf = self.compile("native", preview=preview)
        self.assertIn(b"/Pattern CS", pdf)
        tree = ElementTree.parse(preview)
        ramps = tree.findall("{*}defs/{*}linearGradient")
        self.assertEqual(len(ramps), 2)
        for ramp in ramps:
            self.assertEqual(ramp.get("gradientUnits"), "userSpaceOnUse")
            self.assertIn("scale(", ramp.get("gradientTransform"))
            path, = [p for p in tree.findall("{*}path") if p.get("stroke") == f"url(#{ramp.get('id')})"]
            self.assertIn("translate(", path.get("transform"))

    def test_conic_output_and_preview(self):
        self.src.write_text(
            PAGE + '#circle(radius:38pt,fill:gradient.conic(green,black).repeat(2,mirror:true))'
        )
        data = self.compile("native")
        self.assertIn(b"/ShadingType 1 ", data)
        self.assertIn(b"/FunctionType 4 ", data)
        preview = self.src.with_suffix(".svg")
        preview.write_text("keep")
        self.compile("native", 1, preview=preview)
        self.assertEqual(preview.read_text(), "keep")
        if TYPST:
            self.compile("auto", preview=preview)
            self.assertTrue(ElementTree.parse(preview).getroot().tag.endswith("svg"))

    @unittest.skipUnless(fitz and TYPST, "requires PyMuPDF and Typst")
    def test_conic_placement(self):
        from check_math import differences

        self.src.write_text(
            PAGE + '#set document(title:"Toolkit")\n'
            '#set square(size:40pt)\n#let stops = color.map.viridis\n'
            '#stack(dir:ltr,spacing:1fr,square(fill:gradient.linear(red,blue)),'
            'square(fill:gradient.conic(..stops,center:(20%,30%))),'
            'square(fill:gradient.radial(..stops)))\n'
            '#pagebreak()\n#circle(radius:35pt,fill:gradient.conic(..color.map.rainbow,angle:30deg))'
        )
        data = self.compile("native")
        with (fitz.open(stream=self.compile("reference"), filetype="pdf") as want,
              fitz.open(stream=data, filetype="pdf") as got):
            self.assertFalse(got.is_repaired)
            differences(want, got, pixels=True)
        if renderer := shutil.which("pdftoppm"):
            result = subprocess.run(
                [renderer, "-singlefile", "-r", "96", "-"], input=data,
                capture_output=True, timeout=10, check=True,
            )
            self.assertTrue(result.stdout.startswith(b"P6"))
            self.assertNotIn(b"Syntax Error", result.stderr)

    def test_gradient_text_resources(self):
        self.src.write_text(
            PAGE + '#set text(fill:gradient.linear(red,blue))\n'
            '#let mark(word)={set text(fill:gradient.linear(..color.map.rainbow));box(word)}\n'
            'An inline #mark[example] in color.'
        )
        preview = self.src.with_suffix(".svg")
        pdf = self.compile("native", preview=preview)
        self.assertIn(b"/Pattern cs /G", pdf)
        tree = ElementTree.parse(preview)
        ramps = tree.findall("{*}defs/{*}linearGradient")
        self.assertEqual(len(ramps), 2)
        self.assertIn("scale(200 160)", ramps[0].get("gradientTransform"))
        self.assertNotEqual(ramps[0].get("gradientTransform"), ramps[1].get("gradientTransform"))
        for ramp in ramps:
            self.assertEqual(ramp.get("gradientUnits"), "userSpaceOnUse")
            self.assertTrue(any(node.get("fill") == f"url(#{ramp.get('id')})"
                                for node in tree.findall("{*}text")))
        for content in (
            '#underline[Test]', '#hide[Test]', '#rotate(45deg)[Test]', '$x^2$',
            '#figure(rect(),caption:[Sample])', '#grid(columns:2,[One],[Two])',
        ):
            with self.subTest(content=content):
                self.src.write_text(PAGE + "#set text(fill:gradient.linear(red,blue))\n" + content)
                self.compile("native", 1)

    def test_gradient_validation(self):
        for expr in (
            "linear(red)", "linear(red,(blue,100%))", "linear((red,1%),(blue,100%))",
            "linear((red,0%),(red,30%),(blue,15%),(green,100%))",
            "linear(red,blue,angle:20pt)", "linear(red,blue,dir:left)",
            "conic(red,blue,dir:ttb)", "conic(red,blue,center:(20%,))",
            "radial(red,blue,focal-center:(10%,10%))", "radial(red,blue,radius:0%)",
            "linear(red,blue).sharp(1)", "linear(red,blue).repeat(0)",
            "linear(red,blue).sharp(8,smoothness:110%)", "linear(red,blue).repeat(100000)",
            'linear(red,blue,relative:"parent")', "linear(red.transparentize(50%),blue)",
        ):
            with self.subTest(expr=expr):
                self.src.write_text("#let unused = gradient." + expr + "\nBody")
                self.compile("native", 1)

    def test_curve_preview(self):
        self.src.write_text(
            PAGE + '#let shape = curve.with(fill: yellow, curve.move((0pt, 0pt)),\n'
            '  curve.line((24pt, 0pt)), curve.quad((0pt, 12pt), (24pt, 12pt), relative: true),\n'
            '  curve.close(mode: "straight"))\n#shape(fill-rule: "even-odd", fill: rgb("#0033ff"))',
            encoding="utf-8",
        )
        preview = self.src.with_suffix(".svg")
        self.compile("native", preview=preview)
        path, = ElementTree.parse(preview).findall("{*}path")
        self.assertEqual(path.get("d").split(), ["M8", "8", "L32", "8", "C32", "16", "40", "20", "56", "20", "Z"])
        self.assertEqual(path.get("fill-rule"), "evenodd")
        self.assertEqual(path.get("fill"), "rgb(0,51,255)")
        self.assertIsNone(path.get("stroke"))

    @unittest.skipUnless(fitz and TYPST, "requires PyMuPDF and Typst")
    def test_curve_geometry(self):
        from check_math import differences

        for body in (
            "#curve(stroke:2pt,curve.quad((20pt,40pt),(40pt,40pt),relative:true),"
            "curve.quad(auto,(40pt,-40pt),relative:true))",
            "#curve(fill:yellow, stroke:blue, curve.move((0pt,25pt)),curve.line((50pt,25pt)),"
            "curve.cubic(none,(45pt,0pt),(25pt,0pt)),curve.close())",
            "#set align(center)\n#curve(curve.cubic((20pt,130pt),(180pt,120pt),(80pt,10pt)))",
            "#curve(fill:yellow,stroke:blue,curve.cubic((88pt,-55pt),none,(45pt,-14pt)),"
            "curve.quad(none,(76pt,39pt)))",
            "#polygon((20%,0pt),(60%,0pt),(80%,1cm),(0%,1cm),fill:teal,stroke:blue)",
            "#let shape=polygon.regular(size:3em,vertices:5,fill:red)\n#set text(13pt)\n#shape",
            "#set curve(stroke:6pt+blue)\n#let parts=(curve.move((15pt,0pt)),"
            "curve.line((0pt,30pt)),curve.line((30pt,30pt)),curve.line((10pt,20pt)))\n"
            "#stack(dir:ltr, spacing:1cm, curve(stroke:(miter-limit:4),..parts),"
            "curve(stroke:(miter-limit:5),..parts))",
            "#let note=rect.with(fill:red,stroke:navy)\n#note(fill:yellow)[Override]",
        ):
            with self.subTest(body=body):
                self.src.write_text(PAGE + "Above.\n" + body + "\nBelow.", encoding="utf-8")
                with (fitz.open(stream=self.compile("reference"), filetype="pdf") as want,
                      fitz.open(stream=self.compile("native"), filetype="pdf") as got):
                    differences(want, got, pixels=True)
                    for a, b in zip(want, got, strict=True):
                        for x, y in zip(a.get_drawings(), b.get_drawings(), strict=True):
                            self.assertEqual(x["type"], y["type"])
                            for u, v in zip(x["rect"], y["rect"], strict=True):
                                self.assertAlmostEqual(u, v, delta=0.01)

    def test_curve_validation(self):
        for expr in (
            "curve.line((0pt,1))", "curve.move((0pt,1pt),relative:1)",
            "curve.cubic((12pt,20pt),auto,(30pt,25pt))", "curve.quad(auto,none)",
            'curve.close(mode:"bad")', 'curve(fill-rule:"bad",curve.line((2pt,3pt)))',
            "polygon(curve.line((0pt,1pt)))", "polygon.regular(size:30%)",
        ):
            with self.subTest(expr=expr):
                self.src.write_text(f"#let unused = {expr}\nValid text.", encoding="utf-8")
                self.compile("native", 1)
                if TYPST:
                    self.compile("reference", 1)

    def test_path_preview(self):
        preview = self.src.with_suffix(".svg")
        self.src.write_text(PAGE + "#line(start:(2pt,3pt),end:(50%,10pt),stroke:1.5pt + red)\n"
                            "#circle(radius:14pt, fill:rgb(30%,0,25%))\n"
                            "#rect(radius:15%, stroke:blue)", encoding="utf-8")
        self.compile("native", preview=preview)
        line, circle, rect = ElementTree.parse(preview).findall("{*}path")
        self.assertEqual(line.get("d").split(), ["M10", "11", "L100", "18"])
        self.assertEqual(float(line.get("stroke-width")), 1.5)
        self.assertEqual(circle.get("fill"), "rgb(77,0,64)")
        self.assertEqual(circle.get("d").count("C"), 4)
        self.assertEqual(rect.get("d").count("C"), 4)
        self.assertTrue(rect.get("d").endswith("Z"))

    @unittest.skipUnless(fitz and TYPST, "requires PyMuPDF and Typst")
    def test_stroke_rasterization(self):
        # Absolute coordinates rounded to 0.001 pt can move the entire
        # outline on fractional-size paper. Check the rendered result.
        for body in ("#rect(width:33pt,height:24pt)", "#circle(radius:18pt)",
                     '#rect(width:30pt,height:20pt,radius:2pt,stroke:(paint:red,dash:"dashed"))',
                     '#line(length:30%,angle:45deg,stroke:(thickness:2pt,cap:"round",dash:"dashed"))',
                     "#rect(width:70pt,height:32pt,radius:(top:5pt),stroke:blue,fill:silver)",
                     "#block(height:40pt,stroke:1.5pt)", "#block(width:40pt,stroke:1pt)"):
            with self.subTest(body=body):
                self.src.write_text('#set page("a7",margin:10pt)\n' + body, encoding="utf-8")
                with (fitz.open(stream=self.compile("native"), filetype="pdf") as got,
                      fitz.open(stream=self.compile("reference"), filetype="pdf") as want):
                    self.assertTrue(got[0].get_pixmap(dpi=144).samples ==
                                    want[0].get_pixmap(dpi=144).samples)

    def test_line_caps_and_dashes(self):
        preview = self.src.with_suffix(".svg")
        self.src.write_text(
            PAGE + '#set line(length:80pt,stroke:(cap:"round",paint:blue,dash:"dotted"))\n'
            '#stack(spacing:8pt,line(stroke:2pt),'
            'line(stroke:(cap:"square",dash:(array:(3pt,"dot",4pt,2pt),phase:1.5pt))))'
        )
        pdf = self.compile("native", preview=preview)
        a, b = ElementTree.parse(preview).findall("{*}path")
        self.assertEqual(a.get("stroke-linecap"), "round")
        self.assertEqual(a.get("stroke-dasharray"), "2 2")
        self.assertEqual(b.get("stroke-linecap"), "square")
        self.assertEqual(b.get("stroke-dasharray"), "3 1 4 2")
        self.assertEqual(float(b.get("stroke-dashoffset")), 1.5)
        if fitz and TYPST:
            with (fitz.open(stream=pdf, filetype="pdf") as got,
                  fitz.open(stream=self.compile("reference"), filetype="pdf") as want):
                for a, b in zip(got[0].get_drawings(), want[0].get_drawings(), strict=True):
                    self.assertEqual(a["lineCap"], b["lineCap"])
                    self.assertEqual(a["dashes"], b["dashes"])
                self.assertEqual(got[0].get_pixmap(dpi=144).samples,
                                 want[0].get_pixmap(dpi=144).samples)

    def test_single_border_callout(self):
        preview = self.src.with_suffix(".svg")
        self.src.write_text(PAGE + """#set par(justify:true)
#block(width:100%,fill:rgb("#e9f2f0"),stroke:(left:2pt+navy),radius:5pt,
       inset:(x:1em,y:0.5em),breakable:true)[
  #text(fill:navy,weight:"bold")[Question 1] — Bonus
  #parbreak()
  State the problem.
]
#block(width:100%,inset:(top:0.5em,bottom:0.5em,left:1.5em,right:1em))[
  #text(weight:"bold",style:"italic")[Solution:]
  #parbreak()
  Give a solution.
]""", encoding="utf-8")
        pdf = self.compile("native", preview=preview)
        body, border = ElementTree.parse(preview).findall("{*}path")
        self.assertEqual(body.get("fill"), "rgb(233,242,240)")
        self.assertEqual(body.get("d").count("C"), 4)
        self.assertEqual(border.get("d").count("C"), 4)
        self.assertTrue(border.get("d").endswith("Z"))
        if fitz and TYPST:
            with (fitz.open(stream=pdf, filetype="pdf") as got,
                  fitz.open(stream=self.compile("reference"), filetype="pdf") as want):
                self.assertEqual(len(got), len(want))
                for dpi in (72, 144, 216):
                    self.assertTrue(got[0].get_pixmap(dpi=dpi).samples ==
                                    want[0].get_pixmap(dpi=dpi).samples, dpi)

    def test_nested_callout(self):
        preview = self.src.with_suffix(".svg")
        self.src.write_text(PAGE + CALLOUT, encoding="utf-8")
        pdf = self.compile("native", preview=preview)
        paths = ElementTree.parse(preview).findall("{*}path")
        self.assertEqual([p.get("d").count("C") for p in paths], [4, 2, 2, 0])
        self.assertEqual(paths[-1].get("stroke-dasharray"), "3 3")
        if fitz and TYPST:
            with (fitz.open(stream=pdf, filetype="pdf") as got,
                  fitz.open(stream=self.compile("reference"), filetype="pdf") as want):
                for dpi in (72, 144, 216):
                    self.assertTrue(got[0].get_pixmap(dpi=dpi).samples ==
                                    want[0].get_pixmap(dpi=dpi).samples, dpi)

    def test_block_height_bounds(self):
        for height, margin in (("8pt", "4pt"), ("8pt", "4.1pt"), ("8.001pt", "4pt"),
                               ("160pt", "8pt")):
            with self.subTest(height=height, margin=margin):
                self.src.write_text(f"#set page(height:{height}, margin:{margin})\n"
                                    "#block(width:50%, height:10000pt, fill:red)", encoding="utf-8")
                self.compile("native", 1)

    def test_block_over_two_pages(self):
        preview = self.src.with_suffix(".svg")
        self.src.write_text(PAGE + "#set align(center)\n#block(width:50%, height:150%, fill:blue)",
                            encoding="utf-8")
        self.compile("native", preview=preview)
        rects = ElementTree.parse(preview).findall("{http://www.w3.org/2000/svg}rect")
        fills = [(float(r.get("x")), float(r.get("width")), float(r.get("height")))
                 for r in rects if r.get("fill") == "rgb(0,116,217)"]
        self.assertEqual(fills, [(54.0, 92.0, 144.0), (54.0, 92.0, 72.0)])

    def test_centered_table_rules(self):
        preview = self.src.with_suffix(".svg")
        self.src.write_text(PAGE + "#align(center)[#table(columns:(30pt,50pt), [A], [B])]",
                            encoding="utf-8")
        self.compile("native", preview=preview)
        paths = ElementTree.parse(preview).findall("{http://www.w3.org/2000/svg}path")
        self.assertTrue(any(p.get("d", "").startswith("M60 ") and "H140" in p.get("d") for p in paths))

    def test_repeat_preview(self):
        self.src.write_text(
            '#set page(width:210pt,height:160pt,margin:10pt)\n'
            'A #box(width:1fr, repeat[.]) B\n#repeat(gap:2pt)[-]')
        preview = self.src.with_suffix(".svg")
        self.compile("native", preview=preview)
        runs = [node for node in ElementTree.parse(preview).iterfind(".//{*}text")
                if node.get("letter-spacing")]
        self.assertEqual([node.text for node in runs], ["." * 70, "-" * 33])
        self.assertGreater(float(runs[0].get("letter-spacing")), 0)
        self.assertGreater(float(runs[1].get("letter-spacing")), 2)

    @unittest.skipUnless(TYPST and fitz, "requires Typst and PyMuPDF")
    def test_repeated_leader_layout(self):
        from check_math import differences

        for body in (
            'Name #box(width:1fr, repeat[.]) Date #box(width:2fr, repeat[-])',
            '#let mark = repeat(gap:1pt)[·]\nResult #box(width:1fr,mark) 72',
            'Signature #box(width:1fr)[#repeat[.]]\n\n#v(8pt,weak:true)\n#align(right)[Today]',
            '#set block(spacing:8pt)\nAbove\n#repeat[.]\nAfter',
            '#align(center)[#repeat(gap:1em,justify:false)[x]]',
            '#set page(width:1420pt,margin:10pt)\n#repeat[.]',
        ):
            with self.subTest(body=body):
                self.src.write_text(
                    '#set page(width:240pt,height:170pt,margin:10pt)\n' + body, encoding="utf-8")
                with (fitz.open(stream=self.compile("reference"), filetype="pdf") as ref,
                      fitz.open(stream=self.compile("native"), filetype="pdf") as native):
                    self.assertFalse(native.is_repaired)
                    differences(ref, native, pixels=True)

    def test_repeat_limits(self):
        for body in (
            '#repeat[Two words]', '#repeat(gap:-1pt)[.]',
            '#box(width:0fr,repeat[.])', '#box(width:1fr,repeat[.]) ' + 'word ' * 15,
            '#repeat[.]#repeat(justify:"yes")[.]', '#let unused=repeat[.] + 1',
        ):
            with self.subTest(body=body):
                self.src.write_text(PAGE + body, encoding="utf-8")
                self.compile("native", 1)

    def test_repeated_header_preview(self):
        preview = self.src.with_suffix(".svg")
        self.src.write_text(PAGE + '#table(columns:2, fill:(_,y)=>if y==0 {rgb("#dce8ff")},'
                            + 'table.header([*AV*], [*To*]),' + "[A], [B]," * 20 + ")",
                            encoding="utf-8")
        self.compile("native", preview=preview)
        rects = ElementTree.parse(preview).findall("{http://www.w3.org/2000/svg}rect")
        pages = sum(r.get("stroke") == "#bbb" for r in rects)
        self.assertGreater(pages, 1)
        self.assertEqual(sum(r.get("fill") == "rgb(220,232,255)" for r in rects), pages * 2)

    def test_header_shadowing(self):
        self.src.write_text("#let table = 1; #table(table.header([H]),[A])", encoding="utf-8")
        self.compile("native", 1)
        if TYPST:
            self.compile("reference", 1)
            self.compile("auto", 1)

    def test_rule_order_and_preview(self):
        preview = self.src.with_suffix(".svg")
        self.src.write_text(PAGE + "#set table.hline(stroke:0.6pt)\n"
                            "#table(columns:2, stroke:none, table.hline(stroke:red), "
                            "[A], table.vline(stroke:blue+2pt), [B], [C], [D])",
                            encoding="utf-8")
        native = self.compile("native", preview=preview)
        paths = ElementTree.parse(preview).findall("{http://www.w3.org/2000/svg}path")
        self.assertEqual([(p.get("stroke"), float(p.get("stroke-width"))) for p in paths],
                         [("rgb(255,65,54)", 0.6), ("rgb(0,116,217)", 2.0)])
        if not (fitz and TYPST):
            return
        for data in (native, self.compile("reference")):
            with fitz.open(stream=data, filetype="pdf") as doc:
                first, second = doc[0].get_drawings()
                self.assertAlmostEqual(first["width"], 0.6, delta=0.01)
                self.assertAlmostEqual(second["width"], 2.0, delta=0.01)

    def test_rule_limits(self):
        for source in ("#grid(columns:0, grid.vline(), [A])",
                       "#table(" + "table.hline()," * 4097 + "[A])",
                       "#table(columns:(" + "12pt," * 1024 + ")," + "table.hline()," * 1025 + "[A])"):
            self.src.write_text(source, encoding="utf-8")
            self.compile("native", 1)

    def test_line_validation(self):
        for line in ("table.hline(y:3)", "table.hline(end:0)", "table.hline(start:2,end:1)",
                     "table.vline(position:top)", "table.vline(x:2,position:right)",
                     "table.vline(stroke:auto)", "table.vline(x:1.0)"):
            with self.subTest(line=line):
                self.src.write_text(f"#table(columns:2, {line}, [A], [B])", encoding="utf-8")
                self.compile("native", 1)
                if TYPST:
                    self.compile("reference", 1)
                    self.compile("auto", 1)

    def test_shape_settings_reject_unused_invalid_options(self):
        for body in (
            "#set rect(radius:(top:4pt,left:false))", "#set square(radius:(unknown:5pt))",
            "#block(radius:(top:3pt,rest:true))", "#box(radius:())",
            "#set stack(1fr)", "#set stack(spacing:auto)", '#stack(dir:"ltr")[X]',
            "#stack(3,[X])", "#stack(dir:ltr,h(2pt,3pt),[A])",
            "#set pad(x:true)", "#set move(dx:red)", "#pad(2pt,3pt)[Body]",
            "#set grid(columns: false)", "#set table(fill: (red, 3pt))",
            "#set rect(inset: (left: false))", "#set box(stroke: auto)",
            "#set rect(stroke: red)\n#rect(stroke: 50%)[A]",
            "#set ellipse(radius:2pt)", "#set circle(radius:10pt,width:20pt)",
            '#set line(angle:12pt)', '#set line(stroke:(cap:"flat",))',
            '#set rect(stroke:(dash:"unknown",))', '#line(stroke:(dash:(phase:2pt),))',
            '#line(stroke:(paint:none,))', '#line(stroke:(dash:(1pt,"bad"),))',
            "#square(size:12pt,width:24pt)", "#line(stroke:none)",
        ):
            with self.subTest(body=body):
                self.src.write_text(PAGE + body + "\nAfter.", encoding="utf-8")
                self.compile("native", 1)
                if TYPST:
                    self.compile("reference", 1)
                    self.compile("auto", 1)

    def test_smallcaps_nonbreaking_space(self):
        preview = self.src.with_suffix(".svg")
        for body, text in (
            ("#smallcaps[North~South.]", "North\u00a0South."),
            ("#smallcaps(all:true)[Office\u00a01]", "Office\u00a01"),
            ("#set page(width:90pt)\n#smallcaps[A B C D Foo~Bar]", "Foo\u00a0Bar"),
            ("#show figure.caption:smallcaps\n#figure([A],caption:[North])", "Figure\u00a01"),
        ):
            with self.subTest(body=body):
                self.src.write_text(PAGE + body, encoding="utf-8")
                pdf = self.compile("native", preview=preview)
                self.assertIn(text, "".join(ElementTree.parse(preview).getroot().itertext()))
                if not (fitz and TYPST):
                    continue
                with (fitz.open(stream=pdf, filetype="pdf") as got,
                      fitz.open(stream=self.compile("reference"), filetype="pdf") as want):
                    self.assertIn(text, got[0].get_text())
                    self.assertTrue(got[0].get_pixmap(dpi=144).samples == want[0].get_pixmap(dpi=144).samples)

    def test_listings(self):
        code = '''```cpp
#include <iostream>
int main() {
  std::cout << "Hello!";
  return 0;
}
```'''
        listing = f'#figure({code}, caption: [A short example])'
        for body in (
            'See @program.\n' + listing + ' <program>',
            '#let program = ' + code + '\n#figure(program, caption: [Output])',
            '#figure([Foo `one`],caption:[Inline])\n' + listing,
            '#figure(rect(),caption:[Box])\n#figure(```\nA\nB\n```,caption:[Letters])\n' + listing,
            '#set par(justify:true)\n' + listing + '\n'
            '#figure(table(columns:2,table.header[A][B],[X],[$e^(i pi)+1=0$]),caption:[Data])',
        ):
            with self.subTest(body=body):
                self.src.write_text(
                    '#set page(width:270pt,height:300pt,margin:8pt)\n' + body, encoding="utf-8")
                preview = self.src.with_suffix(".svg")
                pdf = self.compile("native", preview=preview)
                self.assertIn("Listing", "".join(ElementTree.parse(preview).getroot().itertext()))
                if fitz and TYPST:
                    from check_math import differences
                    from check_public import links_match

                    with (fitz.open(stream=self.compile("reference"), filetype="pdf") as ref,
                          fitz.open(stream=pdf, filetype="pdf") as native):
                        differences(ref, native)
                        self.assertTrue(links_match(ref, native))

    def test_unsupported_highlighting(self):
        for code in ("#define GREETING 2", "/* Comment */", 'auto s = "a\\nb";',
                     "std::vector<int> v;", "int x = 0xff;", "int\tx = 3;"):
            with self.subTest(code=code):
                self.src.write_text(f"{PAGE}```cpp\n{code}\n```", encoding="utf-8")
                self.compile("native", status=1)
                got = self.compile("auto")
                if TYPST:
                    assert_same_pdf(self, got, self.compile("reference"))

    def test_figure_image_and_caption(self):
        from test_images import png

        self.src.with_name("sample.png").write_bytes(png())
        self.src.write_text(PAGE + 'See @img.\n#figure(image("sample.png", width:72pt),'
                            ' caption:[A sample.]) <img>', encoding="utf-8")
        preview = self.src.with_suffix(".svg")
        pdf = self.compile("native", preview=preview)
        svg = ElementTree.parse(preview)
        image, = svg.findall(".//{*}image")
        self.assertAlmostEqual(float(image.get("x")), 64.0)
        self.assertEqual(float(image.get("width")), 72.0)
        view, = svg.findall(".//{*}view")
        link, = svg.findall(".//{*}a")
        self.assertEqual(link.get("href"), "#" + view.get("id"))
        if not (fitz and TYPST):
            return
        with (fitz.open(stream=pdf, filetype="pdf") as got,
              fitz.open(stream=self.compile("reference"), filetype="pdf") as want):
            for a, b in zip(got, want, strict=True):
                for x, y in zip(a.get_image_info(), b.get_image_info(), strict=True):
                    for i, j in zip(x["bbox"], y["bbox"]):
                        self.assertAlmostEqual(i, j, delta=0.01)

    def test_layout(self):
        for body in (
            "#table(columns:4, fill:(x,_)=>\n if calc.odd(x){luma(240)}\n else{white},"
            "align:(x,y)=>\n if y==0{center}\n else if x==0{left}\n else{right},"
            "[], [*Q1*], [*Q2*], [*Q3*], [Sales], [10 €], [25 €], [120 €])",
            "#set align(center)\n#set grid(columns:(auto,70pt),"
            "align:(x,y)=>if y==0 {auto} else {right})\n#grid([Item],[Quantity],[A],[3],[B])",
            CALLOUT,
            '#set line(length:60%,stroke:(dash:"dashed",paint:navy))\n'
            '#show strong: set text(fill:red)\n#show table.cell.where(y:0): strong\n'
            '#block(width:100%,breakable:false)[*First* #line() Second]\n'
            '#table(columns:2,[Cell],[Data])\n#stack(dir:ltr,[*Left*],1fr,[Right])\n#line()',
            "#set rect(radius:(top-left:4pt))\n#rect[Round]",
            "#set rect(radius:(bottom-left:6pt))\n#rect(radius:(top:4pt),fill:aqua,stroke:blue)[Draft]",
            "#square(size:36pt,radius:(top:60%,bottom:50%),stroke:red)",
            "#box(inset:5pt,radius:(top-left:5pt,bottom-right:3pt),stroke:blue)[Ready]",
            "#block(inset:4pt,fill:lime,block(inset:3pt,width:100%,fill:white)[Inner])",
            "#set align(right)\n#block(inset:3pt,fill:silver)[#block(fill:aqua)[One]#block[Second]]",
            '#block[ #block(stroke:(dash:"dashed",paint:blue),inset:4pt)[First] '
            '#block(stroke:(dash:"dotted",paint:red),inset:4pt)[Second] ]',
            "#block(width:80%)[A #line(length:100%) B #line(length:75%) C]",
            "Left #h(1fr) Middle #h(2fr) Right.",
            "#set align(center+horizon)\nAbove.\n\n#stack(dir:ltr,[A],rect(width:20pt,height:35pt)[X],[B])\n\nAfter.",
            "#align(right+bottom)[#rect(width:48pt,height:32pt)[X]]",
            "#stack(dir:ltr, [AV], [Qv], [Office], [2026])",
            "#set align(right)\n#move(dx:4pt,dy:2pt)[Total]\n#pad(x:6pt)[Ready]",
            "#set par(first-line-indent:4pt)\nA.\n\n#place(top+right)[P]\n\n#place(center)[Q]\n\nB.",
            "#set par(first-line-indent:4pt)\n#place(top+right)[P]\n\nFirst paragraph.",
            "#set align(right+bottom)\n#stack(dir:rtl,[#set align(top)\nX],rect(width:30pt,height:34pt),[Y])",
            "#stack(dir:ltr,[A],[#set align(horizon)\nBeta],rect(width:30pt,height:34pt)[X])",
            "#stack(dir:ltr,align(horizon)[Mid],rect(width:25pt,height:35pt),align(bottom)[Low])",
            "#stack(dir:ttb,align(horizon)[A],rect(width:20pt,height:28pt),align(bottom)[B])",
            "Before.\n\n#stack(dir:ltr,align(bottom)[A],rect(width:24pt,height:35pt),[B])\n\nAfter.",
            "#pagebreak()\n#stack(dir:ltr,[A],align(bottom)[B])\n#pagebreak()\nEnd.",
            "Start.\n#set page(height:155pt)\n#stack(dir:ltr,align(bottom)[A],[B])\n#set page(height:120pt)\nEnd.",
            "#page[#stack(dir:ltr,align(horizon)[A],[B])]",
            "#v(0pt)\n#stack(dir:ltr,align(horizon)[A],[B])",
            "#stack(dir:ltr,align(horizon)[A],[B])\n#v(0pt)",
            "#v(1fr)\n#stack(dir:ttb,align(horizon)[A],rect(width:26pt,height:22pt),align(bottom)[B])",
            "#h(1fr).\\\nA #h(1fr) B\\\nC #h(2fr) D #h(1fr) E",
            "#pad(left:10pt,right:10pt)[PL #h(1fr) PR]",
            "#table(columns:(1fr,1fr),[A #h(1fr) B],[C #h(2fr) D])",
            "#stack(dir:rtl)[A][B][C]\n#stack(dir:direction.rtl)[A][B][C]",
            "#stack(dir:ttb,rect(width:40pt),rect(width:120pt),rect(width:90pt))",
            "#stack(dir:ltr,spacing:1fr,rect(stroke:red),rect(stroke:2pt),rect(stroke:2pt+red))",
            "#set stack(dir:ltr,spacing:4pt)\n#stack[A][B]\n#stack(dir:btt,[X],v(6pt),[Y])",
            "#stack(dir:ltr,[a],h(1fr),[b],h(1fr),[c])",
            "#stack(dir:ltr,spacing:1fr,stack([a],1fr,[b]),stack([a],v(1fr),[b]))",
            "#stack(dir:rtl,align(center,[A]),align(left,[B]),[C])",
            "#stack(dir:ltr,spacing:5pt,box(inset:2pt,fill:aqua)[Label],circle(radius:9pt))",
            "#figure(stack(dir:ltr,spacing:1em,circle(),square()),caption:[Shapes])",
            "#stack(dir:ltr,[Item],1fr,[Price])\n" * 12,
            "#figure(pad(left:10%)[X],caption:[Padded])",
            "A #box(move(dx:2pt,dy:4pt)[H]) B",
            "A #box(stroke:blue,pad(left:10%,right:3pt)[H]) B",
            "#rect(inset:0pt,fill:blue,pad(10pt,right:20pt,rect(width:20pt,height:20pt,fill:navy)))",
            '#box(width:10pt,height:5pt)"X"',
            "#box(square(size:12pt))'s",
            '#box[123]"X"',
            '#text(11pt)[#box(square(size:12pt))]A',
            '#text(fill:black)[#box(width:10pt,height:5pt)]Next',
            "#pad(5pt)[Inset]\nAfter",
            "#set pad(x:4pt)\n#pad(top:3pt,rect(width:55%)[A])",
            "#set pad(left:5pt)\n#pad(x:10%,[Wide])\n#pad(3pt)[Narrow]",
            "#set move(dx:3pt)\nA\n#move(dy:-2pt)[Moved]\nB",
            "#rect(inset:0pt,fill:gray,move(dx:4pt,dy:6pt,"
            "rect(inset:8pt,fill:white,stroke:black,[Label])))",
            "Above\n#pad(top:2pt,block(spacing:1pt,fill:silver)[X])\nBelow",
            "#place(top + center, rect(width:40pt, height:24pt)[A])\n#lorem(30)",
            "Before\n#place(right, dx:-4pt)[Side]\nAfter",
            "#set place(bottom+right)\n#place[Mark]\n#place(top+center)[Head]\nBody.",
            "#rect(width:100%,height:58pt,place(horizon+right,square()))\n"
            "#place(top+left,dx:-5pt,square(size:5pt,fill:red))",
            "#place(top+right)[Label]\n#table(columns:2,table.header[H][I],"
            + "[A],[B]," * 15 + ")",
            'First.\n#page("a7")[#place(bottom+right)[End]\nSecond.]\nLast.',
            "#set rect(radius:4pt)\n#rect[Round]",
            "#square(size:36pt)[#set align(center+horizon)\nN]",
            "#set circle(radius:14pt)\nBefore #box(circle(fill:navy)) after.",
            '#set line(length:38%,angle:3deg,stroke:(paint:navy,thickness:0.15em,dash:"dotted"))\n'
            '#line()\n#line()\n#text(14pt)[#line()]\n'
            '#[#set line(stroke:lime)\n#line()]\n#[#set line(stroke:red)\n#line()]\n'
            '#line()\n#set page(width:130pt)\n#line()',
            "#line(angle:37deg)\n#line(start:(60pt,13pt),length:25%,angle:-0.25rad)",
            "#line(length:45pt,angle:180deg)\n#line(angle:12deg,end:(70pt,6pt))",
            '#set line(stroke:(paint:navy,cap:"round",thickness:2pt,dash:"dotted"))\n'
            '#line(stroke:(paint:red,dash:"solid"))\n#line(stroke:1.4pt)',
            '#set rect(stroke:(paint:lime,thickness:2pt,join:"round"))\n#rect(stroke:red)',
            '#rect(width:80pt,height:45pt,stroke:(dash:"dash-dotted",),'
            'place(center+horizon,line(stroke:(dash:"dashed",cap:"round"))))',
            '#square(size:24pt,stroke:(:))\n#circle(radius:12pt,stroke:(:))',
            '#block(inset:4pt,stroke:(paint:navy,thickness:1pt,dash:"solid"))[Hello]',
            "#set line(stroke:1.5pt + red)\n#line(length:80%)\n"
            "#line(start:(6pt,10pt),end:(80%,2pt),stroke:blue)",
            "#let s = square(size:22pt,fill:red)\n#block(fill:aqua,inset:2pt,s)",
            "#ellipse[Text]\n#circle(fill:rgb(30%,0,25%))[A]",
            "#box(inset:4pt,radius:3pt,fill:luma(230))[Note]",
            "#block(width:75%,inset:5pt,stroke:1pt,radius:25%)[Note]",
            "#rect(width:80pt,radius:(top:5pt,bottom:7pt),stroke:(right:1.5pt+orange),fill:silver)[Note]",
            "#block(stroke:(top:navy),inset:4pt)[Name]",
            "An #box(stroke:(bottom:1pt),inset:3pt,radius:4pt)[inline] label.",
            "#set figure(gap:0.4em, numbering:\"(i)\", supplement:[Fig.])\n"
            "#show figure.caption: emph\n#figure(rect[Hi],caption:[\nA short example.\n])",
            "#show figure.where(kind:table): set figure.caption(position:top)\n"
            "#figure(table(columns:2)[A][B],caption:[Top])\n"
            "#figure(table([C]),caption:figure.caption(position:bottom,[Bottom]))",
            "#set figure.caption(separator:[ --- ])\n"
            "#figure([Plain],caption:[First])\n#figure(table([Cell]),caption:[Other])\n"
            "#figure(caption:[Second])[#rect[Body]]",
            '#figure([Hello],kind:"demo",supplement:[Demo],caption:[Intro])',
            "#show figure: set block(spacing:6pt)\n#show figure.caption: set align(start)\n"
            "Above.\n#figure(rect(width:140pt,height:16pt,fill:red),caption:[Left])\nBelow.",
            '#show figure.where(kind:table): set figure(numbering:"I")\n'
            '#show figure.where(kind:table): set figure.caption(position:top,separator:[\\ ])\n'
            '#show figure.caption: set text(8pt,fill:blue)\n#show figure.caption: set align(left)\n'
            '#show figure.caption.where(kind:table): set align(center)\n'
            '#show figure.caption.where(kind:table): smallcaps\n'
            '#figure(table([Cell]), caption:[First])\n#figure([Body], caption:[Second])',
            '#let label = [Fig.]\n#show figure.where(kind:image): set figure(supplement:label)\n'
            '#show figure.caption.where(kind:table): strong\n#figure([A], caption:[Picture])\n'
            '#figure(table([Cell]), caption:[Table])',
            '#show figure: set figure(numbering:"I")\n#set figure(numbering:"1")\n'
            '#figure([One], caption:[Roman])\n#figure([Two], numbering:"a", caption:[Latin])',
            "#show figure: align.with(left)\n#show figure: set align(right)\n"
            "#show figure.caption: it => text(8pt,it.body)\n#figure([One],caption:[Caption])",
            "#show figure.caption: pad.with(x:10%)\n#figure(rect[Map],caption:[Route])",
            "#figure(rect[Block],caption:[Caption])\n\n" * 4,
            "#set align(center)\n#table(columns:2, table.header[Heading][Name],"
            + "[A.], [Box]," * 20 + ")",
            "#align(right)[#grid(columns:2, fill: (aqua,none), gutter:3pt,"
            "align:(auto,left),[Short],[Word],[A],[B])]",
            "#align(center)[#table(columns:2, table.vline(stroke:red),"
            "[A],[$x^2$],table.hline(),[X.],[Total])]",
            "#align(right)[#table(columns:(100pt,100pt),[A],[B])]",
            "#set table(columns:2, stroke:2pt + red, inset: (y:2pt, x:4pt))\n"
            "#set table(fill: (_, y) => if y == 0 { aqua })\n"
            "#table(stroke:blue, inset:(left:1pt), table.header[A][B], [C], [D])",
            "#set grid(columns:2, gutter:8pt, align:(center, right))\n"
            "#grid(row-gutter:2pt,[Long],[Word],[A],[B])\n"
            "#set grid(row-gutter:1pt)\n#grid(gutter:4pt,[C],[D],[E],[F])",
            "#set rect(inset:0.5em,stroke:navy, width:60%)\n#set text(13pt)\n"
            "#[#set rect(stroke:2pt, inset:(left:7pt))\n#rect[Inside]]\n#rect[Outside]",
            "#set box(fill:aqua,inset:(x:3pt,y:1pt))\n"
            "First #box[A] and #box(inset:(top:2pt))[B].",
            "#table(columns:2, fill:(_,y)=>if y==0 {luma(230)}, [A], [B], [C])",
            "#grid(columns:3, fill:(red,none), gutter:3pt, [A], [B], [C], [D])",
            "#table(columns:2, fill: (x,y)=>if calc.odd(x+y) {green},"
            + "[A],[B]," * 20 + ")",
            "#table(columns:2, [#lorem(10)], [B], [C], [D])",
            "#show table.cell.where(y:0): strong\n"
            "#table(columns:2, table.header([Amount],[Ingredient])," + "[2],[Eggs]," * 20 + ")",
            '#show grid.cell.where(x:0): set text(style:"italic")\n'
            '#show grid.cell.where(y:0): set text(weight:"bold", style:"normal")\n'
            '#show grid.cell.where(x:1,y:1): set text(15pt,red)\n'
            '#grid(columns:(auto,1fr), grid.header([A],[B]), [C],[D])',
            "#set page(numbering:\"1\")\n#show table.cell: emph\n"
            "#table(columns:2, [_A_],[B],[*C*],[D])",
            "#[#show table.cell.where(x:0): strong\n#table(columns:2,[A],[B])]\n\n"
            "#table(columns:2,[A],[B])",
            "#table(stroke:2pt+navy, columns:3, table.hline(stroke:none, start:1),"
            "[A], table.vline(stroke:0.6pt), [B], [C], table.hline(stroke:green),"
            "[D], [E], [F], table.hline(y:1, start:1, end:2, stroke:1pt))",
            "#grid(columns:2, grid.vline(x:0,position:right),"
            "grid.vline(x:1,stroke:1pt,start:2), [A],[B],[C],[D],[E],[F])",
            "#set table.hline(stroke:0.6pt)\n#table(columns:2, stroke:none,"
            "table.header([X],[Y]),table.hline(stroke:blue),table.vline(x:1,start:1),"
            + "[A],[B]," * 17 + "table.hline(stroke:2pt+red))",
            "#table(columns:2, fill:(_,y)=>if y==0 {luma(230)}, table.header([*AV*],[*To*]),"
            + "[AV],[To]," * 20 + ")",
            "Intro #v(100pt) #grid(columns:2, grid.header([X],[Y],[A],[B]),"
            + "[A],[B]," * 28 + ")",
            "#table(columns:2, table.header(repeat:false)[X][Y]," + "[A],[B]," * 18 + ")",
            "#table(columns:3, align:(left, right), inset:(rest:3pt, x:5pt, right:1pt),"
            "stroke:0.5pt, [One], [Two], [Three], [A], [A.], [B])",
            "#grid(columns:(auto, 1fr), gutter:3pt, column-gutter:9pt, align:(right, center),"
            "[Alpha], [Word.], [B], [Some long words that wrap])",
            "#table(columns:(auto, 1fr, auto), [AV], [To], [AV], [B], [C], [To])",
            "#table(columns:(1fr, 1fr), [#v(2pt)A], [B], [C#v(5pt)], [D])",
            "*#table(columns:2, [A], [B], [C], [D])*",
            "#table(columns:2," + "[A], [B]," * 20 + ")",
            "#show heading: set align(center)\n= Heading.\n#align(right)[A. #h(5pt)]",
            "#align(center)[A $x+y$]",
            "#table(stroke:red+1pt,[X]) #grid(stroke:2pt+blue,[Y]) #table([Z])",
            "Before.\n\n#block(spacing:4pt, above:1pt, inset:3pt, fill:red)[First.\\ Second.]\n\nAfter.",
            "#let note = block(stroke:1pt + blue, inset:4pt)[A *word*.]\n#note\n#note",
            "#set align(center)\n#block(width:60%, inset:8pt, fill:silver, lorem(10))",
            "#set align(right)\n#block(width:80%, inset:4pt, fill:aqua, rect(width:50%)[Hi])",
            "#block(height:150%, width:80%, fill:blue)\n\nNext.",
            "#figure(block[Body], caption:[Example])",
            "#set par(justify:true)\n#set align(center)\n"
            "#rect(fill:red)[A very long line that may wrap at the margin.]",
            "#set par(justify:true)\n#table([A very long line that may wrap at the margin.])",
            "#rect[First] #box(inset:2pt)[_Café_] #box(inset:3pt)[*X*]\n\n"
            "#rect[Second] #box(fill:green)[New] #rect[Last]",
            "A #rect() #rect(width:50%, stroke:blue, fill:luma(235))[B] C",
            "#align(right)[#rect(outset:3pt, inset:(x:3pt, y:6pt))[One\\ Two]]",
            "#align(center)[A #box(fill:green, inset:2pt)[*B*] #box(stroke:red)[C.]]",
            "A\\ #box(width:4pt, height:2pt, fill:blue)\\ B",
            "Before #box[A]$x^2$",
            "A #box(baseline:20%, stroke:red)[To\\ AV]",
            "#rect(inset:3pt, stroke:red+0.5pt, fill:aqua)[Row]\n\n" * 13,
        ):
            with self.subTest(body=body):
                self.src.write_text(PAGE + body, encoding="utf-8")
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
        for src in (
            PAGE + "#stack(dir:ltr,spacing:-2pt,[A],[B])",
            PAGE + "#set page(columns:2)\n#stack(dir:ltr,[A],[B])",
            PAGE + "#stack([A],h(1fr),[B])",
            PAGE + "#stack(dir:ltr,rect(width:60%),rect(width:60%))",
            PAGE + "X #h(1fr) #box[End]",
            PAGE + "X #h(1fr) #h(2pt) End",
            PAGE + "#set text(tracking:1pt)\nA #h(1fr) B",
            "#set page(width:55pt,margin:5pt)\nStart #h(1fr) A very long phrase.",
            PAGE + "#pad(top:10%)[Relative]",
            "#set page(width:155pt,height:65pt,margin:5pt)\nX\n\n#pad(4pt)[One.\n\nTwo.]\nAfter.",
            PAGE + "#v(5pt)\n#place(right)[Body]",
            PAGE + "#set page(height:auto)\n#place(top)[Body]\nAfter.",
            PAGE + "#block[Before #block[Body]]",
            PAGE + "#block[#block[Body] After]",
            PAGE + "#block[#block[#block[Child]]]",
            PAGE + "#block[#block(spacing:0pt)[A]#block(fill:aqua)[B]]",
            PAGE + "#block(width:100%)[A #line(angle:15deg) B]",
            PAGE + "#block[" + "#block[X]" * 33 + "]",
            PAGE + "#set table(inset:0.4em)\n#show table.cell: set text(13pt)\n#table[A]",
            PAGE + "#align(right)[#table(columns:(35pt,auto),[#h(2pt) Prefix],[A])]",
            PAGE + "#show figure: it => it.body\n#figure([X], caption:[Hidden caption])",
            PAGE + "#show figure.caption: pad.with(x:35%)\n#figure([X], caption:[No room left])",
            PAGE + "#let table = image\n#show figure.where(kind:table): set text(red)\n#figure([X])",
            PAGE + "#figure(rect(height:140pt),caption:[Too tall])",
            PAGE + "#rect(radius:0.2pt,stroke:3pt)[Thick]",
            PAGE + "#block(stroke:(left:2pt),radius:1pt)[Thick]",
            PAGE + '#box(stroke:(right:(dash:"dashed",)))[Dashed]',
            PAGE + "#line(stroke:(dash:(1pt, 2pt) * 20,))",
            PAGE + "#set block(inset:4pt)\n#rect[Body]",
            PAGE + "#block(sticky:true)[Note]",
            PAGE + "#block(width:55pt, height:24pt, clip:true)[Text]",
            PAGE + "#block(height:150%, breakable:false, fill:blue)",
            PAGE + "First.\n\n#block(height:100%, fill:red)[Text]",
            PAGE + "#grid(gutter:2pt, grid.hline(), [A])",
            PAGE + "#grid(columns:1fr,[#table(columns:2,[A],[B])])",
            PAGE + "#grid(columns:1fr,[#grid(fill:red,[A])])",
            PAGE + "#table(columns:2,table.cell(rowspan:2,colspan:2)[Both],[A],[B])",
            PAGE + "#table(columns:2,table.header(table.cell(rowspan:2)[Top],[Y]),[Z])",
            PAGE + "#table(table.hline())",
            PAGE + "#grid(grid.vline())",
            PAGE + "#show table.cell.where(x:1): set text(1.3em)\n"
            "#table(columns:2, inset:0.55em, [A], [B])",
            PAGE + "#table(columns:2,table.header([H]),[A],[B])",
            PAGE + "#table(table.header([#underline[H]]),[A])",
            PAGE + '#table(table.header([#link("https://example.org")[H]]),[A])',
            PAGE + "#box(inset:1pt)[#h(12pt)]",
            PAGE + "#box(clip:true)[A]",
            PAGE + "A $x$ #box[A]",
            PAGE + "- Item #box[A]",
            PAGE + "#rect(height:200pt)[A]",
            "#set page(width:55pt,margin:5pt)\nBefore #box[A]$x^2$",
            "#set page(width:150pt, height:76pt, margin:5pt)\nIntro.\n\n"
            "#table(columns:(1fr,1fr), [A\\ B\\ C\\ D], [X])",
            PAGE + "Before\n\n#grid()\n\nAfter",
            "#set page(width:175pt,height:55pt,margin:5pt)\nFirst\n\n"
            "#table(columns:(1fr,1fr)," + "[A],[B],[],[]," * 7 + ")",
        ):
            with self.subTest(src=src):
                self.src.write_text(src, encoding="utf-8")
                self.compile("native", 1)
                got = self.compile("auto")
                if TYPST:
                    assert_same_pdf(self, got, self.compile("reference"))


if __name__ == "__main__":
    unittest.main()
