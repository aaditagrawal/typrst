# Page settings and numbering

> This page describes the small renderer, `--engine native`. The default engine
> compiles these documents like Typst 0.15.1 does. Where the page says that a
> document is delegated to Typst, the small renderer refuses it.

Page rules can override individual sides. This example keeps the original
top and bottom margins while changing both horizontal margins.

```typst
#set page("a5", margin: 18mm)
#set page(
  margin: (x: 15mm),
  header: [#align(right)[*Résumé*]],
  numbering: "1 / 1",
  number-align: center,
)
= First section
Page one.
#pagebreak()
= Second section
Page two.
```

The native engine resolves percentage margins against the page width or
height and `em` lengths against the root text size. It supports fixed
dimensions, named paper sizes, `flipped` and opaque fills.
Single-line running text can use both alignment axes.
`header: align(right + horizon)[Quarterly report]` aligns the title to
the right and centers it vertically inside the available header area.

## Print bleed

Use `bleed` to extend a fixed-size page past its trim edge. A uniform
length or a dictionary of `top`, `bottom`, `left`, `right`, `x`, `y` and
`rest` values can combine absolute, percentage and em lengths. Each new
bleed setting replaces the previous one. Unspecified sides become zero.
Automatic page sizes and binding-relative sides require the Typst engine.

```typst
#set page(
  "a5", margin: 12mm, bleed: 3mm,
  background: rect(width: 100%, height: 100%, fill: aqua),
)
= Page with a full background
The text stays within the trimmed page.
```

The PDF media box includes the extra area. The trim box marks the finished
page. Backgrounds and foregrounds fill the larger sheet. Body text, headers
and footers keep the same distance from the trimmed edges. The stacked SVG
preview crops each page at the trim box.

## Page size and section changes

Use `#page` to put a block on its own sheet. The block can span several
pages. The previous settings resume after the block. A new `#set page`
starts a section with the settings that follow it.

```typst
#set page("a5", margin: 14mm, numbering: "1 / 1")
= Introduction
Portrait text.
#page(flipped: true)[
  = Wide material
  #table(columns: 3, [Item], [Quantity], [Cost], [Paper], [10], [15])
]
Back to portrait.
#set page(width: auto, height: auto, margin: 5pt, numbering: none)
$ a^2 + b^2 = c^2 $
```

An automatic width fits the widest line, list or frame on each page.
An automatic height includes the content and any trailing vertical space.
Percentage margins on an automatic axis resolve to zero. The PDF media
box has a three-point minimum in both directions. The stacked SVG preview
uses the actual size of each sheet and a ten-point gap between sheets.

`#page[]` creates an empty page. A weak break (`#pagebreak(weak: true)`)
separates content without forcing an extra blank page at either end.
The default strong break can create blanks, including one at the end of
the document. For two-sided layouts, use `#pagebreak(to: "odd")` or
`#pagebreak(to: "even", weak: true)`. The renderer counts physical pages
after grouping columns and includes any inserted blank in the global
page total. Counters and cross-references span section boundaries.
Automatic mode uses Typst for multi-column pages with automatic dimensions,
page rules inside layout containers and unsupported contextual styles.

## Line numbering

Use `#set par.line` to number lines after pagination. Numbering continues
across pages by default. This example restarts at one on each page and
marks the first line and every fifth line.

```typst
#set page(margin: (left: 3em))
#set par.line(
  numbering: n => if n == 1 or calc.rem(n, 5) == 0 { n },
  numbering-scope: "page",
  number-clearance: 0.8em,
)
#lorem(80)
```

Use a numbering pattern such as `"I"` or `"1."` for regular labels.
Set `number-margin` to `right` to place them on the other side.
`number-align` aligns labels within the width of the widest label on
the page. To skip figure lines, use
`#show figure: set par.line(numbering: none)`. Footnote text participates
in the counter. Display equations have separate numbering.

The native path supports single-column flows and simple label callbacks.
Multiple page sections, positioned content, complex labels and unsupported
label fonts go through the official engine in automatic mode.

### Weak vertical spacing

`#v(5pt, weak: true)` replaces the usual gap between paragraphs or
blocks. Adjacent weak spaces keep the largest distance. The space
disappears at the start and end of a page. Automatic mode delegates
negative or fractional weak spaces and nested layouts.

