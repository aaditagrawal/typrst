# typrst

typrst compiles Typst documents to PDF. The default build is a
[Blood](https://blood-lang.org/) program with its own evaluator, text shaper,
layout engine and PDF writer. Common documents need a single process.
For features outside the native subset, typrst can run the official
[Typst](https://typst.app/) compiler on the original project.

## Build and try it

Use Python 3.11+, Make, curl and tar. On Linux, install Clang 16 or newer
and the system development headers. On Apple Silicon, install Xcode Command
Line Tools. The bootstrap script supports Linux x86-64 and arm64, and macOS
arm64. It installs Blood 0.0.20 and Typst 0.15.1 under `.tools/` in this
checkout and checks the downloaded installer and compiler archives.

```sh
make bootstrap
make
. scripts/env.sh
./typrst build fixtures/small.typ -o example.pdf --timing
./typrst build fixtures/math.typ -o math.pdf --svg overview.svg
```

If the pinned tools are already on `PATH`, just run `make`. The native
engine needs no separate Rust toolchain or Typst executable. Keep
`typst` on `PATH` for automatic fallback, or set `TYPRST_TYPST` to its
absolute path. The per-command override is `--typst PATH`.

For templates that use [New Computer Modern text](docs/fonts.md#new-computer-modern-text),
run `make bootstrap-newcm`, then `. scripts/env.sh`. The optional target
installs the four pinned text fonts under `.tools/` for this checkout only.

## Choose a renderer

| Mode | What happens | When to use it |
| --- | --- | --- |
| `--engine auto` (default) | Tries Blood for supported PDF builds. On a native limitation it reports the location and sends the whole input to Typst. | Fast previews across mixed projects |
| `--engine native` | Uses only Blood. Fails with a diagnostic when a feature needs Typst. | Measuring speed or checking native coverage |
| `--engine typst` | Invokes the official compiler directly. | Publication, exact layout, PDF tags and standards |

`--timing` reports the engine on stderr. An accepted native document can
still differ from Typst. Automatic mode doesn't run a second compiler
to check its work. For guaranteed Typst semantics, select `--engine typst`
and use the same Typst version, fonts, packages, flags and environment as
the target project.

```sh
./typrst build main.typ -o main.pdf --timing
./typrst build main.typ --engine native
./typrst compile main.typ final.pdf --engine typst --root .
./typrst compile main.typ 'page-{p}.svg'
./typrst watch main.typ
./typrst bench main.typ -n 101 --json
./typrst fonts -v
./typrst supported
```

`build` defaults to PDF. `compile` (alias `c`) infers the format from
the output path. Use `-` for stdin or stdout. Use `--svg FILE` alongside
a PDF for a single vertically stacked preview. The native preview uses
viewer fonts. Standard SVG export through `compile` uses Typst's format.

Watch mode (alias `w`) uses Typst's incremental compiler for edits.
Stdin, other output formats and options such as `--root`, `--font-path`,
`--pages` and `--pdf-standard` also select Typst directly. Both engines accept
[`--input KEY=VALUE`](docs/language.md#document-inputs-and-compiler-version)
for `sys.inputs`. Local projects can use `--package-path` and
`--package-cache-path` with either engine. A fallback may fetch missing packages under Typst's normal
package policy.

## What runs in Blood

The native path handles prose, many Typst expressions and templates,
local imports, tables, figures, selected image formats, multi-column
pages and a growing range of math. [SPEC.md](SPEC.md) explains the
boundaries and links to examples and reproducible tests for each feature.

For large package-based documents, check the actual route with `--timing`.
The [public corpus](docs/public-corpus.md) includes 108 real templates.
With the pinned packages and embedded fonts, eight render natively, 96
produce byte-identical PDFs through Typst, and four fail in the reference
compiler too. Providing New Computer Modern text fonts brings native
coverage to 13 templates. Only native builds get the Blood renderer’s speedup.

## Measure and verify

```sh
make test
make sanitize
make compare
make compat SUITE=/path/to/typst/tests/suite
python3 scripts/check_math.py --pixels --count 250
python3 scripts/hillclimb.py --rounds 15 --json timings.json
```

Install PyMuPDF and NumPy for layout and pixel checks, and Poppler's
`pdftotext` and `pdfinfo` for independent text and page checks. Some
integration tests are optional when their comparison tools or test fonts
are missing. Run `make check` for Blood's type checker and linter.

[Performance measurements](docs/performance.md) separate fresh-process
time including output from repeated in-process compilation. The benchmark
rejects fallback unless explicitly enabled. To compare with the original
Rust implementation, run `make rust` and pass `--rust target/release/typrst`
to `scripts/hillclimb.py`. Cargo still builds the original sources in
`src/` for comparison. The Blood package in `blood/` produces `./typrst`.

Use `make optimized` for profile-guided optimization with ThinLTO. On
Linux with static system libraries, `make optimized-static` builds
`./typrst-pgo-static` to reduce startup costs. Both targets require the
Clang profiling runtime and matching `llvm-profdata`. See
[profile-guided builds](docs/performance.md#profile-guided-builds)
for training, verification and measurements.

For workloads that use Typst, you can [train the official compiler on local
projects](docs/performance.md#profile-the-official-compiler-on-your-projects).
That build has its own PDF and diagnostic checks.

## License

The project is MIT licensed. See the notices for [fonts and data](blood/NOTICE),
[math fonts](blood/NOTICE.math) and [Typst-derived material](blood/NOTICE.typst).
