# Compatibility with Typst

The reference for this release is Typst **0.15.1**. The command-line
interface offers two renderers. Files under [blood/](blood/) implement the
native renderer. The official compiler supplies full language evaluation,
package handling and export through its CLI.

## Routing contract

| Request | Automatic behavior |
| --- | --- |
| Ordinary PDF build from a file | Evaluate in Blood, then paginate and export if supported |
| Native limitation, including one discovered during pagination | Report the first limitation and run Typst on the original input |
| Explicit Typst options for layout, inputs, diagnostics or dependency output | Use Typst from the start |
| `--package-path` or `--package-cache-path` | Try the specified installed packages in Blood and pass the same overrides on fallback |
| Stdin, watch, non-PDF format | Use Typst |
| `bench` | Require native compilation and report failures |

The decision applies to the **whole document**. A supported first chapter
doesn't get combined with a separately compiled second chapter. This
preserves the official compiler's scopes, numbering, references, queries
and page layout when a document requires fallback. A limitation in a
header or footer can surface only after pagination. The PDF writer runs
after these checks.

Use `--engine native` to make a native limitation a nonzero exit. This
also prevents automatic package downloads. Use `--engine typst` to skip
the native attempt, including for a PDF that might otherwise succeed.
An unavailable Typst executable is an error when that engine is needed.
See [CLI parsing](blood/cli_args.blood) and [process invocation](blood/reference.blood)
for the accepted option spellings and forwarding rules.

## Native surface

Features below describe the tested subset. A given combination may need
the official compiler even if both features work individually.