## Footnotes

Footnote markers attach to the previous word even when separated by a
space. A label lets later references reuse an entry. Both the marker and
the entry link back to each other in the native PDF and stacked SVG.

```typst
#set page("a5", margin: 18mm, numbering: "1 / 1")
#set footnote(numbering: "1")
#set footnote.entry(
  indent: 1em, gap: 0.5em, clearance: 1em,
  separator: line(length: 30%, stroke: 0.5pt),
)
#show footnote.entry: set text(9pt)
Our data came from a survey. #footnote[
  See the #link("https://example.org")[study protocol].
]<survey>

The same survey @survey supplied the follow-up data.
```

The native engine reserves room for entries as the body fills each
page. It keeps a single counter across pages. Use `@survey` for the
original marker style or `#footnote(<survey>, numbering: "i")` to give a
reference its own numbering pattern. `#show footnote: set text(red)`
colors the markers in the body. `#set footnote.entry(separator: none)`
hides the rule. Use `#set footnote.entry(separator: repeat[.])` for
a row of dots in the body text size above the entries on each page.

A footnote can refer to text, numbers and simple formatted content
declared earlier, such as `#let source = [*Journal* 41]` followed by
`#footnote[See #source.]`. Each entry keeps the values in scope where
its marker occurs. The renderer measures literal entries once per
layout pass, after composing the body.

The native path handles up to 512 entries in ordinary left-aligned text
with a fixed page size and one column. Auto mode delegates a document
when an entry must split, when footnotes are nested or when a layout
such as a table cell, page section or justified paragraph needs Typst's
footnote placement.

## Vertical layout and indentation

Use `#v(1fr)` to allocate the remaining height on a page. Two equal
fractions around a title center it. With unequal weights, the larger
fraction gets proportionately more space. Fractions absorb ordinary
paragraph spacing at that boundary. Fixed lengths still take up room.

```typst
#set page("a5", margin: 18mm)
#align(center)[
  #v(1fr)
  *A short report*

  Notes from the field
  #v(1fr)
]
#pagebreak()
#align(center + horizon)[Copyright 2026]
#pagebreak()
#set par(first-line-indent: 1.5em, justify: true)

The first paragraph has no indent.

The second paragraph starts with an indent. Only its first line moves.
```

Vertical alignment advances from top to `horizon` to bottom as the page
fills. A page break resets that progression. Fractional spacing takes
precedence on pages using both features. Automatic mode delegates some
combinations with placed figures or repeated table headers.

For an indent on every left-aligned paragraph use
`#set par(first-line-indent: (amount: 1em, all: true))`. The ordinary
length form applies to consecutive paragraphs. An automatic page break
within a paragraph never introduces another indent.

Use `#set par(hanging-indent: 1em)` to inset the continuation lines.
The two indents can be used together, including in justified prose.
Use `body-indent` on lists to control the space after their markers.

## Space around blocks

```typst
#set block(spacing: 0.75em, above: 1em)
Opening paragraph.

#block[An example.]

#block(above: auto)[A second example.]
```

`spacing` sets both sides. `above` and `below` override each side
individually. An explicit gap replaces ordinary paragraph spacing,
even if it is smaller. Two adjacent explicit gaps use the larger one.
Lengths can combine absolute units and `em`. The latter follows the
text size at the block. Set either side to `auto` to restore its
default. More general global block settings can require Typst.

## Line breaking

Use `#par(justify: true)[...]` to set the options of one paragraph.
The constructor ends any preceding paragraph and starts a new one
after its body. Use `#linebreak()` for a forced break inside the body.
For example, `#box(width: 50%, par(justify: false)[Alice and Bob])`
gives the author text half the available width.

The default `linebreaks: auto` chooses the last fitting break in ragged
text and the lowest-cost sequence of breaks in justified text. Select
`"simple"` or `"optimized"` explicitly to make this choice independently
of justification. Hyphenation still follows `justify` unless set on
`text`.

```typst
#set par(
  justify: true,
  linebreaks: "optimized",
  justification-limits: (spacing: (min: 85%, max: 130%)),
)
#set text(costs: (hyphenation: 250%, runt: 0%))
#lorem(70)
```

