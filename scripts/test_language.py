"""Exercise the Blood evaluator against Typst without allowing delegation."""
import importlib.util
import os
from pathlib import Path
import random
import shutil
import subprocess
import sys
import tempfile
import unittest

BINARY = Path(os.environ.get("TYPRST_BIN", "./typrst")).resolve()
TYPST = shutil.which(os.environ.get("TYPRST_TYPST", "typst"))
PDFTOTEXT = shutil.which("pdftotext")


class LanguageTests(unittest.TestCase):
    def setUp(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.root = Path(tmp.name).resolve()
        self.src = self.root / "main.typ"
        self.env = {k: v for k, v in os.environ.items()
                    if not k.startswith(("TYPST_", "TYPRST_"))}
        self.env.update(SOURCE_DATE_EPOCH="1700000000", TYPST_IGNORE_SYSTEM_FONTS="true")

    def compile(self, native=True):
        args = ([BINARY, "build", "--engine", "native", self.src, "-o", "-"] if native
                else [TYPST, "compile", self.src, "-"])
        return subprocess.run(args, capture_output=True, env=self.env, timeout=10)

    def text(self, native):
        result = self.compile(native)
        self.assertEqual(result.returncode, 0, result.stderr.decode(errors="replace"))
        return subprocess.check_output([PDFTOTEXT, "-layout", "-", "-"],
                                       input=result.stdout, timeout=10).decode().strip()

    @unittest.skipUnless(TYPST and PDFTOTEXT, "needs Typst and pdftotext")
    def test_expressions_and_bindings(self):
        chapter = self.root / "chapters"
        chapter.mkdir()
        (self.root / "lib.typ").write_text("#let a = 4\n#let f(n) = a * n", encoding="utf-8")
        (chapter / "one.typ").write_text(
            '#import "../lib.typ": (f as times,)\n#times(5)', encoding="utf-8")
        (chapter / "lib.typ").write_text('#let show-page() = [#include "one.typ"]', encoding="utf-8")
        for src in (
            '#let size(x:auto)=if x==auto {"default"} else {"custom"}\n'
            '#size() #size(x:1pt) #size(x:(x:1pt)) #size(x:none) #(auto != 50%)',
            '#if false [#include "missing.typ"] else [OK]',
            '#import "chapters/lib.typ": show-page\n#show-page()',
            '#import "lib.typ" as kit\n#let d = dictionary(kit)\n#d.keys() #d.at("f")(3)',
            "#(0x10 + 2 * 3) #(not 2 in (1, 3)) #(true or bad) #(-0.000001)",
            '#let s = "A\\u{42}"\n#(s * 2) #upper("word") #("Café".len())',
            "#let a = 3\n#let f(x, y:a) = { let p = x*y; p+1 }\n#let a = 7\n#f(2) #f(2, y:a)",
            "#let a = 1\n#let label = [#a]\n#let a = 2\n#let wrap(body) = [*#body*]\n#wrap[#label]",
            "#let (_, y, _) = (1, 2, 3)\nThe y coordinate is #y.",
            '#let (x,y) = (y:4,x:8,z:1)\n#let f(a,b) = a+b\n#f(..(x,y))',
            '#let opts=(fill:blue)\n#text(..opts)[Blue] #text(16pt, rgb("#239dad"))[*Typst*]',
            '#str.len("abc") is the same as\n#"abc".len()',
            '#set page(width:250pt, height:180pt, margin:(rest:8%, x:5% + 4pt))\nA#h(30%)B#v(10%)C',
            '#set page(margin:10%)\n#table(columns:(25%,1fr),[First],[Second])',
            '#(100% - 50pt).length #(100% - 50pt).ratio #(2cm + 5mm).mm()',
            '#for phase in ("Launch", "Orbit", "Descent") [+ #phase]',
            "#for i in range(5, -1, step:-2, inclusive:true) { let n=i*i; [#n.] }",
            '#for (k,v) in (a:1, b:2) [#k#v.] #(a:1).at("b", default:9)',
            '#for (i,s) in ("one","two").enumerate(start:1) [#i#s.]',
            '#let array=(2,3,5)\n#calc.min(..array) #calc.max("typst","is","cool")',
            "#calc.sqrt(2.5) #calc.binom(10,5) #range(8).filter(calc.even).sum()",
            "#range(6).map(n => n*n).filter(n => n > 1).sum()",
            '#int("−ff",base:16) #str(255,base:16) #float(40%) #float("2.3e-4")',
            '#calc.round(calc.pi,digits:3) #calc.rem(-1.75,0.5) #calc.quo(-4,3)',
            '#(-8).bit-rshift(2) #(-1).bit-rshift(58,logical:true) #(5).signum()',
            '#repr((float(-0), float(int(-0.5)), float.signum(-0.0)))',
            '#(a:-2,b:1,c:-6).map(calc.abs).filter(calc.even)',
            '#("2", "4", "8").map(int).sum()',

            '#range(1, 5).rev().slice(1).map(str).join(", ", last:" and ")',
            "#if true [OK] else [#missing]\n#for i in range(0) [#missing]",
            "A#let x = 1\nB#let y = 2;\nC#let z = 3 // note\nD",
            '#import "lib.typ" as lib\n#let a = 7\n#lib.f(3) #include "/chapters/one.typ"',
        ):
            with self.subTest(src=src):
                self.src.write_text(src, encoding="utf-8")
                self.assertEqual(self.text(True), self.text(False))

    @unittest.skipUnless(TYPST and PDFTOTEXT, "needs Typst and pdftotext")
    def test_alignment_and_direction(self):
        for src in (
            '#(top + right).x #left.x #left.y (none)',
            '#left.axis() #bottom.axis() #(left + top).axis()',
            '#top.inv() #left.inv() #center.inv() #(left + bottom).inv()',
            '#direction.from(left) #direction.from(top) #direction.to(right) #direction.to(bottom)',
            '#ltr.axis() #ttb.axis() #ltr.sign() #rtl.sign() #ttb.sign() #btt.sign()',
            '#ltr.start() #rtl.start() #ttb.end() #btt.end() #direction.inv(ltr)',
            '#stack(dir: direction.to(left))[A][B][C]',
        ):
            with self.subTest(src=src):
                self.src.write_text(src, encoding="utf-8")
                self.assertEqual(self.text(True), self.text(False))

    @unittest.skipUnless(TYPST and PDFTOTEXT, "needs Typst and pdftotext")
    def test_system_and_standard_modules(self):
        for src in (
            '#("table" in std) #("nope" in std) #("inputs" in sys)',
            '#type(sys) #type(std) #repr(sys) #repr(std)',
            '#let upper(x)=x\n#upper("foo") #std.upper("foo")',
            '#version(1) #version((1,2),3) #sys.version #sys.version.patch',
            '#(sys.version >= version(0,14)) #(version(1,0) == version(1))',
            '#array(sys.version) #version(1).at(3) #sys.version.at(-1)',
            '#let x=version()\n#x #array(x)',
            '#sys.inputs.at("name", default:"Anon") #sys.inputs.keys()',
            '#dictionary(sys).at("version") #dictionary(sys).keys() #dictionary(sys).inputs.keys()',
        ):
            with self.subTest(src=src):
                self.src.write_text(src, encoding="utf-8")
                self.assertEqual(self.text(True), self.text(False))

    @unittest.skipUnless(TYPST and PDFTOTEXT, "needs Typst and pdftotext")
    def test_integer_boundaries_and_special_floats(self):
        for src in (
            '/ Max: #int.max\n/ Min: #int.min',
            '#(-8).bit-rshift(2,logical:true) #int.from-bytes(bytes((0,0,0,0,0,0,0,1)))',
            '#str(int.min,base:16) #repr(int.min) #int.max.bit-xor(int.min)',
            '#(9007199254740993 - 9007199254740992) #int.from-bytes(int.min.to-bytes())',
            '#float.is-nan(0) #float.is-nan(float.nan) #float.is-infinite(float.inf)',
            '#float.nan.signum() #(-float.inf).signum() #repr(-float.inf)',
        ):
            with self.subTest(src=src):
                self.src.write_text(src, encoding="utf-8")
                self.assertEqual(self.text(True), self.text(False))

    @unittest.skipUnless(TYPST and PDFTOTEXT, "needs Typst and pdftotext")
    def test_return_guards_and_representations(self):
        (self.root / "parts.typ").write_text(
            '#let suffix = " ok"\n#let label-for(x) = {return str(x) + suffix}', encoding="utf-8")
        for src in (
            '#let convert(x)={if x < 0 {let y=-x;return y}; let y=x+1;return y}\n'
            '#convert(-2) #convert(4)',
            '#let f(n)={assert(n!=0);if n < 0 {return -n};n}\n#f(-3) #f(7)',
            '#let title(x)=context {if x==0{return} else if x==1{return [A]};'
            'let next=x+1;return [#next]}\n#title(0)#title(1)#title(2)',
            '#let index-of(xs, key) = { for (i, x) in xs.enumerate() { if x == key { return i } }; -1 }\n'
            '#index-of(("A","B","C"),"B") #index-of(("A","B"),"C")',
            '#let get(n)={for i in range(5) { if i==n { return [Row #i] } }; [Missing]}\n'
            '#get(3) #get(6)',
            '#let f(n)={let guard(x)={if x>0{if x==2{return 7};return x};0};guard(n)+1}\n'
            '#f(2) #f(1) #f(-2)',
            '#let f(n)={if n>0 {assert(n>=1);let s="ok";return s};"other"}\n#f(2) #f(0)',
            '#let twice(x) = {return x*2}\n#twice(4) #repr(twice)',
            '#let fmt(x) = {if x < 0 {return [negative]}; [#x]}\n#fmt(-1) #fmt(3)',
            '#let yes() = {if true {return [ok]}; [#missing]}\n#yes()',
            '#let row(hide,details)={if hide {return}\n'
            'pad(bottom:4pt,[Item])\n details}\n#row(true,[skip]) #row(false,[tail])',
            '#let format(hide,authors)={if hide {return}\n'
            'let names=authors.map(a=>upper(a)); [Authors: ]; names.join(", ")}\n'
            '#format(false,("Ada","Lin"))',
            '#let unused(bib)={let fmt(x)={text(x)}\n'
            'show bibliography: it=>fmt(it)\nset bibliography(title:none)\nbib}\nVisible',
            '#range(20).map(x => {return x*x}).sum() #repr(x => x*x)',
            '#let pick(n)={if n==0 {return 9};if n==1{return 5};return n}\n#pick(0) #pick(1) #pick(2)',
            '#let f(n)={if n==0{return 2}else if n==1{return 3}else{return 4}}\n#f(0) #f(1) #f(2)',
            '#let f(n)={assert(n>0);let a=n+1;return x=>x+a}\n#f(2)(3)',
            '#let f(n)={let a=0;if n>0 {for i in range(n){let z=i+1;a+=z}};return a}\n#f(3) #f(0)',
            '#let f(n)={let a=0;for i in range(n){let z=i+1;if calc.odd(z){a+=z}};return a}\n#f(6)',
            '#let f(x)={if x>0 {x+=1; return [Item #x]}; [no]}\n#f(2) #f(0)',
            '#let f(x)={for i in range(8){x+=i; if x>3{return x}};0}\n#f(1)',
            '#let f(x)={if x>0 {x+=1; return y=>x+y}; y=>y}\n#f(1)(4)',
            '#let f(x)={for i in range(5){x+=i; for j in range(3){x+=j; if x>4{return [#i #j #x]}}};'
            ' [no]}\n#f(1)',
            '#let f(x,k:1)={if x>0 {x+=k; return x};0}\n#range(32).map(f.with(k:3)).sum()',
            '#import "parts.typ": label-for as render\n#render(<intro>) #repr(render)',
            '#repr([*Hi*]) #repr([Hello]) #repr([_word_]) #repr([])',
            '#str(<intro>) #type(<glacier>) #(label("note") == <note>)',
            '#let title = [*Strong* title]\n#if title != "" [#title]',
        ):
            with self.subTest(src=src):
                self.src.write_text(src, encoding="utf-8")
                self.assertEqual(self.text(True), self.text(False))

    @unittest.skipUnless(TYPST and PDFTOTEXT, "needs Typst and pdftotext")
    def test_unicode_identifiers_and_markup_escapes(self):
        (self.root / "values.typ").write_text("#let 价 = 5", encoding="utf-8")
        for src in (
            '#let _schön = "OK"\n#let 始料不及 = "unused"\n#let π = calc.pi\n'
            '#if -π < 0 { _schön } else { 始料不及 }',
            '#let δ-2 = 17\n#let λ(値, 量: 2) = 値 * 量\n#λ(δ-2, 量: 3)',
            '#let 名 = (名: 43)\n#名.名',
            '#let 𐐀test = 9\n#let x𝟜 = 6\n#(𐐀test + x𝟜)',
            '#let café = 12\n#let cafe\u0301 = 2\n#café #cafe\u0301',
            '#let δ = "captured"\n#let value = [#δ]\n#let δ = "new"\n#value #δ',
            '#import "values.typ": 价\n#价… #1π',
            r'price \$1.50! \u{00000000041} \u{e9} \u{03C0} \u{23} \u{2A} \u{5C}',
            r'`\u{41}` \u{41} #"A\u{42}"',
        ):
            with self.subTest(src=src):
                self.src.write_text(src, encoding="utf-8")
                self.assertEqual(self.text(True), self.text(False))

    def test_invalid_unicode_identifiers_and_markup_escapes(self):
        for src in (
            r'\u{}', r'\u{4', r'\u{ffz}', r'\u{0x41}', r'\u{+41}', r'\u{-1}',
            r'\u{d800}', r'\u{DFff}', r'\u{110000}', r'\u{100000000000000000001}',
            r'#if false [\u{z}]', r'#let unused = [\u{d800}]',
            '#let \u0301a = 1', '#let 😱 = "bad"', '#let 1π = 1',
            '#let a = 1\n#aπ', '#let π = 1\n#π-2', '#let π = 1\n#(1π)',
        ):
            with self.subTest(src=src):
                self.src.write_text(src, encoding="utf-8")
                result = self.compile(True)
                self.assertEqual(result.returncode, 1, result.stderr)
                self.assertNotIn(b"blood trap", result.stderr)
                self.assertEqual(result.stdout, b"")
                if TYPST:
                    self.assertNotEqual(self.compile(False).returncode, 0)

    @unittest.skipUnless(TYPST and PDFTOTEXT, "needs Typst and pdftotext")
    def test_string_matching_and_unicode(self):
        for src in (
            r'#"a".to-unicode() #("a\u{0300}".codepoints().map(str.to-unicode))',
            '#str.from-unicode(97) #str.from-unicode(128161).to-unicode()',
            '#"Day by Day.".matches("Day")',
            r'#"quoted\n  words" text #"\"hello\n  world\"!"',
            r'#text(blue)[first #"line one\nline two" last]',
            '#"a,b;c".split(regex("[,;]"))',
            r'#"id42 id129".matches(regex("id\\d+")).map(m => m.start)',
            r'#"a1b23".replace(regex("\\d+"), m => str(m.end), count:2)',
            r'#"aa".match(regex("^[a-z]+$")).text #"abc123".position(regex("\\d+"))',
            r'#(regex("\\d+") in "042") #"aaa".ends-with(regex("aa"))',
            r'#repr(regex("\\w+")) #(type(regex("[0-9]")) == regex)',
            '#"éaé".matches("é").map(m=>m.start) #"abc".matches("").len()',
            '#"abc".match("b").text #"a".find("b") #"ab".position("b")',
            '#"abc".starts-with("a") #"abc".ends-with("c") #"é".contains("é")',
            '#"abracadabra".replace("a", m => str(m.start), count:3)',
            '#"é,a,b".split(",").map(str.len) #("  a ", "b ").map(str.trim).join("/")',
            '#"àb".clusters().map(str.len) #"àb".rev().codepoints().map(str.to-unicode)',
            '#"ê".at(2,default:"end") #"é!".slice(-1,count:1) #"xxx".trim("x",at:end,repeat:false)',
            'A #"" B #none C #[] D\n\n#""\n\nAfter',
        ):
            with self.subTest(src=src):
                self.src.write_text(src, encoding="utf-8")
                self.assertEqual(self.text(True), self.text(False))
        for src in (
            '#let f(hide)={if hide {return}; [X]; let y=}\n#f(true)',
            '#let f(hide)={if hide {return}; [X] [Y]}\n#f(true)',
            '#let unused(bib)={show bibliography: it=>; bib}\nVisible',
            '#let f(bib)={show bibliography: it=>text(it); bib}\n#f([title])',
            '#str.from-unicode(1114112)', '#"é".at(1,default:3)', '#"ab".to-unicode()',
            '#(2,1).sorted(by:(x,y)=>x == y)', '#(1,2).dedup(by:(x,y)=>x < y)',
            '#(2,1).sorted(by:(x,y)=>x < y+1)', '#(2,1).sorted(by:(a,b,c)=>a <= b)',
            '#dictionary((x:1,))', '#dictionary(std)', '#dictionary(sys,sys)',
            r'#"empty\n\nline"', r'#"tab\tstop"', r'#"return\rbreak"',
            '#let invalid = regex("[a-")\nIgnored', '#"é".contains(regex("[a-z]"))',
            '#"aba".matches(regex("(ab)"))', '#"abc".matches(regex("a*"))',
            '#"x".trim(at:left)', '#"abc".replace("a",x=>false)', '#"x".matches(regex("."))',
        ):
            with self.subTest(src=src):
                self.assert_declined(src)

    @unittest.skipUnless(TYPST and importlib.util.find_spec("fitz"), "needs Typst and PyMuPDF")
    def test_regex_show_selectors(self):
        import fitz

        def raster(native):
            result = self.compile(native)
            self.assertEqual(result.returncode, 0, result.stderr.decode(errors="replace"))
            with fitz.open(stream=result.stdout, filetype="pdf") as document:
                return [page.get_pixmap(dpi=144).digest for page in document]

        for body in (
            r'#show regex("\\d+"): set text(red)' '\nThe numbers 1 to 10.',
            '#show regex("[A-Z]+"): strong\nAn ABC example.',
            '#show regex("[a-z]+"): emph\nSome words 12 and 3.',
        ):
            with self.subTest(body=body):
                self.src.write_text(body, encoding="utf-8")
                self.assertEqual(raster(True), raster(False))
        for body in (
            '#show regex("[0-9]"): strong\n1 *2* 3',
            '#show regex("[a-z]+"): strong\none\n\ntwo',
            '#show regex("[a-z]+"): emph\nÉté',
        ):
            self.assert_declined(body)

    @unittest.skipUnless(TYPST and importlib.util.find_spec("fitz"), "needs Typst and PyMuPDF")
    def test_justified_content_separators(self):
        from check_math import differences, fitz

        prefix = '#set page(width:153pt,height:210pt,margin:10pt)\n#set par(justify:true)\n'
        for body in (
            '#(([Code Style], [Software], [C/C++], [Writing], [Networks]).join(", "))',
            '#([Adams] + ", " + strong[Lee] + ", " + emph[Journal] + ", " + "2024")',
            'A #("short ")story with #("an extra ")word or two.',
            '#([Alpha] + " " + strong[Beta] + " " + [Gamma])',
            '#("a  b")',
            '#("Researcher    /    designer    /    writer")',
            '#("A   good  sign") and *#("one  more  narrow  line")*.',
            '#align(center)[#("  profile  title  ")]',
        ):
            with self.subTest(body=body):
                self.src.write_text(prefix + body, encoding="utf-8")
                with fitz.open(stream=self.compile(False).stdout, filetype="pdf") as ref, \
                     fitz.open(stream=self.compile(True).stdout, filetype="pdf") as native:
                    self.assertGreater(differences(ref, native, pixels=True)[0], 0)
        for body in ('A #("word ") next', 'Two #("more ")', '#link("https://x.test")[#("a  b")]'):
            with self.subTest(body=body):
                self.src.write_text(prefix + body, encoding="utf-8")
                result = self.compile()
                self.assertEqual(result.returncode, 1)
                self.assertIn(b"unsupported by native", result.stderr)

    @unittest.skipUnless(TYPST and importlib.util.find_spec("fitz"), "needs Typst and PyMuPDF")
    def test_fractional_advances_across_words_and_runs(self):
        import fitz

        # Repeated spaces can accumulate a sub-micropoint error. The
        # next run after "A " at 14.3pt starts between millipoints.
        page = "#set page(width:183pt,height:218pt,margin:8pt)\n#set text(14.3pt)\n"
        for src in (
            '#set page(width:166pt,height:530pt,margin:2pt)\n'
            '#set par(justify:true)\n#set text(hyphenate:false)\n'
            '#("ordinary    i  ordinary issue   49    issue")',
            page + "A #text(orange)[word] at the center.\n\n" * 12,
            page + "A *word* at the center.\n\n" * 12,
        ):
            with self.subTest(src=src):
                self.src.write_text(src, encoding="utf-8")
                renders = []
                for native in (False, True):
                    result = self.compile(native)
                    self.assertEqual(result.returncode, 0, result.stderr.decode(errors="replace"))
                    with fitz.open(stream=result.stdout, filetype="pdf") as document:
                        renders.append([page.get_pixmap(dpi=144).digest for page in document])
                self.assertEqual(*renders)
        # Inspect coordinates directly instead of rasterizing this large page.
        for size in ("0.01", "9999.999", "10000"):
            with self.subTest(size=size):
                self.assert_glyphs(
                    "#set page(width:12400pt,height:11950pt,margin:0pt)\n"
                    f"#set text({size}pt)\ni #text(blue)[i]", delta=0.001,
                )

    @unittest.skipUnless(TYPST and importlib.util.find_spec("fitz"), "needs Typst and PyMuPDF")
    def test_slashes_and_repeated_spaces(self):
        for src in (
            '#set page(width:55pt,margin:1pt)\nTitle / role / town',
            '#set page(width:62pt,margin:1pt)\n#set par(justify:true)\n*#("Title  /  role  /  town")*',
            '#set page(width:69pt,margin:1pt)\n#set par(justify:true)\n#("Title    /    role    /    town")',
            '#set page(width:76pt,margin:1pt)\n#set par(linebreaks:"optimized")\n#("A  B   C    D     E  F  G")',
            '#set page(width:86pt,margin:1pt)\n#set par(justify:true)\n#("A\u00a0B   C  D    E F   G H   I")',
        ):
            with self.subTest(src=src):
                self.assert_glyphs(src)

    @unittest.skipUnless(TYPST and importlib.util.find_spec("fitz"), "needs Typst and PyMuPDF")
    def test_empty_string_and_spacer_paragraphs(self):
        import fitz

        def layout(native):
            result = self.compile(native)
            self.assertEqual(result.returncode, 0, result.stderr.decode(errors="replace"))
            with fitz.open(stream=result.stdout, filetype="pdf") as document:
                return [(page.rect.height, [(char["c"], *char["origin"])
                        for block in page.get_text("rawdict")["blocks"]
                        for line in block.get("lines", []) for span in line["spans"]
                        for char in span["chars"] if not char["c"].isspace()])
                        for page in document]

        for body in (
            '#"abc".find("")', '#"" Hi', '#"" *hi*', 'A #"" B #none C #[] D',
            '#""\n\nNext', '#""\n#pagebreak()\nHi', '#h(3pt)\n\nAfter',
            'Before\n\n#h(3pt)\n\nAfter', '#h(3pt)#""\n\nAfter',
        ):
            with self.subTest(body=body):
                self.src.write_text('#set page(width:180pt,height:auto,margin:10pt)\n' + body,
                                    encoding="utf-8")
                native, reference = layout(True), layout(False)
                self.assertEqual(len(native), len(reference))
                for (height, a), (expected, b) in zip(native, reference):
                    self.assertAlmostEqual(height, expected, delta=0.01)
                    self.assertEqual([v[0] for v in a], [v[0] for v in b])
                    for (_, x, y), (_, u, v) in zip(a, b):
                        self.assertAlmostEqual(x, u, delta=0.01)
                        self.assertAlmostEqual(y, v, delta=0.01)

    @unittest.skipUnless(TYPST and PDFTOTEXT, "needs Typst and pdftotext")
    def test_real_calculations_and_angle_units(self):
        for src in (
            '#calc.exp(1) #calc.root(16.0,4) #calc.root(-27.0,3) #calc.pow(3.5,1.25)',
            '#calc.sin(1.5) #calc.sin(90deg) #calc.cos(90deg) #calc.tan(90deg)',
            '#calc.asin(0.985).rad() #calc.acos(-0.5).rad() #calc.atan(2) #calc.atan2(-2,-3)',
            '#calc.sinh(0.2) #calc.cosh(1) #calc.tanh(1.5) #calc.asinh(1) #calc.acosh(2.5) #calc.atanh(0.5)',
            '#calc.log(81,base:3) #calc.ln(calc.e) #calc.erf(0.2) #calc.erf(-2.5)',
            '#calc.norm() #calc.norm(1,2,-3,0.5) #calc.norm(p:3,1,2)',
            '#let a=90deg * 50% + 0.25rad\n#a #a.deg() #a.rad() #type(a) #(a < 90deg)',
            '#range(12).map(x=>calc.sin(x*1deg)).sum() #range(12).map(x=>str(x,base:16))',
            '#range(12).map(x=>calc.round(x/3,digits:2)) #range(12).map(x=>calc.pow(x,2)).sum()',
            '#let str(v)=v+1\n#range(8).map(v=>str(v))',
            '#let s=calc.sin\n#(0deg,45deg,90deg).map(s)',
        ):
            with self.subTest(src=src):
                self.src.write_text(src, encoding="utf-8")
                self.assertEqual(self.text(True), self.text(False))

    @unittest.skipUnless(TYPST and PDFTOTEXT, "needs Typst and pdftotext")
    def test_calendar_and_fixed_today(self):
        for src in (
            '#let date=datetime(year:2026, month:6, day:9)\n'
            '#date.display("[month repr:long] [day padding:none], [year]")',
            '#let d=datetime(year:1,month:2,day:3,hour:4,minute:5,second:6)\n'
            '#d.display("[year repr:full] [year base:calendar] [month repr:numerical] '
            '[day padding:zero] [hour repr:24]:[minute padding:zero]")',
            '#let x=datetime(year:2024, month:3, day:1)\n'
            '#(x - duration(days:2)).display() #(x + duration(days:2)).display()',
            '#let x=datetime(year:2024, month:1, day:1, hour:1, minute:2, second:3)\n'
            '#x.display() #x.weekday() #x.ordinal()',
            '#datetime.today().display() #datetime.today(offset:3).display()\n'
            '#datetime.today(offset:duration(hours:-5)).display()',
            '#duration(days:3, hours:12).hours() #duration(minutes:-61)',
        ):
            with self.subTest(src=src):
                self.src.write_text(src, encoding="utf-8")
                self.assertEqual(self.text(True), self.text(False))
        for epoch in ("-1", "0", "86399", "86400"):
            self.env["SOURCE_DATE_EPOCH"] = epoch
            self.src.write_text("#datetime.today().display() #datetime.today(offset:1).display()")
            self.assertEqual(self.text(True), self.text(False))
        self.env.pop("SOURCE_DATE_EPOCH")
        self.assertNotEqual(self.compile().returncode, 0)

    @unittest.skipUnless(TYPST and PDFTOTEXT, "needs Typst and pdftotext")
    def test_variadic_arguments(self):
        for src in (
            '#let format(title,..authors)={\n'
            '  let by=authors\n    .pos()\n    .join(", ", last:" and ")\n'
            '  [*#title* by #by]\n}\n#format("Notes","Ada","Ben","Cal")',
            '#let f(x,..rest,z,b:9)=rest\n#f(1,2,3,4,b:8,theme:5)',
            '#let opts=arguments(stroke:red, inset:1em,[Body])\n#box(..opts)',
            '#let a=align(center,text(red)[Hello])\n#a',
            '#block(width:100%,align(center,text(red)[Title]))',
            '#let f(..opts)=align(right,text(..opts))\n#let a=f(fill:blue)[Note]\n#a',
            '#{arguments(-1,a:0,b:1,2)\n  .filter(v=>v>0)}',
            '#{arguments(0,a:1,2)\n  .map(v=>v+1)}',
            '#let f(..x)=x.len()\n#range(30).map(f).sum() #range(5).fold(0,f)',
            '#let x=[Earlier]\n#let args=arguments([#x],title:[#x])\n'
            '#let x=[Later]\n#args.at(0) #args.title #x',
            '#let q(..opts,body)={set text(..opts); body}\n#show: q.with(fill:blue)\nHello',
            '#let last(..,v)=v\n#last(1,2,3,4)',
            '#let f=(a,..rest,z)=>a+z+rest.len()\n#f(1,2,3,4)',
            '#let opts=arguments(1,2,x:3)\n#arguments.pos(opts) #arguments.named(opts)',
        ):
            with self.subTest(src=src):
                self.src.write_text(src, encoding="utf-8")
                self.assertEqual(self.text(True), self.text(False))

    @unittest.skipUnless(TYPST and importlib.util.find_spec("fitz"), "needs Typst and PyMuPDF")
    def test_partial_applications(self):
        parts = self.root / "parts"
        parts.mkdir()
        (parts / "tag.typ").write_text(
            '#let tag(prefix,body,tint:blue)=[#text(tint)[#prefix] #body]\n'
            '#let local=tag.with([#read("label.txt")])', encoding="utf-8")
        (parts / "label.txt").write_text("Local", encoding="utf-8")
        for src in (
            '#let note = block.with(width:100%, spacing:0pt, breakable:false)\n'
            '#([One],[Two],[Three]).map(note).join()',
            '#let tile = square.with(width:8pt)\nTiles #tile(fill:red) #tile(width:12pt)',
            '#let f(a,b,k:0)=a+b*k\n#let g=f.with(2,k:3)\n#g(4) #g.with(5)(k:7)',
            '#let add(a,b)=a+b\n#let inc=add.with(1)\n#range(40).map(inc).sum() #inc(2)',
            '#let f(a,b,c)=a+b+c\n#range(9).fold(3,f.with(1))',
            '#let f(x,k:2)={k+=x; k}\n#range(10).map(f.with(k:3)).sum() #range(10).map(f).sum()',
            '#let f(prefix,x,width:3)=[#prefix #(width+x)]\n#range(8).map(f.with("n")).join([, ])',
            '#let cut(k,x)=x.n > k\n#range(20).map(x=>(n:x,)).filter(cut.with(4)).len()',
            '#let f(a,b)=a+b\n#let s=state("count",2)\n#s.update(f.with(6))\n#context s.get()',
            '#let f(a,b)=str(a)+"."+str(b)\n#numbering(f.with(1),3) #repr(f.with("a"))',
            '#let f(..opts,body)=text(..opts,body)\n#let note=f.with(fill:red)\n#note[Entry]',
            '#let f(doc,ink:red)={set text(ink);doc}\n#let g=f.with(ink:blue)\n#show: g\nHello',
            '#let who="Earlier"\n#let f(options)=[#options.v]\n'
            '#let g=f.with((v:[#who],))\n#let who="Later"\n#g()',
            '#let f(a,b)=[#a #b]\n#let maker(x)=f.with([#x])\n#let label=maker("Value")\n#label[Body]',
            '#import "parts/tag.typ": local\n#local(tint:red)[Imported] #local[Again]',
        ):
            with self.subTest(src=src):
                self.assert_glyphs(src)

    def test_partial_application_guards(self):
        for src in (
            '#let card=rect.with(fill:7)\n#card(fill:red)[A]',
            '#let f(x,y)=x+y\n#let g=f.with(4)\n#g()',
            '#let f(x,y:0)=x+y\n#let g=f.with(y:[#missing])\n#g(2,y:3)',
            '#let f(a)=a\n#let unused=f.with((body:[#missing],))\nVisible',
            '#let f(..xs)=xs.len()\n#f.with(k:1)(k:2)',
        ):
            with self.subTest(src=src):
                self.assert_declined(src)

    @unittest.skipUnless(TYPST and importlib.util.find_spec("fitz"), "needs Typst and PyMuPDF")
    def test_skipped_style_tails(self):
        prefix = '#let f(on)={if on {let n=2; if n>0 {n=3}; '
        for src in (
            prefix + 'set text(style:"italic"); if n>2 {[#n]} else {[low]}}}\n#f(false) Visible',
            prefix + 'show strong: set text(blue); [*#n*]}}\n#f(false) Visible',
            '#if false {let n=2; [A]; set text(red); [B]} Visible',
        ):
            with self.subTest(src=src):
                self.assert_glyphs(src)
        for broken in ('set text(,); [#n]', 'show strong: set text(red); [#(1+)]'):
            self.assert_declined(prefix + broken + '}}\n#f(false) Visible')

    @unittest.skipUnless(TYPST and PDFTOTEXT, "needs Typst and pdftotext")
    def test_show_rules_and_scopes(self):
        library = self.root / "library"
        library.mkdir()
        (library / "intro.typ").write_text("Title", encoding="utf-8")
        (library / "style.typ").write_text(
            '#let template(doc, tint: blue)=[#text(tint)[#include "intro.typ"] #doc]',
            encoding="utf-8")
        (self.root / "intro.typ").write_text("Body", encoding="utf-8")
        for src in (
            '#import "library/style.typ": template\n#show: template.with(tint: red)\n#include "intro.typ"',
            '#let t(x)=[#x]\n#show: t\n#show: body => [Start #body End]\nHi',
            '#set par(justify:true)\n#set heading(numbering:"I.")\n#show heading: smallcaps\n'
            '#show heading: set align(center)\n#show heading: set text(weight:"regular")\n'
            '= Introduction\n#lorem(40)',
            '#show heading.where(level:2): smallcaps\n#show heading: set text(weight:"regular")\n'
            '= Plain\n== Small capitals\nText',
            '#show strong: set text(baseline:1pt, kerning:false)\n*AV*',
            '#set page(height:140pt)\n#show heading: set block(sticky:false)\n'
            '#lorem(20)\n\n= Chapter\n#lorem(10)',
            '#show title: set block(below:1.2em)\n#show title: set text(17pt)\n'
            '#title[Title]\n#show heading: set block(spacing:1em, above:5pt)\n= Section\nText',
            '#let letter(body,subject:none,place:none,date:none)={\n'
            '  set document(title:subject, date:date)\n'
            '  show title: set block(below:auto, inset:(right:10%))\n'
            '  show title: set text(11pt)\n'
            '  let line=(place,date.display("[month repr:long] [day padding:none], [year]"))\n'
            '    .filter(p=>p!=none).join(", ")\n'
            '  align(right,line)\n'
            '  if subject != none { title() }\n'
            '  body\n}\n'
            '#show: letter.with(subject:[Sample], place:[Town], date:datetime(year:2026,month:6,day:9))\n'
            'Dear Reader,',
            '#set text(12pt)\n#set par(leading:0.65em)\n#show raw: set text(font:"DejaVu Sans Mono")\n'
            '#show heading: it => { it; par(text(size:0pt, "")) }\n= Intro\n== Methods\n`Example`',
            '#let note(body)={set par(leading:16pt);body}\n#note[Text\\ Next.] After.',
            '#let paper(body)={\n'
            '  set par(leading:0.65em)\n'
            '  align(center)[#v(1.5em) #text(14pt, weight:"bold")[Title]]\n'
            '  { set par(leading:1.2em); [Example\\ abstract] }\n'
            '  pagebreak()\n'
            '  set page(numbering:"1")\n'
            '  counter(page).update(1)\n'
            '  set par(leading:0.65em, justify:true)\n'
            '  show heading: it => { it; par([]) }\n'
            '  body\n}\n#show: paper\n= Introduction\nBody.',
            '#show heading: set text(navy)\n= First\nText\n== Second',
            '#show heading.where(level: 2): set align(center)\n= First\n== Second\nText',
            '#show heading: set text(16pt)\n#[#show heading: set text(14pt)\n= A] B\n= C',
            '#let t(body)=[#set page(width:240pt,height:180pt,margin:10%)\n'
            '#set text(size:14pt)\n#body]\n#show: t\n= Head\nBody',
            '#show: set text(blue)\n#let x=3\n#x',
            '#set heading(numbering: "1.a.")\n= Launch\n== Orbit\n'
            '#heading(depth:2, numbering:none)[Interlude]\n== Return\n'
            '#context counter(heading).display("I.i")',
            '#set heading(numbering: "1.")\n= A\n=== C\n#context counter(heading).get()\n'
            '#heading(offset:1)[D]\n= E',
            '#set page(width:145pt,height:220pt,margin:10%)\n#set par(justify:true)\n'
            '= When will the next moon rise and set\nB',
        ):
            with self.subTest(src=src):
                self.src.write_text(src, encoding="utf-8")
                self.assertEqual(self.text(True), self.text(False))

    @unittest.skipUnless(TYPST and PDFTOTEXT, "needs Typst and pdftotext")
    def test_imported_template_blocks_and_stored_content(self):
        folder = self.root / "parts"
        folder.mkdir()
        (folder / "name.txt").write_text("Notebook", encoding="utf-8")
        (folder / "theme.typ").write_text(
            '#let ink=blue\n#let chapter(doc, scale:12pt)={\n'
            '  set page(margin:18pt)\n  set text(ink,scale)\n'
            '  show heading: set text(red)\n  let title=read("name.txt")\n'
            '  [= #title]\n  doc\n}\n'
            '#let paint(body)=text(ink,body)\n'
            '#let name="Ink"\n'
            '#let summary=table(columns:2,table.header[Title][Cost],[#name],[10])',
            encoding="utf-8")
        (self.root / "name.txt").write_text("Contents", encoding="utf-8")
        for src in (
            '#import "parts/theme.typ"\n#show: theme.chapter.with(scale:14pt)\n'
            '#read("name.txt")\n\n== Notes\nToday.',
            '#import "parts/theme.typ": chapter\n#show: chapter\n'
            '#let title="Other"\n#title',
            '#import "parts/theme.typ" as book\n#let name="Wrong"\n#book.summary',
            '#import "parts/theme.typ": *\n#let words=paint[Ready]\n#type(words) #words',
            '#let task(body,critical:false)={ set text(red) if critical; [- #body] }\n'
            '#task(critical:true)[Food today?]\n#task[Work deadline]',
            '#let mark(x)=if type(x)==str {text(blue,x)} else {strong(x)}\n'
            '#mark("Note") #mark[Body]',
            '#let rec=rect(fill:blue)[OK]\n#type(rec)\n\n#rec',
            '#let value=grid(columns:2,[A],[B])\n#value',
            '#let x=[A]\n#let a=[#x #let x=[B];#x]\n#let x=[C]\n#a #x #a\n\n',
            '#let x=[A]\n#let y={set text(red); x; let x=[B]; x}\n#let x=[C]\n#y #x #y',
            '#let x=[A]\n#let result=[#import "parts/theme.typ": paint\n#paint[#x]]\n'
            '#let x=[B]\n#result #result #x',
        ):
            with self.subTest(src=src):
                self.src.write_text(src, encoding="utf-8")
                self.assertEqual(self.text(True), self.text(False))

    @unittest.skipUnless(TYPST and PDFTOTEXT, "needs Typst and pdftotext")
    def test_collection_pipelines(self):
        for src in (
            '#let (a,..rest,b)=range(6)\n#a #rest #b',
            '#table(columns:5 * (1fr,),..for x in range(1,10) {'
            'for y in range(1,6) {(str(x*y),)} })',
            '#let x=[Earlier]\n#let labels=(x, [A]) * 3\n#let x=[Later]\n#labels.join(", ")',
            '#(2 * range(4)) #((1,2) * 3) #(0 * (1,))',
            '#let (a:key,..d)=(a:"One",b:2,c:3)\n#key #d.pairs()',
            '#for (x,y) in range(6).chunks(2) [#x and #y. ]',
            '#let x=9\n#for x in range(3) {let y=x+1; let x=y*2; [#x.]}\n#x',
            '#let t=for i in range(4) {let y=i+1; [#y.]}\n#let y=8\n#t#y',
            '#for i in range(80) { str(i) + " " }',
            '#let x=99\n#for x in range(3) { let y=x+1\n [#y] ; }\n#x',
            '#let ids=for i in range(5) {(i, i+1)}\n#ids.sum()',
            '#let rows=range(10).map(i=>(cost:str(i)))\n#rows.map(row=>int(row.cost)).sum()',
            '#let int(x)=x+10\n#range(10).map(i=>(cost:i)).map(row=>int(row.cost)).sum()',
            '#let rows=range(20).map(i=>(i,i*i))\n#for i in range(10) [#rows.at(i).last(). ]',
            '#let f(n)=for i in range(n) {(i,)}\n#f(6).sum()',
            '#let records=((n:1),(n:2))\n#let prefix=[P]\n'
            '#let y=for v in records {let p=prefix; [#p#v.n]}\n#y #records.last().n',
            '#let map=(a:[A],b:[B])\n#for (k,v) in map [#k#v]\n#map.a',
            '#let labels=for i in range(20) [Item #i. ]\n#labels\n',
            '#let left=(2,4,5)\n#left.zip((3,2,6)).map(((a,b))=>a+b)',
            '#range(1,9).windows(3).map(w=>w.sum())',
            '#range(10).filter(calc.even).fold(0,(acc,x)=>acc+x)',
            '#range(-7,11,step:3).filter(calc.odd).sum()',
            '#let k=3\n#range(4000).map(x=>x*k).sum()',
            '#let rows=((n:"A",v:4),(n:"B",v:5))\n'
            '#table(columns:2,..rows.map(((n,v))=>([Name #n],[#v])).flatten())',
            '#let rows=((x:2,y:4),(x:1,y:3),(x:2,y:3))\n#rows.sorted(key:r=>(r.x,r.y))',
            '#("apple","banana"," apple ").dedup(key:s=>s.trim())',
            '#("sorted","by","decreasing","length").sorted(key: str.len, by: (l,r)=>l>=r)',
            '#("ab","xy","abc","t").sorted(by: (l,r)=>r > l, key: s=>s.len())',
            '#let descending(a,b) = a >= b\n#range(9).sorted(by:descending)',
            '#range(9,0,step:-1).sorted(by:(a,b)=>a <= b)',
            '#(("a",1),("b",2),("a",5)).to-dict()',
            '#let n=2\n#let list=range(3).map(i=>[*#(i+n)*]).join([, ],last:[ and ])\n'
            '#let n=9\n#list',
            '#("A","B","C").intersperse("-").join()',
            '#("first","second").join(", ",last:" or ")',
            '#range(60)',
            '#(1, -3, true, "word", (x: 2))',
        ):
            with self.subTest(src=src):
                self.src.write_text(src, encoding="utf-8")
                self.assertEqual(self.text(True), self.text(False))

    def assert_glyphs(self, src, *, delta=0.012):
        import fitz

        def glyphs(native):
            result = self.compile(native)
            self.assertEqual(result.returncode, 0, result.stderr.decode(errors="replace"))
            with fitz.open(stream=result.stdout, filetype="pdf") as document:
                return [(char["c"], span["color"], span["flags"], span["size"], *char["origin"])
                        for page in document for block in page.get_text("rawdict")["blocks"]
                        for line in block.get("lines", []) for span in line["spans"]
                        for char in span["chars"] if not char["c"].isspace()]

        self.src.write_text(src, encoding="utf-8")
        native, reference = glyphs(True), glyphs(False)
        self.assertTrue(reference)
        self.assertEqual(len(native), len(reference))
        for actual, expected in zip(native, reference):
            self.assertEqual(actual[:3], expected[:3])
            for a, b in zip(actual[3:], expected[3:]):
                self.assertAlmostEqual(a, b, delta=delta)


    @unittest.skipUnless(TYPST and importlib.util.find_spec("fitz"), "needs Typst and PyMuPDF")
    def test_fractional_font_advances(self):
        for size, row in (
            ("8.743134927", "AVATAR words with a long field of numbers and names. "),
            ("11.123456", "A *bold* label or _italic_ number. "),
        ):
            with self.subTest(size=size):
                self.assert_glyphs(
                    "#set page(width:390pt,height:275pt,margin:12pt)\n"
                    f"#set text(size:{size}pt)\n" + row * 5, delta=0.001)

    @unittest.skipUnless(TYPST and importlib.util.find_spec("fitz"), "needs Typst and PyMuPDF")
    def test_inline_show_rules(self):
        for src in (
            '#set strong(delta:0)\nNo *effect!*',
            '#set strong(delta:0)\n#show strong: set text(red)\n*Color* and #strong(delta:300)[bold]',
            '#set text(weight:500)\n#set strong(delta:120)\nA *label* and #strong[more]',
            '#set text(weight:700)\n#strong(delta:-300)[Light] #strong(delta:-150)[Semi]',
            '#[#set strong(delta:0)\n*Light*] *Bold*',
            '#show strong: set text(red)\n#show emph: it => text(blue, it.body)\n'
            'A *strong _word_* and _soft *sound*_. #strong[B] #emph[C]',
            '#let sample(tint) = [#show strong: it => {set text(tint); it}\n*Hi*]\n'
            '#sample(red) #sample(blue) *Outside*',
            '#show heading: set text(16pt)\n#show strong: set text(1.2em,blue)\n'
            '= *Title*\n*First*\n\n#strong[Second]\n\nThird',
            '#show emph: set text(style:"italic")\n_A #text(style:"normal")[B]_',
            '#set text(blue)\n#show text: set text(red)\n"One two" #text(lime)[three] *four*',
            '#show strong: set text(blue)\n#show emph: set text(red)\n'
            '#table(columns:2,[*A*],[_B_])\n\n#box(fill:lime)[*C* _D_]',
            '#show text: set text(red)\n#rect(fill:blue,stroke:green+1pt)[*Hi* _there_]',
        ):
            with self.subTest(src=src):
                self.assert_glyphs(src)

    @unittest.skipUnless(TYPST and importlib.util.find_spec("fitz"), "needs Typst and PyMuPDF")
    def test_code_value_theme_and_paragraph_spacing(self):
        import fitz

        def spans(native):
            result = self.compile(native)
            self.assertEqual(result.returncode, 0, result.stderr.decode(errors="replace"))
            with fitz.open(stream=result.stdout, filetype="pdf") as document:
                return [(span["text"], span["color"], span["size"], *span["origin"])
                        for block in document[0].get_text("dict")["blocks"]
                        for line in block.get("lines", []) for span in line["spans"]]

        self.src.write_text('#set text(blue)\n#true\n\n#false\n\n#auto\n\n#(2pt)\n\n#(3fr)',
                            encoding="utf-8")
        native, reference = spans(True), spans(False)
        self.assertEqual(len(native), 5)
        self.assertEqual(len(native), len(reference))
        for actual, expected in zip(native, reference):
            self.assertEqual(actual[:2], expected[:2])
            for a, b in zip(actual[2:], expected[2:]):
                self.assertAlmostEqual(a, b, delta=0.012)

    @unittest.skipUnless(TYPST and importlib.util.find_spec("fitz"), "needs Typst and PyMuPDF")
    def test_pdf_document_metadata_and_title(self):
        import xml.etree.ElementTree as ET
        import fitz

        def inspect(native):
            result = self.compile(native)
            self.assertEqual(result.returncode, 0, result.stderr.decode(errors="replace"))
            with fitz.open(stream=result.stdout, filetype="pdf") as document:
                self.assertFalse(document.is_repaired)
                info = tuple(document.metadata[key] for key in ("title", "author", "subject", "keywords"))
                tree = ET.fromstring(document.get_xml_metadata())
                xmp = {node.tag.split("}")[-1]: "".join(node.itertext()) for node in tree.iter()}
                fields = tuple(xmp.get(key, "") for key in ("title", "creator", "description", "Keywords"))
                glyphs = [(c["c"], span["color"], span["size"], *c["origin"])
                          for page in document for block in page.get_text("rawdict")["blocks"]
                          for line in block.get("lines", []) for span in line["spans"]
                          for c in span["chars"] if c["c"].strip()]
                return (info, fields, document.get_toc(), len(document[0].get_links())), glyphs

        for src in (
            '#set document(title:[A *good* book], author:("Ada","Bob"), date:none,\n'
            '  description:[A _brief_ note], keywords:("Maps","Math"))\n'
            '#show title:set text(blue,12pt)\n#show title:set align(center)\n#title()\n'
            '#context document.author.join(", ")\n\n= Chapter\n'
            '#link("https://typst.app")[Site]\n#pagebreak()\n== Section\nBody',
            '#set document(title:"Résumé (revised)", author:"Renée & Jo",\n'
            '  description:"中文 <sample> & 📚", keywords:("A", "B"))\n'
            '#title[Override]\n#context document.keywords.join(", ")',
            '#let style(body,name:[Title])={set document(title:name); title(); body}\n'
            '#show: style.with(name:[Test])\n= Chapter\nText',
        ):
            with self.subTest(src=src):
                self.src.write_text(src, encoding="utf-8")
                info, actual = inspect(True)
                expected, reference = inspect(False)
                self.assertEqual(info, expected)
                self.assertEqual(len(actual), len(reference))
                for a, b in zip(actual, reference):
                    self.assertEqual(a[:2], b[:2])
                    for x, y in zip(a[2:], b[2:]):
                        self.assertAlmostEqual(x, y, delta=0.012)

    @unittest.skipUnless(TYPST and importlib.util.find_spec("fitz"), "needs Typst and PyMuPDF")
    def test_pdf_explicit_dates(self):
        import xml.etree.ElementTree as ET
        import fitz

        def inspect(native):
            result = self.compile(native)
            self.assertEqual(result.returncode, 0, result.stderr.decode(errors="replace"))
            with fitz.open(stream=result.stdout, filetype="pdf") as doc:
                core = (doc.metadata["creationDate"], doc.metadata["modDate"])
                tree = ET.fromstring(doc.get_xml_metadata())
                xmp = {node.tag.split("}")[-1]: node.text for node in tree.iter()}
                return core, xmp.get("CreateDate"), xmp.get("ModifyDate"), doc[0].get_text()

        for date in ("datetime(year:2024, month:2, day:29)",
                     "datetime(year:2025, month:10, day:5, hour:16, minute:5, second:1)",
                     "datetime(hour:10, minute:2, second:0)"):
            with self.subTest(date=date):
                self.src.write_text(f"#set document(date:{date})\n#context document.date.display()")
                self.assertEqual(inspect(True), inspect(False))
                self.src.write_text(f"#set document(date:{date})\n#set document(date:none)\nUndated")
                self.assertEqual(inspect(True), inspect(False))

    @unittest.skipUnless(TYPST and importlib.util.find_spec("fitz"), "needs Typst and PyMuPDF")
    def test_pdf_bookmarks(self):
        import fitz

        def outline(native):
            result = self.compile(native)
            self.assertEqual(result.returncode, 0, result.stderr.decode(errors="replace"))
            with fitz.open(stream=result.stdout, filetype="pdf") as document:
                return [(level, title, page, dest.get("collapse", False), *dest["to"])
                        for level, title, page, dest in document.get_toc(simple=False)]

        for src in (
            '= Alpha\n== Beta\n#heading(bookmarked:false)[Hidden]\n=== Gamma\n= Alpha\n'
            '#link("https://typst.app")[Typst]\n#pagebreak()\n== Café "hello"',
            '#set heading(numbering:"I.a.")\n#show heading: set align(center)\n'
            '= One\n== Two\n=== Third\n#heading(outlined:false)[Hidden]\n'
            '#heading(outlined:false, bookmarked:true)[Shown]',
            '#set page(width:145pt,height:220pt,margin:10%)\n#set par(justify:true)\n'
            '= When will the next moon rise and set\nB\n= Rise and set',
            '#for i in range(80) [= Head #i\n#link("https://typst.app")[Example]\n\n]',
        ):
            with self.subTest(src=src):
                self.src.write_text(src, encoding="utf-8")
                native, reference = outline(True), outline(False)
                self.assertTrue(reference)
                self.assertEqual(len(native), len(reference))
                for actual, expected in zip(native, reference):
                    self.assertEqual(actual[:4], expected[:4])
                    for a, b in zip(actual[4:], expected[4:]):
                        self.assertAlmostEqual(a, b, delta=0.012)

    @unittest.skipUnless(TYPST and PDFTOTEXT, "needs Typst and pdftotext")
    def test_local_data_and_module_paths(self):
        folder = self.root / "data"
        folder.mkdir()
        (folder / "items.csv").write_bytes(b'\xef\xbb\xbfname,cost\r\n"A, B",2\r\nC,3\r\n')
        (folder / "file.txt").write_text("Header\n", encoding="utf-8")
        (folder / "module.typ").write_text(
            '#let rows() = csv("items.csv", row-type:dictionary)\n'
            '#let header() = read("file.txt", encoding:"utf8").trim()', encoding="utf-8")
        (self.root / "items.tsv").write_bytes(b"A\t4\nB\t2\n")
        (self.root / "counts.csv").write_text(
            "group,year,count\nA,2020,1200\nB,2021,63000\n", encoding="utf-8")
        for src in (
            '#csv("data/items.csv").slice(1).first().first()',
            '#import "data/module.typ": rows, header\n#header() #rows().map(r=>int(r.cost)).sum()',
            '#table(columns:2,..csv("/items.tsv",delimiter:"\\t").flatten())',
            '#let items=csv("data/items.csv",row-type:dictionary)\n'
            '#table(columns:2,..for (name,cost) in items { ([#name], [#cost]) })',
            '#if false [#read("unused.txt")] else [#read("data/file.txt").len()]',
            '#let csv(x) = x\n#csv("local")',
            '#let rows=csv("counts.csv").slice(1).map(row=>{\n'
            '  let (..,year,count)=row\n'
            '  let log=calc.log(float(count))\n'
            '  (year,str(calc.round(log,digits:2)))\n'
            '})\n'
            '#show table.cell.where(x:0): strong\n'
            '#table(columns:rows.first().len(),align:right,stroke:none,\n'
            '  fill:(_,y)=>if calc.odd(y) { rgb("D7D9E0") },\n'
            '  table.header[Year][Count ($log_10$)],table.hline(stroke:blue),..rows.flatten())',
        ):
            with self.subTest(src=src):
                self.src.write_text(src, encoding="utf-8")
                self.assertEqual(self.text(True), self.text(False))

    @unittest.skipUnless(TYPST and PDFTOTEXT, "needs Typst and pdftotext")
    def test_structured_data_and_bytes(self):
        folder = self.root / "data"
        folder.mkdir()
        (folder / "items.json").write_text(
            '{"rows":[{"name":"Ink","cost":2.5},{"name":"Pen","cost":1}]}', encoding="utf-8")
        (folder / "module.typ").write_text(
            '#let load()=json("items.json")\n#let config()=toml("book.toml")', encoding="utf-8")
        (folder / "book.toml").write_bytes(
            b'title = "Secret project"\r\nversion = 2 # revised\r\n'
            b'[book]\n authors = ["Mr Robert", "Miss Enola"]\n')
        (self.root / "magic.bin").write_bytes(b"\x89PNG\r\n\x1a\n")
        for src in (
            '#import "data/module.typ": load\n#let catalog=load()\n'
            '#catalog.rows.map(row=>row.cost).sum() #catalog.rows.at(-1).name',
            '#import "data/module.typ": config\n#let details=config()\n'
            '#details.title #(details.book.authors\n  .join(", ",last:" and "))',
            '#let items=json(read("/data/items.json",encoding:none)).rows\n'
            '#table(columns:2,..items.map(row=>([Name #row.name],[#row.cost])).flatten())',
            '#json.encode((z:1,a:(true,none)),pretty:false)',
            '#json(bytes(json.encode((name:"book",version:2)))).name',
            '#let data=read("magic.bin",encoding:none)\n'
            '#array(data.slice(0,4)) #str(data.slice(1,4)) #data',
            '#bytes("Café") #array(bytes("Café")) #array(10000.to-bytes(size:4))',
            '#int.from-bytes(bytes((255,))) #float.from-bytes(1.5.to-bytes(size:4))',
            '#csv(bytes("name,cost\\nInk,3\\n"),row-type:dictionary).first().name',
            '#let json(x)=x\n#json("local") #calc.log(1000) #calc.log(8,base:2)',
        ):
            with self.subTest(src=src):
                self.src.write_text(src, encoding="utf-8")
                self.assertEqual(self.text(True), self.text(False))

    @unittest.skipUnless(TYPST and PDFTOTEXT, "needs Typst and pdftotext")
    def test_mixed_xml_and_yaml_collections(self):
        folder = self.root / "data"
        folder.mkdir()
        (folder / "items.xml").write_bytes(
            b'<?xml version="1.0" encoding="UTF-8"?>\r\n'
            b'<book isbn="Q&#x31;">Ink &amp; pen<chapter n="1"/>After</book>')
        (folder / "books.yaml").write_text(
            '---\n"Science fiction":\n  - title: First\n    year: "1978"\n'
            '  - title: Quasar, Quasar\n    year: 1987 # year\n', encoding="utf-8")
        (folder / "module.typ").write_text(
            '#let load()=xml("items.xml").first()\n#let books()=yaml("books.yaml")',
            encoding="utf-8")
        for src in (
            '#import "data/module.typ": load\n#let n=load()\n'
            '#n.tag #n.attrs.isbn #n.children.first() #n.children.at(1).attrs.n #n.children.last()',
            '#import "data/module.typ": books\n#for (genre, rows) in books() {'
            'genre; for row in rows [ - #row.title (#row.year) ]}',
            '#let r=yaml(read("data/books.yaml",encoding:none)).at("Science fiction")\n'
            '#(type(r.first().year)==str) #(type(r.last().year)==int)',
            '#xml(bytes("<n>A&#x26;B</n>")).first().children.first()',
            '#yaml(bytes("count: 7\\nflag: true\\n")).count',
            '#let d=yaml(bytes("date: 2024-02-20\\n4PPM: [yes, {ok: true}]"))\n'
            '#d.date #d.at("4PPM").first() #d.at("4PPM").last().ok',
            '#let a=json(bytes("[1,[2,3]]")).last()\n#a.at(-1) #a.at(4,default:99)',
            '#let f(x)=(rows:((x:1),(x:x)))\n#let a=f(8).rows.at(-1)\n#a.x',
            '#let d=yaml(bytes("authors:\\n- A\\n- B\\nref:2021: 97-111"))\n'
            '#d.authors.join(", ") #d.at("ref:2021")',
            '#let xml(x)=x\n#let yaml(x)=x\n#xml("local") #yaml(42)',
        ):
            with self.subTest(src=src):
                self.src.write_text(src, encoding="utf-8")
                self.assertEqual(self.text(True), self.text(False))

    @unittest.skipUnless(TYPST and PDFTOTEXT, "needs Typst and pdftotext")
    def test_decimal_invoice_and_assertions(self):
        (self.root / "costs.csv").write_text(
            "item,cost\n" + "".join(f"Item {i},{i}.50\n" for i in range(10)), encoding="utf-8")
        for src in (
            '#let rows=csv("costs.csv",row-type:dictionary)\n#let copies=3\n'
            '#let total=rows.map(r=>decimal(r.cost)*copies).sum()\n'
            '#assert.eq(total,150,message:"wrong total")\nTotal #total',
            '#let values=("1.20","-0.15","3.00").map(decimal)\n'
            '#assert.ne(values.sum(),0)\n#values.sum() #values.product()',
            '#let d=decimal("-1.125")\n#assert(d < 0)\n'
            '#calc.round(d,digits:2) #calc.abs(d) #calc.floor(d) #calc.fract(d)',
            '#(decimal("1.20"), decimal(2)) #str(decimal("−2.50"))',
        ):
            with self.subTest(src=src):
                self.src.write_text(src, encoding="utf-8")
                self.assertEqual(self.text(True), self.text(False))

        for src in (
            '#assert(false)', '#assert.eq(2,3)', '#assert.ne(2,2)',
            '#assert.ne(none,[#missing])', '#assert(true,message:false)',
            '#decimal("broken")', '#(decimal("1.50") + 0.5)',
            '#(decimal("999999999999.999999") * 9)',
        ):
            with self.subTest(src=src):
                self.assert_declined(src)

    def test_data_files_decline_malformed_or_unsupported_input(self):
        (self.root / "bad.csv").write_text("a,b\n1", encoding="utf-8")
        (self.root / "bad.txt").write_bytes(b"\xff")
        (self.root / "bad.json").write_bytes(b'{"x": 1,}')
        (self.root / "bad.toml").write_bytes(b'x = [1,2')
        (self.root / "deep.json").write_bytes(b'[' * 50 + b']' * 50)
        (self.root / "big.txt").write_bytes(b"." * 1048577)
        (self.root / "wide.csv").write_bytes(b"," * 4096)
        for src in (
            '#csv("bad.csv")', '#csv("wide.csv")', '#csv("bad.csv", row-type:"array")',
            '#read("bad.txt")', '#read("big.txt").len()', '#read("big.txt", encoding:none)',
            '#json("bad.json")', '#toml("bad.toml")', '#json("deep.json")',
            '#let unused=json("bad.json")\nNo table', '#json(bytes((255,)))',
            '#str(read("bad.txt",encoding:none))', '#bytes((0,256))',
            '#json("../other.json")', '#toml("@preview/other:1.0.0")',
            '#csv("missing.csv")', '#let unused=csv("bad.csv")\nNo table',
            '#let bad=xml(bytes("<r><x></r>"))\nUnused', '#xml(bytes((255,)))',
            '#xml(bytes("<!DOCTYPE r SYSTEM \'other\'><r/>"))',
            '#xml(bytes("<r xmlns=\'n\'/>"))', '#xml(bytes("<x><!-- hi --></x>"))',
            '#xml(bytes("<r>" * 40 + "</r>" * 40))',
            '#yaml(bytes("a: 1\\na: 2"))', '#yaml(bytes("a: &x word\\nb: *x"))',
            '#yaml(bytes("title: |\\n  text"))', '#yaml(bytes((255,)))',
            '#yaml(bytes("a: 1\\n b: 2"))', '#yaml(bytes("bad: [1,2}"))',
            '#yaml("../data.yml")', '#xml("/missing.xml")',
            '#let read(path)=read(path)\n#read("bad.csv")',
        ):
            with self.subTest(src=src):
                self.assert_declined(src)

    def assert_declined(self, src):
        self.src.write_text(src, encoding="utf-8")
        result = self.compile()
        self.assertEqual(result.returncode, 1, result.stderr)
        self.assertFalse(result.stdout)
        self.assertIn(b"unsupported by native engine", result.stderr)

    def test_invalid_input_yields_no_native_pdf(self):
        for src in (
            "#if false [#(2 + )]", "#let f(x) = [*bad]", "#for n in () [#not]",
            "#let f() = [#missing]; #let unused = f()", "#(1,).at(0, default: [#missing])",
            "#show: _ => [ok]\n#missing", "#show: (x,y) => [#x]\nHi",
            "#let page(body)={set page(margin:1cm);body}\n#show: page\nHi",
            "#let rec(body)=[#rec(body)]\n#show: rec\nHi",
            "#let rec(body)=[#rec(body)]\n#show: _ => [ok]\n#rec[Hi]",
            "#let f(x)=[#show: body => if x [#body] else [ok]\n"
            "#if not x [#missing] else [good]]\n#f(true) #f(false)",
            "#show: outer => [#show: inner => [#outer]\n#missing]\nHello",
            "#(1<2)", "#range(8).map(i=>i<2)",
            "#let bad=for i in (1,) [#missing]\nIgnored", "#let bad=for i in () {let x=; [bad]}",
            "#let (a,..a)=(1,2)", "#let (a,..,b)=(1,)", "#range(3).windows(0)",
            "#(1,).zip((),exact:true)", "#(1,..(:))", "#(..(a:1),)", "#(1,2).join()",
            "#range(4).map(i=>[#missing]).len()", "#().join([#missing])",
            "#heading(level:0)[X]", "#heading(depth:0)[X]", "#heading(numbering:true)[X]",
            "#set heading(offset:-1)\n= X", '#set heading(numbering:"")\n= X',
            "#show heading: set text(red, blue)", "#show heading: set align(4)",
            "#show: template.with(tint: red)\nHi", "#show: it => [#missing]\nA",
            "#set page(width:100%)", "#set text(size:12pt + 0%)", "#(1pt / 50%)",
            "#(none == [#missing])", "#().contains([#missing])",
            "#let f(x: 1) = x\n#f(3)", "#let a = (x:1, x:2)", "#range(1, step: 0)",
            "#set text(size: 9pt, size: 10pt)", '#include "main.typ"',
        ):
            with self.subTest(src=src):
                self.assert_declined(src)
                if TYPST:
                    self.assertEqual(self.compile(False).returncode, 1)

    def test_local_module_boundaries(self):
        project = self.root / "project"
        project.mkdir()
        self.src = project / "main.typ"
        (self.root / "outside.typ").write_text("outside", encoding="utf-8")
        (project / "a.typ").write_text('#import "b.typ": *', encoding="utf-8")
        (project / "b.typ").write_text('#include "a.typ"', encoding="utf-8")
        (project / "lib.typ").write_text('#let x=7', encoding="utf-8")
        for src in (
            '#include "../outside.typ"', '#import "../project/lib.typ": x',
            '#read("../outside.typ")', '#csv("../outside.typ")',
            '#include "/outside.typ"', '#include "a.typ"', '#import "lib.typ": missing',
            '#let path="lib.typ"\n#import path', '#import ("lib.typ")', '#import "li" + "b.typ"',
        ):
            with self.subTest(src=src):
                self.assert_declined(src)
        try:
            (project / "linked.typ").symlink_to(self.root / "outside.typ")
        except OSError:
            self.skipTest("symlinks unavailable")
        self.assert_declined('#include "linked.typ"')
        self.assert_declined('#read("linked.typ")')
        self.assert_declined('#csv("linked.typ")')

    @unittest.skipUnless(TYPST and PDFTOTEXT, "needs Typst and pdftotext")
    def test_numeric_eval_and_string_escapes(self):
        for src in (
            '#eval("1 + 2") #eval("2 * (8 - 3) / 5") #eval("-2 + 0.25")',
            '#eval("(1, 2 + 3, 4)").sum() #eval("((1,2), ())").len()',
            '#eval("2+2",mode:"markup") #eval("*Markup!*",mode:"markup")\n'
            '#eval("= Heading",mode:"markup")',
            '#eval("1+2",mode:"math") #eval("1_2^3",mode:"math")',
            '#eval("num/den",mode:"math",scope:(num:$a+b+c$,den:$x+y+z$))',
            '#eval("qty * price", scope:(qty:5,price:1.5))',
            '#eval("distance + 2cm", mode:"code", scope:(distance:10mm,)).pt()',
            '#let n=8\n#eval("n + 1", scope:(n:3,))',
            r'#repr("\s+\d") #repr("\q\u{}") #repr("\u{110000}") #("\u{41" + "\u{42}")',
            '#let s=state("steps",0)\n#let add(expr)={s.update(old=>eval(expr.replace("X",str(old))));'
            '[Now #context s.get().]}\n#add("10") #add("X + 3") #add("X * 2") #add("X - 5")',
        ):
            with self.subTest(src=src):
                self.src.write_text(src, encoding="utf-8")
                self.assertEqual(self.text(True), self.text(False))
        for src in (
            '#eval("str(1 + 2)")', '#eval("#lorem(2)",mode:"markup")', '#eval("x^",mode:"math")',
            '#eval("(1,2) * 500")', '#eval("1,,2")', '#eval("(1,2")',
            '#eval("x/#n",mode:"math")', '#eval("1^2^3",mode:"math")',
            '#eval("num/den",mode:"math",scope:(num:$a$,den:2))',
            '#let ignored=eval("#missing",mode:"markup")\nOK',
            r'#eval("#read(\"main.typ\")",mode:"markup")',
            '#eval("2+")', '#eval("1; 2")', '#eval("1 // text")', '#eval("1 + 2",scope:())',
            '#let n=1\n#eval("n + 1")', '#eval("f(2)",scope:(f:x=>x,))',
            r'#eval("read(\"main.typ\")")', '#eval("1",scope:(x:[#missing],))',
            '#let eval(src)=eval(src)\n#eval("2")', '#eval("(" * 40 + "1" + ")" * 40)',
        ):
            with self.subTest(src=src):
                self.assert_declined(src)

    @unittest.skipUnless(TYPST and PDFTOTEXT, "needs Typst and pdftotext")
    def test_symbol_values(self):
        for src in (
            '#let dates(a,b)=a + " " + sym.dash.em + " " + b\n#dates("Aug 2024","May 2027")',
            '#let d=sym.dash\n#d.en #d.em #str(std.sym.dash.em)',
            '#let sym=(dash:(em:"own",),)\n#sym.dash.em',
            '#let mark=sym.plus\n#([X]+mark+[Y])',
            '#(type(sym.dash.em)==symbol) #(sym.dash.em != "—")',
        ):
            with self.subTest(src=src):
                self.src.write_text(src, encoding="utf-8")
                self.assertEqual(self.text(True), self.text(False))
        for src in ('#sym.invalid', '#sym.dash.em.en', '#let unused=sym.nope\nHidden',
                    '#let sym()=sym.dash.em\n#sym()', '#let sys()=sys.version\n#sys()'):
            self.assert_declined(src)

    @unittest.skipUnless(TYPST and PDFTOTEXT, "needs Typst and pdftotext")
    def test_placed_values_and_recursive_content(self):
        for src in (
            '#let events=state("event",())\n'
            '#let report=context { events.get()\n  .map(it=>upper(it))\n  .join("/") }\n'
            '#events.update(xs=>xs+("start",))\n#report\n'
            '#events.update(xs=>xs+("stop",))\n#report',
            '#let c=counter("i")\n#let n=context { c.display("I.") }\n'
            '#c.step() #n #c.step() #n #context c.display() #context c.get()',
            '#let s=state("s",1)\n#let v=context { s.get()*par.leading }\n'
            '#v\n#set par(leading:8pt)\n#v',
            '#let n=state("n",3)\n#context {let x=n.get(); for i in range(x) [#i]}',
            '#let entries=state("entries",())\n#let add(email:none,..other)={\n'
            '  entries.update(())\n  let values=()\n  if email!=none [#values.push(("email",email))]\n'
            '  for arg in other.named() [#values.push(arg)]\n'
            '  for pair in values [#context entries.update(xs=>xs+(pair,))]\n}\n'
            '#add(email:[admin\\@example.org],office:[Room 123])\n'
            '#context {entries.get().map(pair=>pair.first()).join(", ")}',
            '#let plain(it)={\n  if it.has("text") {it.text}\n'
            '  else if it.has("children") {it.children.map(plain).join()}\n'
            '  else if it==[ ] {" "}\n}\n#plain("mailto:"+[user\\@example.org])\n'
            '#plain([+1 (800) HELP])',
            '#let arity(n)={\n // arity must still resolve recursively below\n'
            ' if n==0 {1} else {n*arity(n - 1)}\n}\n#arity(4)',
            '#let factorial(n)=if n==0 {1} else {n*factorial(n - 1)}\n'
            '#(1,2,3).map(factorial)',
            '#let is-url(x)={type(x)==str and (x.starts-with("https://") or\n'
            ' x.starts-with("http://"))}\n#is-url("https://example.org")',
        ):
            with self.subTest(src=src):
                self.src.write_text(src, encoding="utf-8")
                self.assertEqual(self.text(True), self.text(False))

    @unittest.skipUnless(TYPST and importlib.util.find_spec("fitz"), "needs Typst and PyMuPDF")
    def test_imported_cells_and_strokes(self):
        import fitz

        def raster(native):
            result = self.compile(native)
            self.assertEqual(result.returncode, 0, result.stderr)
            with fitz.open(stream=result.stdout, filetype="pdf") as doc:
                return [page.get_pixmap(dpi=144).samples for page in doc]

        for src in (
            '#import table: cell, header\n'
            '#table(columns:2,align:center,header([Name],[Qty]),cell(fill:yellow,align:right)[A],'
            '[12],[B],cell(inset:0.06em,text(1.62em)[34]))',
            '#import grid: (cell as td, hline as rule)\n'
            '#grid(columns:(1fr,auto),align:right+bottom,td(inset:(left:2pt))[A],[B],'
            'rule(stroke:red),[C],td(inset:(y:1pt))[D],inset:(x:5pt,y:3pt))',
            '#let f(x)={x=stroke(x); [Thickness #x.thickness.]}\n'
            '#f(3pt) #f(red) #f(stroke(cap:"round",thickness:1pt))',
            '#set line(stroke:3pt+red)\n#line(length:65pt,stroke:stroke(cap:"round"))',
            '#let s=stroke(thickness:0.1em,paint:blue)\n#set text(19pt)\n#line(stroke:s)',
        ):
            with self.subTest(src=src):
                self.src.write_text('#set page(width:260pt,height:135pt,margin:8pt)\n' + src, encoding="utf-8")
                self.assertTrue(raster(True) == raster(False))
        for src in (
            '#let discarded=stroke(cap:"unknown")\nOK',
            '#import table: cell\n#grid(cell[A])',
            '#import table: header\n#table(' + 'header(' * 70 + '[A]' + ')' * 71,
            '#import table: cell\n#table(cell(inset:(wrong:2pt))[X])',
        ):
            self.assert_declined(src)

    @unittest.skipUnless(TYPST and PDFTOTEXT, "needs Typst and pdftotext")
    def test_constructed_shape_fields(self):
        for src in (
            '#rect(width: 10cm, height: 10cm).fields()',
            '#rect(height: 20pt, width: 10pt)[Hello].fields()',
            '#let item = circle(radius: 2.5em)\n#item.fields() #item.has("radius")',
            '#square(size: 3cm).width.length #ellipse().fields()',
            '#rect(height: 50%).height.ratio #rect().at("width", default: 3pt)',
            '#let piece = square(width: 8pt, height: 40pt)[My work]\n'
            '#piece.body.text #piece.fields().keys() #piece.at("width")',
            '#set rect(width: 42pt)\n#rect().has("width") #rect(width: auto).has("width")',
            '#let a = [== Title]\n#a.at("depth") #a.at("text", default: "absent")',
        ):
            with self.subTest(src=src):
                self.src.write_text(src, encoding="utf-8")
                self.assertEqual(self.text(True), self.text(False))
        for src in (
            '#rect().width', '#rect(foo: 2pt).fields()', '#circle(radius: 25%).fields()',
            '#square(size: 4pt, width: 8pt).width', '#ellipse(radius: 2pt).fields()',
            '#rect(width: "ten").has("width")', '#rect()[#missing].fields()',
            '#rect().at("width")', '#rect().at()', '#rect().fields("width")',
        ):
            with self.subTest(src=src):
                self.assert_declined(src)

    @unittest.skipUnless(TYPST and PDFTOTEXT, "needs Typst and pdftotext")
    def test_literal_fields_and_dynamic_case(self):
        for src in (
            '#let it = [= Heading]\n#it.body \\ \n#it.depth \\ \n#it.fields()',
            '#let it=[*Chapter 2*]\n#it.fields() #it.body.text #it.has("depth")',
            '#let template(body)={set text(lang:"fr"); upper(body)}\n'
            '#set text(lang:"de")\n#context [\n#show: template\n#text.lang \\ \n#context text.lang\n]',
            '#set page(width:140pt,height:220pt,margin:8pt)\n#let name="AVail"\n'
            '#upper[Hans #name. lorem Hans #name. lorem Hans #name. lorem]',
            '#let name="Alice"\n#lower[HELLO *#name* #upper[World]]',
        ):
            with self.subTest(src=src):
                self.src.write_text(src, encoding="utf-8")
                self.assertEqual(self.text(True), self.text(False))
        for src in (
            '#let n="word"\n#upper[#n #block[Hello]]',
            '#let n="word"\n#upper[#n #missing]',
            '#let n="word"\n#lower[#n Café]',
            '#let x=[== Deep #unknown]\n#x.fields()',
            '#let x=[== Name]\n#x.level',
        ):
            with self.subTest(src=src):
                self.assert_declined(src)

    def test_unsupported_query_content_and_label_rules(self):
        for src in (
            '#let unused=context {1+}\nHidden', '#let x=1+\n2\nHidden',
            '#let f(n)=f(n)\n#f(1)', '#let f(n)=[#f(n)]\n#f(1)',
            '#let s=state("s",0)\n#context {let n=s.get(); s.update(n+1)}',
            '#let s=state("s")\n#context s.update(1,2)',
            '#let s=state("s")\n#let view=context {s.get(1)}\n#view',
            '#show <x>:set text(size:21pt)\n#title[Hello]<x>',
            '#show <x>:set text(red)\n= Mixed #text(blue)[heading] <x>',
            '#show label(1):set text(red)\nA', '#show <x>:set align(center)\n= Hello <x>',
            '#show <x>:set text(red)\n#title[Hello]<x>\n#link(<x>)[go]',
            '#show <x>:set align(bogus)\nUnused', '#let c=upper([A])\n#c.text',
            '#let x=[#missing]\n#x.has("text")',
            '#let xs=()\n#let f()={if true [#xs.push(1)]; [done]}\n#f()',
        ):
            with self.subTest(src=src):
                self.assert_declined(src)

    @unittest.skipUnless(TYPST and importlib.util.find_spec("fitz"), "needs Typst and PyMuPDF")
    def test_label_rules_heading_blocks_and_list_continuations(self):
        import fitz

        def pages(native):
            result = self.compile(native)
            self.assertEqual(result.returncode, 0, result.stderr.decode(errors="replace"))
            with fitz.open(stream=result.stdout, filetype="pdf") as doc:
                return doc.get_toc(), [p.get_pixmap(dpi=144).samples for p in doc]

        for src in (
            '#show <a>:set text(blue)\n#show label("b"):set text(red)\n'
            '= Intro <a>\n*Strong* #label("b")',
            '#show label("note"):set text(blue)\n_Body_ <note>\nOther',
            '#upper[*my text*] #lower[_MY TEXT_] #upper[already low]',
            '#let n=state("name",[Name])\n#let note=state("note")\n'
            '#let card=[#title[#context n.get()]<card>\n#context {note.get()} <card>]\n'
            '#show <card>:set align(center)\n#show <card>:set text(blue)\n'
            '#n.update(_=>upper([Report]))\n#note.update([Summary])\n#card',
            '#set par(leading:.65em)\n#show heading:set text(weight:"regular",fill:red)\n'
            '#let s=state("summary",[A *short* summary.])\n'
            '#let section(name,body)=block[== #name\n#body]\n'
            '#section("Summary",context {s.get()})\n#section("Contacts",[Sample text])',
            '#let x=[\nnext]\n- #x\n- Last',
            '#let x=[First line\nnext line]\n- #x\n- Last',
            '#let x=[First line\nnext line]\n#table(columns:1,[- #x\n- Last])',
            '#table(columns:(1fr,1fr), align:(x,y)=>if x==0 {left} else {right} +\n'
            ' if y==0 {top} else {bottom}, [A],[B],[C],[D])',
            '#set par(justify:true)\n#set list(marker:[--])\n'
            '#block[== Items\n- A row of words that fill several lines. '
            'Now it is time to test the list width.\n- Short.]',
        ):
            with self.subTest(src=src):
                self.src.write_text('#set page(width:250pt,height:240pt,margin:10pt)\n' + src,
                                    encoding="utf-8")
                self.assertEqual(pages(True), pages(False))

    @unittest.skipUnless(TYPST and importlib.util.find_spec("fitz"), "needs Typst and PyMuPDF")
    def test_contextual_show_inherits_page_margin_styles(self):
        import fitz

        def pages(native):
            result = self.compile(native)
            self.assertEqual(result.returncode, 0, result.stderr.decode(errors="replace"))
            with fitz.open(stream=result.stdout, filetype="pdf") as doc:
                return [p.get_pixmap(dpi=144).digest for p in doc]

        for page in ('numbering:"1", margin:(bottom:20pt)', 'header:[Top],footer:[Bottom]'):
            for body in (
                '#show: it => context {set text(red); it}\nHi',
                '#show: it => context {set text(fill:red,size:9pt); it}\nHi',
                '#show: it => context {text(red,it)}\nHi',
                '#show: it => context [#set text(red)\n#it]\nHi',
                'Before\n\n#show: it => context {set text(red); it}\nHi',
                '#context [#set text(red)\nHi]',
                '#let q=context {set text(red);[Hi]}\n#q',
                '#let q=context {set text(red);[Hi]}\n#q\n#let unused=1',
                '#let q=context {set text(red);[Hi]}\n#q End',
                '#let q=context {set text(red);[Hi]}\n#q #none',
                '#let q(it)=context {set text(red);it}\n#q[Hi]',
            ):
                with self.subTest(page=page, body=body):
                    self.src.write_text(f'#set page(width:160pt,height:160pt,{page})\n' + body,
                                        encoding="utf-8")
                    self.assertEqual(pages(True), pages(False))

    @unittest.skipUnless(TYPST and PDFTOTEXT, "needs Typst and pdftotext")
    def test_measurement_and_layout_regions(self):
        for src in (
            '#context measure([Hey])\n#context measure("Hey").width.pt()',
            '#let size(body)=context {let d=measure(body); [#body is #d.width wide]}\n'
            '#size[Welcome] #size[Office] #size[AV] #size[*Bold*]',
            '#context measure(lorem(25),width:80pt)\n'
            '#context measure(block(lorem(25),width:80pt),width:50pt)',
            '#set page("a4", margin:1in)\n#layout(size=>[#size.width.pt() #size.height.pt()])',
            '#set page(width:280pt,height:200pt,margin:10%)\n'
            '#layout(size=>{let half=50%*size.width; [Half a page is #half wide.]})',
            '#let words=lorem(20)\n#layout(size=>[\n'
            '  #let (height,)=measure(width:size.width,words)\n'
            '  Height: #height #words\n])',
            '#let sizes=context {range(10).map(i=>measure("Welcome").width).sum()}\n#sizes',
        ):
            with self.subTest(src=src):
                self.src.write_text(src, encoding="utf-8")
                self.assertEqual(self.text(True), self.text(False))

    def test_unsupported_measurement_and_layout(self):
        for src in (
            '#measure([A])', '#context measure([A],width:10%)',
            '#context measure([A],height:12pt)', '#context measure([#missing])',
            '#context measure([A],width:0pt)', '#context measure([A],width:3)',
            '#layout()', '#layout((x,y)=>[A])', '#layout(x=>none)',
            '#layout(x=>[#pagebreak() A])', '#layout(x=>[#place(top+left)[A] #x.width])',
            '#set page(width:auto)\n#layout(size=>[#size.width])',
        ):
            with self.subTest(src=src):
                self.assert_declined(src)

    @unittest.skipUnless(TYPST and PDFTOTEXT, "needs Typst and pdftotext")
    def test_contextual_fields_and_page_numbers(self):
        for src in (
            '#let language=context text.lang\n#language\n#set text(lang:"de")\n#language\n'
            '#set text(lang:"fr")\n#language',
            '#let label="A"\n#let box=context [#label #text.lang]\n#let label="B"\n'
            '#box #text(lang:"de")[#box] #box',
            '#set text(lang:"de")\n#context [#set text(lang:"fr")\n#text.lang \\ #context text.lang]',
            '#context text.lang + "!"\n#context text.lang.at(0).',
            '#let size()=1em.to-absolute()\n#context {size()==text.size}',
            '#set text(size:12pt)\n#context [#(6pt + 10em).to-absolute() \\ #text.size]',
            '#let unused=context [#missing]\nSafe',
            '#set page(footer:context [*Report* #h(1fr) #counter(page).display("1/1",both:true)])\n'
            'One#pagebreak()Two#pagebreak()\n#counter(page).update(7)\nThree#pagebreak()Four',
            '#set page(header:context [#set align(right)\n#set text(8pt)\n'
            '#counter(page).display("1 of I",both:true)])\nA#pagebreak()B',
            '#numbering("1.1)",1,2,3) #numbering("I – 1",12,2) '
            '#numbering((..nums)=>nums.pos().map(str).join(".")+")",1,2,3)',
        ):
            with self.subTest(src=src):
                self.src.write_text(src, encoding="utf-8")
                self.assertEqual(self.text(True), self.text(False))
        (self.root / "outside.typ").write_text("#let language=text.lang", encoding="utf-8")
        for src in (
            '#context [#import "outside.typ": language\n#language]',
            '#context [#(1+)]', '#context [abc].field', '#context [#text.invalid]',
            '#let bad=context text.size + "!"\n#bad', '#context [#counter(page).step()]',
            '#set page(footer:context [#counter(page).update(2)])\nBad',
            '#set page(footer:context [#counter(page).display(1)])\nBad',
            '#numbering("1",1.0)', '#numbering("1",n:3)', '#numbering("A",0)',
        ):
            with self.subTest(src=src):
                self.assert_declined(src)

    @unittest.skipUnless(TYPST and PDFTOTEXT, "needs Typst and pdftotext")
    def test_heading_counter_changes_in_layout_order(self):
        for src in (
            '#set heading(numbering:"1.")\n= First <first>\n#counter(heading).step()\n= Third\n'
            '#counter(heading).update(3)\n#counter(heading).update(n=>n*2)\n= Seventh\n'
            '#counter(heading).step(level:2)\n== Second\nSee @first. #context counter(heading).display()',
            '#set heading(numbering:"1.")\n#context counter(heading).final()\n'
            '#counter(heading).update((3,5))\n#counter(heading).update((x,y)=>(x+1,y*2))\n'
            '#context counter(heading).get()\n== Next',
            '#let bump()={counter(heading).step()}\n#set heading(numbering:"1.")\n'
            '#bump()\n= Two <two>\n#context counter(heading).at(<two>)',
        ):
            with self.subTest(src=src):
                self.src.write_text(src, encoding="utf-8")
                self.assertEqual(self.text(True), self.text(False))
        for src in (
            '#counter(heading).update(-1)', '#counter(heading).step(level:33)',
            '#counter(heading).update(n=>[Bad])', '#counter(heading).update((name:1))',
            '#counter(heading).step(2)', '#let heading=1\n#counter(heading).step()',
        ):
            with self.subTest(src=src):
                self.assert_declined(src)

    @unittest.skipUnless(TYPST and importlib.util.find_spec("fitz"), "needs Typst and PyMuPDF")
    def test_heading_numbering_selectors(self):
        import fitz
        for src in (
            '#set heading(numbering:"1.")\n#show heading.where(level:2):set heading(numbering:none)\n'
            '= Main\n== Aside\n#heading(level:2,numbering:"1.a.")[Detail]\n== End\n= Next',
            '#show heading.where(level:2):set heading(numbering:"1.a")\n#set heading(numbering:"I.")\n'
            '= Main <a>\n== Detail <b>\n@a and @b\n#context counter(heading).display()',
            '#show heading: set heading(numbering:"I.")\n'
            '#show heading.where(level:2):set heading(numbering:"1.a")\n= One\n== Two\n= Three',
            '#let prefix(label,n)=label+str(n)\n#set heading(numbering:prefix.with("S"))\n= Alpha\n= Bravo',
            '#set heading(numbering:"1.1.1")\n#show heading.where(level:4):set heading(numbering:none)\n'
            '#show heading.where(level:4):it=>{v(1em,weak:true);text(weight:"bold")[#it.body];h(1em)}\n'
            '= Intro\n== Details\n=== More\nBody.',
        ):
            with self.subTest(src=src):
                self.assert_glyphs(src)
                with fitz.open(stream=self.compile(True).stdout, filetype="pdf") as native, \
                     fitz.open(stream=self.compile(False).stdout, filetype="pdf") as reference:
                    self.assertEqual(native.get_toc(), reference.get_toc())

    @unittest.skipUnless(TYPST and PDFTOTEXT, "needs Typst and pdftotext")
    def test_heading_records_before_and_after_pagination(self):
        for src in (
            '#context query(heading.where(level: 1).or(heading.where(level: 3)))\n'
            '= First result\n== Skipped\n=== Another result',
            '#context query(heading).first().body\n= Introduction',
            '#context { let chapters = query(heading); chapters.last().location().page() }\n'
            '= First\n#pagebreak()\n= Next',
            '#context query(heading.where(level: 2)).len()\n= Intro\n== Subsection',
            '= Intro\n== Subsection\n#context query(heading).map(h => h.level)',
            '#set page(numbering: "i")\n#heading(outlined: false)[Contents]\n'
            '#context {\n'
            '  let chapters = query(heading.where(level: 1, outlined: true))\n'
            '  for ch in chapters {\n'
            '    let loc = ch.location()\n'
            '    let n = counter(page).display(at: loc)\n'
            '    [#ch.body #h(1fr) #n \\ ]\n'
            '  }\n'
            '}\n= Beginning\n== Details\n#pagebreak()\n= End',
        ):
            with self.subTest(src=src):
                self.src.write_text(src, encoding="utf-8")
                self.assertEqual(self.text(True), self.text(False))
        for src in (
            '#context query(heading).first().body',
            '#context query(heading.where(level: 2)).last().body\n= One',
            '#context query(heading.where(unknown: true)).len()\n= One',
            '#context query(heading.where(outlined: false))\n= Listed',
            '#context query(heading).first().body\n= *Rich* heading',
            '#context query(heading)\n#heading(outlined: false)[Unlisted]',
            '#context query(heading)\n#set text(lang: "de")\n= Kapitel',
        ):
            with self.subTest(src=src):
                self.assert_declined(src)

    @unittest.skipUnless(TYPST and PDFTOTEXT, "needs Typst and pdftotext")
    def test_positions_and_heading_queries(self):
        for src in (
            '#context [I am located at #here().position()]',
            '#context locate(<back>).position()\n\n= First\n#pagebreak()\n= Background <back>',
            '#context [Introduction is at #locate(<intro>).position()]\n\n= Introduction <intro>',
            '= Intro <intro>\n#pagebreak()\n#context locate(<intro>).page()',
            '#context here().page()\n#pagebreak()\n#counter(page).update(9)\n'
            '#context [#here().page()/#counter(page).get().first()]',
            '#context counter(page).final().first()\n#pagebreak()\n#counter(page).update(4)\n'
            '#context [#counter(page).display("1 / 1",both:true)]',
            '#set page(numbering:"I")\n#counter(page).update(4)\n'
            '#context [Page #counter(page).display().]',
            '#set page(footer:context [#let (n,) = counter(page).get()\n'
            '#n of #counter(page).final().first()])\nA#pagebreak()B',
            '= Introduction\n== More\n\nThere are '
            '#context query(selector(heading).before(here())).len() headings before me.\n\n= End',
            '#set heading(outlined:false)\n#context query(heading).len()\n= One\n'
            '#context query(selector(heading).after(here())).len()\n= Two',
            '#set heading(numbering:"1.")\n= Introduction <intro>\n== Other\n'
            '#context [#counter(heading).get() \\ #counter(heading).at(here()) \\ '
            '#counter(heading).at(<intro>)]',
            '#set heading(numbering:"1.")\n#context counter(heading).at(<intro>)\n'
            '#context counter(heading).final()\n= Introduction <intro>\n== Other',
        ):
            with self.subTest(src=src):
                self.src.write_text(src, encoding="utf-8")
                self.assertEqual(self.text(True), self.text(False))
        for src in (
            '#here().page()', '#counter(page).get()', '#context here().position().bogus',
            '#context [#here().page()(2)]', '#context counter(heading).final(1)',
            '#context counter(heading).at(<x>)\n= One <x>\n= Two <x>',
            '#context [#here().position()\n\nAnother paragraph]',
            '#context counter(page).display(both:1)', '#let here=1\n#context here().page()',
            '#let heading=1\n#context query(heading).len()', '#context query(heading).len(1)',
        ):
            with self.subTest(src=src):
                self.assert_declined(src)

    @unittest.skipUnless(TYPST and PDFTOTEXT, "needs Typst and pdftotext")
    def test_plain_block_code_and_link_rules(self):
        for src in (
            '#set par(leading:0.65em)\n#show link:set text(fill:blue)\n#link("https://a")[Link]',
            '#show link:set text(navy)\n#set par(spacing:1em)\nhttps://example.org',
            '#let blank(v)=v==none or v=="" or v==[]\n#blank([]) #blank([ ]) #blank([\n Body])',
            '#block(above:0pt,below:1.1em,breakable:false,{set block(spacing:0pt);'
            'set par(spacing:0pt,leading:0.45em,justify:false);'
            'line(length:100%);v(7pt);text(20pt)[Title];v(3pt);text(10pt)[Subtitle]})\nNext',
            '#set page(width:150pt,height:89pt,margin:4pt)\nA\n\nB\n\n'
            '#block(sticky:true,{set block(spacing:0pt); text(10pt)[Label]; v(3pt);'
            'line(length:100%,stroke:0.6pt)})\n\nFirst paragraph of the section.',
            '#let label="one"\n#let fixed=block({set text(red); [#label]})\n'
            '#let label="two"\n#fixed #block({set text(blue); [#label]})',
            '#block(above:auto,below:auto)[Plain block]\nText.',
        ):
            with self.subTest(src=src):
                self.src.write_text(src, encoding="utf-8")
                self.assertEqual(self.text(True), self.text(False))
        for src in (
            '#block({set text(red);missing()})',
            '#let unused=block({set text(red);missing()})',
            '#block({set text(red);[one]},[two])',
            '#block(sticky:1,{set text(red);[Invalid]})',
            '#block(sticky:true,{set text(red);pagebreak();[Invalid]})',
        ):
            with self.subTest(src=src):
                self.assert_declined(src)

    @unittest.skipUnless(TYPST and PDFTOTEXT, "needs Typst and pdftotext")
    def test_sequential_state_and_counters(self):
        examples = [
            '#context counter("c").final()',
            '#let s=state("a",0)\n#context [#s.final() #s.update(1)]',
            '#let c=counter("item")\n#c.update(1)\n'
            '#context [#c.update(2)\n#c.display() \\\n#context c.display()]',
            '#let a=state("s",1)\n#let b=state("s",9)\n#a.update(n=>n+1)\n'
            '#context [#a.update(n=>n*3)\n- #a.get()\n- #b.get()]\n#context b.get()',
            '#let s=state("s",0)\n#let next=context [#s.update(x=>x+1)#s.get() / #context s.get()]\n'
            '#for i in range(8) [#next ] #context s.get()',
            '#let c=counter("item")\n#let page=[#context [#c.step() #c.get() #context c.get()]]\n'
            '#page #page #context c.get()',
            '#let mine=counter("mycounter")\n= Values\n'
            '#context [#mine.get() #mine.at(<intro>) #mine.final()]\n'
            '#mine.update(n=>n+3)\n= Introduction <intro>\n#mine.step()\n#mine.step()',
            '#let c=counter("theorem")\n#let theorem(it)=block['
            '#c.step()\n*Theorem #context c.display():* #it]\n'
            '#theorem[First]\n#theorem[Second]\n#context c.final().first()',
            '#let star=state("star",0)\n'
            '#let compute(expr)={ star.update(old=>eval(expr.replace("⭐",str(old))));'
            ' [New value is #context star.get().] }\n#context star.at(<here>)\n\n'
            '#compute("10") \\\n#compute("⭐ + 3") \\\n*Here.* <here> \\\n'
            '#compute("⭐ * 2") \\\n#compute("⭐ - 5")',
            '#let a=state("s",1)\n#let b=state("s",7)\n'
            '#a.update(x=>x*2)\n= Mid <mid>\n#b.update(x=>x+1)\n'
            '#context [#a.at(<mid>) #b.at(<mid>) #a.final() #b.final()]',
            '#let mine=counter("mycounter")\n#context mine.display() \\\n'
            '#mine.step()\n#context mine.display() \\\n#mine.update(c=>c*3)\n#context mine.display()',
            '#let a=state("s",1)\n#let b=state("s",4)\n#let c=counter("s")\n'
            '#a.update(n=>n+3) #context b.get() #context a.get() #context c.display()',
            '#let x=state("s",0)\n#let add=x.update(n=>n+2)\n#let ignored=x.update(50)\n'
            '#context x.get() #add #pagebreak() #add #context x.get()',
            '#let x=state("s","new")\nA#x.update("now")V #context x.get().',
            '#let c=counter("c")\n#c.update((2,3)) #c.step(level:2) '
            '#context c.display("I.a") #context c.get().at(1)',
            '#let s=state("theme",(fg:red,bg:blue))\n#let c=counter("label")\n'
            '#let label(body)={c.step();context {let style=s.get();let n=c.display();'
            'text(fill:style.fg)[#n. #body]}}\n#label[First] #label[Second]',
            '#let s=state("score",2)\n#let read()=s.get()*2\n'
            '#let report=context {let n=read();n+1}\n#report #s.update(4) #report',
            '#let c=counter("serial")\n#let id()=c.display("A.")\n'
            '#c.step() #context {let label=id();label} #c.step() #context {let label=id();label}',
            '#context {let (a,b)=(3,4);return a+b} #context {let n=text.size; n.pt()}',
            '#let s=state("theme",(fg:blue,id:3.0))\n#for i in range(50) [#context s.get().id ]',
            '#let s=state("score",0)\n#let item=counter("item")\n#item.step()\n'
            '#s.update(n=>n+3)\n#context { let n=item.display(); let value=s.get();'
            ' [Item #n has #value points.] }',
        ]
        rng = random.Random(4112)
        for _ in range(6):
            lines = ['#let a=state("item",0)', '#let b=state("item",5)', '#let c=counter("item")']
            for _ in range(20):
                lines.append(rng.choice(('#a.update(n=>n+1)', '#b.update(n=>n*2)', '#c.step()',
                                         '#context a.get()', '#context b.get()', '#context c.display()')))
            lines.append('#context a.get() #context b.get() #context c.display()')
            examples.append("\n".join(lines))
        for src in examples:
            with self.subTest(src=src):
                self.src.write_text(src, encoding="utf-8")
                self.assertEqual(self.text(True), self.text(False))
        for src in (
            '#let a=state("item",0)\n#context a.get()\n#a.update(n=>missing())',
            '#let a=state("item",0)\n#a.get()', '#context counter("c").final(1)',
            '#let s=state("a",0)\n#context s.at(<unknown>)',
            '#let s=state("a",0)\n#context s.at("bad")',
            '#let s=state("a",0)\n#context [#s.final() #s.update(x=>missing())]',
            '#let s=state("a",0)\n#context s.at(<x>)\n= X <x>\n#s.update(x=>missing())',
            '#let s=state("a",0)\n#context s.at(<x>)\n\nA \\\n*Here.* <x>\n\n#link(<x>)[Go]',
            '#counter("c").step(level:0)', '#counter("c").update(-1)',
            '#let a=state("s",0)\n#context {let n=a.get(); a.update(n+1)}',
            '#if false [#context if.get()]',
        ):
            with self.subTest(src=src):
                self.assert_declined(src)

    @unittest.skipUnless(TYPST and PDFTOTEXT, "needs Typst and pdftotext")
    def test_metadata_queries(self):
        for src in (
            '#metadata("This is a note") <note>\n\n#context { query(<note>).first().value }',
            '#context query(<tag>).last().value\n\n#metadata(1)<tag>\n#metadata(2)<tag>',
            '#metadata(2)\n#metadata(true)<a>\n#context query(metadata).len()',
            '#metadata((k: "Start", n: 3)) <row>\n#context query(<row>).at(-1).value.k',
            '#metadata(9)<x>\n#context query(selector(<x>).before(here())).len()\n\n#metadata(2)<x>',
            '#metadata(1)<x>\n#context query(selector(<x>).after(here())).first().value\n\n#metadata(2)<x>',
            '#let s=state("s",0)\n#s.update(6)\n#metadata(none)<r>\n#s.update(8)\n#context s.at(<r>)',
            '#let row(x)=[#metadata(x) <r>]\n#row(1)\n#row(2)\n#context query(<r>).last().value',
        ):
            with self.subTest(src=src):
                self.src.write_text(src, encoding="utf-8")
                self.assertEqual(self.text(True), self.text(False))
        for src in (
            '#context query(<missing>).len()',
            '#metadata(1)<x>\n#context query(<x>).first().body',
            '#metadata([*Too complex*]) <x>', 'Inline #metadata(1) here', '#metadata(1, 2)',
            '#metadata(1)<x>\n#context query(<x>).at(1).value',
            '#metadata(1)<x>\n= Mixed <x>\n#context query(<x>).len()',
        ):
            with self.subTest(src=src):
                self.assert_declined(src)

    @unittest.skipUnless(TYPST and PDFTOTEXT, "needs Typst and pdftotext")
    def test_multiline_and_returned_closures(self):
        for src in (
            '#let shift(n)=x=>x+n\n#let plus=shift(4)\n#plus(2) #shift(7)(3)',
            '#let pick(x)={if x>0 {1}\n else {2}}\n#pick(-1) #pick(2)',
            '#let op(g:x=>\n x*2)=g(4)\n#op() #op(g:n=>n+3)',
            '#let op(x)={assert(x>0); let y=x+1; z=>x+y+z}\n#op(2)(3)',
            '#let op(x)={let y=x; return z=>x+y+z}\n#op(4)(2)',
            '#let fs=range(3).map(y=>x=>x+y)\n#fs.at(1)(5) #fs.at(2)(7)',
            '#range(4).map(x=>\n if calc.odd(x) {x}\n else {0}).sum()',
        ):
            with self.subTest(src=src):
                self.src.write_text(src, encoding="utf-8")
                self.assertEqual(self.text(True), self.text(False))
        for src in ('#let f=x=>\n x\n#f(2)', '#let f(x)={if x\n {1} else {2}}\n#f(true)',
                    '#let f(x)=y=>x+y\n#f(1)()', '#let f(x)={assert(true); let y=; z=>y}\nUnused'):
            with self.subTest(src=src):
                self.assert_declined(src)

    @unittest.skipUnless(TYPST and PDFTOTEXT, "needs Typst and pdftotext")
    def test_assignment_statements_and_empty_content(self):
        for src in (
            '#{\n  let a = 1\n  let b = 2\n  (a, b) = (b, a)\n  [a = #a, b = #b]\n}\n',
            '#let x=4\n#{let x=3; x*=2; x} #x',
            '#let adjust(n)={let x=n; if n>0 {x*=2} else {x+=4}; x}\n#adjust(3) #adjust(0)',
            '#let f()={let x=1; let old=[#x]; x=4; [#old #x]}\n#f()',
            '#let place(x:[])=[City#if x != [] [: #x]]\n#place() #place(x:[Paris])',
            '#range(30).map(n=>{let x=n; x+=1; x}).sum()',
            '#let f(x)={let y=2; x=y; x}\n#f(3)',
            '#let f(x)={if type(x)!=str {x=repr(x)}; x}\n#f(3) #f("ABC")',
            '#let f(x)={x+=2; return x}\n#f(3)',
            '#let f(a)={let b=3;a.push(b);a}\n#f(())',
            '#let swap(a,b)={(a,b)=(b,a); (a,b)}\n#swap(2,3)',
            '#let f(x)={x.push(3); x}\n#let x=(1,2)\n#f(x) #x',
            '#let f(x)={let old()=x; x*=4; [#old() #x]}\n#f(3)',
            '#range(12).map(i=>{i+=4;i}).sum()',
        ):
            with self.subTest(src=src):
                self.src.write_text(src, encoding="utf-8")
                self.assertEqual(self.text(True), self.text(False))
        for src in (
            '#let x=3\n#{let local=4; x+=local; x}',
            '#let x=1\n#let f(y)={let z=2; x=z; y}\n#f(3)',
            '#{let x=1; (x,_)=(2,[#unknown]); x}',
            '#{let x=1; if false {x=}; x}',
            '#{let x=1; x=2 x=3; x}',
            '#let f(x)={x=3;x}+{x}\n#f(2)',
            '#let f(x)={let old=x; x=10; old}+{x}\n#f(2)',
        ):
            self.assert_declined(src)

    @unittest.skipUnless(TYPST and PDFTOTEXT, "needs Typst and pdftotext")
    def test_local_markup_updates(self):
        for src in (
            '#let xs=(4,)\n#let rows=[#let xs=()\n#if true {for i in range(3) {xs.push([#i])}}\n'
            '#xs.join([, ])]\n#rows #rows #xs.len()',
            '#let f(items)=[#let entries=()\n#for x in items {entries.push([*#x*])}\n'
            '#entries.join([, ])]\n#f(("A","B")) #f(("C","D"))',
            '#[#let a=(1,2)\n#let last=a.pop()\n#a.push(3)\n#(a.at(0)+=2)\n#a #last]',
            '#[#let x=2\nBefore #if false {x=5} else {x=8};#x after]',
            '#[#let x=(:)\n#for (k,v) in (a:1,b:2) {x.insert(k,v*v)}\n#x]',
            '#sym.diamond #sym.diamond.stroked #sym.diamond.filled #sym.square.stroked',
        ):
            with self.subTest(src=src):
                self.src.write_text(src, encoding="utf-8")
                self.assertEqual(self.text(True), self.text(False))
        for src in (
            '#let xs=()\n#[#let i=1\n#xs.push(i)]',
            '#let xs=()\n#let f()=[#let i=1\n#if true {xs.push(i)}]\n#f()',
            '#[#let xs=()\n#for i in () {xs.push(+)}]',
            '#[#let xs=()\n#if true {xs.push(1); return 2}]',
        ):
            with self.subTest(src=src):
                self.assert_declined(src)

    @unittest.skipUnless(TYPST and importlib.util.find_spec("fitz"), "needs Typst and PyMuPDF")
    def test_stored_template_block_scope(self):
        definitions = (
            '#let body-style(body)={set text(13pt,fill:red);body}\n'
            '#let palette(body)={set text(blue);body}\n'
            '#let wrap(body)={body=body-style(body);body=palette(body);body}\n'
        )
        for src in (
            '#show: doc => wrap(doc)\nFirst\n\nSecond\n\nThird',
            '#show: wrap\n#align(center)[First]\n#align(left)[Second]\nLast',
            '#let article=wrap([One\n\nTwo])\n#article',
        ):
            with self.subTest(src=src):
                self.assert_glyphs(definitions + src)
        self.assert_declined(definitions + 'Before #wrap[First\n\nSecond\n\nThird] after.')

    @unittest.skipUnless(TYPST and importlib.util.find_spec("fitz"), "needs Typst and PyMuPDF")
    def test_inert_markup_and_attached_lists(self):
        for src in (
            r'#eval("- *Focus*: transport / transit\n- Safety & reliability", mode:"markup")',
            r'#let sym=(at:"wrong",)' "\n" r'#eval("Report #sym.at Montréal", mode:"markup")',
            r'#eval("Volume up 15% (\\$160)", mode:"markup")',
            '#set par(leading:6pt, spacing:16pt)\nTitle\\\n- One\n- Two',
            '#set par(justify:true)\n#block(width:100%)[#let x=1\n'
            'Summary #x\\\n#eval("- *Notes*: inspect twice", mode:"markup")]',
            '#grid(columns:1,[Label\\\n- Follow up])',
        ):
            with self.subTest(src=src):
                self.assert_glyphs(src)
        for src in (
            r'#let unused=eval("- Item\n- #missing", mode:"markup")',
            r'#let unused=eval("A #sym.at #read(\"a\")", mode:"markup")',
            r'#let unused=eval("A #sym.at() B", mode:"markup")',
            r'#let unused=eval("A #sym.at B", scope:(sym:none), mode:"markup")',
            r'#let unused=eval("A // comment", mode:"markup")',
            r'#let unused=eval("- *Label*: ", mode:"markup")',
        ):
            with self.subTest(src=src):
                self.assert_declined(src + '\nBody')

    @unittest.skipUnless(TYPST and importlib.util.find_spec("fitz"), "needs Typst and PyMuPDF")
    def test_template_iteration_and_wrapped_show(self):
        template = (
            '#let colors(it)={set text(fill: navy); it}\n'
            '#let wide(it)={set page(width:590pt,margin:15pt); it}\n'
            '#let render(it)={it=colors(it); it=wide(it); it}\n'
        )
        for src in (
            template + '#show: render\n#block(width:100%)[#let k=1\n#box(width:510pt)[Heading #k]]',
            template + '#show: it=>{let hidden=render(it); [Other text]}\nDiscarded',
            '#let group(items)={block[Header]; let n=0; for label in items {'
            'if n!=0 {v(0.6em)}; block(width:100%)[#let k=n+1; #k. #label]; n+=1};'
            'block[Count #n]}\n#group(("First","Second","Third"))',
            '#for i in (1,2) {block[Entry #i]; let index=0; for j in range(i) {'
            'block[#index #j]; index=index+1}}',
        ):
            with self.subTest(src=src):
                self.assert_glyphs(src)
        for end in ('it', '[Other text]'):
            for bad in ('#missing', '#text(unknown:true)[Body]', '#let x=(1+)', '#read("absent")'):
                src = template + '#show: it=>{let wrapped=render(it); ' + end + '}\n' + bad
                with self.subTest(src=src):
                    self.assert_declined(src)
        for src in (
            '#let f()={block[Intro];let n=0;for j in () {block[#n]; n+=1+}}\nOK',
            '#let n=0\n#let f()={block[Intro];let x=1;for j in (1,) {block[#x]; n+=1}}\n#f()',
            '#let f()={block[Intro];let n=0;for j in (1,) {block[#n]; n=missing}}\n#f()',
        ):
            with self.subTest(src=src):
                self.assert_declined(src)

    @unittest.skipUnless(TYPST and importlib.util.find_spec("fitz"), "needs Typst and PyMuPDF")
    def test_section_rules_and_contact_blocks(self):
        from check_math import differences, fitz
        from check_public import links_match

        ruled = (
            '#show heading.where(level:2): it=>block(width:100%)[\n'
            '#v(0pt)\n#set align(left)\n#set text(1em,weight:"bold")\n#upper(it.body)\n'
            '#v(-0.75em) #line(length:100%,stroke:1pt+black)\n]\n'
        )
        page = '#set page(width:171pt,height:{}pt,margin:5pt)\n#set text(10pt)\n'
        chapter = ruled + 'Opening.\n\n== Launch\nContent.'
        self.assert_declined(page.format(40) + chapter)
        for src in (
            ruled + '== Awards\nBody',
            page.format(50) + chapter,
            '#set par(justify:true)\n#block(width:100%)[#let contacts=('
            'box(link("mailto:desk@example.org")),box(link("tel:1234")))\n'
            '#set text(weight:500)\n#pad(x:0em)[#contacts.join([#sym.space.en '
            '#sym.diamond.filled #sym.space.en])]]',
            '#set par(justify:true)\n#place(bottom+right,block[\n#set text(7pt,fill:silver)\n'
            'Using #strike(stroke:1pt)[Old] #underline(link("https://example.org")[*New*]). \\\n])',
            '#set page(width:180pt,height:160pt,margin:6pt)\n#set par(justify:true)\n'
            '- *#link("https://example.org")[Jane Austin]*: Some more words are necessary '
            'to check the first line after justification.',
        ):
            with self.subTest(src=src):
                self.src.write_text(src, encoding="utf-8")
                both = [self.compile(native) for native in (False, True)]
                for result in both:
                    self.assertEqual(result.returncode, 0, result.stderr.decode(errors="replace"))
                with fitz.open(stream=both[0].stdout, filetype="pdf") as ref, \
                     fitz.open(stream=both[1].stdout, filetype="pdf") as native:
                    self.assertGreater(differences(ref, native, pixels=True)[0], 0)
                    self.assertTrue(links_match(ref, native))
        self.assert_declined('#block[#link("https://example.org")[First\\ second]]')
        self.assert_declined('#block[#underline[#link("https://x")[One] and #link("https://y")[Two]]]')

    @unittest.skipUnless(TYPST and importlib.util.find_spec("fitz"), "needs Typst and PyMuPDF")
    def test_inline_box_links(self):
        from check_math import differences, fitz
        from check_public import links_match

        for src in (
            'Email #box(link("mailto:someone@example.org")) today.',
            '#show link: underline\n#box(inset:2pt,stroke:0.3pt)[#link("https://a")[one] and '
            '#link("https://b")[two]]',
            '#set align(center)\n#show link: set text(blue)\n'
            '#let site=box(baseline:4pt,height:30pt,link("https://site.test")[website])\n'
            'See #site and #site.',
        ):
            with self.subTest(src=src):
                self.src.write_text(src, encoding="utf-8")
                with fitz.open(stream=self.compile(False).stdout, filetype="pdf") as ref, \
                     fitz.open(stream=self.compile(True).stdout, filetype="pdf") as native:
                    self.assertGreater(differences(ref, native, pixels=True)[0], 0)
                    self.assertTrue(links_match(ref, native))
        self.assert_declined('#box[#link("https://site.test")[first\\ second]]')

    @unittest.skipUnless(TYPST and PDFTOTEXT, "needs Typst and pdftotext")
    def test_collection_updates_and_iteration(self):
        for src in (
            '#let xs=(1,2,3,4)\n#xs.pop() #xs.len()',
            '#let xs=(1,7,4,-3,2)\n#(xs.at(0)=3)\n#xs.at(-1) #xs.filter(calc.odd)',
            '#let d=(name:"Typst",born:2019)\n#(d.launch=20)\n#d.keys() #d.values()\n'
            '#d.insert("city","Berlin")\n#d.remove("name") #d.city',
            '#let x=1\n#let f()=x\n#(x+=2)\n#x #f()',
            '#{let xs=(); for i in range(20) {xs.push(calc.round(i/3,digits:2))}; xs.sum()}',
            '#{let xs=(); for i in range(12) {xs.push(xs.len())}; xs.last()}',
            '#let xs=()\n#for i in range(8){xs.push([Item #i])}\n#xs.join[, ]',
            '#let x=(:)\n#for (k,v) in (a:1,b:2) {x.insert(k,v*v)}\n#x',
            '#{let a=range(5); for i in range(5) {a.at(i)*=2}; a}',
            '#for c in "éàb" [#c.len() ]',
        ):
            with self.subTest(src=src):
                self.src.write_text(src, encoding="utf-8")
                self.assertEqual(self.text(True), self.text(False))
        for src in (
            '#let a=()\n#let f()={let b=3; a.push(b);a}\n#f()',
            '#let x=(1,)\n#(x.at(1)=3)', '#let x=(:)\n#(x.k+=1)',
            '#let a=()\n#a.push([#missing])\n#a.len()',
            '#let a=()\n#for i in range(10) {a.push([#missing])}\n#a.len()',
        ):
            with self.subTest(src=src):
                self.assert_declined(src)

    @unittest.skipUnless(TYPST and PDFTOTEXT, "needs Typst and pdftotext")
    def test_sums_and_block_joins(self):
        for src in (
            '#{let x=none;for i in range(8){x += (i, //comment\n)};x}',
            '#{let x=();for i in range(20){x += (i * i,)};x.sum()}',
            '#(1 // comma,\n) #(2, /* comma */)',
            '#{let a=[from];let b=[*world*];[hello ]\na+[ the ]+b}',
            '#let a=(a:1,b:2)\n#let b=(b:9,c:3)\n#(a+b).keys() #(a+b).values()',
            '#{let x=();for i in range(6){x+=([#i],)};x.join()}',
            '#{let x=();while x.len() < 5 {x+=(x.len(),)};x}',
            '#{[A];none;[B]} #(("abc" + [def]) + [*ghi*])',
        ):
            with self.subTest(src=src):
                self.src.write_text(src, encoding="utf-8")
                self.assertEqual(self.text(True), self.text(False))
        for src in (
            '#{1;2}', '#let x=(a:[#missing])+(a:[x])\nOK',
            '#{let x=();x+=(:);x}', '#{[A] [B]}',
        ):
            with self.subTest(src=src):
                self.assert_declined(src)

    @unittest.skipUnless(TYPST and PDFTOTEXT, "needs Typst and pdftotext")
    def test_styled_local_mutation(self):
        for src in (
            '#let f(flag,doc)={set text(blue);let n=1;if flag {n=42};[#n ];doc}\n#f(true)[items]',
            '#let f(doc)={set text(blue);let xs=();for i in range(4){xs.push(i)};[#xs ];doc}\n#f[items]',
            '#let f(doc)={set text(blue);let n=1;n+=2;[#n ];doc}\n#f[items]',
            '#let report(date:auto, doc)={set document(date:date);let chosen=datetime.today();'
            'if type(date)==datetime {chosen=date};let year=chosen.display("[year repr:last_two]");'
            '[#year ];doc}\n#show: report\nReport',
            '#let f(doc)={set text(blue);if true{pagebreak();outline()};doc}\n#f[= One]',
        ):
            with self.subTest(src=src):
                self.src.write_text(src, encoding="utf-8")
                self.assertEqual(self.text(True), self.text(False))
        for src in (
            '#let k=1\n#let f(doc)={set text(blue);if true{k=2};doc}\n#f[items]',
            '#let f(d)={set text(red);let x=1;if true{d=2};d}\n#f[X]',
        ):
            with self.subTest(src=src):
                self.assert_declined(src)

    @unittest.skipUnless(TYPST and PDFTOTEXT, "needs Typst and pdftotext")
    def test_literal_show_rules(self):
        for src in (
            '#show "Project": smallcaps\n#show "badly": "great"\n\nProject is progressing badly.',
            '#show "key": set text(fill:blue)\nIt is a key.',
            '#show "key": it => [#it #it]\nThe key.',
            '#show "once?": it => [#it #it]\nonce?',
            '#let f(doc)=[#show "something cool": [Typst]\n#doc]\n'
            '#show: f\nI am learning something cool today.',
        ):
            with self.subTest(src=src):
                self.src.write_text(src, encoding="utf-8")
                self.assertEqual(self.text(True), self.text(False))
        for src in (
            '#show "key": "great"\n#let x=3\nkey', '#show "key": it => [ #it ]\nkey.',
            '#show "x": "a"\n#show "a": "z"\nx', '#show "x": "z"\n*x*',
        ):
            with self.subTest(src=src):
                self.assert_declined(src)

    @unittest.skipUnless(TYPST and PDFTOTEXT, "needs Typst and pdftotext")
    def test_transparent_shape_fills(self):
        self.src.write_text(
            '#let half=red.transparentize(50%)\n'
            '#block(fill:half)[Half]\n#block(fill:half.opacify(-50%))[Quarter]\n'
            '#highlight[Text]\n#pagebreak()\n#block(fill:rgb("#ff413680"))[Half again]\n'
            '#table(columns:1,fill:blue.transparentize(50%),[X])',
            encoding="utf-8")
        self.assertEqual(self.text(True), self.text(False))
        svg = self.root / "preview.svg"
        result = subprocess.run(
            [BINARY, "build", "--engine", "native", self.src, "-o", "-", "--svg", svg],
            capture_output=True, env=self.env, timeout=10)
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertEqual(result.stdout.count(b"/A128 << /Type /ExtGState /ca 0.5019608"), 1)
        self.assertIn(b"/A64 << /Type /ExtGState /ca 0.2509804", result.stdout)
        self.assertIn(b"/HL << /Type /ExtGState", result.stdout)
        self.assertEqual(svg.read_text().count('fill-opacity="0.5019608"'), 3)
        for src in (
            '#text(fill:red.transparentize(50%))[X]', '#rect(stroke:rgb("#ff000080"))[X]',
        ):
            with self.subTest(src=src):
                self.assert_declined(src)

    @unittest.skipUnless(TYPST and importlib.util.find_spec("fitz"), "needs Typst and PyMuPDF")
    def test_explicit_blocks_with_default_dimensions(self):
        import fitz

        def pixels(native):
            result = self.compile(native)
            self.assertEqual(result.returncode, 0, result.stderr)
            with fitz.open(stream=result.stdout, filetype="pdf") as doc:
                return [p.get_pixmap(dpi=144).digest for p in doc]

        for src in (
            '#set block(height:20pt,width:100%)\n'
            '#block(fill:red.mix(blue))\n#block(fill:red.mix(blue,space:rgb))\n'
            '#block(fill:color.mix(red,blue,white))\n#block(fill:color.mix((red,70%),(blue,30%)))',
            '#set block(width:5em,height:2em);#block(fill:aqua)[A];#block(width:3em,fill:blue)[B]',
            '#set page(width:216pt,height:150pt,margin:12pt)\n'
            '#set block(width:100%,height:20pt)\n' + '#block(fill:yellow)[Hi]\n' * 3,
        ):
            with self.subTest(src=src):
                self.src.write_text(src, encoding="utf-8")
                self.assertEqual(pixels(True), pixels(False))
        for src in (
            '#set block(width:true)\n#block()[X]',
            '#set block(height:10pt)\n= Heading',
            '#set block(width:85%)\n#table([Hi])',
            '#set block(width:30pt,spacing:5pt)\n#block[Example]',
            '#set block(width:3em)\n#block[#block[Nested]]',
        ):
            with self.subTest(src=src):
                self.assert_declined(src)

    @unittest.skipUnless(TYPST and PDFTOTEXT, "needs Typst and pdftotext")
    def test_color_methods(self):
        for src in (
            '#set text(fill:olive)\n#overline(stroke:green.darken(20%),offset:-12pt,[Forest])',
            '#text(color.hsv(30deg,50%,60%))[orange] #rgb(40%,60%,80%).components()',
            '#let paint=color.hsl(30deg,50%,60%)\n#paint.components(alpha:false) #paint.to-hex()',
            '#let ink=cmyk(1%,2%,3%,4%)\n#(ink.space()==cmyk) #repr(ink)',
            '#let ink=cmyk(27%,0%,3%,5%)\n#ink.to-hex() #repr(rgb(ink)) #rgb(ink).components()',
            '#repr(cmyk(rgb("#239dad"))) #repr(cmyk(luma(50%))) #repr(cmyk(rgb(0,0,0)))',
            '#let ink=cmyk(20%,80%,60%,40%)\n#ink.lighten(35%).to-hex() #ink.darken(20%).to-hex()',
            '#let ink=cmyk(10%,30%,50%,70%)\n#ink.negate(space:cmyk).to-hex() #ink.mix(red,space:rgb).to-hex()',
            '#repr(color.mix((black,2),(cmyk(50%,0%,5%,10%),3),space:cmyk))',
            '#let red = green\n#red.to-hex() #color.red.to-hex()',
            '#let tint(c)=c.lighten(30%)\n#tint(red).darken(20%).to-hex()',
            '#let lab=oklab(27%,20%,-3%,50%)\n#repr(lab) #lab.to-hex()',
            '#let lch=oklch(40%,0.2,160deg,50%)\n#repr(lch) #lch.to-hex()',
            '#repr(oklch(62.84%,0.2451,-95.275deg)) #repr(color.hsl(-22.405deg,20%,50%))',
            '#yellow.negate().to-hex() #yellow.negate(space:rgb).to-hex()',
            '#red.mix(blue).to-hex() #color.mix((red,70%),(blue,30%)).to-hex()',
            '#color.mix((green,12),(blue,4)).to-hex()',
            '#repr(color.mix(red,blue,white)) #red.mix(blue,space:rgb).to-hex()',
            '#color.map.viridis.map(c=>c.to-hex()).join(" ")',
            '#color.map.rainbow.len() #color.map.crest.last().to-hex()',
        ):
            with self.subTest(src=src):
                self.src.write_text(src, encoding="utf-8")
                self.assertEqual(self.text(True), self.text(False))
        for src in (
            '#text(fill:cmyk(50%,10%,0%,5%))[profile]',
            '#cmyk(10%,20%,30%,40%).opacify(20%)', '#cmyk(0%,0%,0%,125%)',
            '#cmyk(1,2,3,4)', '#cmyk(30%,20%,10%).to-hex()',
            '#oklch(40%, 0.2, 160)', '#oklab(20%, 0, 0, 125%)',
            '#color.map.unknown', '#color.mix((red,0%),(blue,0%))',
            '#let paint=green.darken(50pt)\nno', '#rgb(40%,60%,80%).components(alpha:0)',
        ):
            with self.subTest(src=src):
                self.assert_declined(src)

    @unittest.skipUnless(TYPST and importlib.util.find_spec("fitz"), "needs Typst and PyMuPDF")
    def test_justified_loop_words_and_hyphenation(self):
        import fitz

        def pixels(native):
            result = self.compile(native)
            self.assertEqual(result.returncode, 0, result.stderr)
            with fitz.open(stream=result.stdout, filetype="pdf") as doc:
                return [p.get_pixmap(dpi=144).digest for p in doc]

        head = '#set page(width:252pt,height:280pt,margin:14pt)\n#set par(justify:true)\n'
        for body in (
            '#let outer=[outer]\n#for i in range(7) { [A #i]; outer } #outer',
            '#let outer=[outer]\n#for i in range(7) { [#outer]; outer } #outer',
            '#let outer=[outer]\n#let rows=for i in range(7) { [#outer]; outer }\n#rows #outer',
            '#set page(width:247pt,height:372pt,margin:11pt)\n'
            'A _projector B _projector C _projector D _projector E _projector F _projector',
            '#set page(width:174pt,height:372pt,margin:11pt)\n'
            'A _continuation B _continuation C _continuation D _continuation E _continuation F _continuation',
            '#set page(width:174pt,height:372pt,margin:11pt)\n'
            '_long-term hyphenation and careful observations of the page_',
        ):
            with self.subTest(body=body):
                self.src.write_text(head + body, encoding="utf-8")
                self.assertEqual(pixels(True), pixels(False))
        for body in ("soft\u00adhyphen", "_soft\u00adhyphen_", r"soft\u{ad}hyphen"):
            self.assert_declined(head + body)

    @unittest.skipUnless(TYPST and PDFTOTEXT, "needs Typst and pdftotext")
    def test_loop_guards(self):
        for src in (
            '#for i in range(3) { [Blind text #i: ]\n lorem(5)\n parbreak() }',
            '#let outer=[X]\n#for i in range(3) { [#i]; outer }\n#outer',
            '#let rows=for i in range(3) { [#i]; let j=i*2; [ #j] }\n#rows #rows',
            '#let outer=[X]\n#for i in (1,3,5) { [#i]; let outer=[inside]; outer }\n#outer',
            '#for (k,v) in (first:1,last:4) { [#k]; text(red)[ #v]; parbreak() }',
            '#let n=2\n#while n < 10 {n=(n*2)-1; (n,)}\n#n',
            '#for x in "abc nope" {if x == " " {break};x}',
            '#let f(n)={let i=0;while i < n {i+=1; if calc.even(i) {continue};(i,)}}\n#f(5)',
            '#let f()={let t=();for i in range(12){if i==3 {continue};t.push(i);'
            'if i>6 {break}};t.sum()}\n#f()',
            '#let f()={let n=0;for i in range(4){n+=1;for j in range(4){n+=j;'
            'if j==2 {break}}};n}\n#f()',
            '#let f(n)={while n>0 {let i=n;n -= 1;(i,)}}\n#f(5)',
            '#let f(xs)={let i=xs.len() - 1;while i>0 {let item=xs.at(i);'
            'xs.at(i)=xs.at(0);xs.at(0)=item;i -= 1};xs}\n#f((2,3,5,7))',
            '#let x=0\n#let saved="outside"\n#while x < 3 {x+=1;let saved=x;[#saved]}\n#saved',
            '#let i=0\n#let xs=()\n#while i < 8 {let next=i+1;i=next;'
            'if next>2 {let k=next*2;if k==10 {xs.push(k);continue}};xs.push(i)}\n#xs',
            '#let take(n)={let s="";for (v,k) in ((5,"V"),(1,"I")) {'
            'while n>=v {s+=k;n -= v}};s}\n#take(8)',
            '#let f()={let i=0;while i < 2 {i+=1};let j=i;while j < 5 {j+=1};i+j}\n#f()',
            '#while false {[#missing]}\nOK',
        ):
            with self.subTest(src=src):
                self.src.write_text(src, encoding="utf-8")
                self.assertEqual(self.text(True), self.text(False))
        for src in (
            '#for i in range(0) { [A]; let x = }', '#for i in range(2) { [A] [B] }',
            '#let rows=for i in range(2) { [A]; missing() }\nUnused',
            '#let f()={let a=1;for i in range(0){a+=i;if a>4 {break};a=}}',
            '#let f()={let a=1;if true {a+=1;continue};a}\n#f()',
            '#let i=0\n#while i < 2 {let t=i;i+=1}\n#t',
            '#while false {let n=}', '#while false {if true {let x=;break}}',
            '#while true {}', '#while false {i+=}', '#for i in range(5) {if true {break};;i}',
            '#let n=0\n#let f()={let i=1;while n < 10 {n+=i}}\n#f()',
        ):
            with self.subTest(src=src):
                self.assert_declined(src)

    @unittest.skipUnless(TYPST and importlib.util.find_spec("fitz"), "needs Typst and PyMuPDF")
    def test_code_block_imports(self):
        folder = self.root / "lib"
        folder.mkdir()
        (folder / "key.txt").write_text("local", encoding="utf-8")
        (folder / "tools.typ").write_text(
            '#let n=5\n#let inc(x)=x+n\n#let label(x)=[#x #read("key.txt")]', encoding="utf-8")
        (folder / "entry.typ").write_text(
            '#let run(x)={import "tools.typ": inc; inc(x)}\n'
            '#let formatter()={import "tools.typ" as lib; lib.label}', encoding="utf-8")
        (folder / "cyclic.typ").write_text('#import "../main.typ"', encoding="utf-8")
        for src in (
            '#import "lib/entry.typ": *\n#run(7) #formatter()(8)',
            '#let n=3\n#{import "lib/tools.typ": n; n+=1; n} #n',
            '#let load(path)={import path: (inc as apply, n,); apply(n)}\n#load("lib/tools.typ")',
            '#let wrapper(body)={set text(blue); import "lib/tools.typ": label; label(body)}\n'
            '#show: wrapper\nMessage',
            '#let sum()={let x=0; for i in range(4) {import "lib/tools.typ": inc; x+=inc(i)}; x}\n#sum()',
            '#for i in (1,2,3) {import "lib/tools.typ" as t; [#t.inc(i)]}',
            '#let f(x)={import "lib/tools.typ": inc; y => inc(x*y)}\n#f(3)(4)',
            '#let f()={import "lib/cyclic.typ": n; n}\n#{if false {import "bad.typ": *; 3} else {9}}',
            '#let f(x)={if x>0 {x+=1; assert(x>1)} else {panic("negative")}; x}\n#f(2)',
            '#let columns(x)={let tag="line"; grid(columns:2,[#x],[#tag])}\n#columns(9)',
        ):
            with self.subTest(src=src):
                self.assert_glyphs(src)
        for src in (
            '#let f()={import "lib/cyclic.typ": n; n}\n#f()',
            '#let f()={import "lib/tools.typ": (n as,); 2}\nUnused',
            '#{if false {import "bad.typ": n as; 1} else {2}}',
            '#let f()={import "lib/tools.typ": n; n}\n#f() #n',
            '#let f(x)={if x>0 {x+=1; x} else {none}; x}\n#f(2)',
            '#let f(x)={if x>0 {x+=1} else {return 2+}; x}\n#f(2)',
        ):
            with self.subTest(src=src):
                self.assert_declined(src)

    @unittest.skipUnless(TYPST and PDFTOTEXT, "needs Typst and pdftotext")
    def test_nested_module_items_and_reimports(self):
        folder = self.root / "pkg"
        folder.mkdir()
        (folder / "name.txt").write_text("Module", encoding="utf-8")
        (folder / "data.typ").write_text(
            '#let values=()\n#for i in range(8) {values.push(i*i)}\n'
            '#let label()=[#read("name.txt")]\n#let row=(cost:5,)', encoding="utf-8")
        (self.root / "entry.typ").write_text('#import "pkg/data.typ" as data', encoding="utf-8")
        for src in (
            '#import "entry.typ": data.values as xs, data.label\n#label() #xs.sum()',
            '#import "entry.typ" as pkg\n#import pkg.data: (label, values)\n#label() #values',
            '#import "entry.typ" as pkg\n#import pkg: data.values as xs\n'
            '#xs.push(12)\n#xs.len() #pkg.data.values.len()',
        ):
            with self.subTest(src=src):
                self.src.write_text(src, encoding="utf-8")
                self.assertEqual(self.text(True), self.text(False))
        for src in ('#import "entry.typ": data.row.cost', '#import "entry.typ": data.missing',
                    '#import "entry.typ": data.values as values',
                    '#import "entry.typ" as pkg\n#(pkg.data=3)'):
            self.assert_declined(src)

    @unittest.skipUnless(TYPST and importlib.util.find_spec("fitz"), "needs Typst and PyMuPDF")
    def test_lines_returned_by_imported_functions(self):
        import fitz

        (self.root / "rules.typ").write_text(
            '#let rule(first:0,last:none)={let start=0; if first>0 {start=first}; '
            'table.hline(start:start,end:last,stroke:0.08em)}\n'
            '#let divider(column)=grid.vline(x:column,stroke:blue+1pt)', encoding="utf-8")

        def strokes(native):
            result = self.compile(native)
            self.assertEqual(result.returncode, 0, result.stderr.decode(errors="replace"))
            with fitz.open(stream=result.stdout, filetype="pdf") as doc:
                return [(*draw["rect"], draw["width"], *draw["color"])
                        for page in doc for draw in page.get_drawings() if draw["type"] == "s"]

        for body in (
            '#table(columns:2,stroke:none,rule(),[Name],[Value],rule(first:1,last:2),[A],[1],rule())',
            '#grid(columns:2,divider(1),[A],[B],[C],[D])',
            '#let edge=rule()\n#text(size:12pt)[#table(columns:1,stroke:none,edge,[A],edge)]',
        ):
            with self.subTest(body=body):
                self.src.write_text('#import "rules.typ": *\n' + body, encoding="utf-8")
                native, reference = strokes(True), strokes(False)
                self.assertTrue(reference)
                self.assertEqual(len(native), len(reference))
                for actual, expected in zip(native, reference):
                    for a, b in zip(actual, expected):
                        self.assertAlmostEqual(a, b, delta=0.012)

    def package_fixture(self):
        self.src = self.root / "report" / "main.typ"
        self.src.parent.mkdir()
        self.env.update(TYPST_PACKAGE_PATH=str(self.root / "installed"),
                        TYPST_PACKAGE_CACHE_PATH=str(self.root / "cache"))
        package = self.root / "installed" / "preview" / "paper-kit" / "0.2.1"
        (package / "src").mkdir(parents=True)
        (package / "typst.toml").write_text(
            '[package]\nname="paper-kit"\nversion="0.2.1"\nentrypoint="src/main.typ"\n'
            'authors=["A", "B"]\ncompiler="0.15"\n'
            '[template]\npath="template"\nentrypoint="main.typ"\n', encoding="utf-8")
        (package / "label.txt").write_text("Package", encoding="utf-8")
        (package / "src" / "label.txt").write_text("Nested", encoding="utf-8")
        (self.src.parent / "label.txt").write_text("Report", encoding="utf-8")
        (package / "theme.typ").write_text(
            '#let name=read("label.txt")\n#let info=[#read("/label.txt")]', encoding="utf-8")
        (package / "src" / "main.typ").write_text(
            '#import "../theme.typ": name, info\n'
            '#let report(body, ink:blue)={set document(title:name); set page(margin:18pt); '
            'show heading: set text(ink); title(); body}\n'
            '#let show-label(body)=[#read("/label.txt"), #read("label.txt"), #body]\n'
            '#let data=table(columns:2,[#read("/label.txt")],[#read("label.txt")])\n'
            'Included', encoding="utf-8")
        return package

    def test_source_byte_order_mark_does_not_shift_diagnostics(self):
        src = b"#unknown()"
        self.src.write_bytes(src)
        expected = self.compile()
        self.assertNotEqual(expected.returncode, 0)
        self.src.write_bytes(b"\xef\xbb\xbf" + src)
        result = self.compile()
        self.assertEqual(result.returncode, expected.returncode)
        self.assertEqual(result.stderr, expected.stderr)

    @unittest.skipUnless(TYPST and PDFTOTEXT, "needs Typst and pdftotext")
    def test_source_byte_order_marks_and_raw_reads(self):
        package = self.package_fixture()
        main = package / "src" / "main.typ"
        module = self.src.parent / "values.typ"
        piece = self.src.parent / "part.typ"
        bom = b"\xef\xbb\xbf"
        original = main.read_bytes()
        body = (b'#import "@preview/paper-kit:0.2.1": name\n#import "values.typ": value\n'
                b'#include "part.typ"\n#name #value\n'
                b'#array(read("values.typ",encoding:none).slice(0,3)) #read("part.typ").len()')
        for top, local, part, entry in ((b"", b"", b"", b""), (bom, bom, bom, bom),
                                         (bom, b"", bom, b""), (b"", bom, b"", bom)):
            with self.subTest(top=top, local=local, part=part, entry=entry):
                self.src.write_bytes(top + body)
                main.write_bytes(entry + original)
                module.write_bytes(local + b"#let value=42")
                piece.write_bytes(part + b"= Imported")
                result = self.text(True)
                self.assertEqual(result, self.text(False))
                self.assertIn("(239, 187, 191)" if local else "(35, 108, 101)", result)

    @unittest.skipUnless(TYPST and PDFTOTEXT, "needs Typst and pdftotext")
    def test_package_imports_with_distinct_roots(self):
        package = self.package_fixture()
        (self.src.parent / "parts").mkdir()
        (self.src.parent / "parts" / "label.txt").write_text("Local", encoding="utf-8")
        (self.src.parent / "parts" / "notes.typ").write_text(
            '#let line=[#read("/label.txt") and #read("label.txt")]', encoding="utf-8")
        for src in (
            '#import "@preview/paper-kit:0.2.1"\n#show: paper-kit.report.with(ink:red)\n'
            '= Section\n#paper-kit.show-label[#read("label.txt")]',
            '#let value=[#read("/label.txt")]\n#import "@preview/paper-kit:0.2.1": *\n'
            '#show-label(value)\n#data',
            '#import "parts/notes.typ"\n#import "@preview/paper-kit:0.2.1" as kit\n'
            '#set page(header:kit.info,footer:notes.line)\n#kit.show-label(notes.line)',
            '#let id="@preview/paper-kit:0.2.1"\n#import id as kit\n#kit.name',
            '#include "@preview/paper-kit:0.2.1"',
        ):
            with self.subTest(src=src):
                self.src.write_text(src, encoding="utf-8")
                self.assertEqual(self.text(True), self.text(False))
        # A local installation shadows the cache even for the same version.
        cache = self.root / "cache" / package.relative_to(self.root / "installed")
        shutil.copytree(package, cache)
        (cache / "label.txt").write_text("Cached", encoding="utf-8")
        self.src.write_text('#import "@preview/paper-kit:0.2.1": name\n#name', encoding="utf-8")
        for expected in ("Package", "Cached"):
            self.assertEqual(self.text(True), expected)
            self.assertEqual(self.text(False), expected)
            if expected == "Package":
                package.rename(package.with_name("other"))
        # Removing explicit overrides selects the Linux XDG directories.
        if not sys.platform.startswith("linux"):
            return
        self.env.pop("TYPST_PACKAGE_PATH")
        self.env.pop("TYPST_PACKAGE_CACHE_PATH")
        self.env.update(XDG_DATA_HOME=str(self.root / "xdg"), XDG_CACHE_HOME=str(self.root / "xdg-cache"))
        shutil.copytree(cache, self.root / "xdg" / "typst" / "packages" / "preview" / "paper-kit" / "0.2.1")
        self.assertEqual(self.text(True), "Cached")
        self.assertEqual(self.text(False), "Cached")

    @unittest.skipUnless(TYPST and PDFTOTEXT, "needs Typst and pdftotext")
    def test_nested_toml_and_package_tools(self):
        package = self.package_fixture()
        self.src.write_text('#import "@preview/paper-kit:0.2.1": name\n#name', encoding="utf-8")
        manifest = package / "typst.toml"
        initial = manifest.read_text(encoding="utf-8")
        for opts in ("[tool]\n", "[tool.unused]\n",
                     "[tool.tytanic]\ndefault.ppi = 72\n",
                     '[tool.package-check.lints]\n"src/kebab-case" = { allow.matches = ["TeX"] }\n',
                     '[tool.tytanic]\ntests = "tests"\n[tool.tytanic.default]\nppi = 144.0\n'):
            with self.subTest(opts=opts):
                manifest.write_text(initial + opts, encoding="utf-8")
                self.assertEqual(self.text(True), self.text(False))
        self.src.write_text('#let data=toml("config.toml")\n#data.name #data.book.title #data.book.price.net',
                            encoding="utf-8")
        config = self.src.parent / "config.toml"
        for doc in ('name="Ada"\n[book.price]\nnet=9\n[book]\ntitle="Labs"',
                    '"name"="Ada"\nbook = { title="Labs", price.net=9 }',
                    "name='Ada'\nbook = { 'price' = {net=9}, title='Labs' }",
                    'name="Ada"\nbook.title="Labs"\nbook . price . net = 9'):
            config.write_text(doc, encoding="utf-8")
            self.assertEqual(self.text(True), self.text(False))

        self.src.write_text('#let data=toml("config.toml")\n#data.at("one.two").keys()', encoding="utf-8")
        config.write_text('"one.two"={a.b=1, "c/d"={}, a.z=3}', encoding="utf-8")
        self.assertEqual(self.text(True), self.text(False))
        for bad in ('a={b=1,}', 'a={b=1,\nc=2}', 'a={b=1,b=2}', 'a={b={c=1}, b.d=2}',
                    'a={b=2}\na.c=3', 'a={b=2}\n[a]\nc=3', 'a={"b"=1,b=2}',
                    "a=" + "{b=" * 34 + "1" + "}" * 34):
            with self.subTest(toml=bad):
                config.write_text(bad, encoding="utf-8")
                self.assert_declined('#let data=toml("config.toml")\nHidden')

    def test_package_boundaries_and_manifest_validation(self):
        package = self.package_fixture()
        src = '#import "@preview/paper-kit:0.2.1": name\n#name'
        for spec in ("@preview/paper-kit", "@preview/paper-kit:0.2", "@preview/paper-kit:0.2.2",
                     "@preview/../paper-kit:0.2.1", "@preview/paper-kit:0.2.1/../0.2.1"):
            self.assert_declined(f'#import "{spec}" as kit')
        manifest = package / "typst.toml"
        original = manifest.read_text(encoding="utf-8")
        # An invalid installed manifest must not silently select the cache.
        cache = self.root / "cache" / package.relative_to(self.root / "installed")
        shutil.copytree(package, cache)
        for before, after in (
            ("paper-kit", "other"), ("0.2.1", "0.2.2"), ("0.15", "0.15.2"),
            ("0.15", "0.14.4294967296"), ("0.15", "0.15."), ("0.15", "0.15.1.0"),
            ('["A", "B"]', '["A", 2]'), ('path="template"', 'path=1'),
            ("src/main.typ", "../0.2.1/src/main.typ"), ("[template]", 'license=false\n[template]'),
            ("[template]", 'unknown=1\n[template]'), ("[template]", '[tool]\nbad=1\n[template]'),
            ("[template]", '[tool.bad]\n[tool.bad]\n[template]'),
            ("[template]", '[tool.bad]\nx=2\nx.y=1\n[template]'),
            ("[template]", '[tool]\nbad=[]\n[template]'),
        ):
            with self.subTest(invalid=after):
                manifest.write_text(original.replace(before, after), encoding="utf-8")
                self.assert_declined(src)
        manifest.write_text(original, encoding="utf-8")
        main = package / "src" / "main.typ"
        for code in ('#import "@preview/paper-kit:0.2.1": *', '#include "../../0.2.1/theme.typ"',
                     '#let name=read("../../0.2.1/label.txt")', '#let name=[#read("/../0.2.1/label.txt")]'):
            main.write_text(code, encoding="utf-8")
            self.assert_declined(src)
        try:
            main.unlink()
            main.symlink_to(package / "theme.typ")
        except OSError:
            self.skipTest("symlinks unavailable")
        self.assert_declined(src)
        main.unlink()
        main.write_text('#let name="visible"', encoding="utf-8")
        manifest.unlink()
        manifest.symlink_to(cache / "typst.toml")
        self.assert_declined(src)
        package.rename(package.with_name("other"))
        package.symlink_to(cache, target_is_directory=True)
        self.assert_declined(src)

    def test_limits_yield_a_diagnostic(self):
        for src in (
            "#" + "(" * 5000 + "1" + ")" * 5000,
            "#let f(x:" + "f((n:" * 500 + "0" + ")=>1)" * 500 + ")=x",
            "#for i in range(999999999) [#i]",
            "#show: it => [#it]\n" * 200 + "Hello",
            "#show heading: set text(red)\n" * 65 + "= Title",
            "#range(60000).windows(1000)",
            "#range(60000).zip(range(60000))",
            "#(range(40000),range(40000)).flatten()",
            '#("big" * 999999999)',
        ):
            with self.subTest(prefix=src[:30]):
                self.assert_declined(src)
