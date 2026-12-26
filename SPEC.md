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
| Held out: documents from 2,119 other public repositories, first run | 6,360 | 6,352 |
| Exported PDF files of the suite, object by object (`export.py`) | 2,089 | 2,089 |
| Exported SVG files, byte by byte | 2,117 | 2,115 |
| Exported PNG files, pixel by pixel | 2,668 | 2,651 |
| Command lines of both programs: exit code, messages, files and their modes (`cli.py`) | 496 | 496 |

The first two sets guided the work, so the held-out set is the better
estimate for a new document. Of its 8 failures, 3 were faults of the
reference tool with files that start with a byte order mark, and 1 was a
timeout on a busy machine. The other 4 were faults of typrst: images of more
than 67 million pixels (3) and unresolved references (1). They are fixed.
Earlier held-out sets passed 94.45% (1,641 documents), 99.73% (1,495) and
99.75% (10,302: new packages, GitHub, GitLab, and code from issues and the
forum) on their first run.

```sh
make conform   # Typst's test suite, then the exported PDF, SVG and PNG files
make corpus    # templates, documentation and package examples
```

## Known differences

Layout and export:

- Lengths are stored in points. Rust stores multiples of 1/127 pt. A few
  values differ in the last bit, which can change ids in SVG files, a bent
  edge, a random shape seeded from a position, or the place of an empty
  tag of a package that compares widths.
- In PNG files, a glyph cut off by the right edge of the page can differ in a
  few pixels on that edge.
- Encrypted PDF images are an error, even without a password.
- In PNG and SVG files, PDF images can look different: JPEG 2000 and JBIG2
  data is skipped, the Lab color space and ICC profiles for Lab or XYZ data
  are converted differently, and so are soft masks of another size than
  their image. Embedding in PDF output is not affected.
- JPEG images inside SVG images can differ by a few levels in PNG files.
  With CMYK data their colors are wrong.
- WebP and GIF images can have up to 67,108,864 pixels.
- Damaged images and damaged compressed data in PDF images can be read
  further or less far than in Typst.
- With `--font-path`, equally good fallback fonts are chosen by file name,
  not in the order of the directory.
- Nesting limits differ: 64 nested `place` or 16 nested `table` elements
  compile here and fail in Typst.
- Errors in malformed CSL files are worded differently.

Command line:

- `--jobs` limits the threads that compress PDF streams and the processes
  that draw PNG and SVG pages. The default is one for each core, and 1 uses
  neither. Layout always runs on one core.
- `watch` polls the files every 60 ms.
- `--timings` records whole phases, not single function calls.
- Downloads need a server with TLS 1.3. `http://` proxies work, proxies that
  are themselves reached over `https://` don't.
- Package archives with symbolic or hard links are refused.
- `update` doesn't replace the program.

Loops that build a long string with `s = s + x` need memory quadratic in its
length.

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
