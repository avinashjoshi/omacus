#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "$0")/.."

sdk=${ANDROID_HOME:?Set ANDROID_HOME to the Android SDK}
export PATH="$sdk/build-tools/35.0.0:$sdk/ndk/27.2.12479018/toolchains/llvm/prebuilt/linux-x86_64/bin:$PATH"
platform="$sdk/platforms/android-35/android.jar"
abi=${1:-x86_64}
case "$abi" in
    x86_64) target=x86_64-linux-android ;;
    arm64-v8a) target=aarch64-linux-android ;;
    *) echo "Expected x86_64 or arm64-v8a" >&2; exit 1 ;;
esac
export "CC_${target//-/_}=${target}30-clang" "AR_${target//-/_}=llvm-ar"
name=${target//-/_}
export "CARGO_TARGET_${name^^}_LINKER=${target}30-clang"
export CARGO_PROFILE_DEV_DEBUG=0 CARGO_PROFILE_DEV_OPT_LEVEL=1
cargo build --locked --target-dir target/android-rust -p omacus-mobile --target "$target"

out="$PWD/target/android/$abi"
rm -rf "$out"
mkdir -p "$out"/{classes,res/drawable-nodpi,assets,lib/"$abi"}
"${target}30-clang" -std=c11 -Wall -Werror -shared -fPIC -I mobile/include \
    android/bridge.c android/sync.c "target/android-rust/$target/debug/libomacus_mobile.a" \
    -Wl,--exclude-libs,ALL,--gc-sections,-z,defs,-z,max-page-size=16384 \
    -ldl -llog -lm -o "$out/lib/$abi/libnotebook.so"
llvm-strip --strip-unneeded "$out/lib/$abi/libnotebook.so"

cp assets/icon-256.png "$out/res/drawable-nodpi/icon.png"
cp -R android/res/. "$out/res/"
cp assets/fonts/{JetBrainsMono-Regular.ttf,Inter-Regular.ttf,OFL.txt,Inter-OFL.txt} "$out/assets/"
python3 android/tokens.py "$out/res"
aapt2 compile --dir "$out/res" -o "$out/resources.zip"
aapt2 link -I "$platform" --manifest android/AndroidManifest.xml --java "$out" \
    -A "$out/assets" -o "$out/base.apk" "$out/resources.zip"
javac --release 11 -cp "$platform" -d "$out/classes" android/src/*.java "$out/com/omacus/notebook/R.java"
cd "$out"
d8 --lib "$platform" --min-api 30 --output . classes/com/omacus/notebook/*.class
zip -q base.apk classes.dex "lib/$abi/libnotebook.so"
zipalign -f 4 base.apk aligned.apk
key=${HOME}/.android/debug.keystore
if [[ ! -f "$key" ]]; then
    mkdir -p "$(dirname "$key")"
    keytool -genkeypair -keystore "$key" -alias androiddebugkey -storepass android \
        -keypass android -keyalg RSA -validity 10000 -dname "CN=Android Debug,O=Android,C=US"
fi
apksigner sign --ks "$key" --ks-key-alias androiddebugkey --ks-pass pass:android \
    --out omacus-debug.apk aligned.apk
apksigner verify omacus-debug.apk
echo "$out/omacus-debug.apk"
