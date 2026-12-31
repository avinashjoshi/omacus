#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "$0")/.."

destination() {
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
  defaults write com.apple.iphonesimulator ConnectHardwareKeyboard -bool NO
  xcodebuild "${project[@]}" -showdestinations
}

run() {
  xcodebuild "${project[@]}" -destination "platform=iOS Simulator,id=$(<"$RUNNER_TEMP/destination")" \
    -parallel-testing-enabled NO "$@"
}

project=(-project apple/Omacus.xcodeproj -scheme Omacus -derivedDataPath "$RUNNER_TEMP/build")
bundle="$RUNNER_TEMP/notebook.xcresult"

case "${2:-all}" in
  select) destination "$1" ;;
  build) run -quiet build-for-testing ;;
  test) run test-without-building -resultBundlePath "$bundle" ;;
  export)
    device="$(<"$RUNNER_TEMP/destination")"
    for trace in ~/Library/Developer/CoreSimulator/Devices/"$device"/data/Containers/Data/Application/*/Library/Caches/quick-focus-probe.log; do
      if [[ -f "$trace" ]]; then
        grep '^QuickProbe ' "$trace"
      fi
    done
    if [[ -d "$bundle" ]]; then
      xcrun xcresulttool get test-results summary --path "$bundle"
      xcrun xcresulttool export attachments --path "$bundle" --output-path "$RUNNER_TEMP/screens"
    fi ;;
  all)
    bash apple/prepare.sh
    destination "$1"
    run -quiet build-for-testing
    trap 'bash apple/simulator.sh "$1" export' EXIT
    run test-without-building -resultBundlePath "$bundle" ;;
  *) exit 2 ;;
esac
