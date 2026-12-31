# Omacus for iPhone and iPad

Use an Apple silicon Mac, Xcode 27.3 (including iOS Simulator), Python 3
and stable Rust via rustup. The app targets iOS 17 or later. From the repo root:

```sh
bash apple/prepare.sh
open apple/Omacus.xcodeproj
```

Select **Omacus** and an iOS Simulator, then Run or Test. Repeat the prepare
step after changing Rust or the color tokens. It makes the generated palette
and links against the workspace’s debug static library, not a prebuilt download.
For a Debug device build use `bash apple/prepare.sh iphoneos`. For Release,
pass `release` after `iphoneos` or `iphonesimulator`. Each SDK and profile
links its own Rust library.

On a clean disposable simulator, `RUNNER_TEMP=$(mktemp -d) bash apple/simulator.sh phone`
runs the same tests as the PR workflow (`phone`, `pad` or `duo`). It selects
an installed runtime, turns off the simulated hardware keyboard and exports
test attachments. Tests write synthetic pages and use the simulator clipboard.

## Device archive

From a clean checkout, build the device library first. This is also how the
pull request check builds the archive, without signing or uploading it:

```sh
bash apple/prepare.sh iphoneos release
archive="$(mktemp -d)/Omacus.xcarchive"
xcodebuild -project apple/Omacus.xcodeproj -scheme Omacus -configuration Release \
  -destination 'generic/platform=iOS' -archivePath "$archive" \
  CODE_SIGNING_ALLOWED=NO OMACUS_BUNDLE_ID=org.example.Notebook \
  MARKETING_VERSION=1.2.3 CURRENT_PROJECT_VERSION=42 archive
python3 apple/check_archive.py "$archive" org.example.Notebook 1.2.3 42
```

For the owner’s private hosted build see [TestFlight Internal Only](TESTFLIGHT.md).
It is a separate, manually approved workflow, not a release or a PR build.

For a local signed archive use the approved Apple Developer team and the app’s
registered ID. The widget ID is the app ID plus `.QuickWidget`. Both need
matching provisioning on that team. Do **not** override
`PRODUCT_BUNDLE_IDENTIFIER` or a single profile for both targets.
Keep settings, signing material and archives outside the checkout. With
`TEAM`, `APP_ID`, `VERSION` and an unused `BUILD` set privately, and Xcode
configured for automatic signing:

```sh
bash apple/prepare.sh iphoneos release
archive="$HOME/Library/Developer/Xcode/Archives/$(date +%F)/Omacus-$BUILD.xcarchive"
xcodebuild -project apple/Omacus.xcodeproj -scheme Omacus -configuration Release \
  -destination 'generic/platform=iOS' -archivePath "$archive" \
  CODE_SIGN_STYLE=Automatic DEVELOPMENT_TEAM="${TEAM:?}" OMACUS_BUNDLE_ID="${APP_ID:?}" \
  MARKETING_VERSION="${VERSION:?}" CURRENT_PROJECT_VERSION="${BUILD:?}" archive
python3 apple/check_archive.py "$archive" "$APP_ID" "$VERSION" "$BUILD"
open "$archive"
```

Keep the Xcode log private. In Organizer verify both IDs and the build number.
Do not distribute this ordinary Release archive: it still imports `fstat`.
Use the private build below for TestFlight. Confirm the App Store Connect
record, tester access and export compliance separately. Sync uses Rust
cryptography in addition to Apple frameworks; no exemption is assumed.

The app icon is the 448px inner square of `assets/icon.svg` rendered at
1024px on its solid background, without the desktop rim or rounded mask.
WidgetKit uses the containing app’s identity; the widget view also includes
`icon-256.png`.

### Private TestFlight Rust build

The [manual internal build](TESTFLIGHT.md) and its unsigned check use a
separate Rust library in `target/testflight`. To reproduce without signing:

```sh
export RUNNER_TEMP="$(mktemp -d)"
bash apple/testflight-rust.sh iphoneos
python3 -I apple/testflight.py unsigned
python3 apple/check_archive.py --testflight "$RUNNER_TEMP/Internal.xcarchive" org.example.Notebook 1.2.3 42
```

