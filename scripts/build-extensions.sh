#!/bin/sh
# Builds the extensions of this repository into extensions/<name>/dist.
#   scripts/build-extensions.sh                 dist/plugin.wasm of each
#   scripts/build-extensions.sh <key> <tag>     signed files for the GitHub release <tag>
set -eu
cd "$(dirname "$0")/.."
# One target directory: the extensions share all their dependencies.
target=${CARGO_TARGET_DIR:-$PWD/target}
cargo build -p turbocord-plugin-host --no-default-features --features tool --bin turbocord-plugin
for name in typing-everywhere deleted-messages; do
    if [ $# -eq 0 ]; then
        CARGO_TARGET_DIR=$target/extensions "$target/debug/turbocord-plugin" build "extensions/$name"
    else
        CARGO_TARGET_DIR=$target/extensions "$target/debug/turbocord-plugin" release "$1" "extensions/$name" "$2"
    fi
done
