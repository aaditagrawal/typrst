# Measuring typrst

> This page describes the small renderer, `--engine native`. The default engine
> compiles these documents like Typst 0.15.1 does. Where the page says that a
> document is delegated to Typst, the small renderer refuses it.

First check which renderer the project uses. For native builds, the time
breakdown covers input, composition, pagination, PDF creation and writing.
A project using Typst can benefit from its watch mode on subsequent edits.
See [the public corpus](public-corpus.md) for the observed mix and the
limitations of reusing a running compiler.

```sh
make bootstrap
make
. scripts/env.sh
./typrst build fixtures/large.typ -o example.pdf --timing
./typrst bench fixtures/large.typ --json -n 101
```

## Time equivalent work

```sh
make rust
python3 scripts/hillclimb.py --rust target/release/typrst --rounds 17 --cpu
python3 scripts/hillclimb.py --generated --math --projects --pixels \
  --rounds 11 --cpu --json measurements.json
```

The first command after the build compares the two shared fixtures with
the original Rust CLI and Typst. The extended set adds long prose, repeated
and unique math, an outline with forward references, a generated table and
a CSV calculation. The external-font workload requires DejaVu Sans at
`/usr/share/fonts/truetype/dejavu/DejaVuSans.ttf`. Use the same font search
paths for every variant. Ignoring system fonts changes both the work and
potentially the document.

The driver compiles each input once per variant before timing. It records
the renderer, PDF digest, size and page count (with Poppler). It rejects
unexpected fallback. Use `--allow-fallback --mode wall` for arbitrary
projects. With Typst enabled, a delegated PDF must match the reference
bytes at a fixed creation timestamp.

Long inputs can benefit from repeated paragraphs. At 128 KiB and above,
the native renderer remembers up to 512 single-line paragraphs of basic
Latin prose and emphasis in the current document. A hit requires a full
byte match within the same style scope. Code expressions invalidate prior
entries. Reuse preserves line breaks, then recomputes the leading gap
and pagination. For simple left-aligned prose with no further dynamic
markup, repeated rows can point to the original shaped runs. A bounded
table of 4,096 entries lets the PDF writer repeat those text commands
after setting the new baseline. Other eligible paragraphs copy their
glyphs and adjustments. All storage belongs to one render.

In a 33-round experiment with three shuffled Blood builds on one Linux
x86-64 CPU, the shared rows and simpler PDF loop cut median CPU time per
render from 19.39 ms to 12.99 ms for the 395-page repeated prose workload.
The 25-page fixture went from 1.34 ms to 1.23 ms. Unique prose went from
10.38 ms to 10.47 ms. These timings divide process CPU by the number of
in-process iterations (3, 47 and 4 respectively). PDF and SVG bytes were
unchanged across eight comparison workloads. Include both unique and
repeated prose in benchmarks to measure the difference.

- **Wall time** covers a fresh process, file input, evaluation, layout,
  PDF export and file output. It includes startup and operating system
  scheduling delays. This is the direct comparison with the other CLIs.
- **Core time** is the median of complete native renders in one process.
  The top-level source is already in memory. Each iteration constructs a
  new document and PDF and drops them. Includes and data files still use
  the filesystem. Page-dependent references may paginate during composition.
- **CPU time** (`--cpu`, POSIX) charges user and system CPU to the whole
  child process. For a bench process it divides by the iteration count.
  It includes the amortized startup cost. Multiple worker threads may
  consume more CPU time than elapsed wall time.

Variants run in shuffled order each round. JSON includes individual
samples, medians, median absolute deviations, per-stage results and the
last iteration's allocation and buffer-copy counts. The total is measured
independently. Adding stage medians need not give the median total.

### Check the output before comparing times

Use `--verify` to compare page dimensions, non-whitespace glyphs and
origins, line rules, bookmarks and link destinations with Typst. The
geometry tolerance is 0.01 pt. Add `--pixels` for a grayscale comparison
at 144 dpi. Absolute pixel differences must sum to at most 1% of the
reference ink on **each** page. These checks need PyMuPDF and, for
pixels, NumPy. They run outside the timed samples. The comparisons do
not test PDF tags, accessibility, metadata or every possible layout.

## Profile-guided builds

```sh
make optimized
python3 scripts/hillclimb.py --cpu --generated --math --projects --rounds 17 \
  --binary release=./typrst --binary trained=./typrst-pgo --identical --verify
```

