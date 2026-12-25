"""Layout regressions for scoped alignment, lists, terms and numbering."""
import unittest

from oracle import assert_same_pdf
import test_markup

try:
    from check_math import differences, fitz
except ImportError:
    fitz = None


@unittest.skipUnless(test_markup.TYPST and fitz, "requires Typst and PyMuPDF")
class BlockTests(test_markup.MarkupFixture):
    def compare(self, *sources):
        for body in sources:
            with self.subTest(source=body):
                self.src.write_text(
                    '#set page(width: 173pt, height: 127pt, margin: 11pt)\n'
                    '#set text(11pt)\n' + body, encoding="utf-8")
                native = self.compile("native", 0).stdout
                reference = self.compile("reference", 0).stdout
                with (fitz.open(stream=native, filetype="pdf") as actual,
                      fitz.open(stream=reference, filetype="pdf") as expected):
                    differences(expected, actual)
                    self.assertEqual(expected.get_toc(), actual.get_toc())

    def test_alignment_scope_and_hanging_punctuation(self):
        self.compare(
            'A #[#set align(left); two] end.\n#text(red)[#set align(center); Left] end',
            '#set align(right)\n#text(blue)[Hello.] ' + 'a' * 27,
            '#set align(center)\n= Introduction\nThis is #text(red)[red].\n#align(right)[xyz]\n'
            'Read on.\n#set align(left)\nok\n#[#set align(right)\nOK]\nNEXT',
            '#set align(center)\n#lorem(120)\n#set align(right)\n#lorem(37)',
        )

    def test_justification_excludes_the_marker(self):
        self.compare(
            '#set page(width:173pt, height:339pt, margin:4pt)\n'
            '#set par(hanging-indent:0.6em + 4pt, justify:true)\n'
            '#set text(hyphenate:false)\n- First\n- Second item with some words here.',
            '#set par(justify:true)\n8. First\n9. #lorem(35)\n10. A formula $x^2$ '
            'and another $1/2$ test with words at the end.',
            '#set par(justify:true)\n- *Heading* with some more content to consider, '
            'and one more item.\n- An #text(15pt)[example of a sentence] with larger text.',
        )

    def test_exact_shrink_limit(self):
        # The three opening words of the second paragraph fit exactly
        # at minimum space width. Measure that line in font units.
        self.compare(
            '#set page(width:113pt, height:163pt, margin:6pt)\n'
            '#set text(size:15pt)\n#set align(center)\n#set par(justify:true)\n'
            '_value,_ sufficient first $integral_0^1 x dif x$ _value,_ $p - q - r = (x + y)$\n\n'
            'from prose office $x_i + a_k = b + c$. one yes! equations $frac(x + 1, y - 1) = a_b$')

        # A single rounding step can put the line with "ple learn-"
        # below the minimum space width. Keep the original project intact.
        self.src.write_text(
            '#set page(width:110pt, height:398pt, margin:14pt)\n'
            '#set text(size:15pt)\n#set par(justify:true)\n'
            '9. There are plenty of people learning about *type* and decoration.\n'
            '10. Hello.', encoding="utf-8")
        self.assertIn(b"shrink limit", self.compile("native", 1).stderr)
        assert_same_pdf(self, self.compile("auto", 0).stdout, self.compile("reference", 0).stdout)

    def test_numbering_and_lookahead(self):
        self.compare(
            '#set enum(numbering: "I.")\nGood results\n+ First\n+ Second\n  continuation\n+ Third',
            '#set enum(numbering: "a)", reversed: true)\n+ Milk\n+ Coffee\n+ Tea',
            '#set enum(reversed: true, start: 9, indent: 3pt, body-indent: 1em, spacing: 4pt)\n'
            'Intro\n+ First\n\n4. Fourth\n+ Third',
            '#set enum(numbering: "i.")\n+ A small $a/b$ test.\n18. Wide\n+ More text\n  here.',
            '#set enum(numbering: "I.")\n+ A whole sentence to wrap the body column.\n'
            '3. Another sentence for the column.\n+ Fourth\n+ Fifth\n+ Sixth\n+ Seventh',
            '#enum(start: 3, tight: false, [First], [Second])\n'
            '#list[One][Two]\n#enum(numbering: "i.", reversed: true)[Foo][Bar]',
            '#[+] #[-] #[=] #[/] #[1.] #[===]',
        )

    def test_numbering_callbacks(self):
        self.compare(
            '#set enum(numbering: "1.a)")\n+ Outer\n  + Nested\n+ End\n\n'
            '#set enum(numbering: n => super[#n])\n+ Superscript\n+ Markers',
            '#let start = 7\n#set enum(numbering: n => str(n + start) + ")")\n'
            '+ First\n+ Second\n+ Third',
            '#enum(start: 8, numbering: n => strong[#n])[One][Two][Three]',
            '#set enum(numbering: n => sub[#n], number-align: left)\n+ Apple\n+ Pear',
            '#set enum(numbering: n => emph[#n], reversed: true)\n+ Next\n+ Last',
        )
        for source in (
            '#set enum(numbering: n => pagebreak())\n+ Item',
            '#set enum(numbering: n => missing)\n+ Item',
            '#set enum(numbering: n => [#n #n])\n+ Item',
            '#set enum(numbering: n => "")\n+ Item',
        ):
            with self.subTest(source=source):
                self.src.write_text(source, encoding="utf-8")
                self.assertIn(b"unsupported by native engine", self.compile("native", 1).stderr)

    def test_nested_item_scopes(self):
        self.compare(
            '+ The climate\n  - Temperature\n  - Precipitation\n+ The topography\n+ The geology',
            '#set enum(numbering: "1.a.i)", full: true)\n+ Cook\n  + Heat water\n'
            '  + Add rice\n    + Stir\n    + Rest\n  + Finish\n+ Eat',
            '#set enum(numbering: "I.a)")\n+ First\n  + One\n  + Two\n+ Next',
            '#set list(marker: ([•], [--], [+]))\n- First\n  - One\n    - Deep\n  - Two\n- Next',
            '- First\n\n  - One\n  - Two\n\n- Second\n  - Three\n\n  - Four\n- Third',
            'Intro\n' + ('- Foo\n  - First\n  - Second\n  More words.\n- Last\n' * 9),
        )

    def test_explicit_items_and_marker_alignment(self):
        self.compare(
            '#set page(height:auto)\n- a\n- #align(bottom)[b]\n- c\n\nd\n'
            '#set page(height:10em)\n- a\n- #align(bottom)[b]\n- c\n\nd',
            '9. #align(right + top)[A $x+y$ test.]\n10. #align(center)[A paragraph '
            'with *strong* and _italic_ spans wrapped across multiple lines.]\n11. Last',
            '#enum(enum.item(1)[One], [Two], enum.item(10)[Ten], [Next])',
            '#enum.item(auto)[First]\n#enum.item(5)[Five]\n#enum.item[Six]\n'
            '#list.item[Next]\n#list.item[Last]',
            '#set list(marker-align: horizon)\n- First \\\n  and second\n- Final',
            '#set enum(number-align: start + bottom)\n1. One\n2. Two \\\n  Rows\n10. Last',
            '#set enum(number-align: end + top)\n1. #text(18pt)[Big]\n2. First\n12. Last',
            '#set enum(number-align: center + bottom)\n+ ' + 'An item with many lines. ' * 12 + '\n+ End',
        )

    def test_terms(self):
        self.compare(
            '#terms(terms.item([Alpha], [First]), terms.item([Beta], [Second]))',
            '#terms.item([Word], [*bold* and _italic_ styles.])',
            '#for word in ("alpha", "beta", "gamma") [\n  / #word: Latin stuff.\n]',
            '/ Word:\n  A label with a description on a new line.',
            '/ Ligature: A merged glyph.\n/ Kerning: A spacing adjustment\n  between two letters.',
            '#set terms(separator: [: ])\n/ Colon: An alternative separator.',
            '#set par(justify: true)\n/ Role: Editor\n/ #hide[Role]: Reviewer',
            '#set terms(separator: [: ])\n/ To ask: One\n/ #hide[To ask]: Two',
            '#set terms(hanging-indent: 0pt, indent: 1em)\n/ Example: '
            'This definition runs over several lines of text.\n\n/ Another: A second definition.',
        )


if __name__ == "__main__":
    unittest.main()
