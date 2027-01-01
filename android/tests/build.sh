#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "$0")/../.."
export PATH="$ANDROID_HOME/build-tools/35.0.0:$PATH"
platform="$ANDROID_HOME/platforms/android-35/android.jar"
out=target/android/fixture
rm -rf "$out"
mkdir -p "$out/classes"
cp -r target/android/x86_64/{lib,res} "$out/"
export PATH="$ANDROID_HOME/ndk/27.2.12479018/toolchains/llvm/prebuilt/linux-x86_64/bin:$PATH"
target=x86_64-linux-android
export CC_x86_64_linux_android=x86_64-linux-android30-clang AR_x86_64_linux_android=llvm-ar
cargo build --manifest-path tests/mobile-signatures/Cargo.toml --locked --release \
    --target "$target" --target-dir target/signatures
x86_64-linux-android30-clang -std=c11 -Wall -Werror -shared -fPIC -I tests/mobile-signatures \
    android/tests/signatures.c "target/signatures/$target/release/libsignature_fixture.a" \
    -Wl,--exclude-libs,ALL,--gc-sections,-z,defs,-z,max-page-size=16384 \
    -ldl -llog -lm -o "$out/lib/x86_64/libsignatures.so"
cp -R android/tests/res/. "$out/res/"
aapt2 compile --dir "$out/res" -o "$out/resources.zip"
aapt2 link -I "$platform" --manifest android/tests/AndroidManifest.xml \
    --java "$out" --custom-package com.omacus.notebook -A target/android/x86_64/assets \
    -o "$out/base.apk" "$out/resources.zip"
javac --release 11 -cp "$platform" -d "$out/classes" android/src/*.java android/tests/*.java "$out/com/omacus/notebook/R.java"
cd "$out"
d8 --lib "$platform" --min-api 30 --output . classes/com/omacus/notebook/*.class
zip -q base.apk classes.dex lib/x86_64/{libnotebook,libsignatures}.so
zipalign -f 4 base.apk aligned.apk
apksigner sign --ks "$HOME/.android/debug.keystore" --ks-key-alias androiddebugkey --ks-pass pass:android \
    --out fixture.apk aligned.apk
adb -e install --no-incremental "$PWD/fixture.apk"
