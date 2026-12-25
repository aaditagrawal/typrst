# Figures and captions

> This page describes the small renderer, `--engine native`. The default engine
> compiles these documents like Typst 0.15.1 does. Where the page says that a
> document is delegated to Typst, the small renderer refuses it.

By default a figure keeps its body and caption together. The native renderer centers
both and moves the whole figure to the next page when necessary.

```typst
See @route for the map and @timing for the schedule.

#figure(
  image("route.png", width: 70%),
  caption: [Meet by the east entrance.],
) <route>

#show figure.where(kind: table): set figure.caption(position: top)
#figure(
  table(columns: 2, [Stop], [Time], [Depot], [10 am]),
  caption: [Morning route],
) <timing>
```

- Use a supported local [image](images.md), [table or grid](tables.md),
  [block, rectangle or box](shapes.md) or short text. A direct call or a stored
  value like `#let map = image("route.png")` retains the source file's
  image path. Simple single-element bracketed bodies work too.
- For a long table in a single-column document, use
  `#show figure.where(kind: table): set block(breakable: true)`.
  Its header and footer can repeat. A one-line bottom caption can start
  the next page if it does not fit. Floating figures and top captions
  with this setting use the official compiler.
- Tables and code listings each have a separate counter. Other supported
  bodies use the figure counter. To create a separate sequence, pass a string `kind` and a
  plain `supplement` such as `kind: "map", supplement: [Map]`.
- Use `#set figure(numbering: "(i)", gap: 4pt)` for scoped defaults,
  or override options on an individual figure. A numbered figure
  increments the counter even without a caption. With `numbering: none`
  the counter stays unchanged. With `supplement: none` the caption
  omits the prefix but the counter still advances.
- `#set figure.caption(position: top)` puts captions first.
  `caption: figure.caption(position: bottom, [Route])` overrides the
  position locally. Common period, colon, space and dash separators
  work. `#show figure.caption: emph` and `#show figure.caption: strong`
  style the whole caption.
- Labels such as `<route>` go after the call. Forward and backward
  references use the same destination machinery as headings.

The native path handles English figures up to 256 lines or rows,
including the caption. Ordinary figures stay together and must fit
on a fresh page. Nested figures, complex transforms and unsupported
body or caption content delegate to Typst. Use `--engine typst` for
official layout and accessibility tags.

## Floating figures

On a single-column page, `placement: top` or `placement: bottom` reserves
space for the body, caption and clearance. The placement also works in
`#set figure`. Use `#set place(clearance: 1em)` to change the clearance
globally or a show-set rule to target figures.

```typst
#show figure: set place(clearance: 1em)
#figure(
  rect(width: 60pt, height: 24pt, fill: navy),
  caption: [Sample],
  placement: bottom,
) <fig>
See @fig.
```

Use `placement: auto` to choose the closer edge from the position where
the figure would have appeared. Place `#place.flush()` immediately
after floating content to keep the next paragraph behind pending figures.

The label refers to the source position in the text flow. The figure can
appear at a page edge or move to a later page. In a document with columns,
a figure at the start or immediately after an opening heading can use
`scope: "parent"` with top or bottom placement. Automatic mode delegates
[complex floating layouts](shapes.md#floating-content).

Run `python3 scripts/test_tables.py` and `python3 scripts/test_links.py`
with the release binary, Typst and PyMuPDF installed to check native PDF
geometry, annotations, SVG previews and fallback.

## Code listings

Use a raw block as a figure body for a numbered listing. The lines share a
left edge inside the centered block. The caption and cross-references use
the listing number, including for a block stored in a variable.

````typst
See @example for the complete program.

#figure(
  ```cpp
  #include <iostream>
  int main() {
    std::cout << "Hello!";
    return 0;
  }
  ```,
  caption: [A short C++ program],
) <example>
````

Blood highlights a subset of ASCII code in the default theme. Use a
language on a fence, pass `lang` to `raw`, or inherit it from `#set raw`.
An explicit `lang: none` clears an inherited language.

```typst
#set raw(lang: "typc")
The value `"self"` selects the current shape.
#raw("fn main() {}", lang: "rust")
```

| Language | Examples supported by the native highlighter |
| --- | --- |
| `cpp` | Includes, basic keywords, decimal literals, strings, calls and line comments |
| `rust`, `rs` | Functions, primitive types, simple generics, common macros and format fields |
| `html` | Tags, quoted attributes, named entities and single-line comments |
| `typc` | Typst code expressions, strings, lengths, calls, and simple bindings |

Use Typst for complete language grammars. The native lexers delegate
multiline tokens, code that needs wrapping, embedded scripts and styles,
and many context-dependent constructs. Some unusual token sequences can
still receive different colors. Plain raw text keeps its tab expansion
and indentation rules.

## Scoped figure styles

Use a show-set rule to target figures, captions, or a particular kind.
For example, this centers table captions on two lines above the table.

```typst
#show figure: set block(spacing: 6pt)
#show figure.caption: set text(9pt)
#show figure.where(kind: table): set figure(numbering: "I")
#show figure.where(kind: table): set figure.caption(
  position: top, separator: [\ ],
)
#show figure.caption.where(kind: table): smallcaps
#figure(table(columns: 2, [Stop], [Time]), caption: [Schedule])
```

A matching show-set rule takes precedence over surrounding defaults.
Explicit fields on a figure or caption take precedence over both.
The native path supports horizontal alignment, text size, color and
weight, block spacing, and numbering and supplements by kind. Caption
alignment is relative to the width of the wider of body and caption.
Simple wrappers such as `align.with(left)` and `text.with(9pt)` work,
as do plain small caps captions and `it => text(9pt, it.body)` to show
only the caption body. Symmetric horizontal caption padding requires
a centered single line that fits. More complex callbacks delegate.

## Measuring repeated figures

A direct element inside `figure(...)` goes straight to layout. Storing
an element separately requires validation at construction, even when
it is never rendered. To measure the direct path on a deterministic
input from the repository root, run

```sh
work=$(mktemp -d)
python3 - "$work" <<'PY'
from pathlib import Path
import sys
sys.path.insert(0, "scripts")
from test_images import png

root = Path(sys.argv[1])
(root / "a.png").write_bytes(png())
image = 'image("a.png", width:72pt)'
for filename, body in [("main.typ", image), ("paren.typ", f"({image})")]:
    (root / filename).write_text("\n\n".join(
        f'#figure({body},caption:[Sample {i}])' for i in range(120)
    ), encoding="utf-8")
PY
bin="$PWD/typrst"
(cd "$work" && "$bin" bench main.typ -n 13 --json &&
  "$bin" bench paren.typ -n 13 --json)
```

The parenthesized expression takes the general expression path with
separate element validation. The two inputs produced byte-identical
native PDF and SVG outputs. In eleven alternating batches on a single
Linux x86-64 CPU using Blood 0.0.20 at `--release --opt 2`, median
composition was 311 µs for the direct form and 2,405 µs for the
parenthesized expression. Allocations were 285 and 4,005 respectively.
The timings exclude CLI startup and serialization. File paths, machine
load and image sizes affect these numbers.
