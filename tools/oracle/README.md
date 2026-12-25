# Oracle

`typst-oracle` runs the official Typst 0.15.1 crates over many inputs in one process
and writes what they produced (diagnostics, document info, the flattened display list
of every page, HTML) as text. Our engine writes the same format, and
`scripts/conform/` compares the two. It is a development tool; typrst itself never uses it.

The format, the manifest, and the command line both engines share are specified in
[FORMAT.md](FORMAT.md).

## Build

Online, with the dependencies named in `Cargo.toml` (git tag `v0.15.1`):

    cargo build --release

Offline, against a local typst checkout and `cargo vendor` output:

    ORACLE_REF=/path/to/ref tools/oracle/build.sh     # needs $ORACLE_REF/typst and $ORACLE_REF/vendor

`build.sh` compiles a copy of the crate in which the git dependencies point into
`$ORACLE_REF/typst`, and prints the path of the binary
(`$ORACLE_REF/../tmp/oracle/target/release/typst-oracle`, or below `$ORACLE_TARGET`).

## Use

    typst-oracle dump --manifest cases.jsonl --out dumps [--jobs 6] [--shard 0/4] [--export files]
    typst-oracle repr 'calc.round(2.5)'

`--export` additionally writes the PDF, merged SVG, one PNG per page (or the HTML file) of
each case, which is useful for looking at a case or for comparing exporters.

A panic inside typst gives `RESULT panic` instead of ending the run. With `--jobs` above 1 the
`BEGIN`/`END` lines of different cases interleave.

## Conformance runs

    export TYPRST_REF=/path/to/ref        # typst/ (tag v0.15.1), vendor/ (cargo vendor), packages/
    uv run --no-project python -I scripts/conform/suite.py  ENGINE --list-failures --limit 20
    uv run --no-project python -I scripts/conform/suite.py  ENGINE --filter 'layout/grid' --json now.json --baseline before.json
    uv run --no-project python -I scripts/conform/suite.py  ENGINE --show grid-rtl
    uv run --no-project python -I scripts/conform/corpus.py --fetch
    uv run --no-project python -I scripts/conform/corpus.py ENGINE --group templates

Test files and fonts come from `$TYPRST_REF/vendor/typst-dev-assets`, the revision in typst's lock file; the
main branch of that repository has already moved on.

Reference dumps are cached in `$TYPRST_CONFORM_WORK/oracle` (default `$TYPRST_REF/../conform`) per
case, keyed by the case and the oracle binary.

A case passes if result, diagnostics (as a set, with hints and ranges), document info and every
visual item agree: lengths within 0.01pt, color components within 0.004, transform coefficients within
0.001, everything else exactly. Introspection tags, glyph clusters, call traces, diagnostic
order, PDF export diagnostics and SVG inside HTML are reported as *soft* differences; `--strict` turns
them into failures.

`suite.py --check-oracle` tests the oracle itself: the diagnostics in its dumps must equal the
`// Error:`, `// Warning:` and `// Hint:` annotations in typst's suite.
