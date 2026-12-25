# Tables and grids

> This page describes the small renderer, `--engine native`. The default engine
> compiles these documents like Typst 0.15.1 does. Where the page says that a
> document is delegated to Typst, the small renderer refuses it.

The native engine supports rectangular text tables and grids. This table shades
its first row and aligns numbers at the right edge. The grid leaves a gap
between columns and uses a repeating color palette.

```typst
#show table.cell.where(y: 0): strong

#table(
  columns: (1fr, auto, auto),
  align: (left, right, right),
  inset: (x: 7pt, y: 4pt),
  fill: (_, y) => if y == 0 { rgb("#e5edf5") },
  table.header([Route], [Loads], [Hours]),
  table.hline(stroke: 1.5pt + navy),
  [West], [12], [6.5],
  [East], [9], [5.0],
)

#grid(
  columns: (1fr, 1fr), column-gutter: 8pt, row-gutter: 4pt,
  fill: (luma(240), none),
  [Mon], [Open],
  [Tue], [Closed],
)
```

Set defaults within a scope using `#set table(...)` or `#set grid(...)`.
For example, `#set table(columns: 2, stroke: 0.5pt + navy)` followed by
`#table(stroke: red, [Date], [Total])` keeps the width and changes the
color. Insets inherit unspecified sides. A new `gutter` overrides both
directions from an earlier rule.

## Native options

- Use content blocks, strings or `none` as cells. Wrap numbers in brackets,
  as in `[12]` or `[#total]`. Rows grow to fit their content by default.
  Give `rows` a count, a height, or a sequence such as `(auto, 22pt)`.
  Additional rows repeat the last size. A fixed height can let tall
  content extend outside its row.
- Use zero-based `x` and `y` to place a cell in a particular slot.
  With only `x`, placement searches down the column. With only `y`,
  it searches across the row. For example,
  `#grid(columns: 2, grid.cell(x: 1, y: 1)[D], [A], [B], [C])`
  displays A and B above C and D.
- Import `cell`, `header`, `hline` or `vline` explicitly from `table` or
  `grid` and call them inside the matching parent. For example,
  `#import table: cell as td, header` lets you write
  `#table(columns: 2, header([Name], [Qty]), td(inset: 2pt)[Tea], [4])`.
  Wildcard imports of these constructors delegate to Typst.
- Use `table.cell` or `grid.cell` for a local `align`, `fill`, `inset` or `colspan`.
  Omitted inset sides inherit the table setting. Combining a custom cell
  inset with row spans or size-changing cell rules delegates to Typst.
  For example, `#table(columns: 2, table.cell(colspan: 2, align: center)[Total], [Cost], [12])`
  centers the title across both columns. A merged cell hides the internal
  borders. Selectors and callbacks use the coordinates of its first slot.
  Each axis inherits its alignment separately, so `align: right` preserves
  a row's vertical alignment.
- `rowspan` merges a cell vertically across automatic rows. A label must
  fit the height supplied by the other cells. For example, this label
  rotates through 90 degrees and centers between the two rows.

  ```typst
  #table(columns: 2,
    table.cell(rowspan: 2, align: horizon,
      rotate(-90deg, reflow: true)[kg]),
    [12], [18],
  )
  ```

  A spanning label can fit on the first sheet while its background
  continues beneath a repeated header. The native engine checks the
  actual page break before export. Multiline spans, merges across both
  axes, and spans combined with gutters or custom border rules use Typst.
- Top-level cells can mix text, inline boxes, blocks, unnumbered equations,
  images, lines and basic shapes. For example, `#grid(columns: 2, rows: 2em,
  align: horizon, circle(width: 1em, fill: blue), $ x^2 $)`. Horizontal
  percentage lengths use the column width after padding. A fixed row
  provides the height for relative sizing. A breakable block in that row
  receives the space left after preceding lines. Content that needs a
  cell to split across pages uses Typst.
- Cells can contain lists and unpainted grids. The outer column must
  supply the inner grid's width, for example `1fr` or `5cm`. The inner
  grid can have its own automatic tracks, alignment, merged cells and
  gutters. Tables with `stroke: none` work the same way. Inner borders,
  fills, headers and layouts that need to split a cell use Typst.
- Cells without a table or grid header can contain external links. For
  example, `#grid(columns: 2, [Contact], [#link("mailto:hi@example.org")[Email]])`
  places a clickable label in the second column. The PDF annotations follow
  wrapped lines, alignment and local text sizes. Internal destinations and
  links in tables with headers use Typst in automatic mode.
- `columns` accepts a count from 1 to 1024 or tracks such as `auto`, `6em`,
  `35%` and `2fr`. Positive fractions divide the space left after other tracks.
- `align` accepts `left`, `start`, `center`, `right`, `end` or `auto`. Combine
  a horizontal setting with `top`, `horizon` or `bottom` for vertical
  placement in a row. For example, `align: (left + top, right + horizon)`
  centers the second column vertically. Arrays of alignments
  and fill colors repeat across each row. `#align(center)[#table(...)]`
  centers the table and its cells. Use `align: left` to override the cell
  alignment while keeping the table centered.
- Functions for `fill` and `align` take zero-based column and row indices,
  including missing cells at the end of the last row. For example,
  `align: (x, y) => if y == 0 { center } else { right }` centers the first
  row and right-aligns the rest.
