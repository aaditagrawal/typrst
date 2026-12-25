# Blocks, shapes and inline boxes

> This page describes the small renderer, `--engine native`. The default engine
> compiles these documents like Typst 0.15.1 does. Where the page says that a
> document is delegated to Typst, the small renderer refuses it.

Use `block` or `rect` for a separate frame and `box` to keep a short piece
of content within a line. For example, this note has an outline and the label
below it uses a solid fill.

```typst
#rect(width: 75%, inset: (x: 8pt, y: 5pt), stroke: 1pt + navy,
      fill: luma(242))[Keep the packing slip.]

Status #box(inset: 2pt, fill: aqua)[*Ready*] for dispatch.
```

- A rectangle with content starts with a 5 pt inset. Its automatic 1 pt
  black outline disappears when you supply a fill. With no body and no
  dimensions it uses a 45 by 30 pt frame when space permits.
- A box starts with no inset or stroke. The first line of text supplies
  its baseline. A graphic without a body aligns at the bottom. `baseline`
  can shift the box by a length or a fraction of its height, such as `25%`.
- A single empty shape can be rotated, scaled or skewed inside a box.
  For example, `#box(rotate(30deg, square(size: 8pt)))` paints the square
  at the inline position. `reflow: true` also changes the space it occupies.
  Nested transformations and mixed text layers in the box use Typst.
- Both support automatic sizing, positive lengths and percentages of the
  page's content area. Nonnegative `inset` adds inner space and `outset`
  expands the painted area without moving text. Both accept lengths or
  side dictionaries like the [table options](tables.md).
