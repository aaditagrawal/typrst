# Typst language support in Blood

> This page describes the small renderer, `--engine native`. The default engine
> compiles these documents like Typst 0.15.1 does. Where the page says that a
> document is delegated to Typst, the small renderer refuses it.

`./typrst build main.typ --timing` shows which engine wrote the PDF.
Automatic mode tries Blood first and sends the whole document to Typst on
unsupported input. Native layout is approximate. Use `--engine native` to
locate the first unsupported feature or `--engine typst` for exact output.
The reference version is Typst 0.15.1.

## Unicode names and escapes

Code identifiers follow Unicode 16.0 XID start and continuation properties.
An underscore can start a name, and an ASCII hyphen can continue it.
Names are case-sensitive and retain their original Unicode spelling.
Use spaces for subtraction in code, as in `π - 2`. The expression `π-2`
refers to one name. Using a name in code does not require a font for it.

In markup, `\u{03C0}` emits π. A complete escape must encode one scalar in
hexadecimal. The same font and layout restrictions apply as for literal
text. Escaped control characters and ordinary spaces use Typst. Code
strings have their own escape handling, and raw text remains literal.

Normal builds use the checked-in identifier data offline. To verify it,
use the unpacked `unicode-ident` 1.0.16 crate pinned by Typst 0.15.1.
The generator reads its Unicode property test data. Remove `--check` to
regenerate the table and [Unicode notice](../blood/NOTICE.unicode).

```sh
python3 scripts/generate_identifiers.py /path/to/unicode-ident-1.0.16 --check
```

## Expressions and functions

Use parentheses after `#` for a full expression, as in `#(1 + 2 * 3)`.
In markup, `#n + 1` displays the value of `n` followed by the literal text ` + 1`.
Inside parentheses or a code block, a field or method call can start on a new line.
Inside a group or an argument list an expression can also continue after
a binary operator, including in table alignment callbacks.

```typst
#let scores = (3, 1, 4)
#let (_, middle, _) = scores
#let squares = scores.map(n => n * n)
The middle score is #middle and the maximum is #calc.max(..scores).
The sum of squares is #squares.sum().
```

Functions capture names at definition time. Parameters with defaults are
named. A block passed to a function resolves names in the caller's scope.
Functions can return closures, as in `#let shift(n) = x => x + n` followed by
`#shift(4)(2)`. A callback in a parenthesized argument list can continue
after `=>` on the next line. In a code block, `else` may start a new line.
Named functions may call themselves within the nesting and allocation
limits. Recursive calls that could shadow a previous binding or built-in
function use Typst.

```typst
#let label(name, tint: blue) = [#text(fill: tint)[#name]]
#for phase in ("Launch", "Orbit", "Descent") [+ #label(phase)]
```

Use `.with` to bind arguments to a user-defined function. Positional
arguments come before the ones supplied later. A later value overrides
a named parameter, and content arguments keep the scope of the `.with`
call. A repeated key captured by `..opts` delegates to Typst.
Arrays can map a preset such as `block.with(width: 100%)` over content
and join the resulting blocks.

```typst
#let add(a, b) = a + b
#let inc = add.with(1)
#range(4).map(inc).sum()
#let label(body, tint: blue) = text(tint, body)
#let note = label.with(tint: red)
#note[Update]
```

A function can collect remaining arguments in `..opts`. Put a positional
parameter after it to reserve the final argument, or use `..` by itself
to discard extras. Spread the collected arguments into another call.

```typst
#let paint(..opts, body) = text(..opts, body)
#paint(fill: red, size: 12pt)[Important]
#let authors(..names) = names.pos().join(", ", last: " and ")
#authors("Ada", "Ben", "Cal")
```

- `let`, `for` and single-parameter callbacks accept flat array or dictionary
  patterns. `_` discards an item. `..rest` collects unused entries. Calls and
  collection literals can spread an array or dictionary with `..`.
  Multiply an array by a nonnegative integer to repeat its elements.
  For example, `5 * (1fr,)` creates five equally sized table columns.
  Repetition accepts at most 65,536 copies and 65,536 total elements.
- `if`, `else if` and `else` accept content or simple code blocks. A code block
  can bind local names with `let` and return one final expression. Within
  such a block, `=`, `+=`, `-=`, `*=` and `/=` can update those locals.
  Flat patterns can swap values with `(a, b) = (b, a)`. A file-level
  assignment uses parentheses, as in `#(count += 1)`.
- Functions can end in `return` after declarations, assignments or assertions.
  A chain of guards can return early, as in
  `#let sign(x) = { if x < 0 { return -1 }; if x > 0 { return 1 }; 0 }`.
  Each arm may declare its own locals, and guards may follow a call
  that returned `none`, such as `assert`. The remaining body can contain
  declarations and several expressions,
  as in `#let row(hide, details) = { if hide { return }; [Item: ]; details }`.
  A declaration after a content expression affects only the rest of its
  block. For example, `#let pair(x) = { [#x]; let x = 2; [#x] }` displays
  the caller's value followed by `2`. The compiler parses all branches
  and evaluates the selected one.
  A nested `if` or `for` statement can also return from the function.
  The returned value retains preceding changes to local variables,
  even when it is a closure or content from an inner loop.
  Each iteration keeps its own bindings. For example,
  `#let find(xs, key) = { for (i, x) in xs.enumerate() { if x == key { return i } }; -1 }`
  returns the index of the first match or -1. Returns in `while`
  loops, after accumulated output or inside larger expressions use Typst.
- `for` iterates over arrays, ranges, strings and dictionary key/value
  pairs. Use `.enumerate(start: 1)` for indexed pairs. As an expression,
  `for` joins the results in order. Array results concatenate one level,
  text and content combine, and `none` contributes nothing.
  A body that begins with content can emit several expressions, as in
  `#for i in range(3) { [Row #i: ]; lorem(5); parbreak() }`. Direct output
  uses one iteration frame. Stored results capture the variables of each
  iteration so they can be displayed more than once.
- Operators include `+`, `-`, `*`, `/`, comparisons, `in`, `not in`, `not`,
  and short-circuit `and` and `or`. Compare simple literal content with `[]`
  to test for an empty argument. Skipped branches still need valid syntax.

`#eval("1 + 2")` and `#eval("qty * price", scope: (qty: 5, price: 1.5))`
use a separate arithmetic parser. It accepts numeric literals with units,
numeric variables supplied in `scope`, parentheses, unary signs, and
`+`, `-`, `*` and `/`. Numeric arrays can nest and contain expressions.
For instance, `#eval("(1, 2 + 3, 4)").sum()` returns 10. The parser
cannot call functions, access surrounding bindings or read files.

`mode: "markup"` accepts a plain phrase, optionally wrapped in `*` or
`_`, a plain heading or a sequence of simple bullet items. The phrase
starts with an ASCII letter or digit and may include common punctuation,
Latin-1 accents and escaped `\$` or `\@`. The exact token `#sym.at` between
two spaces produces a literal `@` without consulting the caller’s names.
A bullet can have a short emphasized label.

`mode: "math"` accepts numbers, single Latin letters, sub- and superscripts,
and `+`, `-`, `/` and `=`.
A fraction can also use two explicit inline equation operands.

```typst
#eval("*Markup!*", mode: "markup")
#eval("- *Focus*: transport / transit\n- Safety & reliability", mode: "markup")
#eval("1_2^3", mode: "math")
#eval("num/den", mode: "math", scope: (num: $a+b$, den: $x+y$))
```

Other syntax, including code escapes in these two modes, delegates to
Typst. Limits are 4,096 input bytes, 64 variables, 32 arithmetic nesting
levels and 512 bytes per literal equation.

## Values and common calls

