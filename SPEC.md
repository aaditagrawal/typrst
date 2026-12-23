# typrst — supported Typst subset

`typrst build input.typ` uses the native engine. Any compiler diagnostic
stops the build before it writes the PDF or optional SVG. `bench` measures
only successful native builds. Support below is partial: the native engine
does not guarantee identical text, line breaks or pagination to Typst.

`typrst build input.typ --compat` tries the native engine first. On a
diagnostic it reports the reason and retries the original source. This
second attempt uses Typst and does not count as native:

- With `cargo paged`, linked Typst 0.15.1 libraries handle expressions,
  imports, layout and export in the same process. The input directory is
  the project root. PDF and SVG share page frames. A multi-page SVG stacks
  the pages vertically with a 10pt gap.
- With the default build, `typst compile` runs once per format. Set `TYPST`
  to the executable if it isn't on `PATH`. CLI SVG export needs one page.
- On Unix, `TYPRST_COMPAT_SOCKET` overrides either choice with a running
  `scripts/compat.py` worker. The worker requires the same source path and
  font paths on each request. A missing worker is an error.

All three use `TYPRST_FONT_PATHS`. See README for setup.

## Markup

- Comments: `// line`, `/* block */` (nestable)
- Headings: `=` through `======` and `#heading(depth: 2)[Title]` share
  numbering, styling and PDF bookmarks. The level is `depth + offset`
  unless `level` is set to a positive integer (maximum supported level 255).
  Markup supplies its own depth. Calls inherit `#set heading(...)` defaults.
  `numbering` accepts decimal, Latin and Roman patterns like `"1.a)"` or
  `none`. `bookmarked: auto` follows `outlined` (default `true`); explicit
  `true` or `false` overrides it. `#outline()` and references require Typst.
- Paragraphs separated by blank lines; single newlines inside a paragraph
  collapse to spaces
- Inline: `*strong*`, `_emph_`, `` `raw` `` (inline), fenced
  ```` ```lang ... ``` ```` raw blocks
- Escapes: `\*`, `\_`, `` \` ``, `\#`, `\\`, `\/`, `\-`, `\+`, `\=`,
  `\[`, `\]`, `\(`, `\)`, `\~`, `\$`, `\"` — backslash followed by any
  other ASCII punctuation emits that punctuation literally; `\` at
  end-of-line (or anywhere inline) is a hard line break (`Node::LineBreak`)
- Lists: `- item` bullets, `+ item` or `3. item` enumerations, indented sublists at the
  end of an item and `#list([first], [second])`. `#set list(marker: [!],
  indent: L, body-indent: L, spacing: L)` sets a single-character marker,
  marker indent, gap to the body and spacing between items.
- `#enum(start: 3, numbering: "a)")[First][Second]` and `#set enum(...)`
  support numbering patterns, `full`, `reversed`, indents and spacing.
  `/ Term: description` takes `#set terms(separator: [: ], hanging-indent: 2em)`.
- Smart quotes follow `text(lang: ...)` at placement (`en`, `de`, `fr`, `es`).
  `#set smartquote(enabled: false)` keeps straight quotes; `alternative: true`
  selects the language's alternative pairs. `quotes` accepts `auto`, a
  two-character string or string pair for double quotes, or a dictionary
  such as `(single: ("[[", "]]"), double: auto)`. `#smartquote(double: false)`
  inserts a single smart quote. Escapes, raw text and strings stay literal.
- Common dashes and ellipses, nonbreaking spaces, Unicode escapes and bare
  HTTP(S) links.

## Expressions (`#expr`)

Literals: integers, floats, strings `"..."`, lengths (`pt`, `mm`, `cm`,
`in`, `em`), `true`, `false`, `none`, arrays `(1, 2pt, "x")` (trailing
comma required for 1-element), dictionaries `(a: 1, b: "x")`, percentages
and fractions (`1fr`) in the layout contexts below.

