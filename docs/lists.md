# Lists and terms

> This page describes the small renderer, `--engine native`. The default engine
> compiles these documents like Typst 0.15.1 does. Where the page says that a
> document is delegated to Typst, the small renderer refuses it.

The native renderer groups adjacent items of the same kind, including
continuations indented under their item. A blank line can turn a tight
list into a loose one. Nested lists use their own markers and columns.
Returning to the outer level restores its counter and indent.

In a top-level item, `#align` can align the body while leaving its marker
in the marker column. For example, `- #align(right)[Total]` puts the text
at the right edge of the available width. The body must occupy the item
by itself. Mixed blocks or nested alignments can require Typst.

```typst
#set enum(numbering: "1.a.i)", full: true)
+ Preheat the oven
+ Prepare the dough
  + Mix the dry ingredients
  + Add water
    + Stir
    + Rest
+ Bake

#set list(marker: ([•], [--], [+]))
- Vegetables
  - Carrots
  - Peas
- Grains

/ Proof: Allow the dough to rise.
/ Knead: Fold and press the dough repeatedly.
```

A numeric marker sets the current value. The next `+` continues from
there. `start` accepts an integer or `auto`. For a reversed list, automatic
numbering starts at the number of items. Roman and alphabetic labels use
the same formatter as heading numbers. Set `full: true` to include parent
numbers in nested items.

```typst
#enum(numbering: "i.", reversed: true)[Gold][Silver][Bronze]

#enum(enum.item(1)[One], [Two], enum.item(10)[Ten], [Next])

#terms(
  terms.item([Width], [The horizontal extent.]),
  terms.item([Height], [The vertical extent.]),
)
```

Use `indent`, `body-indent`, `spacing` and `tight` to change the layout.
Terms use `hanging-indent` instead of `body-indent`. Use `number-align`
for enumerations or `marker-align` for bullets. For an item split across
two pages, vertical alignment applies to the first fragment.

With `#set par(justify: true)`, ordinary bullet and numbered item
bodies use the paragraph line breaker. The marker and the gap after
it stay fixed while the spaces between words stretch or shrink.

## Implementation and limits

Numbered markup is scanned ahead for the widest label at each level.
The [numbering plan](../blood/list_nested.blood) holds the glyphs and
kerning pairs in shared buffers. The renderer can copy a shaped label
into place without formatting the same number twice. On pages with
automatic width, fragments of a list keep the widest item in the group.
This avoids shifting a short last item when it moves to a new page.

The native path supports up to eight nested child scopes and up to
16 markers in a marker sequence. Available bullets include `•`, `–`, `—`,
`→`, `+`, `‣` and `-`. Custom functions, irregular indentation, complex
list bodies, nested term lists and changes that require relaying out
earlier lines can require Typst. Verify the actual source with
`./typrst build main.typ --engine native`.

Run `python3 scripts/test_lists.py` with PyMuPDF, NumPy and Typst installed.
It compares native and reference PDFs for markup, explicit constructors,
nested scopes, marker alignment, line breaks and styled content.
