# typrst

typrst compiles a [subset of Typst](SPEC.md) to PDF. Its native Rust
parser, evaluator, layout engine and PDF writer have no crate dependencies.
Ordinary prose can use built-in font metrics without scanning system fonts.

```sh
typrst build main.typ -o main.pdf     # compile to PDF (also: --svg out.svg)
typrst build main.typ --timing        # per-stage timing breakdown
typrst build main.typ --compat        # allow Typst assistance on a native diagnostic
typrst bench main.typ -n 100          # in-process micro-benchmark
typrst fonts                          # list the indexed font families
typrst supported                      # print the supported subset inventory
```

`build` and its alias `compile` run natively by default. If compilation
reports a diagnostic, typrst exits with an error and leaves existing exports
alone. **`--compat`** allows a second attempt on the original source. It
reports the engine and reason on stderr. It does not compare or replace
successful native renders.

## Compile without an external Typst process

Build the optional **paged** edition to handle documents outside the native
subset without a Typst installation, Python, or a worker:

```sh
cargo paged --locked
export TYPRST="$PWD/target/$(rustc --print host-tuple)/paged/typrst"
unset TYPRST_COMPAT_SOCKET
"$TYPRST" build main.typ --compat -o main.pdf
```

This edition links Typst 0.15.1 libraries for evaluation, layout and export.
It shares a single layout across PDF and SVG, including page references and
imported templates. A `compat: using paged` message means **Typst assisted
the build**, even though no external compiler ran. Package downloads still
require `curl` and `tar` when a package isn't cached.

Use `cargo build --release` for the smaller, faster-starting native binary.
It has no linked Typst libraries. In this edition only, `--compat` runs an
installed `typst compile` once per format. Put Typst on `PATH` or set
`TYPST` to its executable. In either edition, setting `TYPRST_COMPAT_SOCKET`
explicitly selects the worker below for the second attempt.

## Try a résumé

[The résumé fixture](fixtures/resume.typ) uses named helpers, a link show rule,
placed bullets, section rules, an arrow and flexible gaps that align dates.
Install Latin Modern Roman (regular, bold and italic) or point typrst at
the directory containing the OpenType files:

```sh
export TYPRST_FONT_PATHS="$PWD/fonts-cm"
typrst fonts -v
typrst build fixtures/resume.typ -o resume.pdf --timing
```

typrst also passes those directories to Typst on fallback. Typst's own
bundled fonts aren't installed system fonts. To use them natively, provide
the corresponding files separately.

## Rebuild a document with a warm Typst compiler

For repeated edits to a file that needs fallback, keep one Typst compiler
running on Unix. In a Python virtual environment, start the worker from
this checkout with the same font paths you use for builds:

```sh
python -m pip install typst==0.15.2
python scripts/compat.py main.typ
```

In a second shell, run the `export TYPRST_COMPAT_SOCKET=...` command it
prints, then run `typrst build main.typ --compat` after each edit. The
worker reads changes to the source and its imports. It serves just that
document and rejects different font paths. Restart it after changing fonts
or the compiler environment. Stop it with Ctrl-C and run
`unset TYPRST_COMPAT_SOCKET` to switch back to the CLI.

Successful native builds never contact the worker. The first fallback still
pays startup costs. Across 85 name edits to 17 public résumé templates on
Linux, median wall time fell from 154 ms with a new `typst compile` process
to 12 ms with the worker already running. Both timings include the native
attempt and PDF export.

## Features

- **Parallel font discovery & indexing** — `FontDb::discover` walks the
  platform font directories across `available_parallelism` threads, parses
  sfnt headers (`name`/`OS/2`/`head`/`hhea`/`post`, TTC collections
  included), and indexes faces by family/weight/style. The index is
  cached on disk (`~/.cache/typrst/fontdb-v1.bin`) and validated against
  directory mtimes — a warm load is ~1 ms, and discovery is lazy so
  base-14-only documents never scan at all.
- **Font embedding**: layout and PDF export use the same glyphs and advances.
  The PDF includes full permitted TrueType or name-keyed OpenType CFF1
  programs and Unicode maps for text extraction. This can produce larger
  files than Typst's font subsets. Check embedding with `pdffonts`.
- **Package resolution** — `#import "@preview/pkg:1.2.3"` searches the
  shared typst package dirs first (already-fetched packages work), then
  downloads from `packages.typst.org` into `~/.cache/typrst/packages`.
  `typst.toml` entrypoints, named/wildcard/stem imports, cycle detection.