This increases the cost of a hyphen and removes the penalty for a
one-word last line. For page breaks, zero `orphan` or `widow` cost
allows a single first or last line on a page. Set costs before the
paragraph. Native spacing limits take percentage pairs. Custom
character-level stretching and shrinking can require Typst.

## Columns

Use `columns` on the page to flow the body across columns. The default
gutter is 4% of the available width. A separate `#set columns` before
content can change it. Headers, footers and page numbers still span the
whole page.

```typst
#set page(columns: 2, numbering: "1 / 1")
#set columns(gutter: 12pt)
#lorem(20)
#colbreak()
This starts the next column.
#pagebreak()
This starts a new page.
```

For a short section within a page, use `#columns(2)[Left. #colbreak() Right.]`.
A fixed-width rectangle can also contain a direct `columns` call. The native
engine supports up to 64 columns. Automatic mode uses Typst for floating
objects, tables that split across columns, and local column groups spanning
multiple pages or using mixed text sizes across lines.

Plain headers and footers inherit an initial `#set align`. Use an explicit
`#align` inside a header or footer for an independent alignment.

## Patterns and placement

| Setting | Result |
| --- | --- |
| `numbering: "1"` | Current page in decimal |
| `numbering: "— 1 —"` | Decimal number surrounded by em dashes |
| `numbering: "i / i"` | Lowercase Roman current and total, for example `ii / iv` |
| `numbering: "1 of 1"` | Decimal current and total |
| `number-align: right + top` | Number in the upper right margin |
| `footer: none` | Suppress content in the footer, including automatic numbers |
| `footer: auto` | Restore automatic footer content |

The first pattern symbol selects the page number and the second selects the
total. Symbols are `1`, `i`, `I`, `a` and `A`. Native Roman numerals go through
3,999. PDF viewer labels use the current page and omit the total.

Numbers default to the bottom center. Use `left`, `center` or `right` with
`top` or `bottom`. A vertical alignment alone starts at the left. An explicit
header or footer replaces the automatic number in that margin. Single-line
headers and footers can contain simple styled text and `#align`. A single
fractional spacer between two pieces of text pushes them to opposite
edges, as in `header: [_Thesis_ #h(1fr) Academy]`. Adjust
`header-ascent` and `footer-descent` with a length or a percentage of their
respective margin. Both default to 30%.

A direct `rect` in a margin resolves percentage width and height against
that header or footer. With `background` and `foreground`, the reference
area is the full fixed-size page. Text, images and simple shapes center
on the sheet, independently of asymmetric body margins.

```typst
#set page(
  background: rotate(24deg, text(18pt, fill: rgb("ffcbc4"))[*DRAFT*]),
  header: [Working notes], numbering: "1 / 1",
)
```

Static page layers are laid out once per section. A background paints
before the header, a foreground after the footer. Dynamic layers,
automatic page sizes and layers combined with footnotes use Typst.

For an image header, give the logo a horizontal alignment. A conditional
header can use the current page's dimensions, horizontal padding and
an optional separator rule. The image and rule must fit the margin.

```typ
#let logo = image("logo.svg", width: 35%)
#set page(margin: (y: 24mm), header: context {
  if counter(page).get().first() == 1 { align(center, logo) }
  else [
    #pad(right: -1em)[#align(end, image("logo.svg", width: page.width / 5))]
    #line(length: 100%, stroke: 0.4pt)
  ]
})
```

For a letterhead, use one static `stack` with a short label or logo on each
side. A separator can follow it with an optional `v` gap. This example
needs a local `logo.svg` in the document directory.

```typst
#set page(
  margin: (x: 1in, top: 70pt, bottom: 1in),
  header-ascent: 16pt,
  header: [
    #stack(dir: ltr,
      align(bottom + left, stack(spacing: 2pt, "College", "Mathematics")),
      align(bottom + right, move(dy: 2pt, image("logo.svg", height: 25pt))),
    )
    #v(-4pt)
    #line(length: 100%, stroke: 0.4pt)
  ],
)
#set heading(numbering: "P1.")
= Exercises
```

The stack and separator must fit the remaining margin. The renderer
measures them once per applicable layout and reuses the image resource
in the PDF. Custom outer shape or paragraph spacing rules, overflowing
headers and complex combinations use Typst in automatic mode.

