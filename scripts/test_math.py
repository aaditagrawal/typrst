"""Regression tests for native equations and the complete engine."""
import os
from pathlib import Path
import shutil
import subprocess
import tempfile
import unittest
import xml.etree.ElementTree as ET

try:
    from check_math import differences, fitz
except ImportError:
    fitz = None

from oracle import alone, assert_same_pdf

BIN = Path(os.environ.get("TYPRST_BIN", "./typrst")).resolve()
TYPST = shutil.which(os.environ.get("TYPRST_TYPST", "typst"))


class MathTests(unittest.TestCase):
    def setUp(self):
        temp = tempfile.TemporaryDirectory()
        self.addCleanup(temp.cleanup)
        self.root = Path(temp.name)
        self.source = self.root / "eq.typ"
        self.preview = self.root / "eq.svg"
        self.env = {k: v for k, v in os.environ.items() if not k.startswith(("TYPRST_", "TYPST_"))}
        self.env.update(SOURCE_DATE_EPOCH="1700000000", TYPST_IGNORE_SYSTEM_FONTS="true")
        if TYPST:
            self.env["TYPRST_TYPST"] = str(Path(TYPST).resolve())

    def render(self, engine, status=0, preview=False):
        cmd = ([TYPST, "compile", self.source, "-", "-f", "pdf"] if engine == "reference" else
               [BIN, "build", self.source, "--engine", engine, "-o", "-", "--timing"])
        if preview:
            cmd.extend(["--svg", self.preview])
        env = alone(self.env) if engine == "auto" else self.env
        result = subprocess.run(cmd, capture_output=True, env=env, timeout=15)
        self.assertEqual(result.returncode, status, result.stderr)
        self.assertNotIn(b"blood trap", result.stderr)
        if status:
            self.assertEqual(result.stdout, b"")
        else:
            self.assertTrue(result.stdout.startswith(b"%PDF-"))
        return result

    @unittest.skipUnless(TYPST and fitz, "requires Typst and PyMuPDF")
    def test_display_placement_and_number_gutter(self):
        rule = "#show math.equation.where(block:true): set "
        for setting, align, sides in (
            ('numbering:"(1)", number-align:right+horizon', 'center', 'left:0pt'),
            ('numbering:"1.", number-align:horizon+left', 'left', 'left:2em'),
            ('numbering:"1.", number-align:end', 'right', 'right:10%'),
            ('numbering:"(I)", number-align:start', 'right', 'x:1em'),
            ('numbering:none', 'center', 'left:15%, right:1em'),
            ('numbering:none', 'end', 'x:15%'),
        ):
            with self.subTest(setting=setting, align=align, sides=sides):
                self.source.write_text(
                    '#set page(width:250pt,height:170pt,margin:7pt)\n'
                    f'#set math.equation({setting})\n'
                    f'{rule}block(above:1em, below:1.4em)\n'
                    f'{rule}align({align})\n{rule}block(inset: ({sides},))\n'
                    'Before $x^2$.\n\n$ V = A d eta. $\n\n$ x = a/b $\n\nAfter.',
                    encoding="utf-8")
                with fitz.open(stream=self.render("reference").stdout, filetype="pdf") as ref, \
                        fitz.open(stream=self.render("native").stdout, filetype="pdf") as native:
                    differences(ref, native, pixels=True)

    def test_equation_font_selection_without_system_fonts(self):
        equation = '$ sum_(i in NN) 1 + i $'
        rule = '#show math.equation: set text(font: "{}")\n'
        self.source.write_text(equation, encoding="utf-8")
        expected = self.render("native").stdout
        for family in ("Pennstander Math", "New Computer Modern Math"):
            self.source.write_text(rule.format(family) + equation, encoding="utf-8")
            result = self.render("native", preview=True)
            self.assertEqual(result.stdout, expected)
            self.assertEqual(b"unknown font family: pennstander math" in result.stderr,
                             family == "Pennstander Math")
            if TYPST and fitz:
                with fitz.open(stream=self.render("reference").stdout, filetype="pdf") as ref, \
                        fitz.open(stream=result.stdout, filetype="pdf") as native:
                    differences(ref, native, pixels=True)
        for body in ('$ stretch(->)^"Gauss-Jordan Elimination" $', '$ sin(x) $', '$ op("avg") $'):
            with self.subTest(body=body):
                # Mixed expressions in a missing family use two faces.
                # Start with a cacheable equation to exercise reuse too.
                self.source.write_text(body + "\n" + rule.format("Absent Math") + body, encoding="utf-8")
                self.render("native", 1)
                self.assertIn(b"engine=blood", self.render("auto").stderr)
        for family in ("Libertinus Serif", "DejaVu Sans Mono", "New Computer Modern"):
            self.source.write_text(rule.format(family) + equation, encoding="utf-8")
            self.render("native", 1)
        self.source.write_text(rule.format("Pennstander Math") + equation, encoding="utf-8")
        self.env["TYPST_IGNORE_SYSTEM_FONTS"] = "false"
        self.render("native", 1)
        self.env.update(TYPST_IGNORE_SYSTEM_FONTS="true", TYPST_FONT_PATHS=str(self.root))
        self.render("native", 1)

    def test_searchable_equations_and_preview(self):
        self.source.write_text("Bounds $0 < x < 1$ and $x_i^2 > 0$.\n$ alpha/beta = 1 $", encoding="utf-8")
        result = self.render("native", preview=True)
        self.assertIn(b"engine=native", result.stderr)
        self.assertEqual(result.stdout, self.render("native").stdout)
        for face in (b"TyprstMath-Text", b"TyprstMath-Script"):
            self.assertIn(face, result.stdout)
        self.assertEqual(result.stdout.count(b"/ToUnicode "), 3)
        svg = ET.parse(self.preview).getroot()
        self.assertIn("0<𝑥<1", "".join(svg.itertext()).replace("\n", ""))
        self.assertIn("𝛼", "".join(svg.itertext()))
        self.assertEqual(len(svg.findall("{http://www.w3.org/2000/svg}path")), 1)

    @unittest.skipUnless(TYPST and fitz, "requires Typst and PyMuPDF")
    def test_local_math_ink(self):
        self.source.write_text(
            '#set text(fill: blue)\n#let pigment = rgb("ff88bb")\n'
            '$ text(fill: #pigment, (x+y)/z) = text(fill: #black, x) + a $\n'
            '$ text(fill: #red, a)/(z+1) + k^text(fill: #green, x) $\n'
            '$ sqrt(text(fill: #green, x/2)) + text(fill: #blue, text(fill: #red, alpha) + beta) $\n'
            '#let pigment = red\n$ text(fill: #pigment, (x+y)/z) = text(fill: #black, x) + a $',
            encoding="utf-8")

        def inks(doc):
            return [tuple(round(x * 255) for x in span["color"])
                    for page in doc for span in page.get_texttrace() for _ in span["chars"]]

        with fitz.open(stream=self.render("reference").stdout, filetype="pdf") as ref, \
                fitz.open(stream=self.render("native", preview=True).stdout, filetype="pdf") as native:
            differences(ref, native, pixels=True)
            self.assertEqual(inks(ref), inks(native))
        svg = ET.parse(self.preview)
        self.assertIsNotNone(svg.find(".//{*}text[@fill='rgb(255,136,187)']"))
        self.assertIsNotNone(svg.find(".//{*}path[@stroke='rgb(255,136,187)']"))

    @unittest.skipUnless(TYPST and fitz, "requires Typst and PyMuPDF")
    def test_fence_sizes_symbol_roles_and_chancery(self):
        for body in (
            r'$ [a,b/2] + lr(]sum_(x=1)^n], size: #50%) x $' + '\n'
            r'$ \{ (x/y) \} $' + '\n#set math.lr(size: 1em)\n$ { (a / b), a, b in (0; 1/2] } $',
            '#let loves = math.class("relation", sym.suit.heart)\n$x loves y and y loves 5$',
            '$ cal(D) $\n#show math.equation: set text(stylistic-set: 6)\n'
            '$ cal(D) $\n$ cal(R) != R $\n$ x_(z^cal(A)) + sqrt(cal(D)) = bold(cal(B)) $',
        ):
            with self.subTest(source=body):
                self.source.write_text(body, encoding="utf-8")
                with fitz.open(stream=self.render("reference").stdout, filetype="pdf") as ref, \
                        fitz.open(stream=self.render("native").stdout, filetype="pdf") as native:
                    differences(ref, native, pixels=True)

    @unittest.skipUnless(TYPST and fitz, "requires Typst and PyMuPDF")
    def test_glyphs_scripts_fractions_and_line_breaks(self):
        examples = [
            "The energy is $E=m c^2$, where $c$ is fixed.\n$ x^2 + y^2 = z^2 $",
            "#set page(width:193pt,height:232pt,margin:15pt)\n#set text(size:12pt)\n"
            "#set par(justify:true)\n#set align(center)\n"
            "old school fly $frac(x+1, y-1)=a_b$ #text(14pt)[hello,] yes! word",
            "#set page(width:124pt,height:90pt,margin:4pt)\n#set par(justify:true)\n"
            "The simple identity $x^2+y^2=z^2+2 sqrt(u)$ follows immediately "
            "from $a/b = sqrt(x+1)$, as before.\n\n"
            "$frac(x^2,2) + sqrt(2) = y_i$ at this point.",
            "#set page(width:102pt,margin:6pt)\n#set text(hyphenate:true)\n"
            "An extraordinary discovery is $a+b+c+d+e=f$, a short equality.",
            "A $sin(x) + cos(x)$ B.\n$ f(x) = exp(x) - ln(x) $",
            "$ bold(upright(x))_i + italic(Delta) = sans(alpha) + mono(a b) $\n"
            "$ cal(A) + scr(B) + frak(z) + bb(N) = NN $",
            "$ x_scr(A B C) + y^(t_scr(bold(D))) + x_cal(A B C) $\n"
            "$ x bold(-y) + serif(x+y)_1 + bold(x^2) + bold(x)^2 $",
            "$ italic(bb(D)) + bold(vec(a,b)) + frac(sans(A),scr(Z)) $",
            '#let n = -16\n#let m = 0.125\n#let name = "speed"\n'
            '$ bold(n + #n) + #m x + x^#name + #str(n) y $\n'
            '$ x_#n + #(n + 2) = #calc.abs(n) $',
            '#let double(n) = 2*n\n'
            '#for i in range(12) [Entry #i $x_#i + #i = #double(i)$.\n\n]',
            '#let n = 3\n$#n + 2$ $#n + 2$\n#let n = 4\n$#n + 2$',
            "A $beta^2 + gamma^2 approx 7$ B.\n$ alpha_i^2 + delta_i^2 $",
            "A $x/y$ B.\n\nC\n$ (a + b)/c = frac(x^2 + 1, y^2) $",
            "#set page(width: 80pt, height: 130pt, margin: 0pt)\n"
            "Are we $(x+y)^2$ and $a + b + c + d = e$?\n+ One $x/y$\n+ Two $2/3$",
            "#set text(fill: blue)\n$ f(x)/y = frac(1,2) $",
            "A $sum_(k=1)^n k$ and $integral_0^1 x dif x$.\n$ sum_(k=1)^n k = (n(n+1))/2 $",
            "$ x_(1+2) + f_i(t) = sin^2(t) + cos^2(t) $\n$ lim_(x -> 0) x $",
            "$ x = sqrt(3 - 2 sqrt(2)) $\n$ sqrt(frac(x^2 + 1, y + 3)) $",
            "A $x + sqrt(x^2+y^2)$, $log_2(8) = 3$ and $a + (b/c)$.",
            "$ product_(k=1)^n k $\n$ integral_0^infinity e^(-x) dif x $",
            "A $root(3,x)^2$ and $sqrt(a_i^2 + b_i^2)/x$.\n$ root(n+1, x^2+1) $",
            "$x^(y^2)$ and $frac(x_i^2, frac(y_i^2, 3))$.\n$ a/(b/c) $",
            "$sin(x)/cos(x)$ and $1/(sin(x) + cos(x))$ and $f(x_i^2)/g(x_j^2)$.",
            "#set text(size: 8pt)\nA $sqrt(h_(i+1))$ B.\n\nC",
            "#set text(size: 11pt)\nA $frac(sqrt(5^(e^2)),frac(1_B,sqrt(a * H^B_B)))$ B.",
            "$sqrt(2)$ #text(15pt, red)[$sqrt(2)$] $sqrt(2)$",
            "A $norm(vec(x, y))$ B.\n$ vec(1, 2)^2 = mat(1, 2; 3, 4) $",
            "$ cases(x, y, z) $ and $binom(n, k) = frac(n!, k!)$.",
            "$floor(x) + ceil(y) = round(z)$ and $abs(frac(x,y))$.",
            '#set math.mat(delim: "[", column-gap: 0.25em, align: right)\n'
            '$ mat(1, 2; 3, 4; 5, 6) $ and $mat(1, 2; 3, 4)$.',
            '$vec(x,y)$ #[\n#set math.vec(delim: "[")\n$vec(x,y)$\n] $vec(x,y)$',
            '#set math.vec(delim: none)\n$vec(x,y)$\n\nEnd.',
            '#set math.cases(reverse: true)\n$ cases(x, y, z) $',
            '$"distance" = "speed" dot "time offset"$ and $x_"start" + a^"end"$.',
            '$ cases(1 "if" x > 0, 2 "else, if" x < 0) $',
            '#set math.vec(delim: "[")\n$ vec(x) $ and $vec(x, y)$.',
            '$ sum_(k=0)^n k &= 1 + ... + n \\ &= (n(n+1)) / 2 $',
            '$ (3x + y) / 7 &= 9 && "given" \\ 3x + y &= 63 & "multiply by 7" '
            '\\ x &= 21 - y/3 & "divide by 3" $',
            '#set math.equation(numbering: "(1)")\n$ x $\n$ a &= b \\ c &= d $\n'
            '#[\n#set math.equation(numbering: none)\n$ z $\n]\n$ x/y $',
            '#set math.equation(numbering: "1.", number-align: left + bottom)\n'
            '$ E &= sqrt(m_0^2 + p^2) \\ &approx 125 "GeV" $\n$ sqrt(1/2) $',
            '#set page(width: 220pt, height: 130pt, margin: 10pt)\n'
            '#table(columns: (auto, 1fr), align: center, stroke: 0.4pt, '
            'table.header[Year][Count ($log_10$) and $x/y$], '
            + '[2026], [$sqrt(x + y)$ and $x_i$], ' * 12 + ')',
            '#table(columns:(auto,1fr),align:horizon,inset:7pt,'
            ' [Volume],$ pi h (D^2 - d^2) / 4 $,[Edge],$sqrt(2) / 12 a^3$)',
            '#let x = 33\n#let quantity = $ #x / 3 $\n#let x = 14\n'
            '#grid(columns:2,align:center+horizon,quantity,$ #x / 2 $)',
            '#let wrap(it) = table.cell(align:right,it)\n'
            '#table(columns:2, wrap($ sum_(i=1)^n i $), [Top $ a/b $ bottom])',
            '#grid(columns: (45pt, 1fr), align: center, [$sum_(i=1)^n a_i$ Z.], [$vec(1,2)$])',
            "#for i in range(40) [Entry #i $sum_(k=1)^n k$ and $f_i^2$.\n\n]",
            (Path(__file__).resolve().parents[1] / "fixtures/math.typ").read_text(encoding="utf-8"),
        ]
        for body in examples:
            with self.subTest(source=body[:70]):
                self.source.write_text(body, encoding="utf-8")
                with fitz.open(stream=self.render("reference").stdout, filetype="pdf") as ref, \
                     fitz.open(stream=self.render("native").stdout, filetype="pdf") as native:
                    count, _, _, _ = differences(ref, native)
                    self.assertGreater(count, 0)

    def test_all_bundled_faces(self):
        self.source.write_text(
            "Regular *Bold* _Italic_ *_Both_*\n\n"
            "`Mono` *`Bold`* _`Italic`_ *_`Both`_*\n\n"
            "Math $x^(y^2)$ and $root(n, x)$.", encoding="utf-8")
        pdf = self.render("native").stdout
        self.assertIn(b"TyprstMath-ScriptScript", pdf)
        if fitz:
            with fitz.open(stream=pdf, filetype="pdf") as doc:
                self.assertEqual(len(doc[0].get_fonts()), 11)
                self.assertFalse(doc.is_repaired)

    @unittest.skipUnless(fitz, "requires PyMuPDF")
    def test_math_encodings_with_alternate_text(self):
        # Each term uses a different encoding at all three script sizes.
        # Faces 56 through 67 in between the math ranges belong to text.
        terms = ("x", "emptyset", "angle.arc", "infinity.tie", '"A"', "upright(A)",
                 "bold(upright(A))", "sans(upright(A))", "sans(bold(upright(A)))",
                 "mono(A)", "bb(italic(e))")
        text = ('#smallcaps[Quita *Bold* _École_ *_Trainset_*] #super[st] *#sub[12]* _#super[32]_ *_#super[2]_*\n\n'
                '◆ *◆* _◆_ *_◆_* #text(weight:600)[Heavy] '
                '#text(weight:600,style:"italic")[Heavy]\n\n'
                '#text(number-width:"proportional")[100] Пример Ładny\n\n')
        text += "\n\n".join(f"A ${v}$ $x^({v})$ $x^(y^({v}))$" for v in terms)
        self.source.write_text(text, encoding="utf-8")
        pdf = self.render("native").stdout
        with fitz.open(stream=pdf, filetype="pdf") as result:
            self.assertFalse(result.is_repaired)
            faces = {font[4] for page in result for font in page.get_fonts()}
            expected = {f"F{i}" for i in [0, *range(32, 56), 56, 60, *range(64, 77), *range(92, 100), *range(101, 104)]}
            self.assertEqual(faces, expected)
            if TYPST:
                with fitz.open(stream=self.render("reference").stdout, filetype="pdf") as ref:
                    differences(ref, result)

    def test_repeated_formula_observes_shadowing(self):
        # The same bytes acquire a different meaning after the let.
        self.source.write_text("$alpha + beta$ $alpha + beta$\n#let alpha = 3\n$alpha + beta$",
                               encoding="utf-8")
        self.assertIn(b"shadowed math identifier", self.render("native", 1).stderr)
        got = self.render("auto").stdout
        if TYPST:
            assert_same_pdf(self, got, self.render("reference").stdout)

    @unittest.skipUnless(TYPST and fitz, "requires Typst and PyMuPDF")
    def test_sizes_and_operators(self):
        for body in [
            '$sum_i x_i/2 = display(sum_i x_i/2)$',
            '$ script(X_1^2, cramped: #false) + sscript(a/b) = inline(sum_i x_i/2) $',
            '$ display(cramped: #true, sqrt(x^2+1)) = x^script(y_1) $',
            '$ op("argmax", limits: #true)_(i=1)^n x_i $',
            '$ inline(Pr_(x->0) x) = op(limits: #false, "arg min",)_i a_i $',
            '$ a sin script((a+b)^2) + sin abs(x) $',
            '$ script(integral_0^1 x dif x) = abs(display(1/2)) $',
        ]:
            with self.subTest(source=body):
                self.source.write_text(body, encoding="utf-8")
                with fitz.open(stream=self.render("reference").stdout, filetype="pdf") as ref, \
                     fitz.open(stream=self.render("native").stdout, filetype="pdf") as native:
                    self.assertGreater(differences(ref, native)[0], 0)

    @unittest.skipUnless(TYPST and fitz, "requires Typst and PyMuPDF")
    def test_delimiter_assemblies(self):
        for size, expr in [
            (9, 'vec(delim: "}", h, a+b, a+b)'),
            (8, 'floor(vec(A, 3, h))'),
            (10, 'vec(delim: "⟦", A, 3, 1, x_n)'),
            (15, 'vec(delim: "⌋", y^2, f_i, y^2)'),
            (11, 'norm(vec(1,2,3,4)) + root(3, vec(A,3,h))'),
        ]:
            with self.subTest(size=size, expr=expr):
                self.source.write_text(
                    '#set page(width:320pt,height:210pt,margin:9pt)\n'
                    f'#set text(size:{size}pt)\n$ {expr} $', encoding="utf-8")
                with fitz.open(stream=self.render("reference").stdout, filetype="pdf") as ref, \
                     fitz.open(stream=self.render("native").stdout, filetype="pdf") as native:
                    self.assertGreater(differences(ref, native, pixels=True)[0], 0)

    @unittest.skipUnless(TYPST and fitz, "requires Typst and PyMuPDF")
    def test_scripts_and_decorations(self):
        for expr in [
            "a'''_b = a^'''_b",
            "scripts(sum)_1^2 != sum_1^2",
            "limits(A)_1^2 != A_1^2",
            "attach(Pi, t: x, b: y, tl: 1, bl: 2, tr: 3, br: 4)",
            "attach(sum, t:n, b:i=0, tl:A, br:z)",
            "attach(f, br:i, tl:1/2) + attach(overline(f), br:y)",
            "attach(script(x), tl:i, tr:b, bl:sqrt(x+1))",
            'script(y = attach("Hi"))',
            "f: NN -> RR",
            "underline(1 + 2 + ... + 5) = overline(x_i^2)",
            "cancel(Pi, angle: #90deg) + cancel(x, angle: #(a => a + 45deg))",
            "cancel(stroke: #(thickness: 0.8pt, paint: lime), length: #1cm, cross: #true, g^2)^2 y",
            "cancel(pi, stroke: #red, length: #300%, angle: #10deg)/2",
            "cancel(1/(1+x), inverted: #true)",
        ]:
            with self.subTest(expr=expr):
                self.source.write_text(
                    '#set page(width:290pt,height:165pt,margin:8pt)\n'
                    f'#set text(size:9pt)\n$ {expr} $', encoding="utf-8")
                with fitz.open(stream=self.render("reference").stdout, filetype="pdf") as ref, \
                     fitz.open(stream=self.render("native").stdout, filetype="pdf") as native:
                    self.assertGreater(differences(ref, native, pixels=True)[0], 0)

    @unittest.skipUnless(TYPST and fitz, "requires Typst and PyMuPDF")
    def test_horizontal_math_accents(self):
        for size, expr in [
            (12, r"accent(a, \u{0303}) = tilde(a)"),
            (10, "grave(a) + accent(a, `) + acute(i)"),
            (9, "dot.double(j) + hat(i, dotless: #false) + tilde(dot(x))"),
            (12, "underbrace(a+b+c, n+1) + overbracket(x, i=1)"),
            (11, "overbrace(x+y, 3)"),
            (11, "overparen(x^2+y^2) + undershell(1/2)"),
            (15, "harpoon.lt(x_(i=1))"),
            (9, "script(harpoon(x_(i=1)))"),
            (8, "script(a + harpoon.lt(sum)_(x+y))"),
            (14, "harpoon.lt(sqrt(x+y), size: #200%)"),
            (14, "dash((a+b)/c)_1^2"),
            (14, "dash(hat(x^2), size: #200%)^2"),
            (12, "script(harpoon(size: #100%, mat(1,2;3,4)))"),
            (8, "arrow.l(vec(1,2))"),
        ]:
            with self.subTest(size=size, expr=expr):
                self.source.write_text(
                    '#set page(width:360pt,height:175pt,margin:10pt)\n'
                    f'#set text({size}pt)\nA ${expr}$ B.', encoding="utf-8")
                with fitz.open(stream=self.render("reference").stdout, filetype="pdf") as ref, \
                     fitz.open(stream=self.render("native").stdout, filetype="pdf") as native:
                    self.assertGreater(differences(ref, native, pixels=True)[0], 0)

    @unittest.skipUnless(TYPST and fitz, "requires Typst and PyMuPDF")
    def test_groups_spacing_and_display_list_items(self):
        cases = [
            "A $x_i!^2 + x^(i+j)! + x^i ! + x_i!=2$ B.",
            '$ mat(..#range(1, 5).chunks(2)) $\n$mat(..#range(-2, 4).chunks(3))$',
            '#let data = ((1,-2,13), (4,5,6))\n#let matrix = math.mat(..data)\n'
            'Here $v := matrix$.\n$ matrix + matrix $\n#math.mat(..data)',
            '#let rows = range(6).chunks(2)\n#set math.mat(delim:"[", align:right)\n'
            'Inline $mat(..#rows)$ and display $ mat(..#rows) $',
            '#math.equation(block:true, alt:"heat balance", $dif S = (delta q)/T$)',
            'Inline #math.equation($ x/y $), then #math.equation(block:true, $a/b$) end.',
            '#set math.equation(numbering:"(1)")\n'
            '#show math.equation: set block(above:8pt, below:16pt)\n'
            'Before $x$.\n$ a = b/c $ \nAfter.\n\n#block[Normal gap.]',
            '#show math.equation: set block(spacing:1em)\n'
            'Before. #[#show math.equation: set block(above:3pt)\n$ z/3 $] After.\n$ z/3 $',
            "$ T_n = 2T_(n-1)+n, #h(2cm) T_0 = c. $",
            "$A in [2,32)$ or $(x/2,3]$\n$ sum_0^30x^2 = integral_0^30x space d x $",
            "$a thin b med c thick d quad e wide f$ and $x space -2$.",
            "$a space.thin b space.med c space.hair d space.en e space.quad f$",
            "$a space.fig b space.punct c space.nobreak d space.nobreak.narrow e$",
            '#show math.equation: set text(14pt, fill:blue)\nInline $x/y$.\n$ x/y $\nAfter.',
            'A $x/y$.\n\n#[#show math.equation: set text(weight:"regular")\n'
            'B $x/y$ and $sqrt(x^2 + y^2)$.\n$ mat(1,2;3,4;5,6) $]\n\nC $x/y$.',
            '#show math.equation: set text(weight:"regular",size:13pt)\n'
            '#set math.equation(numbering:"(1)")\n$ overline(x) = integral_0^1 x space d x $',
            "$ script(a #h(0.75em) b) + x^(c #h(2pt) d) $",
            "$ f(x, y) := cases((x dot y)/2, 2) $",
            "$ sum_(i=0)^n (Q_i (a_i - epsilon)) / 2 $",
            "$ sin [a+b]^2 + {0,1,2}^n + {0}^* $",
            "$ chevron.l(x/2) + chevron.l (x) $",
            '$ {x in RR | x "is natural"} $\n$ {x mid(|) sum_(i=1)^n w_i abs(f_i (x)) < 1} $',
            '$ sin |x| + op("test") || y $\n$ a arrow.squiggly b $',
            r"$ dot \ dots \ ast \ tilde \ star $",
            "Here $arrow.t.quad$ is an arrow and $arrow.l$ is another.",
            "$ a_1 = (T_(n-1)/T_(n-2))^4 + [x/y]^2, $",
            "List\n1. $ sum_(k=1)^n k^3 $\n2. $ sqrt(x+1) $\n\nEnd.",
            '#set text(lang:"es")\n#set enum(numbering:"ai)")\n'
            '1. $ sum_(k=1)^n k^3 $\n2. $ sum_(k=1)^n k 2^k $\n3. $ 1/2 $',
            "- $ 1/2 $\n- $ a $",
        ]
        for body in cases:
            with self.subTest(source=body):
                self.source.write_text(
                    "#set page(width:390pt,height:230pt,margin:12pt)\n" + body,
                    encoding="utf-8")
                with fitz.open(stream=self.render("reference").stdout, filetype="pdf") as ref, \
                     fitz.open(stream=self.render("native").stdout, filetype="pdf") as native:
                    self.assertGreater(differences(ref, native, pixels=True)[0], 0)

    @unittest.skipUnless(shutil.which("pdftotext"), "requires Poppler")
    def test_assembled_arrow_has_one_text_character(self):
        self.source.write_text('$ arrow(a+b+c+d) $', encoding="utf-8")
        pdf = self.render("native").stdout
        text = subprocess.check_output(["pdftotext", "-", "-"], input=pdf).decode("utf-8")
        self.assertEqual(text.count("\u20d7"), 1, text)

    @unittest.skipUnless(TYPST and shutil.which("pdftotext"), "requires Typst and Poppler")
    def test_baseline_changes_preserve_extracted_spacing(self):
        for source in (
            "$ (-1)^n + (1/2 + 3)^(-1/2) $",
            # A baseline change must not split the final piece of a
            # horizontal construction out of its ActualText span.
            r"$ arrow(P_(c, i dot j) P_(1, i) j) \ "
            r"arrow(P_(c, i dot j) P_(1, i) j, dotless: #false) $",
            r"$ P -> Q stretch(->, size: #200%) R \ "
            'R stretch(->) S stretch(->, size: #50%)^"epimorphism" T $',
            '$ x = underbrace(1 + 2 + ... + 5, underbrace("numbers", x + y)) $',
            "#table(columns: (70pt,), align: horizon + center, stroke: 0.6pt, "
            "[$mat(2241/2210,-71/1105;-71/1105,147/1105)$])",
        ):
            with self.subTest(source=source):
                self.source.write_text(source, encoding="utf-8")
                pdf = self.render("native").stdout
                reference = self.render("reference").stdout
                for mode in ("-layout", "-raw"):
                    cmd = ["pdftotext", mode, "-", "-"]
                    self.assertEqual(subprocess.check_output(cmd, input=pdf),
                                     subprocess.check_output(cmd, input=reference))

    def test_stretched_mark_preview_uses_outlines(self):
        self.source.write_text("$ arrow(a+b+c+d) + dot(i) $", encoding="utf-8")
        self.render("native", preview=True)
        svg = ET.parse(self.preview)
        shapes = svg.findall(".//{*}g[@aria-label='\u20d7']/{*}path")
        self.assertGreater(len(shapes), 2)
        self.assertTrue(all(path.get("d", "").startswith("M") for path in shapes))
        self.assertNotIn("\u20d7", "".join(svg.getroot().itertext()))

    @unittest.skipUnless(TYPST and fitz, "requires Typst and PyMuPDF")
    def test_stretched_relations_and_delimiters(self):
        for expr in [
            'H stretch(=)^"define" U + p V',
            'f : X stretch(->>, size: #150%)_"surjective" Y',
            r'x stretch(harpoons.ltrb, size: #3em) y stretch(\[, size: #150%) z',
            'a stretch(↚)^"label"_"alongword" y',
            'x stretch(->, size: #(100% + 1.5em))^"surjection" y',
            'stretch(=, size: #1.8em)',
            'sscript(stretch(=, size: #3em))',
        ]:
            with self.subTest(expr=expr):
                self.source.write_text('#set page(width:410pt, height:auto, margin:12pt)\n'
                                       f'#set text(14pt)\n$ {expr} $', encoding="utf-8")
                with fitz.open(stream=self.render("reference").stdout, filetype="pdf") as ref, \
                     fitz.open(stream=self.render("native").stdout, filetype="pdf") as native:
                    self.assertGreater(differences(ref, native, pixels=True)[0], 0)

    def test_stretch_search_and_preview(self):
        self.source.write_text('$ a stretch(->>, size: #5em) b $', encoding="utf-8")
        result = self.render("native", preview=True)
        svg = ET.parse(self.preview)
        shapes = svg.findall(".//{*}g[@aria-label='↠']/{*}path")
        self.assertGreater(len(shapes), 2)
        self.assertEqual(result.stdout.count(b"/ActualText<FEFF21A0>"), 1)
        if shutil.which("pdftotext"):
            text = subprocess.check_output(["pdftotext", "-", "-"], input=result.stdout)
            self.assertEqual(text.decode().count("↠"), 1)

    def test_cancellation_preview(self):
        self.source.write_text(
            '$ cancel(sum x, cross: #true, stroke: #(paint: red, thickness: 1.5pt, dash: "dashed")) $',
            encoding="utf-8")
        self.render("native", preview=True)
        paths = ET.parse(self.preview).findall('.//{http://www.w3.org/2000/svg}path[@stroke-dasharray]')
        self.assertEqual(len(paths), 2)
        for path in paths:
            self.assertEqual(path.get("stroke-dasharray"), "3 3")
            self.assertAlmostEqual(float(path.get("stroke-width")), 1.5)

    def test_interpolation_keeps_typed_arguments_and_quotes(self):
        for body in ['#let n = 2\n$ frac(#n, 3) $',
                     '#let n = 2\n$ sqrt(#n) $',
                     r'#let t = "a\" + x + \"b"' + '\n$ #t $']:
            with self.subTest(source=body):
                self.source.write_text(body, encoding="utf-8")
                self.render("native", 1)
                code = 0 if "#let t" in body else 1
                got = self.render("auto", code).stdout
                if TYPST:
                    want = self.render("reference", code).stdout
                    if not code:
                        assert_same_pdf(self, got, want)

    def test_decline_malformed_math_before_writing(self):
        for body in ["$x", "$frac(1,2,3)$", "$y^$", "$αβ$", "$foo + bar$", "$x + )$",
                     '#math.mat(())', '#math.mat((1,2), (3,))', '#math.mat(("x",2))',
                     '#math.mat((1pt,2pt))', '$ mat(..#range(3)) $', '$ mat(..#range(6).chunks(2),0) $',
                     '#math.equation([])', '#math.equation($x$, $y$)',
                     '#math.equation(block:"yes", $x$)', '#math.equation(alt:2, $x$)',
                     '#math.equation([$x$something$y$])',
                     "$a^b^c$", "$bold(x,y)$", "$bold(x$", "$script(a,b)$",
                     "$bold(a;b)$", "$text(fill: #red, a; b)$", "$sqrt(a;b)$", "$frac(a;b,c)$",
                     "$a #h(2cm)[oops] b$", "$a #h(1pt).bogus b$", "$a #h(1, 2) b$",
                     "$x + {z]$", "$a #h(2cm)^2 b$", "$sin [x^2$",
                     "$ phi(x, alpha: y) $", "$cancel(x, x)$", "$cancel()$",
                     "$attach(x, b:1, b:2)$", "$attach(t:2)$", "$attach(x, a:2)$",
                     "$cancel(x, angle: #3pt)$", "$cancel(x, length: #90deg)$",
                     "$cancel(x, cross: #true, cross: #false)$",
                     "$accent(x)$", "$dot()$", "$dot(x, size: #1cm)$",
                     "$hat(x, dotless: #true, dotless: #false)$",
                     "$underbrace(x, a, b)$", "#let dot = 2\n$dot(x)$",
                     "$display(x, unknown: #true)$", '$op("test", limits: 1)$',
                     "$sscript(cramped: #true, x, cramped: #false)$",
                     "$" + "scr(" * 64 + "A" + ")" * 64 + "$",
                     "$" + "(" * 64 + "x" + ")" * 64 + "$"]:
            with self.subTest(source=body):
                self.source.write_text("Ordinary text first. " + body, encoding="utf-8")
                self.assertIn(b"unsupported by native", self.render("native", 1).stderr)

    @unittest.skipUnless(TYPST, "requires Typst")
    def test_complete_engine_where_native_refuses(self):
        for body in ["$ cancel(x, angle: #(a => a)) $", "$ mat(augment: #1, 1, 2; 3, 4) $",
                     "$ overbrace(x+y, #text(red)[3]) $", '$ class("relation", x) $']:
            with self.subTest(source=body):
                self.source.write_text("A $x^2$ and\n" + body + "\nB", encoding="utf-8")
                self.render("native", 1)
                result = self.render("auto")
                self.assertIn(b"engine=blood", result.stderr)
                assert_same_pdf(self, result.stdout, self.render("reference").stdout)


if __name__ == "__main__":
    unittest.main()
