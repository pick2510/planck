#!/bin/sh
# Renders every script here into OUT (default: ./shots-out), without a display.
set -e
here=$(cd "$(dirname "$0")" && pwd)
out=${1:-shots-out}
mkdir -p "$out"
cd "$out"
cargo run --quiet --manifest-path "$here/../../../../Cargo.toml" -p planck-ui-egui --example ui_shot -- "$here"/*.jsonl
