#!/usr/bin/env bash
# BlackPearl installs plugins/ directly from GitHub's source ZIP. Stage both
# release binaries alongside the schema, never the developer's settings.
set -euo pipefail
cd "$(dirname "$0")/.."
dest=plugins/sparrow-runtime
linux=x86_64-unknown-linux-gnu
win=x86_64-pc-windows-gnu
export CARGO_TARGET_DIR="$PWD/target"
export CARGO_ENCODED_RUSTFLAGS="--remap-path-prefix=$HOME=/build"$'\x1f'"--remap-path-prefix=$PWD=/sparrow"$'\x1f'"--remap-path-prefix=${CARGO_HOME:-$HOME/.cargo}=/cargo"
cargo build --locked --release --target "$linux"
CARGO_ENCODED_RUSTFLAGS+=$'\x1f-C\x1flink-arg=-Wl,--no-insert-timestamp' cargo build --locked --release --target "$win"
install -m755 "target/$linux/release/sparrow" "$dest/sparrow"
install -m644 "target/$win/release/sparrow.exe" "$dest/sparrow.exe"
# Catch stale binaries after an edit to any production source or dependency.
sha256sum Cargo.toml Cargo.lock src/{main,acquire,http,matching,providers}.rs src/providers/*.rs \
    "$dest/sparrow" "$dest/sparrow.exe" > catalog.sha256
