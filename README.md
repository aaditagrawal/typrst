# typrst

typrst compiles [Typst](https://typst.app/) documents. It is a
[Blood](https://blood-lang.org/) port of Typst 0.15.1: parser, evaluator,
standard library, layout, math, bibliographies, plugins, packages and
export to PDF, PNG, SVG, HTML and bundles. It runs as one program. The
official compiler isn't needed.

## Build and try it

Use Python 3.11+, Make, curl and tar. On Linux, install Clang 16 or newer
and the system development headers. On Apple Silicon, install Xcode Command
Line Tools. The bootstrap script supports Linux x86-64 and arm64, and macOS
arm64. It installs Blood 0.0.20 under `.tools/` in this checkout, and
Typst 0.15.1 for the comparisons below. It checks the downloaded installer
and compiler archives.

```sh
make bootstrap
make
. scripts/env.sh
./typrst compile fixtures/small.typ example.pdf
./typrst compile fixtures/math.typ 'page-{p}.svg'
./typrst watch fixtures/small.typ
```

If Blood is already on `PATH`, just run `make`. For a quick build while
working on the engine, use `make dev`.

## Commands

The commands and options are Typst's: `compile` (`c`), `watch` (`w`),
`init`, `query`, `eval`, `fonts`, `update`, `completions` and `info`.
`typrst help COMMAND` prints them. The environment variables are the same
too, for example `TYPST_FONT_PATHS` and `TYPST_PACKAGE_CACHE_PATH`.
Packages come from the same directories and the same registry.

typrst adds:

```sh
./typrst build main.typ -o main.pdf --timing      # PDF by default, prints the time
./typrst build main.typ -o main.pdf --svg all.svg # and one stacked preview of all pages
./typrst bench main.typ -n 101 --json             # the small renderer, in process
```

| Mode | What happens | When to use it |
| --- | --- | --- |
| `--engine auto` (default) | The complete engine. Never starts another program. | Everything |
| `--engine native` | The small renderer in `blood/`: a subset of Typst with approximate layout. Fails with a diagnostic when a document needs more. | Quick previews of simple documents |
| `--engine typst` | Runs the official compiler, found through `--typst PATH`, `TYPRST_TYPST` or `PATH`. | Comparisons |

## How close it is to Typst

Measured on 2026-12-26, against the official 0.15.1 crates and program:

| Compared | The same |
| --- | --- |
| Typst's own test suite: layout and diagnostics | 4,045 of 4,045 |
| Templates, documentation and package examples | 1,288 of 1,288 |
| 6,360 documents from 2,119 projects never used while fixing, first run | 6,352 of 6,360 |
| PDF files of the test suite | 2,089 of 2,089 |
| SVG files of the test suite | 2,115 of 2,117 |
| PNG files of the test suite, by pixel | 2,651 of 2,668, 16 more differ by at most 2 of 255 levels |
| Command lines, with their messages and output files | 496 of 496 |

[SPEC.md](SPEC.md) lists the known differences and explains how to repeat
the measurements.

## Speed

Median wall times on an Apple Silicon Mac with 10 cores, measured on
2026-12-25. Fonts of the system are ignored.

| Document | Typst 0.15.1 | typrst |
| --- | ---: | ---: |
| One page to PDF | 10 ms | 4 ms |
| 25 pages to PDF | 45 ms | 16 ms |
| 223 pages to PDF | 593 ms | 139 ms |
| 223 pages to SVG | 604 ms | 134 ms |
| 25 pages to PNG | 165 ms | 94 ms |
| 223 pages to PNG | 1349 ms | 747 ms |
| 223 pages, `watch` after changing a word | 203 ms | 111 ms |

Over 28 documents to PDF, among them templates and documents with
WebAssembly plugins, typrst needs 69% fewer CPU cycles than Typst.
Documents with plugins gain the least, 33% to 43%.

The small renderer (`--engine native`) is still faster on the simple
documents it supports: 4 ms instead of 16 ms for the 25 pages of
`fixtures/large.typ`.

`make optimized` builds `./typrst-pgo` with profile-guided optimization,
which saves about another 10% on long documents. It takes a few minutes and
needs Clang's profiling runtime and a matching `llvm-profdata`.
[Performance measurements](docs/performance.md) describes this and the
benchmarks of the small renderer.

## Where things are

| Directory | Content |
| --- | --- |
| `engine/` | The engine. [docs/engine.md](docs/engine.md) explains its structure. |
| `lib/` | Its libraries: syntax, fonts, shaping, regular expressions, data formats, CSL, WebAssembly, SVG, rasterizer, PDF writer |
| `blood/` | The entry point and the small renderer |
| `scripts/conform/` | Comparisons with official Typst |
| `scripts/gen/` | Generators for tables made from Typst's sources |
| `tools/oracle/` | A Rust program that dumps what the official crates lay out |
| `src/` | The original Rust prototype, for comparison |

## Test

```sh
make test       # unit tests and the command line
make conform    # Typst's own test suite and its exported files
make corpus     # templates, documentation and package examples
make sanitize
```

`make conform` and `make corpus` need git and a Rust toolchain. They build a
reference program from the official sources at tag v0.15.1 under
`~/.cache/typrst-conform`, or `TYPRST_REF`. Install PyMuPDF and NumPy for the
layout checks of the small renderer, and Poppler's `pdftotext` and
`pdfinfo` for its text and page checks. `make check` runs Blood's type
checker and linter.

## License

The project is MIT licensed. The engine and its libraries are translations of
Typst (Apache 2.0) and of crates with their own licenses, listed with their
texts in [NOTICE](NOTICE). The small renderer has separate notices for
[fonts and data](blood/NOTICE),
[math fonts](blood/NOTICE.math) and [Typst-derived material](blood/NOTICE.typst).