Headers and footers can branch on either the physical sheet number
(`here().page()`) or the displayed counter (`counter(page).get().first()`).
Use an integer comparison, `calc.odd` or `calc.even`. An optional `else`
supplies the other branch. The renderer reuses static margins when
their content, dimensions and style agree.

```typst
#set page(
  numbering: "i",
  header: context if here().page() == 1 [First page] else [Report],
)
Preface
#pagebreak()
#set page(numbering: "1 / 1")
#counter(page).update(1)
Chapter one
#pagebreak()
Chapter two
```

A computed header can look up body headings after pagination. The example
leaves the header empty on each chapter's first page, then prints the
chapter name and physical page number on subsequent pages.

```typst
#set page(header: context {
  let i = here().page()
  if query(heading).any(h => h.location().page() == i) { return }
  let previous = query(selector(heading).before(here()))
  if previous != () {
    grid(
      columns: (1fr, 10fr, 1fr),
      align: (left, center, right),
      [], previous.last().body, [#i],
    )
  }
})
= Notes
First page
#pagebreak()
Second page
```

A header precedes its page's body. A footer follows it. `query(heading)`,
`query(metadata)` and queries for a standalone metadata label can use
`before(here())` and `after(here())` on a selector. Read a matched heading's
`level` or simple text `body`, or use `location().page()` for either kind of
match. Other fields, ambiguous labels and indexes above 256 elements use
Typst. A margin grid must have one row of single-line text cells,
positive fractional column widths and enough room in the margin.

A header or footer can select a standalone marker by its string value.
An absent marker yields an empty match list. The same margin can format
the logical page number and total inside an aligned text element.

```typst
#let marked(name) = query(metadata.where(value: name)).any(
  el => el.location().page() == here().page(),
)
#set page(footer: context {
  if not marked("cover") {
    align(center, counter(page).display("1 / 1", both: true))
  }
})
#metadata("cover")
Title
#pagebreak()
Body
```

The marker may also come from a variable or a contextual expression.
Keep the marker outside paragraphs and use strings of at most 1,024
bytes for margin lookups. Complex selectors use Typst.

A positive counter update at a page boundary changes the displayed
number and PDF label. A two-symbol pattern uses the final counter
value as the total. In this example the two chapters display `1 / 2`
and `2 / 2` on physical sheets two and three. Page destinations and
`here().page()` still refer to those physical sheets.

You can also use `#counter(page).step()` or an update such as
`#counter(page).update(n => n + 5)` at a page boundary. A relative update
runs when the previous section’s page count is known. The result must be a
positive integer or a single-element array containing one. Multiple
unresolved changes at the same boundary go through Typst.

Typrst lays out numbers after counting the pages and checks the result
before writing either file.
Automatic mode delegates multiline margins, counter callbacks and unsupported
patterns to Typst. Run `python3 scripts/test_pages.py`
to check PDF and SVG output. PDF geometry comparisons use Typst and PyMuPDF.

## Page-sized blocks

For slides or a title page, an unpainted `block` can fill the content
region of a fixed-size, single-column page. Center a narrower block
vertically and anchor a label to the bottom of the sheet.

```typst
#set page(width: 320pt, height: 180pt, margin: 12pt)
#block(width: 100%, height: 100%)[
  #align(center + horizon)[
    #block(width: 220pt)[#text(24pt)[Field Notes]]
  ]
]
#counter(page).update(0)
#pagebreak()
#block(width: 100%, height: 100%)[
  Observations
  #place(bottom + right)[#context counter(page).display("01")]
]
```

An integer counter update after a full unnumbered page applies at the
immediately following break. Here the second sheet displays `01`.
Typrst checks the placement against final pagination. Automatic mode
uses Typst when the block would share a page or overflow, when there
is content between the update and the break, or when a placed label
needs a total page count.

## Page references

```typst
#set page(numbering: "i", supplement: [p.])
= Preface <preface>
See #ref(<results>, form: "page").

#set page(numbering: "1 / 1")
#counter(page).update(1)
= Results <results>
#set ref(form: "page")
Back to @preface.
```

The links read “p. 1” and “p. i”. The custom supplement stays in scope
across the change of numbering scheme. Page references take the
target's logical number, omitting the surrounding punctuation and total.
The destination still points to the physical sheet. A target needs page
numbering even if its heading or figure is unnumbered.