- `#set document(title: [..], author: ("..", ".."))` sets PDF metadata.
  Title and description accept strings or inline content. Author and
  keywords accept strings or arrays of strings. The description becomes
  the PDF subject. An explicit date-only `datetime` sets both PDF dates
  to midnight UTC. Omit `date` or use `none` to leave them unset.
- `#title()` displays the configured document title, including inline
  styles. `#title[Other title]` overrides only the visible text. Titles
  support `#show title: set text(..)`, horizontal alignment and block
  spacing (`above`, `below`, including `auto`) and `inset`. They do not
  create heading bookmarks.
- `#set page(paper: "a4", width: L, height: L, margin: L | (x: L, y: L) | (top: .., right: .., bottom: .., left: ..) | (rest: L), flipped: bool)`.
  Paper sizes: `a0`–`a11`, `iso-b1`–`iso-b8`, `iso-c3`–`iso-c8`, `us-letter`,
  `us-legal` and `us-tabloid`. Explicit dimensions override paper defaults.
- `#set page(header: [Title], numbering: "1 of 1", number-align: right)`.
  Pages accept a solid `fill` and single-paragraph headers and footers.
  Numbering uses one or two decimal, Latin or Roman placeholders for the
  current page and total. An explicit header or footer overrides a number
  on the same side. `header-ascent` and `footer-descent` take lengths or
  percentages of the respective margin.
- In a header or footer, `context if here().page() == 1 [Sender]` selects
  content by physical page. A single comparison with an integer per `if`
  or `else if` is supported, as is `counter(page).get().first()` in place
  of `here().page()`. Use `context [#counter(page).display("1 of 1", both: true)]`
  to show the current and total pages, including blank parity pages.
- `#set text(size: L, font: "..", weight: "bold" | int, style: "italic", fill: rgb("#26428b"))` — `font` resolves through the font
  database: base-14 aliases (`times`, `courier`, `serif`, `mono`, `sans`,
  …) map to the built-in Times/Courier faces; any other family is looked
  up in the discovered fonts. A missing family produces a diagnostic.
- `#set text(tracking: 0.1em, spacing: 200%)` adds a length between
  characters and sets the word space to a length or a percentage of the
  font's space width. Both settings also work on `#text` and show-set rules.
  Tracked text uses individual glyph advances. In untracked runs beside
  fractional boxes, supported embedded faces also use pair kerning and
  ligature advance adjustments to fit the box.
- `#super`, `#sub` and `#text(baseline: -2pt)` shift text in place. Scripts
  use available OpenType substitutions or a smaller, shifted run.
- `#set par.line(numbering: "1", numbering-scope: "page")` numbers lines
  in the margin. Scope defaults to `"document"`. `number-margin`,
  `number-align` and `number-clearance` control placement.
- `#set par(justify: bool, leading: L, spacing: L)` — embedded fonts add
  leading to the next line's cap height. Base-14 uses `size + leading`
  when leading is less than the font size, otherwise `leading`.
- `#let name = <expr>` — literal, variable, `mod.field`, or binary
  arithmetic (`+ - * /` on numbers/lengths; `+` also concatenates
  strings and content). Later `#name` substitutes the value.
- Assignments in code blocks update local bindings. `context` can read
  `text.size`, `text.lang`, `counter(heading).get()` and `.display()`.
  Mixed lengths expose `.em` and `.abs`. A relative dimension such as
  `25% + 1cm` exposes `.ratio` and `.length` and resolves against its
  container. `context (2em + 1pt).to-absolute()` uses the current size.
- `#var` substitutes the bound value. Arrays and dictionaries display as
  `(1, 2)` and `(k: "value")`, with multiline formatting for long values.
- `type(value)` returns a type for comparisons such as `type(sent) == datetime`.
  Colors, symbols, labels, strings, `auto` and `none` are distinct. Label
  values can be inspected, but attaching labels and resolving references
  require Typst.
