#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "$0")/.."

case "${1:-iphonesimulator}" in
  iphonesimulator) target=aarch64-apple-ios-sim ;;
  iphoneos) target=aarch64-apple-ios ;;
  *) echo "Use iphonesimulator or iphoneos" >&2; exit 2 ;;
esac

python3 apple/palette.py
rustup target add "$target"
export IPHONEOS_DEPLOYMENT_TARGET=17.0
SDKROOT=$(xcrun --sdk "${1:-iphonesimulator}" --show-sdk-path)
export SDKROOT
cargo rustc -p omacus-mobile --locked --target "$target" --target-dir target -- --print native-static-libs
