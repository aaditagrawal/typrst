"""Exercise native annotations, cross-references and destinations against Typst."""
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
URL = "https://example.org/a(b)?x=3&y=2"


class LinkTests(unittest.TestCase):
    bib = """@article{first, title={A study in Typst}, author={Jones, Bob},
  journal={The Journal}, volume={101}, number={3}, year={2021}, pages={102--110}}
@article{second, title={A second study}, journal={Advances in Science},
  volume={14}, year={2001}, pages={101--109}}
@misc{resource, author={{Group}}, title={Community}, year={2024}, url={https://example.org/}}
"""

    def setUp(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.source = Path(tmp.name) / "page.typ"
        self.preview = self.source.with_suffix(".svg")
        self.env = {k: v for k, v in os.environ.items() if not k.startswith(("TYPRST_", "TYPST_"))}
        self.env.update(TYPST_IGNORE_SYSTEM_FONTS="true", SOURCE_DATE_EPOCH="1700000000")
        if TYPST:
            self.env["TYPRST_TYPST"] = str(Path(TYPST).resolve())

    def compile(self, engine, status=0, svg=False):
        if engine == "reference":
            cmd = [TYPST, "compile", self.source, "-", "-f", "pdf"]
        else:
            cmd = [BIN, "build", self.source, "-o", "-", "--engine", engine, "--timing"]
            if svg:
                cmd.extend(["--svg", self.preview])
        env = alone(self.env) if engine == "auto" else self.env
        result = subprocess.run(cmd, env=env, capture_output=True, timeout=20)
        self.assertEqual(result.returncode, status, result.stderr)
        self.assertNotIn(b"blood trap", result.stderr)
        if status:
            self.assertEqual(result.stdout, b"")
            if engine == "native":
                self.assertIn(b"unsupported by native", result.stderr)
        else:
            self.assertTrue(result.stdout.startswith(b"%PDF-"))
        return result

    def test_stored_link_keeps_its_original_title(self):
        self.source.write_text(
            '#let title="First title"\n'
            '#let item=link("https://example.org")[#quote(title)]\n'
            '#let title="Another"\n'
            '#show link: set text(fill:blue)\n'
            '#item and #item.', encoding="utf-8")
        native = self.compile("native", svg=True)
        self.assertEqual(native.stdout.count(b"/Subtype /Link "), 2)
        self.assertEqual(self.preview.read_text(encoding="utf-8").count("“First title”"), 2)
        if TYPST and fitz:
            from check_math import differences
            from check_public import links_match

            with (fitz.open(stream=self.compile("reference").stdout, filetype="pdf") as ref,
                  fitz.open(stream=native.stdout, filetype="pdf") as got):
                self.assertGreater(differences(ref, got)[0], 20)
                self.assertTrue(links_match(ref, got))
        self.source.write_text('#let unused=link(false)[Invalid]\nBody', encoding="utf-8")
        self.compile("native", 1)

    def test_numbered_bibliography(self):
        self.source.with_suffix(".bib").write_text(self.bib, encoding="utf-8")
        self.source.write_text(
            'A study. @second @first\n\nMore. @resource\n\n'
            '#bibliography("page.bib", title: none, style: "nlm-citation-sequence-superscript")',
            encoding="utf-8")
        result = self.compile("native")
        self.assertIn(b"engine=native", result.stderr)
        self.assertEqual(result.stdout.count(b"/Subtype /Link"), 7)
        self.assertIn(b"/URI (https://example.org/)", result.stdout)

    @unittest.skipUnless(TYPST and fitz, "requires Typst and PyMuPDF")
    def test_bibliography_replay_and_link_positions(self):
        from check_math import differences
        from check_public import links_match

        self.source.with_suffix(".bib").write_text(self.bib, encoding="utf-8")
        for body in (
            'A study. @second @first\n\nMore. @resource',
            'A study. @first @second @resource\n\nAgain. @second @first.',
            'First. @first\n#pagebreak()\nSecond. @second',
            '#set page(width:236pt,margin:16pt)\n#set text(12pt)\n'
            '#set par(justify:true,leading:0.6em,spacing:1.2em)\n'
            'Here is a longer paragraph about how to cite papers and books. @first',
        ):
            with self.subTest(body=body):
                self.source.write_text(
                    '#let references(body) = [#body]\n' + body + '\n\n'
                    '#references[#bibliography("page.bib", title: none, style: "vancouver-superscript")]',
                    encoding="utf-8")
                with (fitz.open(stream=self.compile("reference").stdout, filetype="pdf") as ref,
                      fitz.open(stream=self.compile("native").stdout, filetype="pdf") as native):
                    differences(ref, native, pixels=True)
                    self.assertTrue(links_match(ref, native))

    @unittest.skipUnless(TYPST and fitz, "requires Typst and PyMuPDF")
    def test_ieee_citations_and_backlinks(self):
        from check_math import differences
        from check_public import links_match

        bib = (self.bib + """@article{paper, title={Impact of {PDF} in public libraries},
  author={Parks, Lee and Jamie T. White}, journal={Journal of Library Science},
  volume=7, number=2, year=2022, pages={365-380}, doi={10.1000/abcd1234}}
@book{book, title={Library Science}, publisher={Press}, location={New York},
  author={E. J. Fox}, year=2001}
@misc{post, title={Short Report}, author={{Data Team}}}
""")
        self.source.with_suffix(".bib").write_text(bib, encoding="utf-8")
        for doc in (
            'Read @paper, @book and @post[p.~7].\n\n#bibliography("page.bib")',
            '@second #cite(<first>) @book.\n\nAgain. @book @first.\n\n'
            '#bibliography("page.bib", style: "ieee", title: none)',
            '#set page(numbering:"1")\n#set heading(numbering:"1.")\n= Work <w>\n'
            '@paper in @w (see #ref(<w>, form:"page")).\n\n#bibliography("page.bib")',
            '#set page(width:119pt,margin:9pt)\n#set par(justify:true)\n'
            'Text. Developments.@second, some more.\n\n#bibliography("page.bib", title:none)',
            '#set page(width:141pt,margin:9pt)\n'
            'Text. Developments @first[].\n\n#bibliography("page.bib", title:none)',
        ):
            with self.subTest(source=doc):
                self.source.write_text(doc, encoding="utf-8")
                with (fitz.open(stream=self.compile("reference").stdout, filetype="pdf") as ref,
                      fitz.open(stream=self.compile("native").stdout, filetype="pdf") as native):
                    differences(ref, native, pixels=True)
                    self.assertEqual(ref.get_toc(), native.get_toc())
                    self.assertTrue(links_match(ref, native))

    @unittest.skipUnless(TYPST and fitz, "requires Typst and PyMuPDF")
    def test_author_year_citations(self):
        from check_math import differences
        from check_public import links_match
        bib = self.bib + """@article{paper, title={Patterns in type},
  author={Adler, Jill and White, Simon}, journal={Journal of Design}, year=2022}
@book{book, title={Layout Advice}, publisher={Press}, author={Moore, J. M.}, year=2011}
@article{undated, title={Paper}, author={Taylor, Mary}}
"""
        self.source.with_suffix(".bib").write_text(bib, encoding="utf-8")
        for body in (
            'Read @first @paper. See #cite(label("paper")) or #cite(<book>,form:"prose").',
            '#set page(width:183pt, margin:9pt)\n'
            'Read @first[p.~45] and #cite(<paper>,form:"author"). See #cite(<undated>,form:"year").',
            '@paper \\ #cite(<paper>) \\ #cite(label("paper"))\n#set text(0pt)',
            '#cite(<paper>, form:"prose") wrote the article.\n#set text(size: 0pt)',
            '#set par(justify:true)\nRead #cite(<paper>,form:"prose") and @first.',
        ):
            with self.subTest(body=body):
                self.source.write_text(body + '\n#bibliography("page.bib",style:"apa")',
                                       encoding="utf-8")
                with (fitz.open(stream=self.compile("reference").stdout, filetype="pdf") as ref,
                      fitz.open(stream=self.compile("native").stdout, filetype="pdf") as native):
                    differences(ref, native, pixels=True)
                    self.assertEqual(ref.get_toc(), native.get_toc())
                    self.assertTrue(links_match(ref, native))

    def test_bibliography_limits(self):
        for bib, cite, style in (
            (self.bib, '@second', 'apa'),
            (self.bib, '#cite(<first>, form:"prose")', 'ieee'),
            (self.bib, '@first[chapter 2]', 'apa'),
            (self.bib, '@first', 'chicago-author-date'),
            (self.bib.replace('title={A second', 'author={Jones, Chris}, title={A second'),
             '@first and @second', 'apa'),
            (self.bib, '#link(<first>)[chapter] @first', 'ieee'),
            (self.bib, '#cite(<missing>)', 'ieee'),
            (self.bib.replace('Typst', r'\textit{Typst}'), '@first', 'ieee'),
            (self.bib, '@first[p. 2]', 'vancouver-superscript'),
            (self.bib, '@unknown', 'vancouver-superscript'),
            (self.bib * 2, '@first', 'vancouver-superscript'),
            (self.bib.replace('Typst', '{Typst}'), '@first', 'vancouver-superscript'),
            (self.bib.replace('102--110', '110--102'), '@first', 'vancouver-superscript'),
            (self.bib.replace('volume=', 'isbn='), '@first', 'vancouver-superscript'),
        ):
            with self.subTest(bib=bib, cite=cite, style=style):
                self.source.with_suffix(".bib").write_text(bib, encoding="utf-8")
                self.source.write_text(
                    f'Read {cite}.\n\n#bibliography("page.bib", title: none, style: "{style}")',
                    encoding="utf-8")
                self.compile("native", status=1)

    def test_escaping_and_preview(self):
        self.source.write_text(f'Link #link("{URL}")[the label] and {URL}.', encoding="utf-8")
        result = self.compile("native", svg=True)
        self.assertIn(b"engine=native", result.stderr)
        self.assertIn(b"/Annots [", result.stdout)
        # Both clickable rectangles reuse the same PDF action dictionary.
        self.assertEqual(result.stdout.count(rb"/URI (https://example.org/a\(b\)?x=3&y=2)"), 1)
        self.assertEqual(result.stdout.count(b"/Subtype /Link"), 2)
        if fitz:
            with fitz.open(stream=result.stdout, filetype="pdf") as pdf:
                self.assertEqual([a["uri"] for a in pdf[0].get_links()], [URL, URL])
        svg = ElementTree.parse(self.preview)
        anchors = svg.findall(".//{http://www.w3.org/2000/svg}a")
        self.assertEqual([(a.get("href"), "".join(a.itertext())) for a in anchors],
                         [(URL, "the label"), (URL, URL)])

    @unittest.skipUnless(TYPST and fitz, "requires Typst and PyMuPDF")
    def test_link_show_rules(self):
        from check_public import links_match

        for src in (
            '#show link: underline\n\nhttps://example.com \\\n\n'
            '#link("https://example.com") \\\n#link("https://example.com")[\n  See example.com\n]',
            '#let dock = left\n#let dock = center\n#let label = [Site]\n#show link: underline\n'
            '#pad(top:3pt, align(dock)[#link("https://example.com")[#label]])',
            '#let align(pos, body) = [#body *Shadow*]\n'
            '#pad(align(left)[#link("https://example.com")[Mail]])',
            '#show link: set text(red)\nA #link("mailto:a@example.com") '
            'and #[#show link: set text(blue)\nhttps://b.example] then https://c.example.',
            '#show link: set text(fill: navy)\n#show link: underline\n'
            'Visit #link("https://example.com")[our page] today.',
            '#show link: underline\n#set heading(numbering:"1.")\n'
            '= Title <intro>\n#link(<intro>)[Go to the title] and @intro.',
        ):
            with self.subTest(src=src):
                self.source.write_text(src, encoding="utf-8")
                with (fitz.open(stream=self.compile("reference").stdout, filetype="pdf") as ref,
                      fitz.open(stream=self.compile("native").stdout, filetype="pdf") as native):
                    self.assertTrue(links_match(ref, native))
                    self.assertTrue(ref[0].get_links())
                    for left, right in zip(ref, native, strict=True):
                        self.assertTrue(left.get_pixmap(dpi=144).samples == right.get_pixmap(dpi=144).samples)

    @unittest.skipUnless(TYPST and fitz, "requires Typst and PyMuPDF")
    def test_cell_links_follow_their_own_baselines(self):
        from check_math import differences
        from check_public import links_match

        for src in (
            r"""#set par(justify:true)
#show link: underline
#grid(columns: (1fr, 1fr), gutter: 1em,
  align(left)[#text(size: 14pt, weight: "bold")[Student Name] \
    Email: #link("mailto:email@example.com")[email\@example.com] \ Roll: 123456],
  align(right)[#text(size: 14pt)[Assignment 1] \ Course: Algebra \ Date: April 15])
""",
            r"""#set page(width:264pt, height:371pt, margin:8pt)
#set text(14pt)
#show link: set text(blue)
#set align(center)
#table(columns:(auto, 1fr), align:right,
  [*A. Miller* \ #link("https://a.b")[An example with a longer line and a space]],
  [*A. Miller* \ A #link("https://a.b")[link] here.],
  align(left)[Name: John Smith \ #link("https://a.b")[An example with a longer line and a space]],
  align(right)[#text(size:17pt, weight:"bold")[John Smith] \ #link("https://a.b")[One *two*] \ End.])
After. #link("https://example.com/")[One two]""",
        ):
            with self.subTest(src=src):
                self.source.write_text(src, encoding="utf-8")
                with (fitz.open(stream=self.compile("reference").stdout, filetype="pdf") as ref,
                      fitz.open(stream=self.compile("native").stdout, filetype="pdf") as native):
                    self.assertTrue(ref[0].get_links())
                    self.assertTrue(links_match(ref, native))
                    differences(ref, native, pixels=True)

    def test_padded_alignment_still_validates(self):
        for text in (
            '#let hidden = pad(align(left)[#missing])\nX',
            '#if false { pad(align(left)[#(1+)]) }',
            '#pad(align(left)[A] + [#missing])',
            '#pad(align(missing)[X])',
            '#pad(align(left)[#missing])',
        ):
            with self.subTest(text=text):
                self.source.write_text(text, encoding="utf-8")
                self.compile("native", 1)

    def test_link_show_guards(self):
        for src in (
            '#show link: set text(16pt)\nhttps://example.com',
            '#show link: underline\n#show link: underline\nhttps://example.com',
            '#let underline = lower\n#show link: underline\nhttps://example.com',
            '#show link: set text(red)\n#link("https://example.com")[A #text(red)[label]]',
            '#set text(weight:"bold")\n#link("https://example.com")[*Bold* text]',
            '#link("https://example.com")[#linebreak()]',
            '#show link: underline\n#link("https://example.com")[trailing ]words',
        ):
            with self.subTest(src=src):
                self.source.write_text(src, encoding="utf-8")
                self.compile("native", status=1)

    @unittest.skipUnless(TYPST and fitz, "requires Typst and PyMuPDF")
    def test_links_and_text_positions(self):
        def geometry(pdf):
            with fitz.open(stream=pdf, filetype="pdf") as doc:
                annotations = [(page.number, a.get("uri"), tuple(a["from"]))
                               for page in doc for a in page.get_links() if a["from"].width > 0.0001]
                glyphs = [(page.number, c["c"], c["origin"])
                          for page in doc for block in page.get_text("rawdict")["blocks"]
                          for line in block.get("lines", []) for span in line["spans"]
                          for c in span["chars"] if c["c"].strip()]
                return annotations, glyphs

        narrow = "#set page(width: 100pt, height: 68pt, margin: 4pt)\n#set text(10pt)\n"
        for source in [
            f'A #link("{URL}")[*bold* _italic_ `raw` #text(red)[red]] end.',
            f'A #link("{URL}")[label] #link("{URL}", "other") B.',
            f'A#link("{URL}")[ *top* ]B #link("{URL}")[ end ]!',
            f'#text(blue)[#link("{URL}")[A] and http://example.org/].',
            f"See ({URL}), https://example.com/f(a[b])?!",
            '#link("mailto:test@example.com") or #link("tel:123456").',
            '#set page(width:180pt,height:auto,margin:auto)\n'
            'For info see #link("https://myhost.tld").',
            narrow + 'Address http://127.0.0.1/data and https://abc.example.com/data/section-2.1/123.',
            narrow + 'See https://www.example.org/data/123456789012345678901234567890/path?q=42 '
            'and #link("https://example.org/12a3/doc/name-with-dashes").',
            '#set page(width:264pt,height:107pt,margin:10pt)\n'
            '- A link http://xyz-abc.com/test/AnotherLongLineOfText/v1/a[b]/file.',
            '#set page(width:60pt,height:65pt,margin:2pt)\n#set text(12pt)\n'
            'See here: https://12.3.4.5/#test',
            '#set page(width:54pt,height:82pt,margin:8pt)\n#set text(15pt)\n'
            'A #link("http://x.org/foo/hello123.html").',
            f'First {URL}.\n#pagebreak()\nAgain #link("{URL}")[here]. '
            f'Next https://example.net/ and #link("{URL}")[this label].',
            f'= #link("{URL}")[Title]\n- #link("{URL}")[Item]\n- Next',
            narrow + f'Prefix #link("{URL}")[' + "one two three four " * 18 + "] suffix.",
            narrow + f'See #link("{URL}")[PDF/UA-1 details and #text(14pt)[style] changes] today.',
        ]:
            with self.subTest(source=source[:100]):
                self.source.write_text(source, encoding="utf-8")
                native = geometry(self.compile("native").stdout)
                reference = geometry(self.compile("reference").stdout)
                self.assertTrue(reference[0])
                for left, right in zip(native, reference):
                    self.assertEqual(len(left), len(right))
                    for a, b in zip(left, right):
                        self.assertEqual(a[:2], b[:2])
                        for x, y in zip(a[2], b[2]):
                            self.assertAlmostEqual(x, y, delta=0.01)

    def test_forward_reference_and_preview(self):
        self.source.write_text(
            '#set heading(numbering: "1.")\nSee @part:first.\n#pagebreak()\n'
            '= First <part:first>\n#link(<part:first>)[Back to the top].', encoding="utf-8")
        result = self.compile("native", svg=True)
        self.assertIn(b"engine=native", result.stderr)
        self.assertEqual(result.stdout.count(b"/Dest [8 0 R /XYZ "), 3)  # two links plus bookmark
        svg = ElementTree.parse(self.preview)
        view, = svg.findall(".//{*}view")
        self.assertGreater(float(view.get("viewBox").split()[1]), 800)
        anchors = svg.findall(".//{*}a")
        self.assertEqual([a.get("href") for a in anchors], ["#" + view.get("id")] * 2)
        self.assertEqual("".join(anchors[0].itertext()).replace("\xa0", " "), "Section 1")

    @unittest.skipUnless(TYPST and fitz, "requires Typst and PyMuPDF")
    def test_reference_rules_and_target_counters(self):
        from check_math import differences
        from check_public import links_match

        prefix = ('#set heading(numbering:"1.a.")\n#set math.equation(numbering:"(1)")\n'
                  '#set page(numbering:"i")\n')
        for source in (
            '#show ref.where(form:"normal"): set ref(supplement: item => {\n'
            '  if item.func() == heading { "Chapter" } else { [Other] }\n'
            '})\n#set ref(supplement:"Alt")\n'
            'See @first and @plot.\n\n= First <first>\n'
            '#figure(rect[Example], caption:[View]) <plot>\n'
            '@first[Part], #ref(<first>, supplement:auto), #ref(<first>, form:"page").',
            '#show ref.where(form:"page"): set ref(supplement: el => if el.func() == heading { [p.] })\n'
            '= First <first>\n#pagebreak()\nSee #ref(<first>, form:"page") and @first.',
            '#show ref: it => {\n'
            '  let eq = math.equation\n  let target = it.element\n'
            '  if target == none or target.func() != eq { return it }\n'
            '  link(target.location(), counter(eq).display(at: target.location()))\n'
            '}\n= Beginning <first>\nIn @first we prove @result.\n'
            '$ a^2 + b^2 = c^2 $ <result>\n\nSee @result again.',
            '#show ref: r => {\n  let el = r.element\n'
            '  if el.func() == heading {\n'
            '    link(el.location(), counter(heading).display(at: el.location()))\n'
            '  } else { r }\n}\n'
            '= Start <first>\n== Details <details>\nSee @details and @first.',
        ):
            with self.subTest(source=source):
                self.source.write_text(prefix + source, encoding="utf-8")
                with (fitz.open(stream=self.compile("reference").stdout, filetype="pdf") as ref,
                      fitz.open(stream=self.compile("native", svg=True).stdout, filetype="pdf") as got):
                    differences(ref, got, pixels=True)
                    self.assertTrue(any(page.get_links() for page in ref))
                    self.assertTrue(links_match(ref, got))
                ElementTree.parse(self.preview)

    def test_unsupported_reference_callbacks(self):
        for rule in (
            '#show ref: x => [Different]',
            '#show ref: x => link(x.element.location(), [Other])',
            '#show ref: x => link(x.element.location(), counter(math.equation).display(at:x.element.location()))',
            '#show ref: set ref(supplement: e => [*Rich*])',
            '#show ref: set ref(supplement: e => e.unknown-field)',
        ):
            with self.subTest(rule=rule):
                self.source.write_text('#set heading(numbering:"1.")\n' + rule +
                                       '\n= Start <start>\nSee @start.', encoding="utf-8")
                self.compile("native", 1)

    @unittest.skipUnless(TYPST and fitz, "requires Typst and PyMuPDF")
    def test_position_destinations(self):
        from check_math import differences
        from check_public import links_match
        self.source.write_text(
            '#set page(width: 208pt, height: 121pt, margin: 5pt)\n'
            '#set heading(numbering: "1.")\n'
            'See @top and #link((page:2, x:11pt, y:34pt))[this point].\n'
            '#pagebreak()\n= Heading <top>\n'
            '#let point = (x:2mm, page:1, y:3pt)\n'
            '#link(point)[Back] or #link(label("top"))[Here].\n'
            '#link((page:2, x:11pt, y:34pt))[Again]', encoding="utf-8")
        pdf = self.compile("native", svg=True).stdout
        with fitz.open(stream=pdf, filetype="pdf") as actual, \
             fitz.open(stream=self.compile("reference").stdout, filetype="pdf") as expected:
            self.assertTrue(links_match(expected, actual))
            self.assertGreater(differences(expected, actual, pixels=True)[0], 0)
        svg = ElementTree.parse(self.preview)
        views = svg.findall(".//{*}view")
        self.assertEqual(len(views), 3)
        self.assertIn([11.0, 155.0], [list(map(float, v.get("viewBox").split()[:2])) for v in views])

    @unittest.skipUnless(TYPST and fitz, "requires Typst and PyMuPDF")
    def test_destinations_follow_pagination(self):
        from check_math import differences
        from check_public import links_match
        common = ('#set page(width: 161pt, height: 122pt, margin: 9pt)\n'
                  '#set heading(numbering: "I.a.")\n'
                  '#set math.equation(numbering: "(1)", supplement: [Eq.])\n')
        for source in [
            'See @intro, @mean[Equation] and @sub[].\n= Introduction <intro>\n'
            '#lorem(36)\n$ (x+y)/2 $ <mean>\n== Sum <sub>\nBy @mean, see @intro[Sec.].',
            '#heading(supplement: [Chap.])[My title] <s-1>\n#pagebreak()\n'
            'See @s-1 and #ref(<s-1>, supplement: none).\n'
            '#link(<s-1>)[Go *back* to the previous page with its heading].',
            '#link(<a>)[Overview] and https://x.org.\n'
            '#heading(numbering: none)[A title] <a>\n'
            '$ a &= b \\ &= c $ <eq.a>\n#ref(<eq.a>, supplement: [Form.]), @eq.a[].',
            '#set heading(supplement: none)\n= Top <top>\n'
            '#[\n#set heading(numbering: "(1)")\n== Sub <sub>\n]\n'
            'Back to @top, *@sub*, or #ref(<top>).',
            '#set page(numbering: "1.", supplement: [p.])\n'
            '= Introduction <intro>\nWe are on #ref(<intro>, form: "page")!',
            '#set page(numbering:"1")\nHere <here> we are on #ref(<here>,form:"page").',
            '#set page(numbering:"i / i", supplement:[p.])\n'
            '#set ref(form:"page")\nSee @end.\n= Front <front>\nFirst.\n'
            '#set page(numbering:"(1)",supplement:none)\n#counter(page).update(8)\n'
            '== Detail <end>\nBack to @front, #ref(<front>,form:"normal") on @front[pg.].',
            '#set page(numbering:"I.a)",supplement:auto)\n#set ref(form:"page")\n'
            '== A section <a>\nSee @a and @a[p.].\n#pagebreak()\n@a in the first paragraph.',
            '#set page(numbering:"1",width:109pt,height:110pt,margin:12pt)\n'
            '#set text(9pt)\n#set align(right)\n#set ref(form:"page")\n'
            'This is a sentence. <a>\nFirst @a, then #link(<a>)[here].',
            '#set page(numbering:"1 / 1")\n#set ref(supplement:[pg.],form:"page")\n'
            'See @mean. #lorem(28)\n$ x+y=z $ <mean>\n'
            'See #ref(<mean>, supplement:none, form:"normal"), @mean.',
        ]:
            with self.subTest(source=source):
                self.source.write_text(common + source, encoding="utf-8")
                with (fitz.open(stream=self.compile("reference").stdout, filetype="pdf") as ref,
                      fitz.open(stream=self.compile("native").stdout, filetype="pdf") as native):
                    differences(ref, native)
                    self.assertEqual(ref.get_toc(), native.get_toc())
                    self.assertTrue(any(page.get_links() for page in ref))
                    self.assertTrue(links_match(ref, native))

    @unittest.skipUnless(TYPST and fitz, "requires Typst and PyMuPDF")
    def test_reference_annotations_with_text_selectors(self):
        from check_public import links_match

        for body in ('#set heading(numbering: "1")\n= Title <key>',
                     '#figure(rect[Sample], caption:[A picture]) <key>'):
            for selector in ("", "#show text: set text(fill:green)\n"):
                with self.subTest(body=body, selector=selector):
                    source = selector + "See @key.\n\n" + body + "\n\nAgain @key."
                    self.source.write_text(source, encoding="utf-8")
                    self.compile("native", 1 if selector else 0)
                    auto = self.compile("auto")
                    self.assertIn(b"engine=blood", auto.stderr)
                    with (fitz.open(stream=self.compile("reference").stdout, filetype="pdf") as ref,
                          fitz.open(stream=auto.stdout, filetype="pdf") as got):
                        self.assertTrue(any(page.get_links() for page in ref))
                        self.assertTrue(links_match(ref, got))

    @unittest.skipUnless(TYPST and fitz, "requires Typst and PyMuPDF")
    def test_discarded_heading_in_prose(self):
        from check_math import differences

        for source in (
            "Where is\n= A missing heading\nmy heading?",
            "A first sentence.\n== One\nAnother sentence.\n== Two\nThe end.",
        ):
            with self.subTest(source=source):
                self.source.write_text("#show heading: none\n" + source, encoding="utf-8")
                with (fitz.open(stream=self.compile("reference").stdout, filetype="pdf") as ref,
                      fitz.open(stream=self.compile("native").stdout, filetype="pdf") as native):
                    differences(ref, native, pixels=True)
                    self.assertEqual(ref.get_toc(), native.get_toc())
                    for left, right in zip(ref.get_toc(False), native.get_toc(False)):
                        self.assertLess(abs(left[3]["to"] - right[3]["to"]), 0.01)

    @unittest.skipUnless(TYPST and fitz, "requires Typst and PyMuPDF")
    def test_counter_scope_in_replaced_headings(self):
        from check_math import differences

        self.source.write_text(
            '#set heading(numbering: "(I)")\n#show heading: set align(center)\n'
            '#show heading: it => block[\\~ #emph(it.body) #counter(heading).display() \\~]\n'
            '= Dragon\nFirst line.\n\n= Other\nSecond line.', encoding="utf-8")
        with (fitz.open(stream=self.compile("reference").stdout, filetype="pdf") as ref,
              fitz.open(stream=self.compile("native").stdout, filetype="pdf") as native):
            differences(ref, native, pixels=True)
            self.assertEqual(ref.get_toc(), native.get_toc())
            self.assertEqual([title for _, title, _ in native.get_toc()], ["(I) Dragon", "(II) Other"])
        for invalid in ("#counter(heading).display()", "#let body = [#counter(heading).display()]\n#body"):
            self.source.write_text(invalid, encoding="utf-8")
            self.compile("native", 1)
            auto = self.compile("auto", 1)
            self.assertIn(b"engine=blood", auto.stderr)
            self.assertIn(b"can only be used when context is known", auto.stderr)

    @unittest.skipUnless(TYPST and fitz, "requires Typst and PyMuPDF")
    def test_outlines_follow_pagination(self):
        from check_math import differences
        from check_public import links_match

        prefix = '#set page(width:241pt, height:143pt, margin:12pt)\n'
        for source in [
            '#outline()\n#heading[First]\n#heading(outlined:false)[Hidden]\n== Another',
            '#show outline.entry.where(level:1): set block(above:1.2em)\n'
            '#outline()\n= Start\n== Child\n= Next\n== End',
            '#set outline.entry(fill:none)\n#outline()\n= Test',
            '#show outline.entry.where(level:1): set outline.entry(fill:none)\n'
            '#show outline.entry.where(level:1): x => { v(0.7em, weak:true); strong(x) }\n'
            '#set heading(numbering:"I.a.")\n#outline()\n= Start\n== Child\n= Last',
            '#show outline.entry.where(level:2): item => { v(4pt, weak:true); strong(item) }\n'
            '#set heading(numbering:"1.")\n#outline()\n= North\n== South\n= West\n== East',
            '#show heading: none\n#set heading(numbering:"I-I.")\n#set outline(title:none)\n'
            '#outline()\n#line(length:100%)\n#outline(indent:1em)\n'
            '= Software\n== Tools\n=== Editors\n= Design',
            '#show heading.where(level:1): none\n#outline()\n'
            '= First\n\nIntro.\n\n== Child\n\n= Last\n\nBody.',
            '#show heading: none\n#outline()\n= One\n\nText.\n\n== Two\n\nMore.',
            '#show outline.entry: it => link(\n'
            '  it.element.location(),\n'
            '  // Omit page numbers and leaders.\n'
            '  it.indented(it.prefix(), it.body()),\n'
            ')\n#outline()\n= About ACME Corp.\n== History',
            '#set heading(numbering:"I.a.")\n'
            '#show outline.entry.where(level:2): item => link(item.element.location(), '
            'item.indented(item.prefix(), item.body()))\n'
            '#outline(indent:1em)\n= Start\n== Child\n#pagebreak()\n= Next\n== End',
            '#let unary(.., last) = "|" * last\n#set heading(numbering:unary)\n'
            '#outline()\n= Start <sec>\n== Child\n== Next\n= End\nSee @sec. #context counter(heading).display()',
            '#set outline.entry(fill:repeat(gap:0.2em)[·])\n#set text(13pt)\n'
            '#outline()\n= Start\n#pagebreak()\n= Last',
            '#set outline.entry(fill:repeat(gap:1pt, justify:false)[-])\n'
            '#outline()\n= First\n== Second',
            '#set heading(numbering:"1.")\n#outline(title:[Sections], depth:2)\n'
            '= Start <start>\n#lorem(60)\n== More\n=== Detail\n= End\nSee @start.',
            '#set outline(title:none, indent:2em)\n#set outline.entry(fill:line(length:100%))\n'
            '#set heading(numbering:"I.a.")\n#outline()\n= First\n== Second\n'
            '#set page(numbering:"(i)")\n#counter(page).update(4)\n= Last',
            '#set page(numbering:"1 / 1")\n#outline()\n#outline(target:figure)\n= Test\n'
            '#figure([Hello],caption:[Great])\n== Details\n#lorem(50)\n== Rear',
            '#figure([First], caption:[Before])\n#outline(target:figure.where(kind:image))\n'
            '#figure([Second], caption:[After])\n#figure(table(columns:2,[A],[B]), caption:[Data])\n'
            '#set outline(target:figure.where(kind:table))\n#outline(title:[List of Tables])',
            '#set text(lang:"fr")\n#outline()\n= Prélude\n== Résumé',
            '#set text(13pt)\n#outline(title:none)\n'
            '#pagebreak()\n#set page(numbering:"— 1 —")\n= Detail\n== More',
            '#set text(lang:"es")\n#let title = [Índice]\n#outline(title:title)\n= Inicio',
            '#outline()\n' + '\n'.join(f'= Heading {i}' for i in range(16)),
        ]:
            with self.subTest(source=source):
                self.source.write_text(prefix + source, encoding="utf-8")
                with (fitz.open(stream=self.compile("reference").stdout, filetype="pdf") as ref,
                      fitz.open(stream=self.compile("native", svg=True).stdout, filetype="pdf") as native):
                    differences(ref, native)
                    self.assertEqual(ref.get_toc(), native.get_toc())
                    self.assertTrue(any(page.get_links() for page in ref))
                    self.assertTrue(links_match(ref, native))
                ElementTree.parse(self.preview)

    @unittest.skipUnless(TYPST and fitz, "requires Typst and PyMuPDF")
    def test_report_outline(self):
        from check_math import differences
        from check_public import links_match

        fonts = [("Libertinus Serif", None)]
        dejavu = Path(os.environ.get("TYPRST_TEST_FONT_DIR", "/usr/share/fonts/truetype/dejavu"))
        if all((dejavu / name).is_file() for name in ("DejaVuSans.ttf", "DejaVuSans-Bold.ttf")):
            fonts.append(("DejaVu Sans", dejavu))
        if os.environ.get("TYPRST_TEST_NEWCM_DIR"):
            fonts.append(("New Computer Modern", Path(os.environ["TYPRST_TEST_NEWCM_DIR"])))

        for font, path in fonts:
            with self.subTest(font=font):
                if path:
                    self.env["TYPRST_FONT_PATHS"] = str(path)
                    self.env["TYPST_FONT_PATHS"] = str(path)
                self.source.write_text(
                    '#set page(width:360pt, height:195pt, margin:15pt)\n'
                    f'#set text(font:"{font}", size:12pt)\n'
                    '#set heading(numbering:"11")\n#outline(indent:auto, title:"Sommaire")\n'
                    '#pagebreak()\n#set page(numbering:"— 1 —")\n'
                    '= Introduction\n== Motivation\n= Essais\n== Calcul\n= Conclusion',
                    encoding="utf-8")
                with (fitz.open(stream=self.compile("reference").stdout, filetype="pdf") as ref,
                      fitz.open(stream=self.compile("native", svg=True).stdout, filetype="pdf") as native):
                    differences(ref, native)
                    self.assertEqual(ref.get_toc(), native.get_toc())
                    self.assertEqual(len(ref[0].get_links()), 5)
                    self.assertTrue(links_match(ref, native))
                ElementTree.parse(self.preview)

    @unittest.skipUnless(TYPST and shutil.which("pdftotext"), "requires Typst and Poppler")
    def test_outline_page_number_separator(self):
        self.source.write_text(
            '#set outline.entry(fill:line(length:100%))\n#outline()\n\n= A New Beginning',
            encoding="utf-8")

        def extract(engine):
            return subprocess.run(
                ["pdftotext", "-layout", "-", "-"], input=self.compile(engine).stdout,
                capture_output=True, check=True, timeout=20).stdout

        self.assertEqual(extract("reference"), extract("native"))

    def test_reject_unsafe_or_malformed(self):
        for source in [
            '#link("javascript:test()")[label]',
            '#link("https://x", name: "y")',
            '#link("https://test',
            '#link("https://a b")[test]',
            '#link("https://x/' + "a" * 8001 + '")[test]',
            '#link("https://x")[#image("absent.png")]',
            '= Unnumbered <name>\nSee @name.',
            '= One <name>\n= Two <name>',
            'See @missing.',
            'See #link(<missing>)[link].',
            '#link((page:0, x:0pt, y:0pt))[invalid page]',
            '#link((page:2, x:0pt, y:0pt))[outside document]',
            '#link((page:1, x:0pt))[missing y]',
            '#link((page:1, x:2%, y:0pt))[invalid length]',
            '#link((page:1, x:0pt, y:0pt, z:1pt))[extra key]',
            '= One <broken\n@broken',
            'Before <word> <another> after',
            '= Without numbering <id>\nSee #ref(<id>,form:"page").',
            '= Title <id>\n#ref(<id>,form:"other")',
            '= Title <id>\n#ref(<id>,form:"page",form:"normal")',
            '= Title <id>\n#ref(<id>,supplement:[Sec.],supplement: none)',
            '#set heading(numbering: "1.")\n= Heading <id>\n@id[*Sec.*]',
            '#outline(target:figure.where(kind:abc))\n= Normal',
            '#outline(target:figure,depth:0)',
            '#outline()\n= A *styled* heading',
            '#outline()\n= We \\ Go',
            '#outline(title:[*Styled*])',
            '#set outline.entry(fill:[custom])\n#outline()\n= Test',
            '#set outline.entry(fill:repeat(gap:1fr)[.])\n#outline()\n= Test',
            '#set outline.entry(fill:repeat[*custom*])\n#outline()\n= Test',
            '#set page("a4")\n#set text(13pt)\n#outline(title:none)\n#pagebreak()\nNo headings.',
        ]:
            with self.subTest(source=source[:64]):
                self.source.write_text(source, encoding="utf-8")
                self.compile("native", status=1, svg=True)
                self.assertFalse(self.preview.exists())

    @unittest.skipUnless(TYPST, "requires Typst")
    def test_complex_links_need_the_complete_engine(self):
        for source in ['#link("https://x")[a #h(4pt)b]',
                       '#link("https://x")[= Heading]',
                       '#link("https://x")[$x^2$]']:
            with self.subTest(source=source):
                self.source.write_text("Prefix " + source + " suffix.", encoding="utf-8")
                self.compile("native", status=1)
                auto = self.compile("auto")
                self.assertIn(b"engine=blood", auto.stderr)
                assert_same_pdf(self, auto.stdout, self.compile("reference").stdout)


if __name__ == "__main__":
    unittest.main()
