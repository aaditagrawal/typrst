#!/usr/bin/env python3
"""Compare native math glyphs, point positions and fraction bars with Typst.

This deterministic stress test covers standalone math, mixed paragraphs and
narrow lists. All generated inputs must take the native route. --pixels adds
a 144 dpi check using NumPy, with the same ink-relative error as compare_layout.
"""
import argparse
import os
from pathlib import Path
import random
import string
import subprocess
import tempfile

try:
    import pymupdf as fitz
except ImportError:
    import fitz


def glyphs(page):
    # A combining mark may live in a different subset from its base.
    # PyMuPDF otherwise omits isolated spans with zero advance from
    # rawdict, even though the ink is visible and the text is searchable.
    flags = fitz.TEXT_PRESERVE_LIGATURES | getattr(fitz, "TEXT_ACCURATE_SIDE_BEARINGS", 0)
    # A full font and its subset can report different global ascent
    # bounds for the same visible glyph. Extract all origins, including
    # those near the page edge, and let the raster check compare clipping.
    for block in page.get_text("rawdict", flags=flags, clip=fitz.INFINITE_RECT())["blocks"]:
        for line in block.get("lines", ()):
            for span in line["spans"]:
                for char in span["chars"]:
                    if char["c"].strip():
                        yield char["c"], *char["origin"], span["size"]


def bars(page):
    for drawing in page.get_drawings():
        if drawing["type"] == "s" and len(drawing["items"]) == 1:
            item = drawing["items"][0]
            if item[0] == "l":
                yield "bar", *item[1], *item[2], drawing["width"]


def differences(ref, native, pixels=False):
    if len(ref) != len(native):
        raise ValueError(f"expected {len(ref)} pages, got {len(native)}")
    count = rules = 0
    worst = max_error = 0.0
    for i, (a, b) in enumerate(zip(ref, native), 1):
        if max(abs(a.rect.width - b.rect.width), abs(a.rect.height - b.rect.height)) > 0.01:
            raise ValueError(f"page {i} size {a.rect} vs {b.rect}")
        if any(abs(x - y) > 0.01 for x, y in zip(a.trimbox, b.trimbox, strict=True)):
            raise ValueError(f"page {i} trim box {a.trimbox} vs {b.trimbox}")
        for extract in (glyphs, bars):
            left, right = list(extract(a)), list(extract(b))
            if len(left) != len(right):
                raise ValueError(f"page {i} {extract.__name__} count {len(left)} vs {len(right)}")
            if extract is bars and pixels:
                # Underlines and independent block rules may be painted
                # in different passes. Compare positions and thicknesses
                # in page order and check the composited pixels below.
                for strokes in (left, right):
                    strokes.sort(key=lambda s: (round(s[2], 2), round(s[1], 2), *s[3:]))
            for j, (x, y) in enumerate(zip(left, right)):
                delta = max(abs(m - n) for m, n in zip(x[1:], y[1:]))
                if delta > 0.01 or x[0] != y[0]:
                    raise ValueError(f"page {i} {extract.__name__}[{j}] {x} vs {y}")
                worst = max(worst, delta)
            if extract is glyphs:
                count += len(left)
            else:
                rules += len(left)
        if pixels:
            import numpy as np
            images = []
            for page in (a, b):
                pix = page.get_pixmap(matrix=fitz.Matrix(2, 2), colorspace=fitz.csGRAY)
                images.append(np.frombuffer(pix.samples, np.uint8).reshape(pix.height, pix.width).astype(np.int16))
            if images[0].shape != images[1].shape:
                raise ValueError(f"page {i} raster sizes differ")
            changed = int(np.abs(images[0] - images[1]).sum())
            ink = int((255 - images[0]).sum())
            error = changed / max(1, ink)
            if error > 0.01:
                raise ValueError(f"page {i} ink-relative raster error {error:.3%}")
            max_error = max(max_error, error)
    return count, rules, worst, max_error


