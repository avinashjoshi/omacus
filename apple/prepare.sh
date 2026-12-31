#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "$0")/.."

case "${1:-iphonesimulator}" in
  iphonesimulator) target=aarch64-apple-ios-sim ;;
  iphoneos) target=aarch64-apple-ios ;;
  *) echo "Use iphonesimulator or iphoneos" >&2; exit 2 ;;
esac

case "${2:-debug}" in
  debug) profile=dev ;;
  release) profile=release ;;
  *) echo "Use debug or release" >&2; exit 2 ;;
esac

python3 apple/palette.py
rustup target add "$target"
export IPHONEOS_DEPLOYMENT_TARGET=17.0
SDKROOT=$(xcrun --sdk "${1:-iphonesimulator}" --show-sdk-path)
export SDKROOT
cargo rustc -p omacus-mobile --locked --target "$target" --profile "$profile" \
  --target-dir target -- --print native-static-libs