- `#a.b` — field access on dictionaries, show elements and imported modules.
- `#let row(role, year: "") = [*#role*#h(1fr)#year]` defines a lexical
  function. Calls accept positional arguments, named defaults and trailing
  content. `..args` collects or spreads mixed arguments; `args.pos()` and
  `args.named()` return the positional array and named dictionary.
  Functions can return values or content, including from code blocks.
  `return value` exits the innermost function, even inside `if` or `for`.
  A bare `return` keeps the output accumulated so far; `return none` discards it.
- Closures accept multiple parameters or a destructuring pattern, e.g.
  `(acc, x) => acc + x` or `((x, y)) => x * y`. Bindings and parameters
  can unpack arrays and dictionaries, including `_`, `..rest`, and field
  aliases. Collections can spread other collections of the same kind.
- `#show: wrap`, `#show: wrap.with(year: 2026)` and `#show: body => [#body]`
  wrap the remaining content. `#show link: underline` and `#show link: set
  text(fill: blue)` style links. Markup `heading`, `heading.where(level: 2)`,
  `strong` and `emph` support text styles and single-argument transforms,
  for example `#show heading: it => upper(it.body)`. Headings also support
  horizontal alignment, e.g. `#show heading: set align(center)`.
- Simple conditional set rules, e.g. `#set text(size: 10pt) if compact`,
  and conditional values such as `fill: if active { blue } else { black }`.
- `#if <cmp> [..] else if <cmp> [..] else [..]` — comparisons
  `== != < <= > >=` on values, `in` and `not in` for arrays, dictionaries
  and strings, `not`, `and` and `or`; bare `#if x`
  tests truthiness (`x != none`, non-false, non-zero).
- `#for x in <array> [..]`, `#for (i, x) in <array> [..]` (index+elem),
  `#for (k, v) in <dict> [..]` (key+value) — body evaluated per item.
- `range(start, end, step: n, inclusive: bool)`, `str` and simple `repr`.
  Arrays support indexing, slicing, `len`, `enumerate`, `rev`, `chunks`,
  `windows`, `flatten`, `zip`, `sum`, `product`, `join`, `fold`, `reduce`,
  `sorted`, `dedup` (integer/string keys), `map`, `filter`, `find`,
  `position`, `any` and `all`. Dictionaries and argument lists support
  `map` and `filter` on values. Generated ranges are limited to 100,000
  entries. Literal string searches are supported; regular expressions are not.
- Numeric `calc` operations include min/max, rounding, powers, roots, logs,
  trigonometry (`rad` and `deg`), remainders, factorials and binomials.
  `calc.pi`, `calc.tau`, `calc.e`, `float.inf` and `float.nan` are available.
  Decimal-number operations require Typst.
- `float`, `bytes`, `array` and `str` conversions, integer and floating-point
  byte encodings, version comparisons, `sys.version` and typed directions
  and alignments. Strings convert to and from UTF-8 bytes.
- Colors include RGB, luma, Oklab, Oklch, HSL, HSV and linear RGB, with
  component access, conversion and mixing. Color expressions can carry
  alpha even where native paint requires an opaque color. Shape fills and
  strokes support `cmyk` and two-stop `gradient.linear(space: cmyk, ...)`.
  PDF retains DeviceCMYK inks. SVG approximates them with RGB. CMYK text
  and color-profile conversions require Typst.
- Integers support `0b`, `0o`, `0x`, `int.min`, `int.max`, `int(value)`,
  `int("ff", base: 16)`, `signum` and bit operations. Floats and lengths
  support scientific notation, for example `1.2e-3` and `2e1pt`.
- Gregorian date-only `datetime`, `datetime.today()` (UTC or an explicit
  offset), whole-second `duration`, date arithmetic in whole days, field
  accessors and common `display` patterns such as `"[year]-[month]-[day]"`.
- `#import "spec" [: a, b | : *]`, `: a as b` and grouped imports
  with a module alias such as `#import "lib.typ" as cv: (a, b as c)`.
- `#include "file.typ"` — parses and evaluates the file inline.
- `#lorem(n)` emits Typst 0.15.1's deterministic placeholder text inline,
  up to one million words per call.