| Area | Native examples | Notes |
| --- | --- | --- |
| Markup | Paragraphs, headings, strong and emphasized text, escapes, nested comments, smart quotes, inline and block raw text | [Markup parser](blood/markup.blood), [raw text](blood/raw.blood) |
| Expressions | Local bindings, functions, closures, positional and named arguments, arrays, dictionaries, arithmetic, conditions, loops, spreads and selected methods | [Language and data](docs/language.md) |
| Files | Includes, module imports, installed packages, local data and selected CSV, JSON and TOML operations | [File and package resolution](docs/language.md#local-files) |
| Styling | Text, paragraph and page settings, selected show rules, heading numbering, title, metadata, highlights, underlines, overlines and strikethrough | [Show rules](docs/language.md#show-rules) |
| Paragraphs | Simple and optimized line breaking, justified prose with inline math, English hyphenation, first-line and hanging indents, leading, paragraph and block spacing, hanging punctuation, configurable line break costs | [Line breaking](blood/justify.blood) |
| Text | Embedded Libertinus Serif, DejaVu Sans Mono, selected installed TrueType and OpenType fonts, size, weight, small caps, subscript and superscript | [Fonts and scripts](docs/fonts.md) |
| Lists | Nested bullets, enumerations, term lists, indented continuations, explicit list constructors and numbering patterns | [Lists](docs/lists.md) |
| Layout | Named paper, margins, automatic dimensions, sections, page and column breaks, fractional vertical space, conditional headers and footers, page numbering and counter resets | [Pages](docs/pages.md) |
| Math | Inline and display equations, math sizes, scripts, fractions, radicals, text operators, alphabets, interpolation, vectors, matrices, cases, multiline alignment and equation numbers | [Math](docs/math.md) |
| Links | Web links, labeled headings, figures and equations, page references, outlines, internal destinations and PDF bookmarks | [Links](#links-and-references), [tables of contents](docs/pages.md#tables-of-contents-and-lists-of-figures) |
| Tables and grids | Fixed, automatic and fractional tracks, repeated table headers, cell styles, fills, alignment, gaps and rules | [Tables](docs/tables.md) |
| Graphics | Blocks, boxes, rectangles, squares, ellipses, circles, lines, uniform rounded corners and selected fills and strokes | [Shapes](docs/shapes.md) |
| Images and figures | Selected local PNG, baseline and progressive JPEG, simple SVG, figures and captions | [Images](docs/images.md), [figures](docs/figures.md) |

## Links and references

```typst
#set heading(numbering: "1.")
#set math.equation(numbering: "(1)")

Compare @formula and @proof.
$ x + y = 3 $ <formula>

= Proof <proof>
See #link(<formula>)[the equation] or https://typst.app/.
```

A forward reference can require a second composition pass. Page references
also depend on pagination, so typrst repeats layout until the displayed
numbers stabilize. The [page layout notes](docs/pages.md#page-references)
describe the limits. A link can target another column or a page with a
different size. External links support HTTP, HTTPS, mail and telephone URIs.

For numbered references, cite local BibTeX entries in the text and put one
bibliography after the citations. The default style is IEEE.

```typst
Compare the two studies @first @second. See also #cite(<first>).

#bibliography("works.bib")
```

Blood formats simple `article`, `book` and `misc` entries in IEEE style,
including DOI links on articles. Use `title: none` to suppress the heading.
For superscript citations, set `style: "nlm-citation-sequence-superscript"`
or use its older name `"vancouver-superscript"`. This style supports simple
`article` and `misc` entries. Both styles number sources in citation order
and create PDF links in both directions. Complex BibTeX, unsupported fields,
unsupported destinations, complex link bodies and dynamic references go
through Typst.

For author–year citations, select `style: "apa"`. The native path
supports simple articles and books with distinct Latin family names,
the forms `"normal"`, `"prose"`, `"author"` and `"year"`, and a single
page supplement such as `@first[p.~45]`. It sorts the entries by author
and links the citation text to the entry. A final zero-point APA
bibliography retains the destinations and its bookmark. More complex
names, ambiguous authors, DOI or URL fields in cited APA records,
and wrapped, justified APA entries go to Typst.

```typst
According to #cite(<first>, form: "prose"), the effect is small.
See also #cite(label("second")).

#bibliography("works.bib", style: "apa")
```

## Output and fidelity

Native PDF output is self-contained and deterministic for a given input,
font selection and build. Its font subsets, object structure, whitespace,
metadata and text extraction can differ from Typst. In particular, it does
not provide Typst's semantic PDF tagging, accessibility structure, archival
standards or full color management. Use Typst for those requirements.
Native `--svg` is a stacked preview with text rendered by the viewer's
installed fonts. It is unsuitable as a reference for exact glyph shapes.

The fast path may accept a document for which the official compiler would
warn or report an error. Rendering success alone cannot establish full
compatibility. Unsupported combinations, highly contextual show rules,
complex scripts, advanced math, packages using unsupported language
features and resource limits can also select Typst. Paths and installed
fonts matter. The native engine treats the entry file's directory as the
project root. Explicit `--root` and `--font-path` select Typst.

For reproducible official output, pin the executable and all data, fonts
and packages. Use the same creation timestamp in both processes.

```sh
export SOURCE_DATE_EPOCH=1700000000
./typrst compile main.typ exact.pdf --engine typst
typst compile main.typ reference.pdf
cmp exact.pdf reference.pdf
```

## Verification

The test suites report native matches and delegated outputs separately.
A matching error on invalid input is distinct from a successful render.

- [Integration tests](scripts/) exercise command routing, diagnostics,
  files, language features, drawing, annotations, text and math.
- [Layout comparison](scripts/compare_layout.py) forces native rendering
  and compares positions, page breaks and optionally page pixels.
- [Math comparison](scripts/check_math.py) checks glyph origins, sizes and
  rule geometry. Pixel checks include ink beyond glyph bounding boxes.
- [Upstream suite comparison](scripts/compat.py) runs extracted sections
  as standalone inputs. Some depend on custom fixtures provided by Typst's
  own test runner. This comparison measures the two CLIs in the same
  environment.
- [Public projects](docs/public-corpus.md) exercise the official examples,
  installed packages and complete templates. A fixed timestamp allows
  byte-for-byte checks of delegated PDFs.

See [performance](docs/performance.md) for the measurement protocol and
where native execution actually saves time.