This optional build needs Clang's profiling runtime and a matching
`llvm-profdata`. The script also looks for the one of Xcode. Set
`LLVM_PROFDATA` to the tool path if needed.
`make optimized` compiles an ordinary release baseline and an instrumented
executable, collects execution counts, merges them, and recompiles with
Blood's `--pgo use`. Before installing `./typrst-pgo`, the script compares
PDF bytes with the baseline on the training set and two held-out fixtures.
It leaves `./typrst` in place. A build can report unprofiled functions for
code outside the training set. Stale functions indicate a mismatch between
training and use, for example a change in code generation flags.

The two profile builds use ThinLTO by default. Pass `--lto off` or
`--lto full` to compare alternatives. Keep the same flags for training
and final compilation.

### Linux process startup

On Linux with Clang, static C libraries and startup objects, try
`make optimized-static`. It applies `--static-pie` to the final profile
build, verifies the ELF image has no interpreter, and installs
`./typrst-pgo-static`. The program can still launch the configured
Typst CLI. Run both the native and delegated tests on your deployment
machine to check system libraries, fonts and package access.

```sh
make optimized-static
python3 scripts/hillclimb.py --mode wall --cpu --rounds 31 --identical \
  --binary release=./typrst --binary trained=./typrst-pgo-static
TYPRST_BIN="$PWD/typrst-pgo-static" python3 -m unittest discover -s scripts
```

Static linking mainly affects fresh processes. Compare the same two
binaries with `--mode core` to isolate work done after startup.

### Custom training

To train on a different distribution, run from the project root with
native inputs. Keep an independent test set for the performance check.

```sh
python3 scripts/optimize.py report.typ notes.typ -o ./typrst-pgo
python3 scripts/hillclimb.py --mode core --rounds 17 --cpu --identical \
  --binary release=./typrst --binary trained=./typrst-pgo held-out.typ
```

## Compiler experiments

A comparison on an AMD EPYC host with Blood 0.0.20 and Clang 19 used 17
shuffled rounds of the two default fixtures plus `--generated --math`. Each
variant used the same source snapshot. The figures below are geometric
means of the twelve per-input median CPU ratios. Smaller is better. The
profile in this experiment was collected from a mixture of prose and
equations, including some of the benchmark workloads. Treat it as a tuning
experiment. Confirm the result on your own documents.

| Release configuration | CPU relative to O2 |
| --- | ---: |
| O2 | 1.000 |
| O3 | 0.992 |
| O2, thin LTO | 0.979 |
| O2, full LTO | 0.959 |
| Optimize for size, s | 1.042 |
| Optimize for size, z | 1.093 |
| O2, profile-guided | 0.909 |

All twelve PDFs were byte-identical across these builds. O3 regressed
some math workloads by over 10%. In a separate run, targeting the host
CPU reduced mean CPU by about 3.5%. A host-specific executable can use
instructions absent on other machines.

## Speeding up the official path

An unmodified build of the pinned Typst CLI can also target the local
machine. Use a checkout of Typst at `9dfd3a08500b7896045f907433cf7b4b02434fad`.

```sh
(cd ../typst && RUSTFLAGS="-C target-cpu=native" cargo build --release --locked -p typst-cli)
export TYPRST_TYPST="$(cd ../typst && pwd)/target/release/typst"
./typrst build main.typ --engine typst -o final.pdf
python3 scripts/hillclimb.py --mode wall --allow-fallback --cpu \
  --reference host="$TYPRST_TYPST" main.typ
```

On this Linux x86-64 machine the glibc build (Rust 1.96.0) matched the
official musl binary for exit status, PDF bytes and diagnostics on the
108 public templates and three fixtures, both with and without system
fonts. In seven shuffled rounds on a 24-input selection, 23 succeeded.
The median per-input wall speedup among successful inputs was 1.19×
with system fonts and 1.14× with embedded fonts only. These tests pinned
one CPU, used one Typst worker and sent the output to stdout. The result
includes toolchain and system library differences. It is separate from
the speed of the Blood renderer.

### Profile the official compiler on your projects

The optional [optimizer](../scripts/optimize_typst.py) builds the official
compiler twice. It uses the unmodified Typst source and the current machine's
CPU features. Use the pinned checkout above and a working 0.15.1 reference
on `PATH`. Supply training documents and keep some projects out of training
for validation. Use the same font search paths, package paths and Rust
toolchain throughout the run.

```sh
rustup component add llvm-tools-preview
python3 scripts/optimize_typst.py --source ../typst \
  --target-dir target/typst-profiles --validate ../thesis/main.typ \
  ../report/main.typ ../paper/main.typ
TYPRST_TYPST="$PWD/target/typst-pgo" ./typrst build ../thesis/main.typ --engine typst
```