- `#pagebreak(weak: bool, to: "odd" | "even")`, `#v(length | fraction)`, `#h(length | percentage | fraction)`, `#linebreak()`.
  Positive fractions divide leftover space proportionally on a line or page.
  `#h(length, weak: true)` replaces adjacent spaces and drops at line ends.
  `#v(length, weak: true)` replaces implicit paragraph spacing.
- `#block(width: 100%, above: L, below: L, spacing: L, inset: L | (left: L, ...))[..]`,
  `#pad(left: L, right: L, top: L, bottom: L)[..]` and out-of-flow
  `#place(right + top, dx: L, dy: L)[..]`. Without a vertical alignment,
  placement is relative to the next line. Horizontal insets (`left`, `right`,
  `x`) also accept percentages. Vertical insets require lengths.
- `#hide[inline text]` reserves space without drawing the runs. Do not
  use this for redaction: outlines and document metadata can include text.
- `#box(width: 1fr, repeat[.])` fits whole copies into the available width.
  `gap` sets the minimum separation. `justify: false` keeps it fixed.
- Native drawings include lines, rectangles, circles, ellipses, squares,
  polygons and curves with straight and cubic segments. Solid fills,
  linear gradients and stroke settings include color, width, cap, join and
  dashes. `move`, `rotate`, `scale` and `skew` transform local frames.
- `#strike`, `#overline`, `#underline` and `#highlight` decorate visible
  runs after line breaking without replacing their searchable text.
- `#link("https://example.org")[..]`, `http:`, `mailto:` and `tel:` links,
  `#underline`, `#upper`, `#lower`, `#smallcaps` and common symbols such as
  `#sym.arrow.r`, `#sym.dash.em` and `#sym.bullet`. A single supported
  dotted symbol such as `$dash.em$` also works in inline math delimiters.
  With embedded fonts, standalone symbols prefer New CM Math Book, then New
  Computer Modern, then the surrounding face. Base-14 text keeps its face.
- Inline `$x^2$` and centered display `$ x^2 + y^2 = r^2 $` equations
  require `NewCMMath-Book.otf` installed or on `TYPRST_FONT_PATHS`. Both
  inside edges must have whitespace for display. Supported atoms include
  single Latin and Greek variables, numbers, quoted ASCII text, common
  symbols (`alpha`, `pi`, `RR`, `in`, `dot`, `->`, `<=`, `!=`), operators
  (`sin`, `log`, `sum`, `product`, `integral`), fences, scripts (`x_i^2`,
  `sum_(k=1)^n`), fractions (`(x+1)/2`, `frac(a,b)`), `sqrt` and `root`.
  Also supported: `floor`, `ceil`, `round`, `abs`, `norm`, `underline`,
  `overline`, `scripts`, `limits`, `upright`, `bold`, `bb`, `frak`, `mono`,
  `sans`, `display`, `inline`, `script` and `sscript`. `mat`, `vec`, `cases`,
  aligned rows, `binom`, primes, accents, `cancel` and extensible delimiters
  use the same math face. Equations are atomic during wrapping and pagination.
  Ink edges and script positioning are approximate. Equation numbering,
  arbitrary code interpolation and custom cancellation callbacks require Typst.
- `#strong[..]`, `#emph[..]`, `#text(size: L, weight: "bold"|int,
  font: "..")[..]`
- `#set align(left | center | right)` and `#align(center + horizon)[..]`.
- `#table(columns: n | (spec, ..), inset: L, stroke: none | L | L + color, ..cells)`,
  `#grid(columns: .., ..cells)` — column spec `auto`, length, or `Nfr`;
  cells are row-major positional or trailing content arguments. A table
  can start with one `table.header[*Amount*][*Ingredient*]` or
  `table.header(repeat: false, [Amount], [Ingredient])`. Its cells form
  one or more complete rows, padded with empty cells as needed. Header
  rows repeat on continuation pages by default. `gutter`,
  `column-gutter` and `row-gutter` take lengths. Unstroked grids support
  block cells and a single horizontal alignment. `#stack(dir: ltr, spacing: L, ..cells)`
  accepts `ltr`, `rtl`, `ttb` and `btt`. Rows stay together across pages.