The native engine accepts literal labels on headings, figures, display
equations and simple text items. A reference can use a plain supplement,
`none` or `auto`. Changing a reference can reflow the document, so the
engine checks the resulting page numbers after each layout. If they have
not stabilized by the fifth layout, automatic mode delegates the entire
document. Run `python3 scripts/test_links.py` to compare text positions,
link rectangles and destinations with Typst.

Use a supplement callback to vary the label by target kind. A
`ref.where` selector can restrict the rule to normal or page references.
Options on the reference itself take priority over the rule.

```typst
#set heading(numbering: "1.")
#show ref.where(form: "normal"): set ref(supplement: el => {
  if el.func() == heading { "Chapter" } else { "Item" }
})

= Overview <intro>
See @intro, or @intro[Part] for a local override.
```

For headings and equations, a transform can keep the original reference
or link to the target's full counter display, including punctuation.
The following renders a clickable “(1)” when the equation uses
`numbering: "(1)"`. Rich supplements and other custom content need Typst.

```typst
#set math.equation(numbering: "(1)")
#show ref: item => {
  let target = item.element
  if target == none or target.func() != math.equation { return item }
  let loc = target.location()
  link(loc, counter(math.equation).display(at: loc))
}

See @result.
$ a + b = c $ <result>
```

For a link to a fixed point, write `#link((page: 2, x: 12pt, y: 3cm))[Details]`.
Pages start at one and count physical sheets, even when the displayed
page number restarts. Typst opens the page ten points above the given
vertical coordinate, stopping at the top. Only absolute length components
contribute to these positions. A page outside the document delegates.

## Tables of contents and lists of figures

`#show heading: none` suppresses the visible heading but keeps its
numbering, bookmark and outline entry. The link points at the next
block, or the end of the preceding block for a trailing heading. In
ordinary prose on one line the bookmark follows the pending space.
Wrapped destinations, page boundaries and multi-column layouts may
need Typst.

An outline uses the previous layout's page numbers. Each entry links to
the corresponding heading, table or figure. The renderer recomputes
the numbers after laying out the entries, including any page breaks
introduced by the outline itself.

During these layout passes, the renderer can reuse up to 8 MiB of
validated image and font data from the preceding pass. It still resolves
each image path under the current document or package root, selects
the fonts for the current text and rebuilds the page contents. A new
build reopens the asset files. The disk index holds only font metadata.

```typst
#set heading(numbering: "1.")
#outline(depth: 2)
#outline(title: [List of Tables], target: figure.where(kind: table))

#pagebreak()
= Results
== Trials
#figure(
  table(columns: 2, [Trial], [Value], [A], [17]),
  caption: [First measurements],
)
```

Use `target: figure` for all figures or `figure.where(kind: image)` to
select the image category. Lists may precede or follow their figures.
Short plain entries support automatic or fixed indentation, depth limits
and localized titles. For example, `#set text(lang: "fr")` makes the
default title “Table des matières”. Use `#outline(title: "Sommaire")`
to replace it or `#outline(title: none)` to omit it.

Use `#show outline.entry.where(level: 1): set block(above: 1.2em)` to
separate top-level entries. The rule supports `above`, `below` and
`spacing`. Omit the level filter to apply the rule to all entries.

To keep the indentation, numbering and link but omit the page number and
leader, use this form. It also accepts the level filter above.

```typst
#show outline.entry: it => link(
  it.element.location(),
  it.indented(it.prefix(), it.body()),
)
```

By default dots connect each entry to its page number. Use
`#set outline.entry(fill: line(length: 100%))` for a solid line
or `#set outline.entry(fill: repeat(gap: 0.2em)[·])` for centered dots.
Use `#set outline.entry(fill: none)` to leave the gap empty.
Entry rules can select a level, add weak vertical space and make
both the title and number bold. For example

```typ
#show outline.entry.where(level: 1): set outline.entry(fill: none)
#show outline.entry.where(level: 1): it => {
  v(0.7em, weak: true)
  strong(it)
}
```

The renderer measures leaders in the selected typeface. Installed fonts currently
support only periods as repeated marks. Automatic mode delegates
wrapped entries, complex selectors, styled captions, unsupported
locales and fonts, ambiguous digit mappings without leaders, multi-glyph
fillers and ambiguous exact fits between
the leaders and page number. The same five-pass limit applies to page
references and outlines.