| Type or module | Native operations |
| --- | --- |
| Numbers | Decimal, hexadecimal, octal and binary integers, floats and scientific notation. Integer arguments distinguish `3` from `3.0`. Methods include `signum` and integer `bit-not`, `bit-and`, `bit-or`, `bit-xor`, `bit-lshift` and `bit-rshift`. |
| Fixed-point decimals | `decimal` on integer or string inputs, arithmetic with integers or other decimals, comparisons, `int`, `str` and `repr`. Use `calc.round`, `abs`, `floor`, `ceil`, `trunc`, `fract`, `clamp`, `min`, `max` or remainders. |
| [Angles and calculations](calculations.md) | `deg` and `rad`, `.deg()` and `.rad()`, trigonometric and hyperbolic functions and their inverses, and `calc.erf`. |
| Lengths and ratios | `pt`, `mm`, `cm`, `in`, `em` and `%`. Read `.abs` and `.em` on a length or `.length` and `.ratio` on a relative length. Convert absolute lengths with `.pt()`, `.mm()`, `.cm()` and `.inches()`. |
| Alignments | Combine horizontal and vertical alignments in either order. Use `.x`, `.y`, `axis()` and `inv()`. For example, `#(bottom + left).inv()` yields `right + top`. |
| Directions | `ltr`, `rtl`, `ttb`, `btt` and their `direction` fields support `axis()`, `inv()`, `sign()`, `start()` and `end()`. Use `direction.from(left)` or `direction.to(top)` with a physical side. |
| Symbols | [Common `sym` names](../blood/language_symbols.blood) including arrows, dashes, Greek letters and arithmetic signs. `sym.dash.em` has type `symbol`. `str(sym.dash.em)` and `"May " + sym.dash.em + " June"` produce strings. Unlisted modifiers and missing glyphs delegate. |
| Strings | `str` on numbers, text, symbols or UTF-8 bytes, ASCII `upper` and `lower`, concatenation, repetition, `len`, `at`, `first`, `last`, `slice`, `rev`, `clusters`, `codepoints`, `str.from-unicode` and `str.to-unicode`. |
| Literal patterns | `contains`, `starts-with`, `ends-with`, `find`, `position`, `match`, `matches`, `trim`, `split`, `replace` with a string or a callback. For `regex` patterns, see below. |
| Bytes | `bytes` accepts text, bytes or an array of integers from 0 through 255. Use `len`, `at`, `slice` or `array` to inspect data. `int` and `float` support `to-bytes` and `from-bytes` with either byte order. |
| Arrays | `range` accepts signed `step` and boolean `inclusive`. Read with `len`, `at`, `first`, `last`, `contains` and `slice`. Use `rev`, `enumerate` and the methods below for transformations. |
| Arguments | `arguments(...)`, named fields, `len`, `pos`, `named`, `at` by name or position, `map` and `filter`. Spread into calls with `..`. Overlapping named arguments delegate. |
| Dictionaries | Named or quoted keys, field access, `at` with optional `default`, `len`, `keys`, `values` and `pairs`. `map` and `filter` pass each value to the callback and preserve keys. Write `(:)` for an empty dictionary. |
| `calc` | `min`, `max`, `abs`, `sqrt`, `exp`, `ln`, `log`, `pow`, `root`, `norm`, `floor`, `ceil`, `trunc`, `fract`, `round`, `clamp`, `rem`, `div-euclid`, `rem-euclid` and `quo`. Constants include `pi`, `tau` and `e`. Bounded integer operations include `even`, `odd`, `fact`, `perm`, `binom`, `gcd` and `lcm`. |
| Content and colors | `text`, `strong`, `emph`, `align` and the built-in color names. Opaque RGB accepts `rgb("#abc")`, `rgb("239dad")` or `rgb(35, 157, 173)`. RGB and `luma` channels accept integer levels (0–255) or percentages. |

