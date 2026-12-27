#!/bin/bash
# Usage: UNI_VENDOR=<vendored crates dir> CARGO_TARGET_DIR=<scratch> run.sh dump DIR | oracle CORPUS OUT | idna HOSTS OUT
set -euo pipefail
here="$(cd "$(dirname "$0")" && pwd)"
: "${UNI_VENDOR:?}" "${CARGO_TARGET_DIR:?}"
work="$CARGO_TARGET_DIR/src"; mkdir -p "$work/.cargo"
cp -R "$here/Cargo.toml" "$here/build.rs" "$here/src" "$work/"
printf '[source.crates-io]\nreplace-with = "v"\n[source.v]\ndirectory = "%s"\n' "$UNI_VENDOR" > "$work/.cargo/config.toml"
(cd "$work" && cargo build --release --offline -q -j 3)
exec "$CARGO_TARGET_DIR/release/uni-oracle" "$@"
