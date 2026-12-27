# Compatibility with Typst

The reference is Typst **0.15.1**. The default engine is a port of its
Rust sources to Blood, under [engine/](engine/) and [lib/](lib/). Every
file names the Rust file it ports. [docs/engine.md](docs/engine.md)
explains the structure. The port covers the language and the standard
library, realization, layout, math, introspection, bibliographies (CSL and
Hayagriva), WebAssembly plugins, syntax highlighting with custom syntaxes
and themes, packages, and export to PDF, PNG, SVG, HTML and bundles.

The default engine never starts another program. If it can't compile a
document that Typst compiles, that is a bug.

## How it is measured

The official crates and typrst lay out the same document. The result, the
diagnostics with their source ranges and hints, the document information
and every glyph, shape, image and link must agree: lengths within 0.01 pt
and everything else as described in [tools/oracle](tools/oracle/README.md).
One difference fails the whole document.

| Set | Cases | Pass |
| --- | ---: | ---: |
| Typst's test suite at tag v0.15.1 (`scripts/conform/suite.py`) | 4,045 | 4,045 |
| Templates and examples from Typst Universe and Typst's documentation (`corpus.py`) | 1,288 | 1,288 |
| Held out: documents from 1,500 other public repositories, first run | 3,978 | 3,978 |
| Exported PDF files of the suite, object by object (`export.py`) | 2,089 | 2,089 |
| Exported SVG files, byte by byte | 2,117 | 2,117 |
| Exported PNG files, pixel by pixel | 2,668 | 2,668 |
| Command lines of both programs: exit code, messages, files and their modes (`cli.py`) | 1,848 | 1,848 |

The first two sets guided the work, so the held-out set is the better
estimate for a new document. In 4 of its files the reference tool misplaces
the diagnostics, because they start with a byte order mark; these were
compared with the official program. Of the exported files of this set, 3,976
of 3,978 PDF files were the same byte by byte on the first run, and of every
second document 1,977 of 1,989 SVG files and all PNG files. The rest differed
in the last digit of a length, because lengths were stored in points; all of
them are the same now. Earlier held-out sets passed 94.45% (1,641 documents),
99.73% (1,495), 99.75% (10,302) and 99.87% (6,360) on their first run.

The PDF files of hayro's tests (363) and the SVG files of resvg's tests
(1,861) were compared as images in PDF, SVG and PNG output. They are the same
wherever Typst finishes.

```sh
make conform   # Typst's test suite, then the exported PDF, SVG and PNG files
make corpus    # templates, documentation and package examples
```

## Known differences

Layout and export:

- In lines of mixed directions with more than 20 items, the parts of a space
  that is split by a change of direction can be written in another order.
  Nothing visible changes.
- Sine, powers and similar functions come from the system's C library, as in
  Typst. Last bits, and with them single pixels, can differ between systems.
- Some damaged JBIG2 data and some JPEG 2000 images, mostly sub-sampled ones
  with tiles that are drawn small, stop Typst with a crash or an endless loop.
  Here they are drawn or left out.
- In a PDF image with wrong offsets to its objects, Typst reads the glyphs of
  a Type 3 font in the order of a hash table and can lose those it reads before
  it repairs the offsets. Here each glyph is read when it is drawn.
- A PNG image that is damaged although all its checksums are right is an
  error in PDF and PNG output only, not in SVG output.
- Some SVG images stop Typst with a crash: lighting filters at the edge of
  the image when it draws PNG files, and damaged images of an extreme size
  inside of them in all formats. A gradient whose references end in a loop
  that it is not part of keeps Typst busy forever, and a color glyph in SVG
  text whose characters belong to several `tspan` elements crashes it. This
  compiler goes on.
- A pattern, mask, clip path or `feImage` in an SVG image that contains itself
  through another element needs all memory; Typst stops with a stack overflow.
- For a few fonts without fitting glyphs, Typst crashes while it shapes marks
  or Arabic letters. This compiler goes on.
- A CSL style whose macros call each other without end needs all memory;
  Typst stops with a stack overflow.
- Values that a script makes in a turn of a loop that also measures or lays
  out something are not freed before the compilation ends. Such a loop needs
  more memory than in Typst if it makes large arrays or texts.

Command line:

- `--jobs` limits the threads that compress PDF streams and the processes
  that draw PNG and SVG pages. The default is one for each core, and 1 uses
  neither. Layout always runs on one core.
- `watch` polls the files every 60 ms. Its live server answers when no
  compilation runs; Typst answers with the last pages meanwhile. It also goes
  on after requests that block that of Typst, such as one that follows
  `/__events` on the same connection.
- `--timings` has the events of Typst with their names, places and nesting.
  What Typst does again and typrst remembers, or the other way round, is
  missing or additional. Pages are then drawn in one process, and all events
  belong to one thread.
- Downloads need a server with TLS 1.3 and don't follow a redirect from
  `https://` to `http://`. A redirect to an address without a host is an
  error; Typst crashes.
- `init` refuses a template with links that lead out of its package.
- With `typrst build`, an output that would replace an input file is an error.
- With an empty `HOME`, the package folders must be given. Typst asks the
  system for the home directory.
- `update` doesn't replace the program.

## Engines

| Request | Engine |
| --- | --- |
| Everything by default, `--engine auto` | The complete engine |
| `--engine native`, `bench` | The small renderer. Reports the first limitation and exits with status 1. |
| `--engine typst`, or `--typst PATH` without `--engine` | The official compiler. An unavailable executable is an error. |

See [CLI parsing](blood/cli_args.blood) and
[process invocation](blood/reference.blood) for typrst's own options. The
Typst commands are in [engine/src/cli](engine/src/cli/).

# The small renderer

The rest of this page and most of [docs/](docs/) describe the renderer
behind `--engine native`. It handles a subset with approximate layout.
Where these pages say that automatic mode delegates a document to Typst,
the small renderer refuses it, and the default engine compiles it.

## Native surface

Features below describe the tested subset. A given combination may need
the default engine even if both features work individually.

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

PDF output of the small renderer is self-contained and deterministic for a
given input, font selection and build. Its layout, font subsets, object
structure and metadata differ from Typst. It has no semantic PDF tagging,
accessibility structure, archival standards or full color management. The
default engine has all of these. With `--engine native`, `--svg` is a
preview with text rendered by the viewer's installed fonts.

The small renderer may accept a document for which Typst would warn or
report an error. It treats the entry file's directory as the project root
and rejects `--root` and `--font-path`.

## Its checks

- [Integration tests](scripts/) exercise the command line, diagnostics,
  files, language features, drawing, annotations, text and math.
- [Layout comparison](scripts/compare_layout.py) compares positions, page
  breaks and optionally page pixels.
- [Math comparison](scripts/check_math.py) checks glyph origins, sizes and
  rule geometry. Pixel checks include ink beyond glyph bounding boxes.

See [performance](docs/performance.md) for the measurement protocol.
