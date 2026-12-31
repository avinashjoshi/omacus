#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "$0")/.."

toolchain=nightly-2026-12-28
rustup toolchain install "$toolchain" --profile minimal --component rust-src --no-self-update
rustc +"$toolchain" --version
flags=(
  --locked --release -p omacus-mobile --target-dir target/testflight
  -Zbuild-std=std,panic_unwind
  -Zbuild-std-features=panic-unwind,backtrace,backtrace-trace-only
)
case "${1:-}" in
  iphoneos)
    python3 apple/palette.py
    export IPHONEOS_DEPLOYMENT_TARGET=17.0
    SDKROOT=$(xcrun --sdk iphoneos --show-sdk-path)
    export SDKROOT
    cargo +"$toolchain" rustc "${flags[@]}" --target aarch64-apple-ios -- --print native-static-libs
    ;;
  test)
    host=$(rustc +"$toolchain" --print host-tuple)
    RUST_BACKTRACE=1 cargo +"$toolchain" test "${flags[@]}" --target "$host" --lib -- --nocapture
    ;;
  *) echo "Use iphoneos or test" >&2; exit 2 ;;
esac
