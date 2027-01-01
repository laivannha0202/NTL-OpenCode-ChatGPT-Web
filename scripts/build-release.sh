#!/usr/bin/env bash
# CI và đóng gói dùng cùng một artifact Cargo, kể cả khi HOME là thư mục tạm.
set -euo pipefail
cd "$(dirname "$0")/.."
export RUSTFLAGS="--remap-path-prefix=${CARGO_HOME:-$HOME/.cargo}=/cargo --remap-path-prefix=$PWD=/ntl --remap-path-prefix=$(rustc --print sysroot)=/rust"
cargo build --release --locked --target-dir target
