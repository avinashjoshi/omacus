#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "$0")/.."

xcodebuild -version
xcodebuild -showsdks
xcrun simctl list devices available -j > "$RUNNER_TEMP/devices.json"
python3 - "$RUNNER_TEMP/devices.json" "$1" <<'PY' > "$RUNNER_TEMP/destination"
import json
import sys

devices = json.load(open(sys.argv[1]))["devices"]
models = {"phone": "iPhone 17", "pad": "iPad Pro 11-inch", "duo": "iPhone Duo"}
for runtime, entries in sorted(devices.items(), reverse=True):
    if "iOS-" not in runtime:
        continue
    for device in entries:
        if device["name"].startswith(models[sys.argv[2]]):
            print(runtime, device["name"], file=sys.stderr)
            print(device["udid"])
            sys.exit()
sys.exit(f"No {sys.argv[2]} destination: {list(devices)}")
PY
id=$(<"$RUNNER_TEMP/destination")
defaults write com.apple.iphonesimulator ConnectHardwareKeyboard -bool NO
xcrun simctl bootstatus "$id" -b
bash apple/prepare.sh
project=(-project apple/Omacus.xcodeproj -scheme Omacus -derivedDataPath "$RUNNER_TEMP/build")
xcodebuild "${project[@]}" -showdestinations
bundle="$RUNNER_TEMP/notebook.xcresult"
trap 'if [[ -d "$bundle" ]]; then xcrun xcresulttool export attachments --path "$bundle" --output-path "$RUNNER_TEMP/screens" || true; fi' EXIT
xcodebuild "${project[@]}" -destination "platform=iOS Simulator,id=$id" \
  -parallel-testing-enabled NO -resultBundlePath "$bundle" -quiet test