This installs `nightly-2026-12-28` and `rust-src` alongside stable and rebuilds
the standard library using [unstable Cargo options](https://doc.rust-lang.org/cargo/reference/unstable.html#build-std).
Allow extra download and compile time. `backtrace-trace-only` keeps unwinding,
panic messages and locations, but prints frame addresses rather than looking
up symbols in image files. Before changing the pin, run
`bash apple/testflight-rust.sh test` for the host Release recovery and Sync
tests and repeat the unsigned device archive check.

Swift’s `#available` still runs. Link Xcode’s `libclang_rt.ios.a` first so
it handles that check instead of Rust’s weak fallback, which can read
`SystemVersion.plist`. Both private archive paths stop on privacy API matches
in either executable. This check does not replace Apple validation.

## Foreground Sync

Open **Pages → Sync**. On an already linked device choose **Add a phone or
computer**. Enter its one-time code on this device and compare all six digits
and four words before approving. Confirm the match here. Choose which local
pages to copy, or join without copying. Each original stays local. New pages
and Quick calculation also stay local.

**Shared** pages calculate and save offline. Tap the status in a shared page
or open **Pages → Sync** for **Sync now** or **Try again**. An exchange runs
on join and on request, not on a timer or in the background. Reopening loads
both notebooks from the device, without a network call. Pending means saved
here but not yet exchanged. Exchanged isn’t a receipt from another device.
After a save, Omacus opens directly on the last page you chose, with its
selection. If the protected copy can’t open, unlock and retry or explicitly
open local pages. A missing shared page never opens its local namesake.
Quick calculation and Back keep the previous page, including a shared one.
Check locks, conflicts or deletes on the other device. If a stale save stops
an edit, keep the app open and copy the unsaved text before leaving.

`SharedPages` serializes coalesced edits and exchanges through `ForegroundSync`.
The shared calculator uses an in-memory Rust book separate from the local
library. Even when IDs match, shared text never enters `Notebook.plist`.
The shared page ID, UTF-16 range and editing state are sealed alongside
the Rust checkpoint in one atomic write, outside the bytes exchanged by
Sync. An older checkpoint without a position still opens the local page.
Choosing a local page clears the shared position after the local save.
Never log or export a checkpoint, join code, proof or comparison.

The host uses AES-GCM and a non-synchronizing, unlocked-this-device-only
Keychain key. Only ciphertext is written under the backup-excluded Sync
directory with complete file protection and atomic replacement. The transport
is ephemeral HTTPS to `sync.omacus.com`, no redirects, 8 MiB each way,
10s inactivity and 20s resource timeouts per request. Only a debug simulator
build can substitute a loopback port.

For the desktop exchange, after `prepare.sh` and the `phone select` and
`phone build` steps of `simulator.sh` with one exported `RUNNER_TEMP`, run
`cargo test --locked -p omacus apple_foreground_peer -- --ignored --nocapture`.
The fixture runs `phone test` and requires the simulator to complete the
loopback handshake, two-way exchange and conflict/deletion checks. A separate
UI peer requires a receipt after terminating and relaunching the app offline,
editing a shared page, restarting offline to continue typing at the saved
caret and reopening it online. Only the debug simulator fixture
substitutes an example code and comparison on screen. It checks the real values
in memory against the disposable desktop before continuing. Other destinations
test protected storage and hosted views without starting a desktop peer.

## Local editor

The library is one protected, atomically replaced property list in Application
Support. The Rust book holds the pages; the envelope adds the active page ID
and UTF-16 selections. No account or exchange-rate download.
The app copies the normal formatted Omacus answer, not a Swift calculation.

The embedded **Quick calculation** widget is a small, static WidgetKit shortcut.
Add it from the Home Screen widget gallery, or test its exact link on a running
simulator with `xcrun simctl openurl booted omacus://quick`. No URL parameters
are accepted. The extension has no notebook access or shared storage. Only the
app opens the reserved local page (`local-quick-calculation`), reusing a blank
last line or adding a newline. That page is never offered for sync. Back
and a normal relaunch return to the previous page. The simulator tests render
the widget content in a host and open the URL, not the Home Screen gallery.