- **Templates**: imported functions with lexical scope, named defaults,
  content arguments, `#show: template.with(...)`, element show rules,
  conditional styles, loops, collection operations, numeric calculations
  and date arithmetic. The [tidy-quote starter](https://typst.app/universe/package/tidy-quote/)
  builds its quote, invoice and payment schedule natively at version 0.1.0.
  The [appreciated-letter starter](https://typst.app/universe/package/appreciated-letter/)
  at version 0.2.0 uses PT Sans and shows the sender on the first page only.
- **Native layout**: greedy line breaking with optional justification,
  numbered lines, lists and headings, repeated leaders, directional stacks,
  headers and footers, and tables with repeating header rows.
- **Equations and drawings**: inline and display math, matrices, aligned
  rows, fractions and accents use the OpenType tables in New CM Math Book.
  Shapes, curves, transforms, gradients and text decorations render in
  both PDF and SVG. See [the supported subset](SPEC.md) for limits.
- **PDF and SVG**: clickable links follow wrapped text. PDF output includes
  heading bookmarks and optional title, authors, subject and keywords. Use
  `#title()` to display the document title. SVG is a preview and relies on
  fonts available to the viewer.

## Benchmarks

Historical measurements, before template and CFF support, on an Apple M4 (16 GB), macOS 27.0, `typrst` built
with `cargo build --release` (rustc 1.96.0, `lto=fat`, `codegen-units=1`,
`target-cpu=native`). The comparison oracle is `typst` 0.15.1 — the fastest
existing Typst compiler — run as a fresh `typst compile` process per
iteration. Median of 15 runs, best in parentheses; both binaries write PDF.

**Full render, fresh process, real documents.**

| Document | `typst compile` wall | `typrst build` wall | speedup |
|---|---:|---:|---:|
| `fixtures/small.typ` (372 B, 1 page) | 56.2 ms (54.8) | **2.4 ms (2.2)** | **23.8x** |
| `fixtures/large.typ` (80 KB, 25 pages) | 92.0 ms (89.8) | **4.4 ms (4.0)** | **20.9x** |

**In-process pipeline** (`typrst bench`, median, excludes process startup):

| Document | parse | eval | layout | pdf | total |
|---|---:|---:|---:|---:|---:|
| `small.typ` | 1.6 µs | 0.9 µs | 2.7 µs | 1.5 µs | **6.6 µs** |
| `large.typ` | 392 µs | 133 µs | 563 µs | 164 µs | **1.3 ms** |

Measure again on your own machine. `bench` excludes process startup and
file I/O for the main source and output. It rejects `--compat`. Both
benchmark commands stop on failed builds. Compare text, links, fonts and
pagination separately: timing alone cannot establish compatibility.

For a before/after comparison, save the old release binary, rebuild, and
run `python3 scripts/bench.py --against path/to/old-typrst 201`. It runs
both native compilers on each input in randomized order, including process
startup and PDF export. Append paths to measure your own documents.

**Big documents.** `python3 scripts/bench.py --big` prints the same
in-process stages for inputs past `fixtures/large.typ`, and times a cold
and warm `typrst fonts` against a private cache directory:

- `big-prose.typ` — `large.typ` repeated to about 1.2 MB (parse, line
  breaking, and PDF text ops at that size)
- `big-lorem.typ` — a 20-iteration `#for` of `#lorem(4000)` plus a list,
  a raw block, and a table, so the source is tiny and the laid-out
  document is not
- `big-font.typ` — the prose document at about 0.6 MB with
  `#set text(font: "DejaVu Sans")`, when that file is installed. Layout
  then uses the face's cmap and hmtx, and the PDF embeds the font. The
  file is skipped when DejaVu Sans is not on the machine.

<details>
<summary>Exact commands</summary>

```sh
cargo build --release
python3 scripts/bench.py 20            # wall-clock table (typst must be on PATH)
python3 scripts/bench.py --big         # big-document stages + font index
./target/release/typrst bench fixtures/large.typ -n 50   # in-process stages
./target/release/typrst build fixtures/small.typ -o /tmp/s.pdf --timing
./target/release/typrst fonts -v       # the parallel font index
```

</details>

## Visual fidelity

typrst uses the PDF base-14 **Times** faces by default — width tables
extracted from the system fonts, metric-compatible with the Adobe AFMs —
to match typst's Libertinus Serif default, and its spacing model was
fitted against typst's actual PDF content streams:

- Same page count on `large.typ`: **25 pages from both compilers**
- Baselines match typst's to within ~0.05 pt at block boundaries
- Line height 14.39 pt @ 11 pt body; block gap 6.05 pt; heading sizes
  1.4/1.2/1.05/1.0 em with tight leading; list markers hung at the margin
  with a 0.5 em gap — all measured, not guessed
- `#set text(font: "…")` swaps in a supported system face with its
  real metrics and embeds it — closer than any base-14 stand-in
- Remaining default-stack differences are intrinsic: Libertinus vs Times
  glyph shapes and widths shift individual line breaks (±one line,
  resyncing at each block)

## Architecture

```
source ──▶ syntax::parse ──▶ Vec<Node>          recovering markup parser
        ──▶ eval::eval    ──▶ Document          set rules, scopes, imports
        │                    ▲                  │
        │              package::resolve ──▶ @preview/local/registry dirs
        │              fontdb::Registry ──▶ parallel index + disk cache
        ──▶ glyphs::resolve                      fallback + shared face metrics
        ──▶ layout::layout──▶ Vec<Page>         line breaking + pagination
        ──▶ pdf::write_pdf──▶ Vec<u8>           display list -> PDF bytes
        ──▶ svg::render   ──▶ String            debug/preview route
```

Everything passes through the types in [`src/ir.rs`](src/ir.rs) — the fixed
contract between stages. `src/font.rs` carries the base-14 metric tables;
`src/fontdb.rs` the discovered-face index and per-face metrics.

## Installation

```sh
cargo install --path .
typrst build main.typ
```

On `x86_64-unknown-linux-gnu`, builds from this checkout statically link
the C runtime to avoid loading libc and libm on every short-lived build.
This makes the binary larger and requires the static libraries from your
distribution's development packages. To use dynamic linking instead, set
`RUSTFLAGS="-C target-cpu=native"` when building. Other targets keep
their usual runtime linkage.

## Development

```sh
cargo test            # unit and CLI integration tests
cargo build --release
cargo test --features paged --target host-tuple  # includes the linked backend
```

Fixture documents live in `fixtures/` and are valid input to both `typst`
and `typrst`, which is what makes the benchmark comparison honest.

### Check public documents against Typst

With Typst 0.15.1 on `PATH`, install PyMuPDF in a virtual environment and
point `TYPRST_FONT_PATHS` at New Computer Modern, New CM Math Book
(`NewCMMath-Book.otf`), Libertinus Serif, static Inter and PT Sans faces.
Run the native starters or compare the pinned
[CVs](scripts/cvs.tsv) and [documents](scripts/documents.tsv) with CLI fallback enabled:

```sh
python -m pip install pymupdf
python scripts/check-cvs.py basic-resume ats-friendly-resume signal-resume modern-jakarta-cv coral-cv simple-cv
python scripts/check-cvs.py --manifest scripts/documents.tsv tidy-quote appreciated-letter
python scripts/check-cvs.py --compat
python scripts/check-cvs.py --manifest scripts/documents.tsv --compat
python scripts/check-cvs.py --examples path/to/typst-checkout --compat
```

To verify the paged build, set `TYPRST` as above and use `--in-process`
instead of `--compat`. The script keeps the reference CLI available for
generating comparison PDFs but disables it and the worker for typrst:

```sh
python scripts/check-cvs.py --in-process
python scripts/check-cvs.py --manifest scripts/documents.tsv --in-process
python scripts/check-cvs.py --examples path/to/typst-checkout --in-process
```

The script runs `typst init` for missing starters under `target/cvs` and
reuses those sources on later runs. It compares normalized text, page
count and sizes, link targets per page, outline, long horizontal rules and
PDF metadata (title, author, subject and keywords). It reports words split
across lines by discretionary soft hyphens separately. A native match does
not imply identical glyphs, line breaks or pixels. For paged output, the
script also requires identical PDF bytes or identical rasterized pages at
72 dpi (scaled down above 4096 pt). It counts `native`, `paged` and external
`fallback` separately. Omit both flags to require independent native builds.

To find more examples, query the Typst Universe index for recently updated
templates outside the two pinned sets. Check the generated TSV before
running it, then keep the name, version and entrypoint of each new case
in [documents.tsv](scripts/documents.tsv). Run unfamiliar templates in an
isolated environment without credentials.

```sh
python scripts/check-cvs.py --recent 12 > target/recent.tsv
python scripts/check-cvs.py --manifest target/recent.tsv --compat
```

The comparison uses Typst 0.15.1 and the examples extracted from
[this Typst source revision](https://github.com/typst/typst/tree/172df910adba27499c471d187b2b4461ea109828).
It reports initialization, reference and build failures separately and
exits nonzero on any failure or mismatch. Reference failures include
examples that need unavailable external assets or a newer Typst, and the
CVs `chuli-cv`, `fantastic-cv` and `vantage-cv`.

## License

MIT. The placeholder text corpora come from
[lipsum 0.9.1](https://github.com/mgeisler/lipsum/tree/0.9.1/src) under
its [MIT license](src/eval/lorem/LICENSE).
