# Native equations

> This page describes the small renderer, `--engine native`. The default engine
> compiles these documents like Typst 0.15.1 does. Where the page says that a
> document is delegated to Typst, the small renderer refuses it.

Surround inline math with dollar signs. Leave a space just inside each
delimiter for display math. The native renderer uses embedded New Computer
Modern Math subsets and has separate metrics for text, script and
scriptscript sizes. The [slope example](../fixtures/math.typ) combines
formulas, a list and colored display math.

```typst
#set math.equation(numbering: "(1)")

For the terms $a_i$ we can write
$ sum_(k=1)^n k = (n(n+1))/2 $ <series>

See @series. For a vector $vec(x, y)$, the length is $sqrt(x^2 + y^2)$.

$ integral_0^1 x dif x = 1/2 $
```

## Operators and structures

- The explicit constructor accepts a single formula body. For example,
  `#math.equation(block: true, $x/y$)` produces a display fraction.
  The native writer accepts an alternate description but its untagged PDF
  omits that description. For accessible output use `--engine typst`.
  Set `#show math.equation: set block(above: 8pt, below: 16pt)` to adjust
  the gaps around display equations independently of other blocks.
- Equation text rules can change size, fill and regular weight. For example,
  `#show math.equation: set text(weight: "regular")` selects regular New
  Computer Modern Math with its own glyphs, script offsets and rule widths.
  Accents and specialized alphabets in this weight still need Typst.
- With `TYPST_IGNORE_SYSTEM_FONTS=true`, embedded families enabled and
  no custom font paths, `#show math.equation: set text(font: "Pennstander Math")`
  warns about the missing family and keeps New Computer Modern Math
  for symbols. A missing family can send quoted text and operators such
  as `sin` to a second face. Those expressions go to Typst.
  Selecting New Computer Modern Math explicitly also works in this mode.
  Other installed families, font lists and ambiguous lookups require Typst.
- For the calligraphic capitals used before Typst 0.15, use
  `#show math.equation: set text(stylistic-set: 6)` before `$cal(R)$`.
  For local color, `$text(fill: #maroon, (a+b)/2)$` applies the fill to
  both the glyphs and the fraction bar. Nested fills take precedence.
- A named symbol can have explicit spacing. For example,
  `#let loves = math.class("relation", sym.suit.heart)` gives the heart in
  `$x loves y$` relation spacing.
- Subscripts and superscripts can occur alone or together. Parentheses
  group multi-token scripts. Selected large operators use limits in display
  style. Spacing depends on whether a glyph acts as a relation, binary
  operator, punctuation or ordinary atom. An adjacent factorial belongs
  to the script in `x_i!`. A space in `x_i !` puts it on the main baseline.
- Fixed spaces such as `#h(1em)`, `thin`, `med`, `thick`, `quad` and `wide`
  replace the automatic gap. Symbols such as `space` and `space.thin`
  retain their Unicode characters. A numbered or bulleted list item can contain a single
  unnumbered display equation. The marker keeps its column and the
  equation centers in the remaining width.
- Parentheses, brackets and braces can carry scripts on the whole group.
  Half-open intervals such as `[0, 1)` can mix square and round delimiters.
  Use `lr(]sum_(x=1)^n], size: #50%)` to scale a pair explicitly, or
  `#set math.lr(size: 1em)` for a fixed delimiter size. Semicolons in
  intervals such as `(0; 1/2]` are punctuation. Arrays in function calls
  require a function that accepts them, such as `mat`.
  For a taller group such as `(x/y)^2`, the script position depends on
  the height or depth of the enclosed expression and the delimiters.
- `chevron.l(x)` surrounds a value with angle brackets. A space before
  the parenthesis in `chevron.l (x)` leaves it as a literal opening angle.
  `|` and `||` respect spaces between operands. Use `mid(|)` for a
  relation-sized gap and a bar that grows with the enclosing group,
  as in `{ x mid(|) x/2 < 1 }`.
- An apostrophe adds a prime. Up to four adjacent primes can share
  one attachment. Use `scripts(sum)` for side scripts and `limits(A)`
  for attachments above and below the base. For display-only limits,
  use `limits(A, inline: #false)`.
- `attach` supports the six named positions `tl`, `tr`, `bl`, `br`,
  `t` and `b`. On ordinary symbols the top and bottom arguments move
  to the right when the corresponding corner is free. For example,
  `attach(x, t: 2)` has the same layout as `x^2`. To keep top and
  bottom centered, use a base such as `limits(x)`.
- Use `display`, `inline`, `script` or `sscript` to change math size and
  limit placement inside an expression. The optional boolean `cramped`
  controls vertical spacing. Quoted ASCII labels inside `op` can take a
  `limits` option to place attachments above and below in display math.
- Use `a/b` or `frac(a,b)` for fractions, `sqrt(x)` or `root(3,x)` for
  radicals. Supported delimiters include `abs`, `norm`, `floor` and `ceil`.
- `mat`, `vec`, `binom` and `cases` handle common mathematical arrays.
  Use a comma between cells and a semicolon between matrix rows. Selected
  delimiter, alignment and gap settings can be scoped to a content block.
  Tall expressions can use assembled parentheses, braces, brackets,
  floors, ceilings, vertical bars and radicals. PDF text extraction sees
  one character per delimiter even when it takes several glyphs to draw.
- `underline` and `overline` adjust the height of their operand.
  `cancel` paints a stroke without changing the expression's dimensions.
  It accepts `cross`, `inverted`, `length`, simple angles and angle offsets,
  and selected stroke colors, thicknesses and dash patterns.