Paint also supports `oklab`, `oklch`, `color.hsl`, `color.hsv` and `color.linear-rgb`.
Use `components(alpha: false)`, `space()` and `to-hex()` to inspect a color.
`lighten` and `darken` keep single-precision components until export.
`negate()` finds a perceptual complement in Oklab. Use `negate(space: rgb)`
for an RGB channel complement. HSL or HSV values support
`saturate` and `desaturate`. CMYK supports component and space queries,
`to-hex()`, explicit RGB conversion, `lighten`, `darken` and
`negate(space: cmyk)`. The `cmyk` constructor accepts four percentages,
an RGB color or a luma value. Use `color.mix(..., space: cmyk)` to mix
process channels. See [CMYK shapes](shapes.md#process-colors). Shape fills
accept an optional alpha channel, `transparentize` and `opacify`. See
[shapes](shapes.md) for examples.

```typst
#let accent = color.hsl(30deg, 50%, 60%)
#text(accent.darken(20%))[Accent] #accent.to-hex()
```

`color.mix` averages positive weights in Oklab unless you specify
`space: rgb`. The 15 preset `color.map` arrays are generated from Typst
0.15.1 by `scripts/generate_color_maps.py`. Nonlinear conversions
delegate if a rounded channel is ambiguous or the document needs
unrounded component values. Negative weights, profile-dependent
conversions and unsupported color spaces also delegate.

```typst
#let accent = color.mix((red, 70%), (blue, 30%))
#text(accent)[Accent]
#for paint in color.map.viridis { square(fill: paint) }
```

In simple flowing text, `#"line one\n  line two"` keeps the line break and
the two leading spaces. Empty lines, tabs and multiline strings in lists,
headings, table cells or justified text delegate to Typst.
In a justified paragraph using bundled Libertinus, a literal string
such as `#("Analyst  /  Engineer")` keeps both spaces in each gap.
Each space stretches independently. If the line wraps there, the
entire gap drops out. Leading or trailing literal spaces need a
supported single-line layout or a supported content separator.

String positions count UTF-8 bytes. For example, `#"éa".position("a")`
returns `2`. A string's `at` returns one grapheme starting at that byte.
`#"Day by Day".matches("Day").map(m => m.start)` returns `(0, 7)`.
Literal replacement accepts `count:` and a callback with the match's
`start`, `end`, `text` and empty `captures`. The native engine limits
`matches` to 16,384 records and replacement strings to 1 MiB. It delegates
version-sensitive graphemes, including joiners and Indic linkers, and
empty strings with nested or complex text styling.

Use `#"a,b;c".split(regex("[,;]"))` to split on commas and semicolons.
String searches, `in`, `split` and `replace` also accept a sequence of ASCII
literals, classes like `[A-Za-z]` or `[^0-9]`, `\d`, `\w` and `\s`. The pattern
may use `^` and `$` as anchors and a final `+` for greedy repetition.
For example, `#"ab42".find(regex("\\d+"))` returns `"42"`.

Patterns have a 256-byte, 32-atom limit. Native matching accepts ASCII
subjects up to 1 MiB with a scan budget of 4,194,304 character checks.
Splitting has the same 65,534-byte input limit as literal splitting.
Unicode, groups, empty matches and other regex syntax use Typst.

Convert numbers, booleans or numeric strings with `int` or `float`. Use `base:`
from 2 through 36 to parse an integer string or format an integer. For
example, `#int("ff", base: 16)` gives `255`, and `#str(255, base: 16)` gives
`ff`. Ratios convert to fractions, so `#float(40%)` gives `0.4`.
`#calc.round(calc.pi, digits: 3)` rounds to `3.142`.

Integer literals, text and byte conversion, bit operations and comparisons
preserve all 64 signed bits. For example, `#str(int.min, base: 16)` yields
`−8000000000000000`. An integer above 10¹² in magnitude can participate in
checked integer addition, subtraction or multiplication. Overflow and
conversions of such values to lengths, indices or floats use Typst.
Use `float.is-nan(float.nan)` and `float.is-infinite(-float.inf)` to classify
the special floats. The native engine supports their `signum` and display,
and delegates arithmetic with these values.

Use `decimal("0.10")` for exact prices. The following prints `0.30` and
checks the total. Failed assertions, including `assert.ne` and
`assert.eq`, delegate for Typst's source diagnostics.

```typst
#let total = ("0.10", "0.20").map(decimal).sum()
#assert.eq(total, decimal("0.30"))
#total
```

Native decimals allow an 18-digit coefficient, up to 18 fractional
places and magnitude up to 10¹². Aligned operands and intermediate results
must fit too. The compiler delegates float conversions, scientific decimal
strings, signed zero and division that requires additional places. For
example, `decimal("2.50") / 2` gives `1.25` natively, while `decimal(1) / 3` delegates.

`datetime` accepts a complete date (years 0000 through 9999), a complete
time through seconds, or both. Use `display()` for ISO-style output, or
supply year, month, day, weekday, ordinal, hour, minute, second and period
fields. Common modifiers include `repr:short`, `repr:long`, `repr:last_two`,
`repr:12` and `padding:none` on the corresponding fields. A format can spell
out defaults such as `[year repr:full]`, `[month repr:numerical]`,
`[hour repr:24]` and `[day padding:zero]`.

```typst
#let date = datetime(year: 2024, month: 3, day: 1)
#let earlier = date - duration(days: 1)
#earlier.display("[month repr:long] [day padding:none], [year]")
```

`duration` accepts integer seconds, minutes, hours, days and weeks.
The compiler delegates fractional seconds, totals beyond a trillion
seconds and unsupported display modifiers. `datetime.today()` requires a
fixed UTC `SOURCE_DATE_EPOCH` for native compilation. The optional `offset`
can be integer hours or a duration smaller than 24 hours in magnitude.

`#set page(margin: 10%)` uses page width for the left and right margins
and page height for the top and bottom. A margin can mix units such as
`5% + 2mm`. Horizontal and vertical spacers use the available content area.
[Table and grid](tables.md) columns accept percentages, `auto` and positive `fr` values.
[Rectangles, boxes and text decorations](shapes.md) support fills and uniform strokes.
The compiler delegates when a percentage has no known basis. Font size and
page dimensions require lengths. See [page settings and numbering](pages.md)
for page rules, repeated headers and footers.

`stroke` accepts a length, an opaque color, a length plus a color, another
stroke, or the supported [line stroke fields](shapes.md). For example,
`#stroke(3pt).thickness` gives `3pt` and `#stroke(red).thickness` gives
`auto`. Unspecified fields inherit at layout time, so
`#set line(stroke: 3pt + red)` followed by
`#line(stroke: stroke(cap: "round"))` draws a red line with round ends.
Reading a normalized dash pattern and using unsupported stroke paints
delegate to Typst.

Values also include `true`, `false`, `none` and `auto`. Run `./typrst supported`
for layout features. Calls support a subset of Typst's arguments.

## Working with data

To build a table from records, map each record to a pair of cells, flatten
the rows and spread the result into `table`.

```typst
#let rows = ((n: "A", v: 4), (n: "B", v: 5))
#table(
  columns: 2,
  ..rows.map(((n, v)) => ([Name #n], [#v])).flatten(),
)
```

- `map`, `filter`, `find`, `position`, `any` and `all` accept a callback.
  `find` and `position` return `none` if nothing matches. A function can leave
  one positional argument open, as in `#range(20).map(multiply.with(3))`
  for `#let multiply(k, x) = k * x`. Each call gets private parameter values,
  including any defaults changed in the callback.
- `zip` stops at the shortest array unless `exact: true` requires equal
  lengths. `chunks`, `windows`, `split` and `intersperse` group or separate items.
  `flatten` removes nested arrays recursively. `to-dict` takes string-keyed
  pairs and keeps the last value for a repeated key.
- `sorted` and `dedup` accept `key:` callbacks over comparable scalar and
  tuple keys. Sorting is stable. Deduplication keeps the first row for each
  key. A direct comparison of the two arguments can set the order in
  `sorted`. For example, `#("a", "long", "word").sorted(key: str.len, by:
  (l, r) => l >= r)` puts longer strings first. Inclusive comparisons preserve
  ties. Strict `<` and `>` comparisons reverse ties. Other callbacks for `by:`
  use Typst.
- `sum`, `product`, `fold` and `reduce` combine items. `join` accepts text and
  content separators, `last` and `default`. Joining arrays without a separator
  concatenates one level. For example, `#range(3).map(i => [*#i*]).join[, ]`
  produces **0**, **1**, **2**.
- `repr` and direct collection display support common scalar values, nested
  arrays and dictionaries. Direct display uses Typst's code colors and shows
  the first 40 entries of a long collection. Unsupported Unicode escapes
  and values requiring a custom representation use Typst.
- `repr` also accepts named functions, anonymous functions and literal content
  consisting of a single word, optionally enclosed in `*` or `_`. For example,
  `#repr([*Hi*])` yields `strong(body: [Hi])`. A string compares unequal to
  a content block, even if both are empty.
- Use `#str(<intro>)` to get the name of an ASCII label or compare two labels
  with `#(label("intro") == <intro>)`. Inspecting the label as a value does
  not attach it to a document element.

Large transformations can hit the memory budget. The native engine limits
windows and zipped output to 65,536 total items, including repeated items.

`+` and `+=` concatenate arrays, bytes, strings and content. They merge
dictionaries in insertion order, replacing duplicate keys with values
from the right. Successive expressions in a code block can join the same
types, separated by a newline or semicolon. `none` has no effect. A pair
of numbers still needs an explicit arithmetic operator.

```typst
#let options = (title: "Draft", size: 11pt)
#let final = options + (title: "Report",)
#{ [*#final.title*]; [ in #final.size] }
```

Native joins allow 65,536 array or content entries, 4,096 dictionary
entries across both operands, or 1 MiB of bytes or text.

### Updating collections

Arrays and dictionaries declared in the current file or code block can
change in place. Use `push` and `pop` on arrays, and `insert` or `remove` on
either type. A call to `pop` or `remove` returns the removed value. Display
it directly or bind it with `let`. An array index can be negative. Writing a
dictionary field may add a key, but updating `at` or using `+=` requires
an existing entry.

```typst
#let costs = ()
#for n in range(4) { costs.push(n * n) }
#(costs.at(-1) += 1)
#let report = (count: costs.len(),)
#(report.total = costs.sum())
#report.count entries cost #report.total.
```

Nested `if` and `for` blocks may declare local variables and update earlier
bindings. Names introduced inside a branch or iteration disappear when
it ends. A loop iterates over a snapshot of its input. Previously defined functions and content retain the
values they captured. A function can update its own parameters in its
outer code block. For example, `#let append(xs) = { xs.push(7); xs }`
returns a new array and leaves the caller's array unchanged. Writes to
captured names, nested field updates, complex index expressions and
arrays or dictionaries growing past 65,536 entries delegate to Typst.

A content block can update names declared inside it, including through
`#if` and `#for`. Each item pushed as content keeps the values of its own
iteration. Each use of the enclosing block starts with fresh locals.

```typst
#let rows = [
  #let items = ()
  #if true { for n in range(3) { items.push([Row #n]) } }
  #items.join([, ])
]
#rows
```

In a `for` loop that only updates locals, `continue` and `break` can
end a nested conditional branch. Writes made before the branch remain
visible. Each control statement affects the nearest loop.

```typst
#let total = 0
#for x in range(20) {
  if x == 3 { continue }
  total += x
  if total > 30 { break }
}
#total
```

A `while` loop at file scope or in a function may update variables,
introduce local declarations and yield a single expression. Each iteration
drops its temporary bindings before checking the condition again.
A write-only `while` can also run inside a `for` loop.
Both `for` and `while` accept a
single `break` or `continue` before that expression, optionally guarded by
`if`. The compiler checks skipped branches for syntax errors and delegates
`while` loops that exceed 10,000 iterations.

```typst
#let n = 2
#while n < 10 {
  n = (n * 2) - 1
  if n > 10 { break }
  (n,)
}
```

A single `xs.push(item)` or `xs += (item,)` in a `for` loop can reuse
the `map` evaluator when `xs` starts empty and `item` is independent of
the growing array. In both cases only one element is added per iteration.
On one CPU, 17 paired trials of two Blood 0.0.20 `--release --opt 1` builds measured
5.28 ms versus 0.63 ms median process CPU per compilation for the example
below, with allocations falling from 5,022 to 16. Each trial compiled the
same input 17 times. With `+=` in place of `push`, 15 paired trials of
40 renders each measured 5.56 ms before and 0.60 ms after the same
optimization, with 5,024 versus 16 allocations. Each pair used one CPU
and the same release flags. Both examples produced identical PDFs across
builds. When the appended item depended on `xs.len()`, the evaluator kept
the original loop and allocation count.

```sh
work=$(mktemp -d)
printf %s '#{let xs=();for i in range(5000){xs.push(i*i)};xs.sum()}' > "$work/push.typ"
./typrst bench "$work/push.typ" -n 17 --json
printf %s '#{let xs=();for i in range(5000){xs+=(i*i,)};xs.sum()}' > "$work/append.typ"
./typrst bench "$work/append.typ" -n 40 --json
```

### Callback timing

For a callback with a single arithmetic operation, the compiler looks up
the operands once and updates the input values on each iteration. A local
benchmark on one CPU core measured these median times for a 4,000-item
range. Each result used 11 paired trials of two Blood 0.0.20 release
builds, seven compilations per trial. The two builds produced identical
PDFs for each expression.

| Expression | Parsing the callback on every item | Reusing the operands |
| --- | ---: | ---: |
| `#range(4000).map(x=>x*x).sum()` | 1.132 ms | 0.326 ms |
| `#range(4000).fold(0,(acc,x)=>acc+x)` | 1.708 ms | 0.171 ms |

To time these expressions in the current build, run the following commands.

```sh
work=$(mktemp -d)
printf %s '#range(4000).map(x=>x*x).sum()' > "$work/map.typ"
printf %s '#range(4000).fold(0,(acc,x)=>acc+x)' > "$work/fold.typ"
./typrst bench "$work/map.typ" -n 7 --json
./typrst bench "$work/fold.typ" -n 7 --json
```

Simple closures calling a built-in function reuse an argument list across
the array. In a separate 17-trial run of two `--release --opt 1` builds
pinned to one CPU, the expression below dropped from 5,017 allocations to
18. Median process CPU time per compilation fell from 5.34 ms to 0.97 ms.
Each trial divided the process's user and system time by 13 compilations,
including its share of startup. Direct calls such as `.map(calc.sin)`
already used this approach.

```sh
printf %s '#range(5000).map(i=>calc.round(i/3,digits:2)).sum()' > "$work/round.typ"
./typrst bench "$work/round.typ" -n 13 --json
```

## Reading simple content

Use `has("text")` and `has("children")` before accessing those fields.
A sequence of plain ASCII text, spaces and escaped `\@` characters can
supply the text of a phone or email link. For example,

```typst
#let plain(it) = {
  if it.has("text") { it.text }
  else if it.has("children") { it.children.map(plain).join() }
  else if it == [ ] { " " }
}
#plain([admin\@example.org])
```

These fields accept up to 4,096 nodes. Markup that needs the full Typst
syntax tree delegates. `upper` and `lower` accept simple ASCII words in
a content block and preserve its `content` type. A simple emphasized
phrase also works, as in `#upper[*field notes*]`.

For a literal heading, `depth` counts the `=` markers. A single heading,
strong span or emphasis span with plain words exposes `body`. Use
`fields()` to get the fields present on the element before layout.

```typst
#let h = [== Part 2]
#h.depth #h.body.text #h.fields()
```

Constructed rectangles, squares, ellipses and circles expose simple fields
in declaration order. Dimension values are relative lengths. A square’s
`size` and a circle’s `radius` supply both dimensions. Reading fields
doesn’t insert the shape on the page or apply defaults from set rules.

```typst
#let badge = circle(radius: 3pt)[A]
#badge.fields() // (width: 0% + 6pt, height: 0% + 6pt, body: [A])
#badge.width.length
#badge.at("inset", default: 0pt)
```

Use `has` or `at` with a default to handle absent fields. Structured
strokes, compound insets and nonliteral body fields can require Typst.

A template can apply `upper` or `lower` to dynamic ASCII content.
Characters change after contextual reads and before line wrapping.
In this example the outer context reads German and the inner one reads
French, so the two lines are `DE` and `FR`.

```typst
#let template(body) = {
  set text(lang: "fr")
  upper(body)
}
#set text(lang: "de")
#context [
  #show: template
  #text.lang \
  #context text.lang
]
```

Use Typst for Unicode casing, nested layout elements in a case
transformation or field inspection on structured heading bodies.

## Plain blocks

At the start of a section, `#set block(height: 20pt, width: 100%)` can
size a series of explicit blocks, such as `#block(fill: red.mix(blue))`.
Either dimension can be omitted or overridden per block. Keep the bodies
empty or use plain text. A heading, table or other implicit block after
this rule delegates the document because its layout may inherit the size.

A template can emit a block on each iteration of a `for` loop and then
update a local binding. The binding lives in the surrounding template.
Each block uses its value at that iteration.

```typst
#let group(items) = {
  block[Header]
  let n = 0
  for label in items {
    if n != 0 { v(0.6em) }
    block(width: 100%)[#let k = n + 1; #k. #label]
    n += 1
  }
  block[Count #n]
}
#group(("First", "Second", "Third"))
```

A left-aligned, unpainted `block` that starts with a heading in markup
or a set rule in code can use the page's text flow. A full-width block
can also start with a local `#let`, `#if` or `#set` and use the page's
horizontal alignment. This keeps the width and positions of nested
grids, rules and links. A local text or paragraph setting ends with the
block. Use `breakable: false` to keep its lines together or `sticky: true`
on a short section label to keep it with the next item.

```typst
#block(above: 0pt, below: 1.1em, breakable: false, {
  set par(spacing: 0pt)
  text(size: 18pt, weight: "bold")[Field notes]
  v(3pt)
  text(10pt)[Spring survey]
})
```

The shared flow supports groups of up to 256 lines. For a list, the
compiler measures each body before reserving its marker column. If a
wider later item would require reflowing a previous row, it delegates
the document to Typst. A tight list after `\` or `#linebreak()` uses
the gap from the preceding paragraph just like one after a word.
A single-line heading can include a trailing horizontal rule. The
compiler delegates the document if the heading and rule might split
across pages. Page breaks, footnotes or placements within a group and
separators that may cover earlier text also use Typst. Sized and painted blocks have separate
[shape layout limits](shapes.md).

### Dividers and manual breaks

`#divider()` draws a full-width line with `2em` of space above and
below. Use `#show divider: set line` for the length and a simple stroke,
`set block` for the vertical spacing, and `set align` for the horizontal
position. A fixed `block[…]` replacement captures its variables where
the rule is defined.

```typst
#show divider: set align(center)
#show divider: set line(length: 50%, stroke: 1pt + blue)
Act one
#divider()
Act two
```

`#linebreak(justify: true)` stretches a fitting line of uniform-size
bundled serif text. Mixed sizes, no-break spaces, nested shapes and lines
requiring another wrap delegate to Typst. A manual break can also be
stored, as in `#let end = linebreak()` followed by `First #end Second`.

## Show rules

A selectorless `#show` passes the rest of the current markup block to a
function. The function captures names where it was defined. The body keeps
the caller's names and file paths. With several wrappers, the page
size comes from the final composition. A discarded body is still
evaluated to catch syntax and argument errors.

```typst
#let template(body, tint: navy) = [
  #set page(margin: 10%)
  #show heading: set text(tint, 16pt)
  #show heading.where(level: 2): set align(center)
  #body
]
#show: template.with(tint: blue)
= Mission
== Launch
Ready.
```

An imported template can use a code block to set document-wide styles,
apply selectors and emit content. In `theme.typ`, for example, define

```typst
#let chapter(body, ink: navy) = {
  set page(margin: 20pt)
  set text(ink, 12pt)
  show heading: set text(red)
  body
}
```

A caller can write

```typst
#import "theme.typ"
#show: theme.chapter.with(ink: blue)
= Notes
Text
```

Code blocks can emit several pieces of content separated by semicolons or
newlines. They insert no extra spaces. Local variables declared after a
style rule can be updated directly or inside `if` and `for` blocks. A conditional rule such as
`set text(red) if critical` only affects the enclosing block. Page and
paragraph rules normally apply at the start of the document or a new page.
A nested code block can scope paragraph settings at a paragraph boundary.
The compiler delegates nested selectorless transforms in code and mixed non-content
results.

Templates can test `type(x) == str` or `type(x) == content`. Stored text,
images, rectangles, boxes, grids and tables retain their defining names
and file paths. Invalid discarded values still trigger fallback.

Use a label selector to color or align a title or a named state query.
A label can select several such elements. A fill can also color a
plain heading or emphasized phrase. Either `<banner>` or
`label("banner")` can name the selector. Mixed heading styles and
references that need a destination for the styled label delegate.

```typst
#let name = state("name", [Field notes])
#show <banner>: set align(center)
#show <banner>: set text(blue)
#title[#context name.get()]<banner>
```

A literal selector can transform one plain paragraph at the end of a
markup block, including the plain body passed to a template. A soft
newline between words counts as one space. For example,

```typst
#show "Project": smallcaps
#show "badly": "great"

Project is progressing badly.
```

A single `#show regex("\\d+"): set text(red)` can color numbers in a plain
paragraph. Native regex selectors accept the same text styles as literal
selectors, including `strong` and `emph`. Replacement functions and matches
with spaces at either edge use Typst.

Up to eight independent rules can target ASCII words or phrases. Use a
literal replacement, `smallcaps`, `strong`, `emph` or a text rule for fill,
weight or style. A single callback can return inline content, as in
`#show "once?": it => [#it #it]`. Overlapping matches, surrounding markup,
paragraph breaks and callback bodies with leading or trailing spaces
delegate to Typst.

Use `#show: template` for default arguments or an inline function such as
`#show: body => [#text(blue)[#body]]`. Heading selectors can apply `set text`
or `set align` to all headings or one positive level. Headings and titles
also support `set block` with `sticky` and nonnegative `spacing`, `above`
or `below` lengths and percentages. Explicit sides override `spacing`.
A heading callback may preserve the matched heading and append an empty
paragraph, for example `#show heading: it => { it; par([]) }`. This can
enable first-line indentation on the next paragraph. The compiler delegates
tight lists immediately after that paragraph and automatic page breaks
through the group. A raw selector can set the built-in monospace font.

A replacement can read `it.body`, `it.level`, `it.outlined` and
`it.numbering` on a plain heading. Its PDF bookmark keeps the
original title and number. In a numbered heading replacement,
`counter(heading).display()` inserts the current formatted number.
For example, this puts the number after the title.

```typst
#set heading(numbering: "(I)")
#show heading: it => block[#emph(it.body) #counter(heading).display()]
= Introduction
```

To begin chapters on odd pages, put `pagebreak` before the heading
block. A strong spacer there starts on the new page.

```typst
#show heading.where(level: 1): it => {
  pagebreak(to: "odd")
  v(5%)
  text(2em, block(it.body))
  v(1em)
}
= Arrival
Field notes
```

The following places a rule beneath each second-level heading.

```typst
#show heading.where(level: 2): it => [
  #pad(bottom: -5pt, it.body)
  #line(length: 100%)
]
```

Single-line padded labels can contain aligned, colored and underlined
links. The clickable regions move with the label. Automatic mode uses
Typst for nested heading replacements, overlapping transformations and
labels that need multiple regions.

Later matching rules apply after earlier ones. For small capitals, select regular Libertinus
Serif. Bold, italic and overlapping substitutions delegate to Typst.

```typst
#show heading: smallcaps
#show heading: set text(weight: "regular")
= Introduction
```

`#set strong(delta: 0)` leaves the font weight unchanged for both
`*markup*` and `#strong[content]`. Explicit calls can override the setting.
With Libertinus Serif, simple spans support signed integer adjustments
from -1000 to 1000, applied to the requested text weight. The default
adjustment is 300. Automatic mode delegates custom nonzero adjustments
inside tables, headings and lists, as well as overlapping weight changes.

```typst
#set strong(delta: 0)
No *effect!* #strong(delta: 200)[Semibold]
```

Inline `strong` and `emph` selectors support `set text` and simple
callbacks. Returning the matched element keeps its built-in bold or
italic styling. Returning `it.body` omits that styling.

```typst
#show strong: set text(red)
#show emph: it => text(blue, it.body)
A *strong* word and a _blue_ one.
```

Link rules can change the color or underline a single line of text.
The rules apply to bare URLs and explicit `#link` labels, including
links to local labels. A single-line inline box in ordinary prose can also
contain external links such as `#box(link("mailto:team@example.org"))`.
The annotation and underline move with the box. Plain single-line
blocks can carry these annotations too, including a block positioned
with `#place`. Internal or wrapping links in boxes delegate to Typst.
A short external link at the start of a justified bullet item can
move with the text if its label fits in a single run. An automatic
reference like `@intro` retains its own styling.

```typst
#show link: set text(fill: navy)
#show link: underline
Visit #link("https://example.com")[our page].
```

`#show text: set text(fill: navy)` changes the fill of text nodes.
Smart quotes keep the surrounding color. A block can have up to 64
active heading, emphasis and link rules. Automatic mode delegates overlapping
callbacks on the same selector, other text selector properties, complex
links with matching rules, inline rules with page headers or footers
and mixed-size justified emphasis.
Some combinations with `em` paragraph spacing or multiple blocks also
use Typst.

### Template timing

Blood reuses the actual render to validate a template argument. If a
template drops its body, the compiler still checks the body for errors.
With a 4,000-item loop, a color template took 0.79 ms and 56 allocations,
down from 1.65 ms and 84 allocations with a separate validation pass.
Four stacked identity rules took 1.34 ms, down from 19.06 ms. These are
local medians across 19 paired trials of two Blood 0.0.20 release builds
on one CPU core. The PDFs were identical for each pair.

Recreate the inputs and time the current build with these commands.

```sh
work=$(mktemp -d)
python3 - "$work" <<'SRC'
from pathlib import Path
import sys
root = Path(sys.argv[1])
body = "#for i in range(4000) [Item #i. ]\n"
color = "#let t(body,tint:red)=[#text(tint)[#body]]\n#show: t.with(tint:blue)\n"
(root / "color.typ").write_text(color + body)
(root / "stack.typ").write_text("#show: body => [#body]\n" * 4 + body)
SRC
./typrst bench "$work/color.typ" -n 14 --json
./typrst bench "$work/stack.typ" -n 3 --json
```

## Document metadata and titles

Set metadata before the first content, either directly or inside a
whole-document template. `title` and `description` take strings, simple
inline content or `none`. Authors and keywords take a string or an array
of strings. Set `date` to a `datetime`, use `date: none` to omit it or
`date: auto` to restore the default.

```typst
#set document(
  title: [Field *notes*],
  author: ("Ada", "Lee"),
  description: [A brief report],
  keywords: ("Measurements", "Results"),
  date: none,
)
#show title: set align(center)
#title()
#context document.author.join(", ")
```

`#title()` uses the stored content. `#title[Other]` overrides the visible
title without changing the metadata. Titles stay with the next paragraph
by default and sit outside the heading counter and PDF outline. Title
selectors accept `set text`, `set align` and `set block`. A left-aligned
title on a fixed-width page can reserve space on the right with
`#show title: set block(below: auto, inset: (right: 10%))`. The automatic
gap follows paragraph spacing. Standalone context reads also accept
`document.title`, `document.description`, `document.date` and `document.keywords`.

PDF Info and XMP carry the title, description, authors, keywords and
explicit dates. A date without a time uses midnight UTC. A time without
a date supplies no timestamp. Native output omits automatic timestamps,
creator and autogenerated identifiers. Control characters, fields longer
than 16,000 UTF-8 bytes, complex metadata content and wrapped justified
titles delegate.

## Contextual values

A `context` value remembers local names and reads `text.lang` and
`text.size` where you place it. Within its content, later set rules
change the style for nested `context` reads. Use `to-absolute()` to
resolve an `em` length in the captured style.

```typst
#let language = context text.lang
#language
#set text(lang: "de")
#language
#context [#(1em + 2pt).to-absolute()]
```

A leading `set text` in a whole-document context also styles page numbers,
headers and footers. For example, `#show: it => context { set text(red); it }`
colors both body text and page numbers. An inline `text(red, it)` changes
only its content.

For one-line headers and footers, the engine evaluates a contextual
block on each page after pagination. It uses the logical page number
and the final counter value, including page-number resets.

```typst
#set page(footer: context [
  *Report* #h(1fr) #counter(page).display("1/1", both: true)
])
First page. #pagebreak() Second page.
```

Use `#numbering("1.a.i", 1, 2)` for `1.b`, or supply a function
such as `#numbering((..ns) => ns.pos().map(str).join("."), 1, 2)`.
The native path accepts up to 64 nonnegative integer parts. Zero in an
alphabetic pattern uses Typst to preserve its warning.

### Measuring content

`measure` returns a dictionary with `width` and `height` at the
current text size. Use `width:` to wrap a paragraph within a limit.
A block with a fixed width uses that width even when its words are
shorter. The compiler computes dimensions in Typst's internal length
unit before converting to points.

```typst
#let width-of(body) = context {
  let size = measure(body)
  [#body is #size.width wide.]
}
#width-of[Welcome]
```

`layout` calls a function with the full text area's size. For example,
this callback measures a paragraph at the available width.

```typst
#let words = lorem(20)
#layout(size => [
  #let (height,) = measure(width: size.width, words)
  Height: #height \
  #words
])
```

The native path measures plain text and simple emphasis with the
bundled text faces. It delegates unverified typography, nonpositive
widths, complex content and measurements over 4,096 lines. A layout
callback can return ordinary paragraphs on a finite, single-column
page. Nested layouts, placements and page breaks inside the callback
use Typst.

### Locations and heading queries

`here().page()` counts physical pages from one. `counter(page).get()`
reports the logical page number, including any manual resets. Use
`.final()` for the last logical number or `.display("1/1", both: true)`
for a formatted pair. A position dictionary contains `page`, `x` and `y`.

```typst
#set heading(numbering: "1.")
= Introduction <intro>
#pagebreak()
#counter(page).update(9)
#context [Sheet #here().page(), page #counter(page).get().first()]
#context locate(<intro>).position()
#context counter(heading).at(<intro>)
```

Use `#context query(heading).len()` to count all headings, including
those excluded from the outline. For a partial count, use
`#context query(selector(heading).before(here())).len()` or `after`.
Heading counters accept `get()`, `at(here())`, `at(<heading-label>)`,
`final()` and `display()`.

You can also build a list from plain heading records. Filter by level or
`outlined: true`, optionally combining heading selectors with `or`. Results
stay in document order, with one entry for a heading matching more than
one selector. `location().page()` gives the physical page. For a logical
number using the section's numbering pattern, pass the location to the
page counter instead.

```typst
#heading(outlined: false)[Contents]
#context {
  let chapters = query(heading.where(level: 1, outlined: true))
  for chapter in chapters {
    let number = counter(page).display(at: chapter.location())
    [#chapter.body #h(1fr) #number \ ]
  }
}

= A beginning
#pagebreak()
= A conclusion
```

The query uses an earlier layout pass. A result that changes the number
or text of the headings needs Typst. So do rich heading bodies, a query
that needs records excluded from the outline, or an arbitrary selector.
Displaying the complete record uses the default English heading fields.

Use a show-set rule to change numbering at one level. For example,
`#show heading.where(level: 3): set heading(numbering: none)` keeps
third-level titles in the bookmarks and skips the counter step.
An explicit `#heading(numbering: "1.a.")[Detail]` takes precedence.
A string pattern in a show-set rule also formats references to the
matching headings. The surrounding counter display retains its own format.

Heading numbering also accepts a function of the current counter
components. For example, `#set heading(numbering: (.., n) => "|" * n)`
uses one vertical bar per count at the current level. Blood uses the
returned value for the heading, its references, outline and bookmarks.
Rich content, whitespace and non-ASCII callback results require Typst.

Forward references and results that depend on pagination share the
existing layout passes. The native engine handles up to 1,024 position
or page reads in ordinary inline text. It delegates unstable results,
ambiguous anchors such as explicit line breaks or centered text,
multi-paragraph location queries, nested contextual blocks and changes
to state inside them.

Use `metadata` on its own line to record a scalar, array or dictionary
without adding visible text. A label can select several records. Queries
see them in document order, including records that follow the query.

```typst
#metadata((name: "Field notes", pages: 12)) <entry>
#metadata((name: "Appendix", pages: 3)) <entry>
#context query(<entry>).last().value.name
```

`query(metadata)` selects all records. A selector can use `before(here())`
or `after(here())` to narrow the results. Read `len()` or the `value` of
`first()`, `last()` or `at(index)`. More than 1,024 records, complex content,
mixed label targets and changes between layout passes delegate to Typst.

## State and named counters

A call to `state` or `counter` with a string key creates a handle. Place the
result of `.update(...)` or `.step(level: 1)` in the main document to apply
it. Storing an update without displaying it leaves the value unchanged.
Inserting the same update twice applies it twice.

```typ
#let score = state("score", 0)
#let item = counter("item")
#item.step()
#score.update(n => n + 3)
#context {
  let n = item.display()
  let value = score.get()
  [Item #n has #value points.]
}
```

A state returns its current value with `#context score.get()`. Handles with
the same key share updates and retain their own initial values. A named
counter has a separate history. Its `.get()` returns an array and
`.display("1.a")` formats the levels. Updates accept values or functions.
A counter function receives each level as a separate argument. Reading
a key checks its entire history, including callbacks after the last read.

A `context` block can initialize local variables with expressions,
including a directly called helper that reads a named state or counter.
The following example displays `5 9`. Storing `report` captures the
function. Each insertion reads the score at that position.

```typst
#let s = state("score", 2)
#let read() = s.get() * 2
#let report = context { let n = read(); n + 1 }
#report #s.update(4) #report
```

Direct reads and contextual markup also support `.at(<label>)` and
`.final()`. The next example displays `0 / 3 / 4`. The renderer records
how many updates had been placed at the label and repeats layout when
the resolved values change. It shares a five-pass limit with page queries.

```typst
#let score = state("score", 0)
#context [#score.get() / #score.at(<start>) / #score.final()]
#score.update(3)
= Start <start>
#score.update(n => n + 1)
```

A plain block starting with a named update can share the surrounding
history. For instance, `#let theorem(it) = block[#c.step() Theorem #context c.display(): #it]`
numbers successive uses when `c` is a named counter.

A stored `context` value can read a state or named counter at each
placement. Use a leading read or `let` binding inside braces to work
with the result. For example, the first line below shows `START` and
the second shows `START / STOP`.

```typst
#let events = state("events", ())
#let report = context {
  events.get().map(it => upper(it)).join(" / ")
}
#events.update(xs => xs + ("start",))
#report

#events.update(xs => xs + ("stop",))
#report
```

A template that starts with a state update can use markup branches
such as `if name != none [#items.push(name)]` with a local array.
A separate `#context events.update(...)` can place an update.
Within `#context [...]`, an ordinary read uses the value at the start of
the bracketed body. A nested `#context` read sees any intervening updates.
The following displays `1 / 2`.

```typst
#let count = counter("items")
#count.update(1)
#context [
  #count.step()
  #count.display() / #context count.display()
]
```

The sequential path supports at most 128 histories per layout pass,
4,096 updates per history, 32 cached initial values per history and 32
counter levels. Up to 128 distinct snapshots can use simple scalars or
short arrays and dictionaries. Content-valued snapshots, missing or
ambiguous labels, writes from read expressions and state in tables, page
margins or other detached content delegate.

## Headings and bookmarks

Use a string pattern to number headings. The last symbol repeats at deeper
levels. A heading with `numbering: none` leaves the counter unchanged.

```typst
#set heading(numbering: "1.a.")
= Launch
== Orbit
#heading(depth: 2, numbering: none)[Interlude]
== Return
#context counter(heading).display("I.i")
```

This produces `1. Launch`, `1.a. Orbit`, `Interlude` and `1.b. Return`.
The final line displays `I.ii`. The native engine also accepts a standalone
`#context counter(heading).get()` to display the current counter array.
`offset` increases the depth. An explicit `level` overrides depth and offset.

In the main flow, `step` and `update` change the counter for later headings.
`step(level: 2)` increments the second component, creating zero parent
components if needed and removing deeper ones. `update` accepts a nonnegative
integer, a nonempty array of up to 32 integers or a callback with one
argument per current component.

```typst
#set heading(numbering: "1.")
#counter(heading).update(3)
#counter(heading).update(n => n * 2)
= Chapter
#counter(heading).step(level: 2)
== Section
```

The headings are numbered `7.` and `7.2.`. Updates inside a contextual
read, heading, list or page margin delegate to Typst.

The PDF outline keeps repeated titles, nested levels and page destinations.
`bookmarked: auto` follows `outlined`. Set `bookmarked: false` to hide a heading
from the PDF outline independently of its counter.

Patterns support `1`, `a`, `A`, `i` and `I` with common separators. Native limits
are 32 bytes per pattern, 64 distinct patterns, 32 numbered levels and
Roman numerals through 3,999. For a linked table of contents, use
[`#outline()`](pages.md#tables-of-contents-and-lists-of-figures).
Custom numbering functions, headings in table cells, empty headings without
a line and multiline justified numbered headings use Typst in automatic mode.

## Document inputs and compiler version

`dictionary(sys)` yields `version` and `inputs`. For example,
`#dictionary(sys).at("version")` prints the compiler version. A dictionary
cast also accepts imported modules with up to 1,024 bindings, preserving
field order and the last value of each repeated name.

Provide strings to `sys.inputs` by repeating `--input KEY=VALUE` with
`build`, `compile` or `bench`. For example, save the following as `report.typ`.

```typst
#let name = sys.inputs.at("name", default: "Guest")
#set page(header: [For #name])
Hello, #name.
#if sys.version >= version(0, 15) [Current edition]
```

```sh
./typrst build report.typ --input "name=Ada Lovelace" --engine native
```

The first equals sign separates the key from the value. Leading and
trailing Unicode whitespace is removed on each side. A repeated key keeps
its position and gets the last value. An empty value is valid. A missing
key or equals sign, more than 256 input flags or an argument over 65,536
bytes goes to Typst in automatic mode. Each render gets a fresh dictionary.
Imports, page headers and footers see the same inputs as the main text.

The compiler borrows the input dictionary when reading a field or
calling a method. With 32 keys and 5,000 field lookups, this reduced
allocations from 5,016 to 16 and median process CPU per compilation from
5.37 ms to 2.41 ms. An arithmetic control took 0.93 ms and 0.97 ms. These
were 13 paired trials of 15 compilations on one CPU with Blood 0.0.20
`--release --opt 1`. Both variants produced byte-identical PDFs. To rerun
the field workload in Bash, use the current build.

```sh
printf '%s' '#range(5000).map(x=>sys.inputs.name).len()' > fields.typ
args=(--input=name=Ada)
for i in {0..30}; do args+=("--input=key$i=value"); done
./typrst bench fields.typ -n 15 --json "${args[@]}"
```

`sys.version` is `version(0, 15, 1)`. Read `major`, `minor` or `patch`, index
with `at`, or pass the version to `array`, `str` or `repr`. Versions have up to
64 explicit 32-bit unsigned components and compare with trailing zeroes.
For example, `version(1) == version(1, 0)`. A named component must exist,
while `version(1).at(2)` returns zero.

Use `#("table" in std)` to test membership in Typst's default standard
library. Membership reflects the reference version, including names whose
implementations still require fallback. Qualify common calls such as
`#std.upper("word")` to bypass a local definition of `upper`.

## Local files

Save this in `lib.typ` beside `main.typ`.

```typst
#let double(n) = n * 2
```

Import it in `main.typ` to display `42`.

```typst
#import "lib.typ": double as twice
#twice(21)
```

`#include "chapters/one.typ"` inserts content. `#import` loads a module, selected
names or `*`. An import can traverse nested modules with
`#import "entry.typ": data.label as caption`. Given `#import "entry.typ" as kit`,
`#import kit.data: label` loads the same function. Importing a dictionary
field or renaming a symbol to its existing name delegates for diagnostics.

An `import` inside a code block binds names only within that block. For
example, `#let apply(n) = { import "lib.typ": double; double(n) }` loads
the module when `apply` runs. Skipped branches and unused functions still
check the import syntax without opening the file.

Paths resolve relative to the file containing the expression.
A leading `/` starts at the main file's directory. `..` must stay inside that
directory. A computed import path needs an explicit alias or an import list.
Symlinked module paths, cycles and `--root` use Typst in automatic mode.

Keep output paths separate from all source files and dependencies. When
native evaluation resolves a module, data file or image that is also the
PDF or companion SVG destination, it stops before writing either output
or delegating to Typst. This check covers existing hard links. Files read
only by Typst, including after an early fallback, are outside this check.

The same project boundaries apply to `read`, `csv`, `json` and `toml`.
`read("title.txt")` returns UTF-8 text, including any trailing newline.
Use `read("logo.png", encoding: none)` for bytes. The three structured
formats also accept bytes directly. `csv` returns rows of
strings and keeps the header row by default. To use headers as dictionary
keys, set `row-type: dictionary`.

Save this in `items.csv` beside `main.typ`.

```csv
name,cost
"A, B",2
C,3
```

The following document displays a total of 5.

```typst
#let rows = csv("items.csv", row-type: dictionary)
Total cost is #rows.map(row => int(row.cost)).sum().
```

To turn the same records into cells, spread an array-valued loop.

```typst
#let items = csv("items.csv", row-type: dictionary)
#table(columns: 2, ..for (name, cost) in items { ([#name], [#cost]) })
```

For a tab-separated file, use `delimiter: "\t"`. Files must be at most
1 MiB. CSV rows must have equal lengths, with at most 4,096 columns and
65,536 fields in total. Dictionary rows require up to 256 distinct,
nonempty header names. Nonstandard quoting uses Typst.

### JSON and TOML

Save this in `catalog.json`.

```json
{"rows":[{"name":"Ink","cost":2.5},{"name":"Pen","cost":1}]}
```

Read values with the same methods used for literal arrays and dictionaries.

```typst
#let catalog = json("catalog.json")
#catalog.rows.first().name costs #catalog.rows.first().cost.
Total cost is #catalog.rows.map(row => row.cost).sum().
```

`json.encode(catalog, pretty: false)` returns compact JSON. The default
uses two spaces per indentation level. Native JSON preserves object order
and distinguishes integers, floats, `none`, `()` and `(:)`. It delegates
duplicate or empty keys and decimal spellings that may round differently
in Typst. For decimal input, the significand may have up to 15 digits and
the net exponent must be between −22 and 22.

Use `toml("book.toml")` for bare and quoted keys, nested tables, dotted keys,
inline tables such as `book = { price.net = 9, title = "Notes" }`,
single-line quoted strings, booleans, decimal integers, simple decimal
fractions and arrays. For example, `book.price.net = 9` and `[book.price]`
followed by `net = 9` both define `data.book.price.net`. Quoting a key
preserves literal dots, as in `"file.name"`. Dates, empty keys, multiline
strings and arrays of tables use Typst.

JSON and TOML allow up to 256 keys per object or table and 65,536 entries
across the input. JSON uses a nesting limit of 40 and TOML allows up to
32 levels of nested tables and arrays combined.

### XML and YAML

These readers accept a local file path or UTF-8 bytes under the same
1 MiB limit. Paths are relative to the calling module. Data loaded in
a package stays under its package root.

```typst
#let book = xml(bytes("<book id='7'>Ink &amp; pen</book>")).first()
#book.tag #book.attrs.id #book.children.first()

#let books = yaml(bytes("items:\n  - title: First\n    year: 1987"))
#books.items.first().title #books.items.first().year
```

An XML document yields a one-element array. Each element has `namespace`,
`tag`, `attrs` and `children` in that order. Child strings retain whitespace
and appear alongside nested elements. XML 1.0 with ASCII names, the five
predefined entities and numeric character references is supported.
Namespaces, DTDs, other declarations, comments, CDATA and processing
instructions use Typst. Native XML never fetches external entities.

YAML supports a single document, indented mappings and sequences, short
single-line arrays and dictionaries, plain or quoted strings, booleans,
nulls and simple decimal numbers. Dates such as `2024-11-01` stay strings.
Quote numeric identifiers to preserve their spelling. Mappings require
unique nonempty string keys. Aliases, anchors, tags, block strings and
multiline scalars use Typst.

Limits are 256 attributes or keys per mapping, 65,536 values and fields,
20 nested levels below the XML root and 32 nested YAML levels. Selecting
a field or array item from a temporary such as `xml("news.xml").first()`
moves the result without copying its descendants.

### Local-data timing

A callback like `row => int(row.cost)` can read just the selected cell.
With 3,000 data rows, this optimization and reuse of evaluated collections
reduced allocations from 18,043 to 3,041 and median time from 3.90 ms to
1.16 ms. Both Blood 0.0.20 release builds produced identical PDFs across
seven paired trials on one CPU core, with four compilations per trial.

```sh
work=$(mktemp -d)
python3 - "$work/items.csv" <<'SRC'
import sys
with open(sys.argv[1], "w") as f:
    f.write("name,cost\n")
    for i in range(3000):
        f.write(f"Item {i},{i*2}\n")
SRC
printf '%s\n' '#let rows=csv("items.csv",row-type:dictionary)' \
  '#rows.map(r=>int(r.cost)).sum()' > "$work/data.typ"
./typrst bench "$work/data.typ" -n 4 --json
```

The same optimization handles a conversion and one arithmetic operation.
For a price calculation, replace `{i*2}` with `{i%100}.{i%100:02}` and
`int(r.cost)` with `decimal(r.cost)*3` above. Under the same conditions,
borrowing each cell and reusing the multiplier reduced median time from
3.04 ms to 1.20 ms and allocations from 9,041 to 3,041.

Stored content keeps its original lexical bindings after validation.
Local blocks omit unrelated collections when a bounded scan can rule
out references, and `for` consumes each row of its private snapshot.
Using the decimal CSV above, the first case below fell from 12,045 to
6,041 allocations and the second from 12,049 to 6,047. Median process
CPU per compilation fell from 2.28 to 1.49 ms and from 2.71 to 2.24 ms
in 15 paired trials on one core. Both release builds produced identical
PDFs for each case.

```sh
printf '%s\n' '#let records = csv("items.csv", row-type:dictionary)' \
  '#let first=[#records.first().cost]' '#first' > "$work/first.typ"
printf '%s\n' '#let records = csv("items.csv", row-type:dictionary)' \
  '#let joined=for row in records {row.cost}' > "$work/loop.typ"
printf '%s' '#joined.len()' >> "$work/loop.typ"
./typrst bench "$work/first.typ" -n 9 --json
./typrst bench "$work/loop.typ" -n 9 --json
```

Chained field and index reads borrow data until a value must leave the
expression. On a catalog of 1,200 records, 40 indexed reads fell from
49,352 allocations to 1,272. Median time fell from 5.79 ms to 0.52 ms
in seven paired trials of four compilations on one CPU core. Both
Blood 0.0.20 release builds produced the same PDF.

```sh
work=$(mktemp -d)
python3 - "$work/catalog.json" <<'SRC'
import json
import sys
rows = [dict(name=f"Item {i}", cost=i % 100, stock=i % 13, active=bool(i % 2))
        for i in range(1200)]
with open(sys.argv[1], "w") as f:
    json.dump(dict(entries=rows, name="Store A"), f)
SRC
printf '%s\n' '#let catalog=json("catalog.json")' \
  '#for i in range(40) [#catalog.entries.at(i).cost ]' > "$work/data.typ"
./typrst bench "$work/data.typ" -n 4 --json
```

## Installed packages

The native compiler reads packages already present on disk. A package ID
such as `@preview/yuan-resume:0.1.0` maps to a directory containing
`preview/yuan-resume/0.1.0/typst.toml`. Typst's local namespaces work
the same way, including `@local`. Installations take precedence over cache
entries for the same version. A malformed installation triggers fallback.

| Search order | Command option | Environment variable | Linux default |
| --- | --- | --- | --- |
| 1 | `--package-path` | `TYPST_PACKAGE_PATH` | `$XDG_DATA_HOME/typst/packages` or `~/.local/share/typst/packages` |
| 2 | `--package-cache-path` | `TYPST_PACKAGE_CACHE_PATH` | `$XDG_CACHE_HOME/typst/packages` or `~/.cache/typst/packages` |

Each option overrides its environment variable for this invocation. On
other platforms the native engine needs explicit search directories. Paths
inside package functions resolve from the package file containing the call.
A leading `/` starts at the package root, even for an entry point in `src/`.
An argument such as `[#read("notes.txt")]` retains its caller's root.

With `yuan-resume` version `0.1.0` already installed, save this in `resume.typ`.

```typst
#import "@preview/yuan-resume:0.1.0": edu-heading, award

#edu-heading(
  department: [Physics], location: [Paris],
  role: [Student], time: [2020],
)
#award(title: [Prize for Mathematics], time: [2024])
```

For a local mirror with a `preview` directory, use the following commands.

```sh
./typrst build resume.typ --engine native --package-path ./packages
./typrst bench resume.typ --package-path ./packages -n 7 --json
```

Table and grid rules can be returned by functions. With the `booktabs`
package installed, try this example.

```typst
#import "@preview/booktabs:0.0.4": *
#show: booktabs-default-table-style
#table(
  columns: 2,
  toprule(), [Name], [Value],
  midrule(), [Apples], [4], [Pears], [3],
  bottomrule(),
)
```

A `table.hline` or `table.vline` belongs in a table. For a grid use
`grid.hline` or `grid.vline`. Relative strokes use the surrounding text size
when the line reaches its table or grid.

The native engine expects ASCII package identifiers and an explicit canonical
`major.minor.patch` version. It validates the manifest name, version, compiler
minimum and entry point. Manifests must fit in 64 KiB and use the supported
`[package]` and optional `[template]` fields. Named `[tool.*]` tables may
contain third-party settings. Other sections, newer compiler
requirements, missing files, unsupported package code and paths crossing
the package root all delegate. Automatic mode lets Typst handle downloads
and diagnostics. Use `--engine native` to prevent fallback or network fetches.

## Limits and fallback

Native limits include magnitudes up to 10¹² for general calculations and layout,
65,536 range items, 4,096 arguments,
128 function parameters and 32 nested imports. Separate depth checks,
a 16 MiB expansion budget and a 64 MiB cumulative allocation budget can
trigger fallback earlier.

Native layout supports inline math such as `$x + y = 3$`, including
simple formulas in table headers. Use `#image("plot.png", width: 50%)`
for a local image. See [images](images.md) for supported PNG and JPEG
formats and sizing options.

Use automatic mode for more complex math, other image formats,
other context queries, complex references, non-local mutation,
complex scripts and unsupported color spaces. The official
Typst executable must be available for fallback. Select it with
`--typst PATH` or `TYPRST_TYPST`.