Use `--profdata PATH` to select a compatible `llvm-profdata` explicitly.
The reference must successfully compile every input. The script fixes the
timestamp, uses one worker and checks PDF bytes and diagnostics against the
reference for each training input, then for all training and validation
inputs plus two fixtures with the optimized compiler. It installs the
verified executable at `target/typst-pgo` by default. Omit `--target-dir` to
discard intermediate Cargo artifacts. Allow several GiB for the two builds
and the profiles. The script does not change the default Typst on `PATH`.

An initial profile trained on 14 public templates and four other inputs
preserved PDF bytes, exit status and diagnostics on the 108 templates and
three fixtures in both font configurations. The table shows medians of
per-input speedups across the 23 successful documents in a 24-input
selection, with nine shuffled rounds on one shared Linux CPU. These are
measurements of the compiler CLI, separate from automatic routing time.

| Compiler | System fonts, wall | System fonts, CPU | Embedded only, wall | Embedded only, CPU |
| --- | ---: | ---: | ---: | ---: |
| Official musl release | 1.00× | 1.00× | 1.00× | 1.00× |
| Local glibc, native CPU | 1.34× | 1.28× | 1.17× | 1.24× |
| Local glibc, native CPU and profile | 1.43× | 1.41× | 1.41× | 1.35× |

We repeated this experiment using the optimizer above with a broader
training set. It used 27 public templates, the large fixture, a mixed
math document and a long external-font document. This build also matched
all 107 successful PDFs and the diagnostics of all 111 inputs in both
font configurations. The comparison below uses the same 24 inputs and
nine rounds, with all four executables shuffled together. Six of the 23
successful documents were in the broader training set.

| Compiler in the second run | System fonts, wall | System fonts, CPU | Embedded only, wall | Embedded only, CPU |
| --- | ---: | ---: | ---: | ---: |
| Official musl release | 1.00× | 1.00× | 1.00× | 1.00× |
| Local glibc, native CPU | 1.27× | 1.31× | 1.12× | 1.11× |
| Local glibc, initial profile | 1.36× | 1.46× | 1.23× | 1.28× |
| Local glibc, broader profile | 1.38× | 1.44× | 1.52× | 1.39× |

On the 17 successful inputs outside the broader training set, that profile
achieved median wall speedups of 1.41× with system fonts and 1.52× with
embedded fonts only. Scheduling on this shared machine affected wall
times. The broader profile helped the embedded-only workload most.

### Template timings

For an end-to-end check, run [the public corpus](public-corpus.md) with a
fresh process and a real PDF file per build. Add the optional font bundle to
both automatic runs. Keep the unmodified release CLI as the reference.

```sh
python3 scripts/check_public.py --packages ../packages --suite templates \
  --newcm-dir ../typst-assets-0.15.1/files/fonts --pixels \
  --bench all --rounds 5 --json stock.json
python3 scripts/check_public.py --packages ../packages --suite templates \
  --newcm-dir ../typst-assets-0.15.1/files/fonts --pixels \
  --bench all --rounds 5 --fallback-typst target/typst-pgo --json trained.json
```

These measurements used the broader profile above, a single shared Linux
x86-64 CPU, one Rayon thread and five shuffled pairs per successful project.
The two runs were taken during development. Support for one more template
landed between them. Each row compares to the reference measured in the
same run. Times sum the per-project wall medians. The ratio of these sums
weights long documents more heavily than the median of speedups.

| Delegated compiler | Route | Projects | Reference | Auto | Median speedup | Ratio of sums |
| --- | --- | ---: | ---: | ---: | ---: | ---: |
| Stock release | Blood | 13 | 1.147 s | 0.114 s | 8.26× | 10.04× |
| Stock release | Typst | 91 | 47.990 s | 49.099 s | 0.96× | 0.98× |
| Stock release | All | 104 | 49.137 s | 49.213 s | 0.97× | 1.00× |
| Local profile | Blood | 14 | 1.118 s | 0.141 s | 5.08× | 7.96× |
| Local profile | Typst | 90 | 48.687 s | 34.485 s | 1.33× | 1.41× |
| Local profile | All | 104 | 49.805 s | 34.625 s | 1.45× | 1.44× |

The stock CLI and automatic mode both rejected four projects. All other
projects passed the compatibility checks for their route, including equal
PDF bytes on delegation. The heavy templates dominate the sum. Their gains
come from the separately built Typst executable. The default installation
uses stock Typst unless you select another executable. These numbers include
projects used for training and reflect this machine's runtime and libraries.