def cases(seed, count):
    rng = random.Random(seed)
    symbols = list("abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLMNOPQRSTUVWXYZ0123456789")
    greek = "alpha beta gamma delta epsilon zeta eta theta iota kappa lambda mu nu xi omicron pi rho sigma tau upsilon phi chi psi omega".split()
    symbols += greek + [s.title() for s in greek] + ["infinity", "partial"]
    short = ["a", "A+b+c", "E=m c^2", "a_1 + b_1", "(x+y)^2", "pi", "sin(x) + cos(x)",
             "a + (x^2+y^2) = 2 z", "a/b", "x/y + c z", "a + b/c = e/f", "f(x) = x^2",
             "x_i^2", "2/3 + 3/4", "1/(a+b)", "(x+2)/y", "alpha <= beta", "c dot b = a * x - y",
             "a + b + c + d = e", "k >= 0", "gamma -> delta", "x != 0"]
    prose = ["The ", "One thing ", "x ", "*Test* ", "Are we ", "foo ", "Z. ", "_it_ "]
    for i in range(count):
        size = rng.randrange(8, 16)
        if i % 3 == 0:
            w, h = rng.randrange(55, 305), rng.randrange(90, 400)
            rows = []
            for _ in range(rng.randrange(1, 5)):
                line = rng.choice(["- ", "", "+ ", "", "", ""])
                for _ in range(rng.randrange(1, 7)):
                    line += rng.choice(prose) + "$" + rng.choice(short) + "$"
                    line += rng.choice([", ", ". ", " ", " ", "! ", " or "])
                rows.append(line + "end.")
            body = "\n".join(rows)
        else:
            w, h = 325, 160
            if i % 3 == 1:
                letter = symbols[(i // 3) % len(symbols)]
                x, y = rng.choices(symbols, k=2)
                expr = f"{letter}_{x}^{y} + {x} = {y}"
            else:
                a, b, c, d = rng.choices(symbols, k=4)
                expr = f"({a} + {b})/({c} - {d}) = frac({a}, {c})"
            body = "A $ " + expr + " $ B." if rng.getrandbits(1) else "A $" + expr + "$ B."
        yield (f"#set page(width: {w}pt, height: {h}pt, margin: 6pt)\n"
               f"#set text(size: {size}pt)\n{body}\n\nEnd.")


def advanced_cases(seed, count):
    """Nested scripts, roots and generated operator limits in both sizes."""
    rng = random.Random(seed)
    letters = list("abcdefgjiklmnpqvyzABDKQWXY123489") + [
        "pi", "alpha", "beta", "delta", "Gamma", "chi", "infinity", "omega", "psi",
    ]

    def atom():
        return rng.choice(letters)

    def term():
        a, b, c = (atom() for _ in range(3))
        return rng.choice([a, f"{a}^{b}", f"{a}_{b}", f"{a}_{b}^{c}",
                           f"{a}_({b}+1)", f"{a}^({b}^{c})"])

    for i in range(count):
        a, b, c = term(), term(), term()
        n, x = atom(), atom()
        mode = (i // 2) % 10
        if mode == 0:
            eq = f"root({n}, {a} + {b}) + sqrt({c})"
        elif mode == 1:
            eq = f"frac({a},frac({b}, {c}))"
        elif mode == 2:
            eq = f"sqrt({a})^{x} + sqrt({b})_{n}"
        elif mode == 3:
            eq = f"({a}+{b})/({c} - 1)"
        elif mode == 4:
            eq = f"sqrt(({a})/({b}))"
        elif mode == 5:
            op = rng.choice(["product", "sum", "max", "min", "gcd", "lim"])
            eq = f"{op}_(i=1)^{n} {a}"
        elif mode == 6:
            eq = f"integral_({n}+{x})^{n} {a} dif x"
        elif mode == 7:
            eq = f"{x}^({a})_({b}) + {n}^({c})"
        elif mode == 8:
            eq = f"sin({n})/cos({n}) + sin^2({x})"
        else:
            eq = f"root(3, sqrt({a}) + {b})"
        inline = f"${eq}$" if i % 2 == 0 else f"$ {eq} $"
        yield ("#set page(width: 360pt, height: 240pt, margin: 6pt)\n"
               f"#set text(size: {rng.randrange(8,16)}pt)\nA {inline} B.\n\nC")


def matrix_cases(seed, count):
    """Test paint order, assembled delimiters, cell dimensions and spacing."""
    rng = random.Random(seed)
    atoms = ["1", "-1", "alpha", "x", "y^2", "a_i", "b+2", "z", "x_j^2"]
    for i in range(count):
        name = rng.choice(["mat", "vec", "cases"])
        rows = rng.randrange(1, 4)
        cols = rng.randrange(1, 4) if name == "mat" else 1
        separator = "; " if name == "mat" else ", "
        cells = separator.join(", ".join(rng.choices(atoms, k=cols)) for _ in range(rows))
        options = ['delim: "["', 'delim: "{"', "delim: none", "gap: 0.3em", "gap: 0em"]
        if name == "mat":
            options += ["row-gap: 0.4em", "column-gap: 1em"]
        options += ["reverse: true"] if name == "cases" else ["align: left", "align: right"]
        rule = f"#set math.{name}({rng.choice(options)})\n" if i % 3 else ""
        eq = f"{name}({cells})"
        if i % 5 == 1:
            eq += "^2"
        if i % 5 == 2:
            eq = f"binom(n, k) + {eq}"
        inline = f"$ {eq} $" if i % 2 else f"${eq}$"
        yield ("#set page(width: 360pt, height: 240pt, margin: 6pt)\n"
               f"#set text(size: {rng.randrange(8, 16)}pt)\n{rule}A {inline} B.\n\nC")


def styled_cases(seed, count):
    """Cover every combination of family, slope and weight at each size."""
    families = "serif sans cal scr frak mono bb".split()
    modifiers = ("", "upright", "italic", "bold", "bold upright", "bold italic")
    greek = "αβγδεζηθικλμνξοπρστυφχψω"
    symbols = [*string.ascii_letters, *greek, *greek.upper(),
               "digamma", "Digamma", "Theta.alt", "sigma.alt", "phi.alt",
               "epsilon.alt", "kappa.alt", "theta.alt", "pi.alt", "rho.alt",
               "partial", "planck", "0123456789", "3.42"]

    def styled(family, modifier, expression):
        result = f"{family}({expression})"
        for name in modifier.split():
            result = f"{name}({result})"
        return result

    # A full row exposes missing glyphs and accumulated width errors.
    # Three rows also exercise simultaneous PDF resource mapping.
    for family in families:
        for modifier in modifiers:
            row = styled(family, modifier, " ".join(symbols))
            yield ("#set page(width: 1600pt, height: 120pt, margin: 5pt)\n"
                   f"$ {row} $\n$ x_({row}) $\n$ y^(x_({row})) $")

    rng = random.Random(seed)
    terms = symbols + ["x_i^2", "e^(i pi)", "sqrt(x^2+y^2)", "x+y",
                       "a b = c", "3.42", "frac(a+b,2)", "x_(i=1)^(n+4)"]
    for _ in range(count):
        expressions = []
        for _ in range(rng.randint(1, 5)):
            family = rng.choice(families)
            e = styled(family, rng.choice(modifiers), rng.choice(terms))
            expressions.append(rng.choice([e, f"x_{e}", f"A^{e}", e + "_t", e + "/z"]))
        body = rng.choice([" + ", " = "]).join(expressions)
        inline = rng.choice([True, False])
        width = rng.randint(155, 360) if inline else 620
        yield (f"#set page(width: {width}pt, height: 170pt, margin: 9pt)\n"
               f"#set text(size: {rng.randint(8, 15)}pt)\n"
               + (f"A ${body}$ in a paragraph." if inline else f"$ {body} $"))


def size_cases(seed, count):
    """Exercise style changes inside fractions, exponents and operators."""
    rng = random.Random(seed)
    sizes = ("inline", "display", "script", "sscript")
    terms = ("X_1^2", "sum_i x_i/2", "vec(1,2,3)", "frac(a,b)",
             "sqrt(x^2+1)", "a + (b + c)", "(a+b)^2", "integral_0^1 x dif x")
    labels = ("argmax", "arg min", "Var", "Pr", "min max", "cos", "MyOp")
    for i in range(count):
        if i % 2:
            label = rng.choice(labels)
            option = rng.choice(("limits: #true", "limits: #false"))
            body = rng.choice((f'op("{label}", {option})', f'op({option}, "{label}",)',
                               f'op("{label}")', 'Pr'))
            body += rng.choice(("_(i=1)^n x_i", "_i a_i", "(x)", "^2 (x)", "_1^2(x)"))
        else:
            body = rng.choice(terms)
        size = rng.choice(sizes)
        flag = rng.choice(("cramped: #true", "cramped: #false"))
        body = rng.choice((f"{size}({body})", f"{size}({flag}, {body})", f"{size}({body}, {flag},)"))
        body = rng.choice((body, f"x^({body})", f"sqrt({body})", f"abs({body})",
                           f"1 / {body}", f"x + {body} = y"))
        yield ("#set page(width: 400pt, height: 240pt, margin: 8pt)\n"
               f"#set text(size: {rng.randrange(8, 16)}pt)\n"
               + (f"A ${body}$ here." if i % 3 else f"$ {body} $"))


def assembly_cases(seed, count):
    """Check custom delimiters, assembled radicals and PDF ActualText."""
    rng = random.Random(seed)
    atoms = ("A", "a+b", "x_n", "y^2", "1", "3", "h", "f_i")
    delimiters = tuple("()[]{}⟦⟧⟨⟩⌈⌉⌊⌋|‖")
    for i in range(count):
        delim = delimiters[i % len(delimiters)]
        n = 3 if delim in "⌊⌋⌈⌉" else rng.choice((3, 4))
        row = ", ".join(rng.choice(atoms) for _ in range(n))
        expr = f'vec(delim: "{delim}", {row})'
        if i % 3 == 1:
            op = rng.choice(("floor", "ceil", "round", "abs", "norm", "sqrt", "root"))
            if op in ("floor", "ceil", "round"):
                row = ", ".join(row.split(", ")[:3])
            arg = f"vec({row})"
            expr = f"root(3, {arg})" if op == "root" else f"{op}({arg})"
        yield ("#set page(width: 320pt, height: 210pt, margin: 9pt)\n"
               f"#set text(size: {rng.randrange(8, 16)}pt)\n"
               + (f"$ {expr} $" if i % 7 else f"Test ${expr}$ here."))


def accent_cases(seed, count):
    """Exercise dotless bases, attachments and both fixed and assembled marks."""
    rng = random.Random(seed)
    accents = ("acute grave hat tilde macron dash breve dot dot.double dot.triple "
               "dot.quad circle acute.double caron arrow.l arrow arrow.l.r harpoon.lt harpoon").split()
    braces = [side + shape for side in ("over", "under")
              for shape in ("brace", "bracket", "paren", "shell")]
    bases = ['i', 'j', 'f', 'x+y', '1+2+3+4', 'A B C', 'i^2', 'x_(i=1)',
             'y_1^2', 'alpha', '5', 'bold(X)', 'x^2+y^2', 'sqrt(x+y)', '1/2',
             'sum', 'integral', 'a beta gamma', 'hat(x^2)', 'dot(x)', 'vec(1,2)',
             'mat(1,2;3,4)', 'sqrt(1/2)']
    for i in range(count):
        mark = rng.choice(accents + braces)
        args = [rng.choice(bases)]
        if mark in braces:
            if rng.random() < 0.75:
                args.append(rng.choice(['n+1', 'i=1', '1/2', 'n "items"', 'sqrt(x)']))
            suffix = ""
        else:
            if rng.random() < 0.25:
                args.append(mark)
                mark = "accent"
            if rng.random() < 0.4:
                args.append("dotless: #" + rng.choice(["true", "false"]))
            if rng.random() < 0.4:
                args.append(f"size: #{rng.choice([50, 100, 125, 150, 200, 250])}%")
            suffix = rng.choice(["", "", "_1", "^2", "_i^2"])
        expr = f'{mark}({", ".join(args)}){suffix}'
        if i % 5 == 0:
            expr = f"script({expr})"
        eq = f"A $a + {expr} y$ B." if i % 2 else f"$ x = {expr} + b $"
        yield ('#set page(width:380pt, height:184pt, margin:9pt)\n'
               f'#set text(size:{rng.randrange(8, 16)}pt)\n{eq}')


def stretch_cases(seed, count):
    """Exercise ordinary, fixed and assembled forms in the MATH table."""
    rng = random.Random(seed)
    signs = "=-→⇒↔⇔←≡↦↤↠⇐↞≣⇏↬↛⇝⇨↣⇛⇍↫↚⇜⇦↢⇚⇎↮↭↶↷⇉⇇⇆⇄⇶⇀⇁↼↽⇋⇌⤇⤆⬌⬄⬱"
    fences = [f"\\{c}" for c in "[](){}"]
    operators = [*signs, "->", "->>", "<->", "<=>", "arrow.r", "harpoons.ltrb", *fences]
    for i in range(count):
        op = signs[i] if i < len(signs) else rng.choice(operators)
        size = "3em" if i < len(signs) else rng.choice([
            None, None, "50%", "100%", "125%", "150%", "300%",
            "1.2em", "2em", "3em", "5em", "17pt", "5mm", "(125% + 1em)",
        ])
        args = [op] + ([f"size: #{size}"] if size else [])
        if i % 4 == 1:
            args.reverse()
        suffix = "" if op in fences else rng.choice([
            "", "", "^x", "_y", '^"define"', '_"surjective"', '^"label"_"alongword"',
            "^(i=1)", "_1^2", '^(i+1)_("label")',
        ])
        expr = f"stretch({', '.join(args)}){suffix}"
        if i % 7:
            expr = f"x {expr} y"
        if i % 6 == 0:
            expr = rng.choice(["script", "sscript"]) + f"({expr})"
        eq = "Top $" + expr + "$ bottom" if i % 2 else f"$ {expr} $"
        yield ("#set page(width: 410pt, height: auto, margin: 12pt)\n"
               f"#set text({rng.randrange(8, 17)}pt)\n{eq}")


def decoration_cases(seed, count):
    """Side scripts, limits, six-position attachments, primes, bars and colored strokes."""
    rng = random.Random(seed)
    atoms = ["x", "a", "Y", "F", "f", "A", "1", "beta", "pi", "sum", "product",
             "integral", "lim", "sin", "max", "Pr", 'op("Q", limits: #true)']
    bodies = ["x", "f", "Y", "Pi", "beta", "x_i", "f^2", "1+2+3", "sqrt(x+1)",
              "1/(1+x)", "(a+b)", "sum x", "overline(x)", "mat(1, 2; 3, 4)"]
    for i in range(count):
        mode = (i // 2) % 9
        if mode == 0:
            prime = "'" * rng.randint(1, 4)
            eq = rng.choice(atoms) + rng.choice([prime, prime + "_i", "^" + prime + "_0"])
        elif mode in (1, 2):
            op = "limits" if mode == 1 else "scripts"
            opt = rng.choice(["", ", inline: #true", ", inline: #false"]) if mode == 1 else ""
            eq = f"{op}({rng.choice(atoms)}{opt})" + rng.choice(["_i", "^x", "_0^1", "_(i=1)^n"])
        elif mode >= 7:
            args = [rng.choice(atoms[:-1] + ["x+y", "overline(f)", "script(x)", "limits(integral)"])]
            for corner in rng.sample(["t", "b", "tl", "tr", "bl", "br"], rng.randint(1, 6)):
                value = rng.choice(["y", "1", "a", "1/2", "x^2", "sqrt(x+1)", "i = 1", "alpha"])
                args.append(f"{corner}: {value}")
            rng.shuffle(args)
            eq = "attach(" + ", ".join(args) + ")"
        else:
            body = rng.choice(bodies)
            if mode in (3, 4):
                eq = ("overline" if mode == 3 else "underline") + f"({body})"
            else:
                args = [body, rng.choice(["cross: #true", "inverted: #true", "cross: #false"])]
                if rng.random() < 0.75:
                    args.append("angle: #" + rng.choice(["0deg", "90deg", "(a => a + 45deg)", "0.32rad"]))
                if rng.random() < 0.65:
                    args.append("length: #" + rng.choice(["6pt", "2em", "120%", "300%", "1cm"]))
                if mode == 6:
                    args.append("stroke: #" + rng.choice([
                        "red", "2pt", "(thickness: 0.8pt, paint: lime)",
                        '(paint: green, dash: "dash-dotted")', '(thickness: 0.1em, dash: "dotted")',
                        '(paint: red, thickness: 1.5pt, dash: "dashed")',
                    ]))
                rng.shuffle(args)
                eq = "cancel(" + ", ".join(args) + ")"
            eq += rng.choice(["", "", "", "_i", "^2", "_1^2"])
        eq = rng.choice(["", "", "a = ", "y + "]) + eq + rng.choice(["", " + 1", " = f", " y"])
        if i % 9 == 0:
            eq = f"script({eq})"
        source = f"Say ${eq}$ now." if i % 2 else f"$ {eq} $"
        yield ("#set page(width: 290pt, height: 165pt, margin: 8pt)\n"
               f"#set text(size: {rng.randrange(8, 16)}pt)\n{source}")


def paragraph_cases(seed, count):
    """Keep math frames intact while optimizing breaks through prose."""
    rng = random.Random(seed)
    formulas = [
        "x", "1/2", "x_i^2", "x^2 + y^2 = z^2", "omega + 3", "p - q - r = (x + y)",
        "frac(x + 1, y - 1) = a_b", "sqrt(2) = 1 + 2 + 3", "x_i + a_k = b + c",
        "pi = 3.14", "a^2 + b^2 = c^2 + 2 sqrt(u)", "x/z = sqrt(a/b) + 5",
        "mat(1,2;3,4)", "sum_(i=0)^n x_i", "alpha <= beta", "vec(a,b,c)",
        "A = B + C + D + E + F", "sin(x) + cos(y) = sqrt(2)", "integral_0^1 x dif x",
    ]
    words = ("the many small examples separate ordinary equations from prose "
             "especially sufficient office different first one approximately").split()
    words += ["hello,", "a sentence.", "yes!", "_value,_", "#text(14pt)[hello,]", "*two terms*"]

    def formula():
        return "$" + rng.choice(formulas) + "$" + rng.choice(["", "", ".", ","])

    def paragraph():
        items = [formula()]
        for _ in range(rng.randint(2, 18)):
            items.insert(rng.randint(0, len(items)), formula() if rng.random() < 0.2 else rng.choice(words))
        return " ".join(items)

    for i in range(count):
        yield (f"#set page(width: {rng.randint(83, 370)}pt, height: {rng.randint(90, 270)}pt, margin: 6pt)\n"
               f"#set text(size: {rng.randint(8, 15)}pt)\n"
               f"#set align({rng.choice(['left', 'left', 'center', 'right'])})\n"
               + ("#set text(hyphenate: true)\n" if i % 6 == 0 else "#set par(justify: true)\n")
               + "\n\n".join(paragraph() for _ in range(rng.randint(1, 3))))


def symbol_cases():
    """Exercise every accepted spelling and all three math style levels."""
    table = Path(__file__).with_name("math-symbols.txt").read_text(encoding="utf-8")
    for row in table.splitlines():
        if not row or row.startswith("#"):
            continue
        kind, scalar, _, *names = row.split()
        if ord(scalar) > 127:
            names.append(scalar)
        for name in names:
            yield f"A $x {name} y$ B."
        k = names[0]
        yield f"A $ x {k} y $ B."
        yield f"A $a_(x {k} y)$ B."
        yield f"A $a_(b^(x {k} y))$ B."
        if kind == "atom":
            yield f"A ${k}^2_j$ B."
            yield f"A $x_{k}^2$ B."
            yield f"A ${k}/y$ B."


def symbol_batches():
    items = list(symbol_cases())
    for start in range(0, len(items), 100):
        yield ("#set page(width: 176pt, height: 90pt, margin: 8pt)\n#set text(size: 12pt)\n"
               + "\n#pagebreak()\n".join(items[start:start+100]))


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--count", default=360, type=int)
    parser.add_argument("--seed", default=8736, type=int)
    parser.add_argument("--binary", default="./typrst", type=Path)
    parser.add_argument("--typst", default="typst")
    parser.add_argument("--pixels", action="store_true")
    modes = parser.add_mutually_exclusive_group()
    modes.add_argument("--advanced", action="store_true", help="exercise limits, radicals and nested fractions")
    modes.add_argument("--matrix", action="store_true", help="exercise matrices, vectors and cases")
    modes.add_argument("--styles", action="store_true", help="exercise math alphabets and nested styles")
    modes.add_argument("--sizes", action="store_true", help="exercise math sizes and operator limits")
    modes.add_argument("--assemblies", action="store_true", help="exercise tall delimiters and radicals")
    modes.add_argument("--decorations", action="store_true", help="exercise attachments, primes, limits, bars and cancellations")
    modes.add_argument("--accents", action="store_true", help="exercise horizontal accents and annotated braces")
    modes.add_argument("--stretch", action="store_true", help="exercise stretched relations, limits and delimiters")
    modes.add_argument("--paragraphs", action="store_true", help="exercise justified and hyphenated text with math")
    modes.add_argument("--symbols", action="store_true", help="test every alias in batches (ignores --count)")
    args = parser.parse_args()
    if args.count < 1:
        parser.error("--count must be positive")
    env = {k: v for k, v in os.environ.items() if not k.startswith(("TYPST_", "TYPRST_"))}
    env.update(SOURCE_DATE_EPOCH="1700000000", TYPST_IGNORE_SYSTEM_FONTS="true")
    n = bars_count = pages = 0
    worst = max_error = 0.0
    with tempfile.TemporaryDirectory() as tmp:
        source = Path(tmp) / "test.typ"
        generate = (advanced_cases if args.advanced else matrix_cases if args.matrix
                    else styled_cases if args.styles else size_cases if args.sizes
                    else assembly_cases if args.assemblies else decoration_cases if args.decorations
                    else accent_cases if args.accents
                    else stretch_cases if args.stretch
                    else paragraph_cases if args.paragraphs else cases)
        inputs = symbol_batches() if args.symbols else generate(args.seed, args.count)
        for i, body in enumerate(inputs):
            source.write_text(body, encoding="utf-8")
            commands = ([args.typst, "compile", source, "-", "-f", "pdf"],
                        [args.binary.resolve(), "build", source, "-o", "-", "--engine", "native"])
            docs = []
            try:
                for cmd in commands:
                    result = subprocess.run(cmd, capture_output=True, env=env, timeout=15)
                    if result.returncode:
                        raise ValueError(result.stderr.decode(errors="replace"))
                    docs.append(fitz.open(stream=result.stdout, filetype="pdf"))
                gc, bc, pos, error = differences(*docs, pixels=args.pixels)
                n += gc
                bars_count += bc
                pages += len(docs[0])
                worst = max(worst, pos)
                max_error = max(max_error, error)
            except ValueError as e:
                raise SystemExit(f"case {i} with seed {args.seed}\n{e}\n{body}") from e
            finally:
                for doc in docs:
                    doc.close()
    print(f"{i+1} documents, {pages} pages, {n} glyphs, {bars_count} bars, "
          f"max deviation {worst:.5f} pt" +
          (f", worst raster error {max_error:.4%}" if args.pixels else ""))


if __name__ == "__main__":
    main()
