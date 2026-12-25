#!/bin/sh
# Prepare the comparison with official Typst: its sources at tag v0.15.1, the crates it locks, and the reference program
# tools/oracle built from them. Needs git, a Rust toolchain and about 4 GB. Safe to run again.
# TYPRST_REF is the directory for the sources (default ~/.cache/typrst-conform/ref).
set -eu
here=$(cd "$(dirname "$0")/../.." && pwd)
ref=${TYPRST_REF:-$HOME/.cache/typrst-conform/ref}
mkdir -p "$ref"
[ -d "$ref/typst" ] || git clone -q --depth 1 --branch v0.15.1 https://github.com/typst/typst.git "$ref/typst"
[ -d "$ref/vendor" ] || { (cd "$ref/typst" && cargo vendor --locked "$ref/vendor.new" > /dev/null) && mv "$ref/vendor.new" "$ref/vendor"; }
ORACLE_REF=$ref "$here/tools/oracle/build.sh"