- Accents include `hat`, `grave`, `acute`, `tilde`, `dot`, `dot.double`,
  `arrow`, `harpoon` and related symbols. Try `hat(i, dotless: #false)`,
  `accent(x, arrow.l)` or `arrow(a+b+c, size: #150%)`. For a note above
  or below a group, use `overbrace(x+y, 3)` or `underbracket(a+b, n)`.
  The native engine uses New Computer Modern's horizontal variants and
  connectors for long marks. A PDF reader sees a single character per
  assembly. The SVG preview uses the corresponding glyph outlines.
- Use `stretch(=)^"define"` or `stretch(->>, size: #150%)_"surjective"`
  to center a label on a relation. The native engine measures the wider
  label, applies the requested size and selects a fixed variant or an
  assembly. It supports 49 horizontal operators in the bundled font and
  escaped parentheses, brackets and braces such as `stretch(\[, size: #3em)`.
  Compound bases and other vertical constructions can require Typst.
- A backslash separates equation rows and `&` aligns them. An equation
  number belongs to the whole display. `number-align` controls placement.
  Use `number-align: left + horizon` to put a number to the left and
  center it vertically across multiple rows. For a single-row display,
  `#show math.equation.where(block: true): set align(left)` moves the
  equation to the left as well, leaving a half-em gap after its number.
  Horizontal block insets can be specified with `left`, `right` or `x`.
  The native engine delegates non-centered multi-row displays.
- Quoted math text can contain spaces. Supported alphabets include
  `bold`, `italic`, `serif`, `sans`, `frak`, `bb`, `cal` and `scr`. See
  [the symbol table](../scripts/math-symbols.txt) for available names.
  A name in the table can still be shadowed by a local binding.
- A matrix can take a rectangular array of signed integers as rows.
  The renderer checks the values before inserting them into a formula.
  It delegates ragged arrays, non-integers and oversized data sets.

```typst
#set math.mat(delim: "[", column-gap: 0.25em, align: right)
$ mat(1, 2; 3, 4) $
#let rows = ((1, -2, 3), (4, 5, 6))
#let matrix = math.mat(..rows)
$ A = matrix $
$ mat(..#range(1, 5).chunks(2)) $
$ cases(1 "if" x > 0, 2 "else, if" x < 0) $
$ sum_(k=0)^n k &= 1 + ... + n \ &= (n(n+1)) / 2 $
$ cal(A) + scr(B) + frak(z) + bb(N) = NN $
$ op("argmax", limits: #true)_(i=1)^n x_i $
$ script(X_1^2, cramped: #false) + sscript(a/b) $
$ a'''_b = a^'''_b $
$ underline(1 + 2 + ... + 5) = overline(x) $
$ cancel(x, angle: #(a => a + 45deg), stroke: #(paint: red, dash: "dashed")) $
```

## Inline equations in paragraphs

In justified prose, the line breaker considers the whole paragraph,
including possible breaks after binary and relation operators. Spaces in
the prose can stretch and shrink. A gap after an operator keeps its width
or disappears at a line break. A fraction, its bar and its scripts stay
together.

```typst
#set page(width: 185pt, height: auto, margin: 10pt)
#set par(justify: true)

The estimate $x^2 + y^2 = z^2 + 2 sqrt(u)$ follows immediately
from the relation $a/b = sqrt(x+1)$ in the preceding paragraph.
```

The same break positions are available with `#set text(hyphenate: true)`
in left-aligned prose. Lists, cells, custom fonts and complex combinations
of inline styles can still require Typst when paragraph optimization is on.

## Values and reuse

Native interpolation accepts numbers and selected text values. It evaluates
expressions before consulting the equation cache. The same formula inside
a loop can therefore produce different output in different iterations.

```typst
#let double(n) = 2*n
#for i in range(4) [
  Entry #i has $x_#i + #i = #double(i)$.

]
```

The renderer groups glyphs into PDF text runs where possible and draws
fraction and radical rules separately. Repeated equations reuse measured
geometry only when their source and applicable settings agree. A run of
cache misses reduces lookup frequency on documents with mostly unique
expressions. The cache is local to a compilation.

## Fallback and verification

Typst distinguishes content from numbers passed as function arguments.
For example, a numeric variable in `frac(#n, 3)` can be a type error.
The native engine leaves ambiguous typed arguments to Typst. Advanced
nested attachments, unsupported accents, formulas inside text requiring complex
line breaking, and oversized or very deeply nested equations can also
require the official engine.

Use the native-only checks to verify a change against Typst 0.15.1.
The generated suites measure glyph positions and sizes, rule geometry
and, with `--pixels`, raster differences relative to the ink on each page.

```sh
python3 scripts/test_math.py
python3 scripts/check_math.py --count 500 --pixels
python3 scripts/check_math.py --advanced --count 500 --pixels
python3 scripts/check_math.py --matrix --count 500 --pixels
python3 scripts/check_math.py --styles --count 500 --pixels
python3 scripts/check_math.py --sizes --count 500 --pixels
python3 scripts/check_math.py --assemblies --count 2350 --pixels
python3 scripts/check_math.py --decorations --count 1000 --pixels
python3 scripts/check_math.py --accents --count 1000 --pixels
python3 scripts/check_math.py --stretch --count 1000 --pixels
python3 scripts/check_math.py --paragraphs --count 500 --pixels
python3 scripts/check_math.py --symbols --pixels
python3 scripts/hillclimb.py --math --rounds 11
```
