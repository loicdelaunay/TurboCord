#!/bin/sh
# Builds the module that the application carries, `engine.wasm`, after a change here.
set -eu
cd "$(dirname "$0")"
# Whose computer it was is nobody's business.
RUSTFLAGS="-C target-feature=+simd128 --remap-path-prefix=${CARGO_HOME:-$HOME/.cargo}=/cargo" cargo build --release --locked --target wasm32-unknown-unknown
cp "${CARGO_TARGET_DIR:-target}/wasm32-unknown-unknown/release/translate_engine.wasm" ../engine.wasm
# A test compares it with the sources: the module cannot be forgotten.
cat Cargo.toml Cargo.lock src/lib.rs | sha256sum | cut -d' ' -f1 >../engine.sha256
