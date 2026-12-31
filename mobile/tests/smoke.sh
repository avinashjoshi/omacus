#!/usr/bin/env bash
set -eu
cd "$(dirname "$0")/../.."
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
cargo build --locked -p omacus-mobile
cc -std=c11 -Wall -Wextra -Werror -Imobile/include mobile/tests/smoke.c \
    "${CARGO_TARGET_DIR:-target}/debug/libomacus_mobile.a" \
    -ldl -lm -pthread -o "$work/smoke"
"$work/smoke" write "$work/book"
"$work/smoke" read "$work/book"
