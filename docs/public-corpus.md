# Public Typst compatibility check

> This page describes the small renderer, `--engine native`. The default engine
> compiles these documents like Typst 0.15.1 does. Where the page says that a
> document is delegated to Typst, the small renderer refuses it.

This opt-in test compares `typrst build` in automatic mode with `typst compile`.
It measures compatibility. Many inputs invoke the official compiler, so the
success rate does not predict a speedup.

## Reproduce locally

Build the Blood executable. Use Python 3.11+, PyMuPDF, NumPy, Poppler's `pdftotext`,
Typst 0.15.1 and local checkouts of these revisions. The original run used
Linux x86-64, PyMuPDF 1.26.6 and Poppler 25.03.0.

| Repository | Revision | Used for |
| --- | --- | --- |
| [typst/packages](https://github.com/typst/packages) | `5aa7faa0e0c5c5a9cbffc8cf61b346a414928d26` | Templates and imported packages |
| [typst/typst](https://github.com/typst/typst) | `9dfd3a08500b7896045f907433cf7b4b02434fad` | Documentation and library examples |
| [typst/typst-dev-assets](https://github.com/typst/typst-dev-assets) | `53c12796fc6c62e12af8788ab80ebed686d5eedb` | Example images, data, bibliography and WebAssembly |

From this repository's root, point the flags at the three checkout roots.
Add `--limit 5` for a quick check. To run only the documentation examples,
replace the three `--suite` flags with `--suite examples`. Omit `--pixels`
to skip the extra checks requiring NumPy.

```sh
python3 scripts/check_public.py --binary ./typrst --typst typst \
  --packages ../packages --typst-src ../typst --assets ../typst-dev-assets \
  --suite templates --suite examples --suite paragraphs --pixels
```

Use trusted checkouts in a disposable offline environment. The driver runs no
project build scripts. Typst evaluates each entrypoint under its normal project
root, including any Typst plugins. The driver uses a temporary home and package
cache, directs Typst to the local packages tree and makes 0.15.1 reject network
downloads before connecting. No project files or PDFs are kept in this repo.

### Time the actual renderer mix

```sh
python3 scripts/check_public.py --binary ./typrst --typst typst \
  --packages ../packages --suite templates --pixels \
  --bench all --rounds 7 --json template-timings.json
```

This runs the same compatibility checks before timing each successful
project. Each round starts a fresh process for each CLI in shuffled order.
Both write a PDF. The script checks the bytes against that CLI’s verified
output after each run. Shared rejections have no timings. Use `--bench native`
to limit the timed subset to native matches. Without `--bench`, `--json`
still records which inputs used Typst, which matched natively and which failed.

The report separates native and delegated projects. Each speedup divides
Typst time by automatic build time. The median summarizes per-project ratios.
The total divides the sum of project medians for Typst by the same sum for
automatic builds, so a slow book can dominate that number. The JSON file
includes all wall and child CPU samples in nanoseconds. These runs use a
single Rayon worker and disable system fonts to match the compatibility test.
Use trusted inputs and allow enough time for two compilers per round per file.

To measure the effect of a [profile-guided Typst build](performance.md#profile-the-official-compiler-on-your-projects),
add `--fallback-typst target/typst-pgo`. The reference CLI `--typst` stays
the same for timing and correctness checks. The alternate executable runs
only when the automatic build delegates. The driver still requires exact PDF
bytes for every successful delegation and includes both executable paths in
the JSON report. See [template timings](performance.md#template-timings)
for an example of how the route mix affects the overall result.

### Optional New Computer Modern run

For a separate test of reports using New Computer Modern, point
`--newcm-dir` at the `files/fonts` directory from [typst-assets
0.15.1](https://crates.io/crates/typst-assets/0.15.1).

```sh
python3 scripts/check_public.py --binary ./typrst --typst typst \
  --packages ../packages --suite templates --pixels \
  --newcm-dir ../typst-assets-0.15.1/files/fonts
```

The driver copies only the four NewCM10 OTF files into a temporary
directory and sets `TYPRST_NEWCM_DIR` for native rendering. Typst uses
its own embedded copies. The native engine checks the font files against
the pinned release. Providing these fonts moved `basic-resume`,
`clickworthy-resume`, `grid-cv`, `mms-templates` and `zen-utbm-report` onto the native path.
Each matched Typst's text, bookmark and link checks. Without the flag,
each delegated and matched Typst's PDF bytes.

## Results with the default PDF settings

| Suite | Inputs | Native matches | Delegated PDF byte matches | Both rejected | Pages rendered | Worst native page error |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| Public templates | 108 | 8 | 96 | 4 | 1,040 | 0.00905% |
| Documentation examples | 713 | 646 | 64 | 3 | 727 | 0.00724% |
| Prose paragraphs | 397 | 247 | 0 | 150 | 247 | 0.05745% |
| Templates with NewCM | 108 | 13 | 91 | 4 | 1,040 | 0.00021% |
| Examples with NewCM | 713 | 653 | 57 | 3 | 727 | 0.01589% |

Both commands use `SOURCE_DATE_EPOCH=1700000000` and disable system fonts.
The NewCM rows rerun the same inputs with `--newcm-dir`.
Missing font warnings are common in templates. Native checks compare page count,
page size and text baseline origins within 0.01 pt, plus normalized text from
`pdftotext -layout`. For each link with a positive-width hit area, the source
page and target URI or destination page must match. The hit rectangle and
internal destination point must agree within 0.01 pt. The check converts
named and direct destinations to the same top-down page coordinates.
Rejections require matching error status and a shared primary diagnostic.

`--pixels` additionally compares bookmark titles, levels and pages, visible
glyphs, positions and rule segments. It renders each page at 144 dpi in
grayscale and divides the sum of absolute pixel differences by the reference
page's total ink. Every page must stay within 1%. These checks do not establish
byte identity, color fidelity or accessibility tag equivalence for native PDFs.

- With embedded fonts, Blood rendered `appreciated-letter/0.2.0`,
  `enunciado-facil-fcfm/0.1.0`, `husky-uw-thesis/0.1.0`, `monofolio/0.1.1`,
  `ohdsi-symposium-submission/0.1.0`, `stux-assignment/0.1.0`,
  `wonderous-book/0.1.2` and `yuan-resume/0.1.0`.
- Adding NewCM enabled `basic-resume/0.2.10`, `clickworthy-resume/1.1.0`,
  `grid-cv/0.1.0`, `mms-templates/0.1.0` and `zen-utbm-report/0.1.0`.
- Template failures were `fauve-cdb/0.1.0` (coordinate resolution),
  `ieee-monolith/0.1.0` (boolean in a length argument), `lucky-icml/0.7.0`
  (string plus type) and `manifesto/0.2.0` (requires HTML).
- Three examples in `crates/typst-library/src/pdf/accessibility.rs` use
  experimental PDF features. Separate checks with `--features a11y-extras`
  produced matching PDFs. `manifesto` also matched with `--features html -f html`.

[The manifest](../scripts/public_templates.json) pins all eight templates from
[typst/templates](https://github.com/typst/templates/tree/f9eaec673858c77faa31ba1c659fceb42e400849)
and a sample of 100 more. We took each preview package's highest numeric
`major.minor.patch` release, kept 898 with a `.typ` under `template/`, excluded
the eight official names, then used `random.Random(0x545950).sample` on sorted
`name/version` strings. The driver reads each package's declared entrypoint.
Examples come from `example` fences in `docs/content` and Rust doc comments in
`crates/typst-library/src`. Each runs separately with its referenced assets.

`--suite paragraphs` extracts standalone prose passages to stress line
wrapping. Many references lose their targets outside the containing document,
which accounts for most of the shared rejections. All 247 renderable
passages passed natively, including the accessibility guide footnote.

## Recheck experimental features

With the same local checkouts, these commands extract the three accessibility
examples, render the HTML template and compare the outputs in a temporary folder.

```sh
(
  set -e
  out=$(mktemp -d)
  export SOURCE_DATE_EPOCH=1700000000 TYPST_IGNORE_SYSTEM_FONTS=true
  export TYPST_PACKAGE_PATH="$PWD/../packages/packages" TYPST_CERT="$out"
  export TYPST_PACKAGE_CACHE_PATH="$out/cache"
  for lines in 119,136 177,202 237,263
  do
    sed -n "${lines}p" ../typst/crates/typst-library/src/pdf/accessibility.rs |
      sed -E 's,^/// ?(>>>)?,,' > "$out/example.typ"
    typst compile --features a11y-extras "$out/example.typ" "$out/ref.pdf"
    ./typrst compile --features a11y-extras "$out/example.typ" "$out/auto.pdf"
    cmp "$out/ref.pdf" "$out/auto.pdf"
  done
  input="$TYPST_PACKAGE_PATH/preview/manifesto/0.2.0/template/docs.typ"
  typst compile --features html -f html "$input" "$out/ref.html"
  ./typrst compile --features html -f html "$input" "$out/auto.html"
  cmp "$out/ref.html" "$out/auto.html"
)
```

## Repeated edits

`./typrst watch main.typ out.pdf` keeps the official compiler running. Use
`python3 scripts/check_watch.py` for a temporary project with an included
chapter or add `--packages ../packages` to check the five projects below.
This POSIX test edits private copies. It verifies the complete PDF against
a fresh official compile after startup and each of five distinct revisions.

| Template | Fresh compile | Initial watch | Watched edit |
| --- | ---: | ---: | ---: |
| appreciated-letter | 18.8 ms | 24.6 ms | 106.3 ms |
| charged-ieee | 182.7 ms | 169.1 ms | 115.5 ms |
| wonderous-book | 223.0 ms | 255.3 ms | 115.0 ms |
| classic-unipi-thesis | 1,694.5 ms | 1,560.1 ms | 189.8 ms |
| modern-uit-thesis | 2,762.9 ms | 2,806.4 ms | 579.8 ms |

These are illustrative wall times on one shared Linux CPU. Initial watch is
one launch. The other columns are medians over five changes to the main file
(first three rows) or an included chapter (last two). All 30 PDFs matched.
Watch latency runs from saving the edit to observing matching bytes, including
Typst's 100 ms event batching delay. That delay can dominate short builds.

Restart watch after changing fonts or command options. In a separate test,
replacing a custom font left the watcher using the old face even after a source
edit. Typst 0.15.1 omitted the font from `--deps`. For a one-off exact build,
use `./typrst build --engine typst main.typ -o out.pdf`.

## Check a smaller font search path

For a project with a controlled font set, test whether skipping the full system
scan helps. `--font-path` alone adds a search directory. The candidate below
explicitly combines it with `--ignore-system-fonts`. Each run compiles from
scratch with the official engine and a fixed timestamp. The check saves no
profile or output and fails if PDF bytes or diagnostic bytes differ.

```sh
packages=../packages/packages
doc="$packages/preview/silky-report-insa/0.5.3/template/main.typ"
RAYON_NUM_THREADS=1 python3 scripts/check_font_subset.py "$doc" \
  --package-path "$packages" --font-path /usr/share/fonts/truetype/liberation --runs 7
```

Typst discovered 445 distinct system font files on this Linux host. Of 20
templates requesting installed families, choosing directories from font names
in PDFs and warnings preserved only nine PDFs byte for byte. These four matching
examples show median wall times over seven runs on one shared CPU. All 84 PDFs
and diagnostic streams matched their respective references.

| Template | Directory under `/usr/share/fonts` | Typst | `typrst` full | `typrst` subset |
| --- | --- | ---: | ---: | ---: |
| silky-report-insa | `truetype/liberation` | 140.8 ms | 144.2 ms | 48.8 ms |
| sns-polylux-template | `truetype/dejavu` | 186.8 ms | 187.5 ms | 102.1 ms |
| eskd-drafting | `truetype/osifont` | 292.7 ms | 252.2 ms | 161.2 ms |
| xwysyy | `opentype/noto` | 420.7 ms | 406.7 ms | 370.1 ms |

If results match, apply the printed candidate flags to
`typrst build --engine typst` for that project. Repeat `--font-path` to test
additional directories.
Recheck after changes to source, dependencies, fonts, flags or Typst. Adding
Arabic, Chinese, emoji or raw code to the first report changed its PDF without
changing any warnings. Font priority and fallback both matter. Keep full
discovery when coverage is uncertain.