- `fill` accepts `none` or a color, including an alpha channel. For example,
  `fill: (rgb("239dad50"), none)` shades alternate columns. The PDF writer
  applies the opacity to the cell interior, preserving text and border colors.
- Put one or more complete rows in a leading `table.header` or `grid.header`.
  Those rows repeat on the next page unless you set `repeat: false`. The
  native engine draws these headers in PDF and SVG for tables without gutters.
  Use `--engine typst` for tagged table headers.
- A single complete `table.footer` or `grid.footer` row can end a
  single-column table or grid. It repeats by default. With `repeat: false`
  it appears only at the end. Repeated rows share the original text,
  kerning and column widths in PDF and SVG. Use automatic row heights
  and simple strokes without gutters. Linked cells, graphics and row
  spans with footers use the official compiler.
- Select cells by their original zero-based `x` and `y` coordinates.
  `#show grid.cell.where(x: 0): set text(style: "italic")` changes the
  first column. Native transforms include `strong`, `emph`, `smallcaps`
  and simple `set text` rules. A conditional transform can compare
  `it.x` and `it.y` to integers and return the cell in both branches.
  Relative geometry such as an `em` inset combined with
  a size-changing cell rule goes to Typst.
- Tables start with a 1 pt black `stroke` and 5 pt `inset`. Grids have neither.
  Use a width, a color, a combination like `0.5pt + navy` or `none` for a
  uniform stroke. An inset can be a length or a dictionary. Individual sides
  override `x` and `y`, which override `rest`.
- On a single page, use a stroke dictionary such as `(x: none)` to
  suppress vertical rules or supply a palette of strokes by column.
  A fixed dictionary inherits unspecified sides. A function such as
  `(_, y) => if y == 0 { (bottom: 1pt) }` supplies all borders for a
  cell, drawing just a rule below the first row in this example.
  A local `table.cell(stroke: ...)` can override the table stroke.
  If both cells style a shared edge, its right or lower neighbor wins
  ties. Explicit lines take precedence.
- `table.hline`, `table.vline` and the corresponding `grid` functions override
  individual boundaries. Set `y` for a horizontal line or `x` for a vertical
  one. Limit a line to a range using `start` and an exclusive `end`. Set
  `stroke: none` on the line to remove a border. A rule such as
  `#set table.hline(stroke: 0.6pt)` changes subsequent line defaults.
- Set `gutter` or override either direction using `column-gutter` and
  `row-gutter`. On a single page, cells can have borders and a header
  alongside these gaps. A fixed gutter gives each cell its own borders,
  even at `0pt`. For example, `row-gutter: (3pt, auto)` separates the
  first two rows and joins subsequent rows. Explicit line overrides
  combined with gutters use Typst.
- Positive fractional column gutters divide the space left after auto and
  fixed columns with other fractional tracks. A single row can use
  `gutter: 1fr`. For multiple rows use `column-gutter: 1fr` with a fixed or
  automatic row gutter.
- In fixed-height cells, percentages in `v` use the space inside the
  insets. Weak gaps collapse, and positive fractions such as `#v(1fr)`
  share the remaining height. Automatic rows with fractional spacing,
  overfull fractions, and mixed graphics and fractions use Typst.

Ordinary rows can continue onto the next page. Automatic mode delegates empty
tables, fractional row heights, complex cell
styles and rows that may need to split. Use `--engine typst` for tagged PDFs or exact
layout. Run `python3 scripts/test_tables.py` to exercise native routing, PDF
layout and SVG fills. PDF comparisons require Typst and PyMuPDF.

## Turning a whole table

A quarter turn with `reflow: true` lays out a table or grid using the
available column height for its width. The result stays together as one
block, with selectable text and vector rules in PDF and SVG.

```typ
#rotate(-90deg, reflow: true, table(
  columns: (1fr, auto),
  table.header([Item], [Price]),
  [Notebook], [7.50],
))
```

Use a fixed page size and a table that fits after rotation. Nested
graphics, row spans, linked cells and other angles use the official
compiler.

## Measuring the layout change

One temporary document stores all cells of a table. Auto columns can reuse
their measured glyphs when a single line fits the final width. Centered
and right-aligned cells translate the measured line by the change in
available space. A narrower column triggers layout at its actual width. Each
new build measures its own input.

This command generates 180 rows and reports in-process timings and allocations.

```sh
work=$(mktemp -d)
python3 - > "$work/orders.typ" <<'PY'
cells = []
for i in range(180):
    state = ("Active", "Delayed", "Open", "Shipped")[i % 4]
    cells.extend((f"Item {i+1}", state, f"{i*7%100}/100", f"USD {i*17+109}"))
print("#table(columns:4,\n" + ",\n".join(f"[{c}]" for c in cells) + ")", end="")
PY
./typrst bench "$work/orders.typ" -n 29 --json
```

In a paired Linux x86-64 run with Blood `--release --opt 2`, the median of
nine batches on one CPU fell from 664 to 272 µs for composition and from
715 to 332 µs overall. The previous implementation laid out auto cells twice
in separate documents. Its 5,793 allocations fell to 33, and the five-page
native PDFs were byte-identical. Times depend on the machine and build.
