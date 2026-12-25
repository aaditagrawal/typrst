#!/bin/sh
# Offline build of the oracle against a local typst checkout and vendored crates.
#
#   ORACLE_REF      directory with typst/ (git tag v0.15.1) and vendor/ (cargo vendor output)
#   ORACLE_TARGET   cargo target dir (default: $ORACLE_REF/../tmp/oracle/target)
#
# Cargo.toml names the official git tag. This script builds from a copy of the
# crate in which those git dependencies are rewritten to paths below $ORACLE_REF
# (cargo cannot [patch] a git source it has never fetched while offline), with
# crates.io replaced by the vendor directory. Prints the path of the binary.
set -eu
here=$(cd "$(dirname "$0")" && pwd)
: "${ORACLE_REF:?set ORACLE_REF to the directory holding typst/ and vendor/}"
target=${ORACLE_TARGET:-$(cd "$ORACLE_REF/.." && pwd)/tmp/oracle/target}
work=$(dirname "$target")/src
mkdir -p "$work" "$target"
# Copy only what changed and stamp it with the current time: cargo compares mtimes.
rsync -rc --delete "$here/src" "$work/"
sed -E "s#^(typst[a-z-]*) = \{ git = \"https://github.com/typst/typst\", tag = \"v0.15.1\"#\1 = { path = \"$ORACLE_REF/typst/crates/\1\"#" \
  "$here/Cargo.toml" > "$work/Cargo.toml.new"
cmp -s "$work/Cargo.toml.new" "$work/Cargo.toml" || mv "$work/Cargo.toml.new" "$work/Cargo.toml"
rm -f "$work/Cargo.toml.new"
# Seed the resolver with the official versions; vendor/ holds exactly these.
[ -f "$work/Cargo.lock" ] || cp "$ORACLE_REF/typst/Cargo.lock" "$work/Cargo.lock"
cat > "$work/offline.toml" <<EOF
[source.crates-io]
replace-with = "vendored-sources"
[source."git+https://github.com/typst/typst-dev-assets?tag=v0.15.1"]
git = "https://github.com/typst/typst-dev-assets"
tag = "v0.15.1"
replace-with = "vendored-sources"
[source.vendored-sources]
directory = "$ORACLE_REF/vendor"
EOF
cd "$work"
CARGO_TARGET_DIR="$target" CARGO_BUILD_JOBS="${CARGO_BUILD_JOBS:-6}" \
  cargo build --release --offline --config "$work/offline.toml" "$@" >&2
echo "$target/release/typst-oracle"