- Use a color, a [gradient](#gradients) or `none` for `fill`. A uniform `stroke` accepts an opaque color or gradient,
  a width, both together in either order, or `none`.

Shape fills accept transparent colors. For example, these two blocks
have the same color and opacity. `opacify(50%)` closes half the remaining
gap to full opacity, while `transparentize(50%)` halves the current alpha.

```typst
#block(fill: red.transparentize(50%))[Half]
#block(fill: rgb("#ff413680"))[Half again]
```

The PDF and SVG exporters round opacity to eight bits. The stroke and
text stay opaque. Transparent strokes, text, page fills and table cells
delegate to Typst.

Use `#set rect(inset: 0.5em, stroke: navy)` or `#set box(fill: aqua)` to
share defaults within a scope. Later settings and call arguments can
override individual sides of `inset` and `outset`, and set a new stroke
width while keeping the color. Relative sizes use the font and available
area at the point of layout.

## Process colors

Use four percentages for cyan, magenta, yellow and black. The PDF retains
the four device channels in a shape's fill or stroke. The SVG preview and
explicit conversions such as `rgb(ink)` use the CMYK profile that ships
with Typst 0.15.1. A PDF viewer or printer may render process colors
differently depending on its own color settings.

```typst
#let ink = cmyk(27%, 0%, 3%, 5%)
#square(fill: ink, stroke: 1pt + ink.darken(30%))
#ink.to-hex()
```

The four device channels round to eight bits each. For the preview, the
Blood renderer evaluates only the 16 neighboring samples needed for each
color in the reference transform. No profile is loaded at runtime.
`scripts/generate_assets.py` checks the profile digest and regenerates it
with the fixed transfer curve. See [the license notice](../blood/NOTICE.typst).
The native path covers simple shapes, paths, lines, blocks and boxes.
CMYK text, table cell backgrounds, multiple process-colored sides, gradient
stops and tiled marks still use Typst.

## Spot colors

A named ink with an opaque RGB alternate can fill a square, rectangle,
circle, ellipse, box or block. A tint is a percentage from 0% through 100%.

```typst
#let ink = color.spot("Ocean Blue", rgb("#239dad"))
#square(fill: ink.tint(70%))
```

The PDF keeps a separate printing plate for each ink name. Repeated tints
share that plate. The SVG preview blends the alternate with white using
the original tint. The PDF stores the tint at eight-bit precision, so a
preview and a PDF viewer can differ slightly. Native layout accepts up to
128 distinct inks with printable ASCII names of 1–100 bytes. Conflicting
alternates for one name, process or reserved names, other alternate spaces,
spot strokes and fills inside temporary layouts use the reference engine.

## Tiled fills

`tiling` repeats a small drawing. Give the cell an absolute `size`, an
optional pair of absolute lengths for `spacing` and an `offset` in lengths
or percentages of the resulting repeat interval. For example, these
blue diamonds stay aligned across two adjacent grid cells.

```typst
#let diamonds = tiling(
  size: (18pt, 18pt),
  relative: "parent",
  place(dx: 6pt, dy: 6pt, rotate(45deg, square(size: 6pt, fill: blue))),
)
#grid(columns: (1fr, 1fr), rows: 60pt,
  grid.cell(fill: diamonds, none), grid.cell(fill: diamonds, none))
```

The default origin is the top-left of the shape or cell. `"parent"`
anchors the pattern to the sheet. On ordinary body text, the sheet
is the default. The PDF writer shares equivalent page-aligned paint
across nearby cells. Repetition uses a native PDF pattern or SVG
`<pattern>`, so the file does not need one path per copy.

A tile can contain a plain rectangle, ellipse, square, circle or line.
A block of up to sixteen `place` calls can combine solid-color marks.
One mark can instead use a gradient fill. As elsewhere, a conic fill
requires the reference engine for SVG. Native tiles use explicit sides
of at least 0.5 pt, nonnegative spacing and opaque solid strokes.
Text or images inside the tile, vertically merged cells with tiled
fills and tiled table headers use the reference engine.

### Measuring tile reuse

This example writes 32 literal cells so each one requests the same
page-relative pattern independently.

```sh
python3 - <<'PYTHON'
from pathlib import Path
paint = 'square(size:12pt,fill:gradient.conic(..color.map.rainbow))'
Path("tiles.typ").write_text(
    '#let t=tiling(size:(16pt,16pt),relative:"parent",' + paint + ')\n'
    '#grid(columns:(1fr,1fr,1fr,1fr,1fr,1fr),rows:18pt,'
    + 'grid.cell(fill:t,none),' * 32 + ')'
)
PYTHON
./typrst bench tiles.typ -n 9 --json
```

On a shared Linux x86-64 machine with Blood `--release --opt 2`, sharing
equivalent page-relative PDF patterns reduced this file from 537,718 to
21,893 bytes. Across seven alternating batches of nine renders, the
median of `total_ns` fell from 1.58 to 0.37 ms per render. The benchmark
includes layout and PDF generation. It excludes process startup, source
reads and file writes. Distinct artwork, offsets or repeat intervals
still require separate patterns.

## Gradients

A gradient follows a shape when you move, align or reuse it. Its coordinates
are relative to the painted area including any outset. The PDF and SVG
preview share the same colors and stop positions.

```typst
#let sky = gradient.linear(navy, aqua, angle: 30deg)
#rect(width: 80%, height: 18pt, fill: sky)
#circle(radius: 24pt, fill: gradient.radial(aqua, white).repeat(3))
```

Use two or more opaque colors or supply every stop as a pair like
`(teal, 30%)` with offsets in order from 0% to 100%. Palette spreads such as
`..color.map.viridis` also work. The default Oklab interpolation uses
adaptive subdivision for the sRGB output. Select `space: rgb` for direct
sRGB interpolation. Linear gradients accept an angle or a direction.
Radial gradients accept `center`, `radius`, `focal-center` and `focal-radius`
as percentages. Keep the focal circle strictly inside the outer circle.

On body text the default linear or radial gradient spans the page.
A simple inline `box` sets its own bounds. For example, try
`#set text(fill: gradient.linear(red, blue))` followed by several words
and `#box[an inline label]`. The renderer positions each paint after
pagination, so automatic paper dimensions work too. Text with a gradient
and extra decorations, custom fonts, formulas, links, figure captions or
page margins uses the official compiler.

Shapes using the same colors and stop offsets can share the
interpolation work and one PDF function. Each shape still has its own
size, placement and axis. Conic fills can share a function when their
centers and sampling domains also match. The renderer remembers at most
four recipes during a build.

For a conic fill, use `gradient.conic(red, blue, angle: 30deg)`. A percentage
pair sets its center. The native PDF uses a bounded Type 4 calculator
function with at most 97 angular samples plus a constant end interval.
SVG has no conic gradient primitive, so requesting `--svg` delegates both
outputs to Typst. Conic strokes and offset paths also delegate.

Linear and radial gradients can also paint a uniform outline, such as
`stroke: 3pt + gradient.linear(red, blue)`. The gradient spans the painted
bounds including the stroke and miter joins. Polygons and straight line
segments in a single path can use a gradient fill or stroke. More complex
paths, mixed stroke settings and simultaneous gradient fills and outlines
delegate to Typst.

Use `repeat` with optional `mirror`, or `sharp` with optional `smoothness`.
Native placement is limited to 512 input stops after repetition or
sharpening, 64 repetitions and 1,024 gradients per document. Transparent
stops, gradients relative to the parent, gradients in cells and shapes that
split across pages go through the official compiler.

### Repeated gradient measurement

To measure layout and PDF export, save this as `strips.typ` and run
`./typrst bench strips.typ -n 5 --json`.

```typst
#set page(width: 200pt, height: 850pt, margin: 8pt)
#set block(spacing: 1pt)
#let paint = gradient.linear(..color.map.rainbow)
#set rect(width: 95%, height: 3pt, fill: paint)
#for i in range(96) { rect() }
```

On a shared Linux x86-64 machine with Blood `--release --opt 2`, sharing
the color function and reusing the settings of empty rectangles reduced
this PDF from 3,172,735 to 60,862 bytes. Median CPU time per render fell
from 12.3 to 1.24 ms across eleven alternating batches of five renders.
CPU time here includes process startup amortized over each batch. The
`bench` command reports elapsed time inside the process, which varies with
host load. Each render constructs the PDF from scratch.

## Rounded shapes and lines

`square` and `circle` take a `size` and `radius` respectively. You can use
a relative `width` or `height` in place of the shorthand. An `ellipse` takes
independent dimensions. Circles and ellipses keep text inside an inscribed
rectangle. A leading `#set align(center + horizon)` in the body centers the
text on both axes.

```typst
#square(size: 36pt)[#set align(center + horizon)
N]
Status #box(circle(radius: 4pt, fill: green)) online
#line(start: (2pt, 3pt), end: (80%, 3pt), stroke: 1.5pt + navy)
```

Use a `radius` on a `rect`, `square`, `box` or `block`, either a length or a
percentage of the shorter outside dimension. Set a whole edge or individual
corners with a dictionary such as `(top: 5pt, bottom-right: 3pt, rest: 0pt)`.
A `set` rule for `rect`, `square` or `box` can supply the other corners.

Lines support
`length` and `angle` or an `end` point, plus an optional `start` point.
An explicit endpoint takes precedence. A relative length uses the available
width for its horizontal component and the height for its vertical component.

```typst
#set line(length: 80pt, stroke: (paint: navy, thickness: 2pt))
#line(angle: 15deg, stroke: (cap: "round", dash: "dotted"))
#rect(stroke: (paint: blue, dash: (3pt, 1pt, "dot", 1pt)))[Draft]
```

You can set shared defaults for `line`, `circle`, `square` and `ellipse` as
for `rect`. A stroke dictionary can set `paint`, `thickness`, `cap`, `join`,
`miter-limit` and `dash`. A `"dot"` takes the final stroke thickness.
Use a named pattern, a sequence of lengths or a dictionary such as
`(array: (3pt, 2pt), phase: 1pt)`. Automatic mode delegates patterns
longer than 32 entries, multiple independently styled borders, thick strokes
at small radii and cases that need another text layout pass. PDF and SVG
share the path geometry.

### Measuring repeated lines

For a series of `#line()` calls with shared defaults, Typrst computes the
unpositioned segment and dash pattern once. A new shape setting, available
area or font size requires a fresh calculation. Each line is still positioned
and painted separately.

```sh
work=$(mktemp -d)
python3 - > "$work/rules.typ" <<'PYTHON'
print('#set line(length:68%,angle:0.5deg,stroke:(paint:blue,thickness:1pt,dash:(array:(4pt,"dot",2pt,1pt),phase:2pt),cap:"round"))')
print("#line()\n" * 260, end="")
PYTHON
./typrst bench "$work/rules.typ" -n 53 --json
```

On Linux x86-64 with Blood 0.0.20 and `--release --opt 2`, the median of
thirteen paired batches fell from 261 to 87 µs during composition and
from 367 to 187 µs overall in process. Reusing the geometry reduced
allocations per build from 1,598 to 296 and produced a byte-identical
seven-page PDF. These numbers apply to repeated presets. Calls that supply
their own arguments take the regular layout path.

## Curves and polygons

Use `curve.move`, `curve.line`, `curve.quad`, `curve.cubic` and
`curve.close` for a custom outline. Coordinates can be lengths or
percentages of the corresponding dimension. With `relative: true`,
controls and endpoints are offsets from the previous endpoint.

```typst
#let panel = curve.with(
  stroke: navy,
  curve.line((40pt, 0pt)),
  curve.quad((10pt, 0pt), (10pt, 10pt), relative: true),
  curve.line((0pt, 10pt)),
  curve.close(mode: "straight"),
)
#panel(fill: aqua)
#polygon((0pt, 0pt), (40pt, 0pt), (20pt, 28pt), fill: yellow)
#polygon.regular(vertices: 5, size: 3em, stroke: 2pt + navy)
```

Curves support smooth and straight closures, `auto` and `none` control
points where allowed, and both `"non-zero"` and `"even-odd"` fill rules.
The layout size includes interior extrema of Bézier curves. The PDF and
SVG writers use the same cubic segments. Use `.with` to bind arguments
on curves, polygons, lines, rectangles, circles, ellipses and squares.
A later named argument replaces its bound value.

Automatic mode delegates unsupported nested paths, gradients and
degenerate paths. The native limits are 4,096 arguments per path,
1,024 regular polygon sides and 65,536 path operations per document.

## Stacks and fractional spacing

`stack` lays out text, shapes, local images and short nested stacks. The default direction
is `ttb`. Use `btt` to reverse it, or `ltr` and `rtl` for a horizontal row.
An explicit gap between two children replaces the `spacing` default there.
Both lengths and fractions work. Horizontal and vertical stacks also accept
`h` and `v` respectively as individual gaps. A child such as
`align(horizon)[Ready]` can center a label vertically in a row.
A stack alone on a page can use the full page height for this alignment.
Use `align(bottom + right, image("logo.svg", height: 24pt))` to put a
logo at the right edge of a row. A `move` across the row’s height can
adjust the ink without affecting the other children. See the
[letterhead example](pages.md#patterns-and-placement).

```typst
#set stack(dir: ltr, spacing: 4pt)
#stack(square(size: 12pt, fill: teal), align(horizon)[Ready], 1fr, [Today])
#stack(dir: ttb, spacing: 3pt)[First][Second]
```

An inline `#h(1fr)` can push a price or date to the right edge. Multiple
fractions divide the free space proportionally.

```typst
Left #h(1fr) Middle #h(2fr) Right
#pad(x: 5pt)[Delivery #h(1fr) Tomorrow]
```

The native path handles up to 64 positive horizontal fractions on one
line and up to 1,024 arguments per stack. Automatic mode delegates complex
wrapping, fractional spacing with tracking, overlapping stacks, image
movement along the stacking direction and stacks that may split across
pages or columns. Equal-height
horizontal rows of simple items can flow onto the next page together.

For ordinary text, `#h(8pt, weak: true)` replaces adjacent markup
spaces and disappears at a line edge. Consecutive weak gaps keep the
largest width. A zero-width weak gap removes the surrounding spaces
and lets adjacent letters kern. Negative gaps, justification and
combinations with tracking or fractional spacers use the official
compiler.

### Repeating leaders

Use `repeat` for a row of dots or other simple marks. Wrapping it in
`box(width: 1fr, …)` fills the space left by the rest of the line.

```typst
Signature #box(width: 1fr, repeat[.]) Date #box(width: 2fr, repeat[-])
#repeat(gap: 2pt, justify: false)[·]
```

A positive `gap` sets the minimum spacing. By default the marks spread
out to fill the width. With `justify: false`, the current alignment
positions the group instead. Native leaders support one simple glyph in
the bundled serif family and up to 1,000 copies. More complex content,
wrapping and ambiguous exact-fit counts use the official compiler.

### Measuring a stack of labels

For short ASCII letters and digits, the native engine shapes a standalone
label directly in the parent frame. It still applies font metrics, ligatures
and pair spacing. Longer or formatted labels use regular content layout.

```sh
work=$(mktemp -d)
python3 - > "$work/labels.typ" <<'PYTHON'
print("#stack(dir:ltr,spacing:1fr,[Product],[Cost],[Today])\n" * 220, end="")
PYTHON
./typrst bench "$work/labels.typ" -n 31 --json
```

On one Linux x86-64 CPU with Blood 0.0.20 and `--release --opt 2`, the
median of eleven paired batches fell from 785 to 450 µs during composition
and from 838 to 506 µs overall in process. Both implementations produced
byte-identical seven-page PDFs. This comparison isolates the label change
on the same source. Times vary with workload and machine.

## Hiding and transforming a label

Use `hide` to leave room for text without painting it. The hidden text
can still affect smart quotes and the line height. The native renderer
measures it in a private layout and omits it from the PDF and SVG text.

```typst
Hello Jane \
#hide[Hello] Joe
```

`rotate`, `scale` and `skew` place a separate block. By default the text
turns, stretches or shears about its center and keeps its original space,
so it may overlap neighboring content. Set `reflow: true` to reserve its
new bounding rectangle. For example, the rotated label below is followed
by a mirrored line and a skewed line.

```typst
#rotate(90deg, reflow: true)[North]
#scale(x: -100%)[Left]
#skew(ax: -12deg, origin: bottom + left)[Slanted]
```

The same transforms apply to simple empty rectangles, squares,
ellipses and circles. Try `#rotate(30deg, reflow: true,
rect(width: 32pt, height: 18pt, fill: blue))`. Reflow uses the bounding
rectangle of the transformed frame. Rounded corners, nested labels and
gradient fills inside transformed shapes use the reference engine.

Use a box for an inline transform and a stack to arrange several labels.

```typst
A#box(scale(75%, origin: bottom + left)[A])A

#stack(dir: ltr, spacing: 1fr,
  ..range(8).map(i => rotate(24deg * i)[X]))
```

A transformed label can use a single Libertinus Serif style, including
emphasis or a `text` wrapper. The native engine supports
degree or radian angles, independent `x` and `y` percentages or one
uniform percentage, and `ax` and `ay` skews. Absolute scale factors
range from 1% through 800%, rotations through ten turns, and skews
through 80 degrees on each axis. Simple transformed labels also work in
table cells and [page backgrounds](pages.md). Singular transforms,
mixed styles, wrapping and labels inside links or lists use Typst.

## Padding and movement

`pad` shrinks the space available to its child and reserves the extra room
around it. `move` draws the child at an offset while keeping its original
space in the flow. Both accept a short passage, a shape or an image.

```typst
#set pad(x: 6pt)
#pad(top: 4pt, rect(width: 75%)[Inset panel])
#pad(top: 2pt, align(center)[#link("https://example.org")[Contact]])
#pad(bottom: -0.3em, grid(columns: (auto, 1fr),
  align(left)[*Project*], align(right)[Today]))
#move(dx: 3pt, dy: -1pt)[Raised label]
```

Use a positional length or `rest` for all four sides. The axis shorthands
`x` and `y` override this default, and individual sides take priority within
the same call. `#set pad` and `#set move` share scoped defaults. Horizontal
padding and both offsets can use percentages. Automatic mode delegates
vertical padding percentages, automatic page dimensions and content that
might split across pages. A short inline label can use
`#box(move(dy: 2pt)[Down])` to offset the text without moving its baseline.

For a single aligned label such as the contact link above, the renderer
lays out the text once at the padded width. The link keeps its clickable
area. A stored value still validates its content when created, even if
the document never displays it.

A padded region may start with one left-aligned heading followed by a
paragraph. Keep it on one page with nonnegative padding and a single
column. PDF bookmarks and references target the inset heading.

A padded grid can align columns, draw shapes and preserve clickable links.
The top and bottom padding apply once around all rows. Automatic mode
delegates grids with repeated headers, cell fills or borders, and any
padded grid that could split across pages.

## Placing content without reserving space

`place` can overlay a short label, shape or image. The default vertical
position follows the text flow. Use `top`, `horizon` or `bottom` to anchor
to the content area instead. `dx` and `dy` accept lengths or percentages.
A fixed-size `rect` or `block` can use one simple placement as its body.

```typst
#place(top + right, dx: -3pt, square(size: 6pt, fill: red))
#place(bottom + center)[Draft]
Content starts at the usual top margin.
```

`#set place` shares defaults within a scope. Automatic mode calls Typst
for ambiguous spacing at a placement, automatic page dimensions and
unsupported combinations with columns.

Inside a line, `box(place(square(size: 6pt)))` overlays a simple shape
at the baseline with no advance. A word joiner can keep an annotation
attached to the following plain word.

```typst
#let mark(..args) = { box(place(..args)); sym.wj; h(0pt, weak: true) }
An annotated #mark(circle(radius: 3pt, fill: red), dy: -5pt) word.
```

Use a normal source space before the mark. The native joiner path takes
one mark in a short document, followed by a letter or digit in the same
Libertinus style. Styled boundaries, relative offsets and line wrapping
at the graphic use Typst.

## Floating content

Add `float: true` and a vertical alignment of `top` or `bottom` to
reserve space above or below the text. The default clearance is 1.5em.
A float that does not fit waits for a fresh page. Later floats wait
behind it, preserving the order within each group.

```typst
#place(top + center, float: true, clearance: 8pt)[*Weekly report*]
#place(bottom + right, float: true, rect(inset: 4pt)[Draft])
#lorem(80)
```

Single-column pages can mix top and bottom floats. A page with columns
can start with a full-width title using `scope: "parent"`. The title
reserves the same height in every column of that page.

```typst
#set page(columns: 2)
#place(top + center, float: true, scope: "parent", clearance: 2em)[
  *Field notes*
]
#lorem(150)
```

Automatic mode delegates floats inside other frames, later placements
across columns and combinations with line numbers, footnotes, multiple
page settings or vertical justification. [Floating figures](figures.md)
also support captions and references.

## Block layout

A `block` has no default outline or inset. Its body can include formatted
text or a direct `rect`, `square`, `circle` or `ellipse`. A percentage width
on that shape uses the block's available inner width. An inline `box` can
also wrap one of these shapes.

```typst
#block(width: 75%, inset: 6pt, fill: silver, spacing: 4pt)[Keep this note.]
#block(width: 100pt, fill: aqua, rect(width: 50%))
```

A full-width block can carry its own paragraph settings. A nested `pad`
reduces the available line width before wrapping. The surrounding text
regains its previous leading and alignment after the block.

```typst
#block(width: 100%, above: 1em, below: 1.2em)[
  #set text(size: 10pt)
  #align(center)[*Summary*]
  #v(0.4em)
  #pad(x: 2em)[
    #set par(justify: true, leading: 0.58em)
    A short opening paragraph sets the context for this example.
  ]
]
```

Use a single column and keep the padded paragraph on one page.
Padded text with more than eight lines, mixed graphics or changing
leading uses Typst.

Give `block`, `rect`, `square` or `box` a solid border on any combination of
sides. The `stroke` dictionary accepts `left`, `right`, `top` and `bottom`.
Use `x` for both vertical sides, `y` for both horizontal sides and `rest`
for unspecified sides. A side overrides its axis, which overrides `rest`.
For example, `#set rect(stroke: 2pt)` followed by
`#rect(stroke: (x: navy, y: teal), radius: 5pt)` inherits the thickness.

Square corners allow different widths or missing sides. For rounded
corners, use a single solid side or cover all four with equal thickness
and positive radii. With four unequal solid strokes, use one absolute
radius larger than the thickest stroke and at most half the shorter
side. Adjacent colors meet at the join between the inner and outer arcs.

A block with a specified width can contain unnumbered display equations
and text panels with explicit vertical gaps between sizes. This panel uses both.

```typst
#block(width: 100%, inset: 12pt, fill: white, radius: 7pt,
       stroke: (left: 4pt + navy, rest: 1pt + silver))[
  #text(size: 14pt, weight: "bold")[Estimate]
  #v(5pt)
  $ y = beta_0 + beta_1 x $
]
```

```typst
#block(width: 100%, stroke: (left: 2pt + navy), fill: luma(245),
       radius: 5pt, inset: (x: 1em, y: 0.5em))[
  *Check the units*
  #parbreak()
  Report the distance in kilometers.
]
```

`spacing` sets both vertical gaps. `above` and `below` override their own
side, with the larger gap winning between neighbors. `breakable: false`
keeps the frame together. At the top of a page an empty, breakable block
can also span up to 64 pages with an explicit height such as `150%`.

A block can hold up to 32 child blocks in vertical order.
A fixed-width body can also contain up to 32 horizontal separators. The
following note uses two background colors and a rule across the content.

```typst
#block(fill: navy, stroke: 2pt + navy, radius: 5pt, breakable: false)[
  #block(width: 100%, inset: 6pt, fill: navy, below: 0pt, radius: (top: 5pt))[
    #text(white)[*Collection*]
  ]
  #block(width: 100%, inset: 1em, fill: white, radius: (bottom: 5pt))[
    Bring the packing slip.
    #line(length: 100%, stroke: navy)
    Open until 5 pm.
  ]
]
```

The same layout works with simple titled notes from
`@preview/showybox:0.2.0`. To try a local copy, set `TYPST_PACKAGE_PATH`
to the directory containing `preview` and compile this source with
`--engine native`. Versions 2.x and more complex bodies can require Typst.

```typst
#import "@preview/showybox:0.2.0": showybox
#showybox(title: "Shipping", [Standard], [Express])
```

Automatic mode delegates mixed text and block siblings, deeper nesting and
paint that could overlap preceding text. Clipping, sticky blocks and content
that may split across pages also use Typst. This includes boxes in lists, in
justified text, after inline math on the same line or at an ambiguous wrap.
Use `--engine typst` for exact layout. Native PDF and SVG checks run
with `python3 scripts/test_tables.py`. Install Typst and PyMuPDF to include
the geometry comparisons.

## Text decorations

Use `underline`, `overline`, `strike` or `highlight` with short spans of
Libertinus Serif text. A `set` rule can establish defaults within a scope.

```typst
#set underline(stroke: navy)
The #underline[shipping label] needs a #highlight[signature].
#strike(stroke: red + 1pt)[Pickup] Delivery
```

Underlines and overlines skip glyph contours at the font's default position.
Use `evade: false` for an unbroken line. A custom `offset` with avoidance
enabled delegates to Typst if the line might cross a glyph. All three line
styles accept `extent`, `background` and a uniform `stroke`. Highlights support
`extent`, `fill`, a uniform `stroke` and `radius`, and named font metrics for
`top-edge` and `bottom-edge`. The default yellow highlight is translucent.

Decorations can be arguments to other functions. On a single text run,
they can also nest. For example, `#align(center, overline(underline[Title]))`
draws both lines after the letters. Nested backgrounds are drawn first,
starting with the innermost background.

Automatic mode delegates nested decorations across multiple runs,
wrapping decorations, complex style or
script changes, some sensitive glyph contours and decorations inside tables,
lists, headings, links, custom fonts or justified text. Use
`python3 scripts/test_decorations.py` to test geometry, paint order and
fallback. To check the bundled metric tables, run
`python3 scripts/generate_decorations.py /path/to/typst-assets-0.15.1 --check`
with fontTools 4.61.1.
