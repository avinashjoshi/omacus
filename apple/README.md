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
For the device ABI, use `bash apple/prepare.sh iphoneos` instead; no signing
team or distribution configuration is included.

On a clean disposable simulator, `RUNNER_TEMP=$(mktemp -d) bash apple/simulator.sh phone`
runs the same tests as the PR workflow (`phone`, `pad` or `duo`). It selects
an installed runtime, turns off the simulated hardware keyboard and exports
test attachments. Tests write synthetic pages and use the simulator clipboard.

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