## Packages

`#import` accepts typst package specs and plain paths:

- `"@preview/name:version"` — searched in `$XDG_DATA_HOME/typst/packages`,
  `~/.local/share/typst/packages`, `$XDG_CACHE_HOME/typst/packages`,
  `~/.cache/typst/packages` (so packages already fetched by `typst` are
  reused), then `~/.cache/typrst/packages`. Missing `@preview` packages
  are downloaded from `packages.typst.org` (via `curl`/`tar`) into the
  typrst cache. `typst.toml` `[package].entrypoint` selects the module.
- `"file.typ"` / `"../dir/file.typ"` — resolved relative to the
  importing file's directory.
- Imported modules evaluate to a dictionary of their `#let` bindings:
  `#import "lib.typ": a, b` binds names, `: *` binds all, bare
  `#import "lib.typ"` binds `lib` to the dict.
- Cyclic imports and nesting beyond 64 levels stop native compilation.

## Fonts

`typrst fonts` lists the index. Discovery (`FontDb::discover`):

- Scans `/System/Library/Fonts{,/Supplemental}`, `/Library/Fonts`,
  `~/Library/Fonts`, `/usr/share/fonts`, `/usr/local/share/fonts`,
  `~/.fonts`, `~/.local/share/fonts`, and `$TYPRST_FONT_PATHS`
  (colon-separated), in parallel across `available_parallelism` threads
  sharing a directory work-queue.
- Parses sfnt headers (`ttf`/`otf`/`ttc`): `name` (family/subfamily/
  PostScript name), `OS/2` (weight, italic), `head`, `hhea`, `post`
  (monospace).
- Caches the index in `~/.cache/typrst/fontdb-v1.bin`, validated against
  every scanned directory's mtime — a warm load is a single file read
  (~1 ms).
- Discovery is lazy. Ordinary WinAnsi text with base-14 aliases needs no scan.
- Layout and PDF share glyph selection and font metrics. For non-WinAnsi
  text, typrst looks for missing glyphs in installed fallback families.
  `#smallcaps` requires Latin OpenType `smcp` single substitutions; the
  default serif stack uses installed Libertinus Serif for small caps.
- PDF embeds whole TrueType faces (including faces from collections) and
  name-keyed OpenType CFF1 (`OTTO`) programs with ToUnicode maps. The
  simple CFF encoding allows up to 255 distinct characters per face.
  Restricted and bitmap-only embedding permissions are rejected.

## Layout model

- Page: width/height from paper; margins; text block =
  `(left, top)` to `(right, bottom)`; content that overflows starts a
  new page.
- Base style: 11pt Times, line height 1.3082 × size, block gap 6.05pt,
  no justification (ragged right) unless `#set par(justify: true)`.
  Baseline model: delta to next line = that line's own line height +
  `max(prev below, next above)` — fitted against typst's PDF output.
- Headings: bold, sizes relative to base — L1 1.4em, L2 1.2em, L3+ 1em.
  Space before is 1.8em for L1 or 1.44em otherwise; space after is 0.75em.
- Lists: bullet `•` / `n.` marker at the margin, 0.5em gap, hanging
  indent — continuation lines align at text start.
- Raw inline: Courier, same size. Raw block: Courier at 0.9em, preserving
  internal line breaks, surrounded by block spacing.
- Tables: 5pt default cell inset, atomic-row pagination, 1pt default
  borders centered on cell boundaries (`#grid` defaults off).
- Greedy line breaking at spaces; `justify` distributes slack across
  space widths.

## Outside the native subset

Use `--compat` for images, figures, footnotes, columns,
row or column spans, arbitrary selectors, queries, state and references.
Context and counters outside the cases above, including counter resets,
require Typst. Native text has no general shaping, hyphenation or
bidirectional layout. CID-keyed CFF, CFF2, variable and
color fonts require another renderer. Use Typst directly for exact reference
output or features that typrst approximates.
