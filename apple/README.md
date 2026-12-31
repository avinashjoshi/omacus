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

## Integrating foreground Sync

There is no pairing or shared editor UI yet. Use `ForegroundSync.shared`
from the main model. It runs each call serially
off the UI thread. Never put the checkpoint, invite or proof in view state,
logs, clipboard history, `Notebook.plist`, a widget or a backup.

1. `open()` returns the separate shared notebook or nil if no save exists.
   A read or protection error is **not** a new session. Keep local editing
   available and offer retry after unlock. No network call is made on open.
2. On an explicit join, call `request(code:name:)`, show `match.numbers` and
   `match.words` for comparison and poll `approved(id)` while foregrounded
   (under the 30-second heartbeat). Use `cancel(id)` when dismissed.
3. Only on a confirmed match, pass `confirm(id, matching: ..., offline: ...,
   selected: ...)` the offline bytes returned by `Library.save` for the
   reviewed revision and just the selected IDs (default `[]`). Never
   offer the reserved local Quick calculation page. This copies selected
   text, not local history. Keep the original local pages. On first save
   failure, retry `saveConfirmation(id)` before any exchange, or cancel.
4. Keep shared and local selection, calculation state and undo histories
   separate even when IDs match. Never feed shared pages to `Library.save`.
   Coalesce typing; call `edit(revision, id:text:)` to persist the draft
   before `exchange(revision)` on join, resume or retry. Use each returned
   revision for the next call. Keep any newer editor input while waiting;
   on `.stale`, reload and compare rather than replaying a superseded edit.
   On `.offline` retry exchange. Stop for `.conflict` or `.review` without
   replacing either side. No automatic polling, deletion or resolution.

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
loopback handshake, two-way exchange and conflict/deletion checks. Other
destinations test protected storage without starting a desktop peer.

## Local editor

The library is one protected, atomically replaced property list in Application
Support. The Rust book holds the pages; the envelope adds the active page ID
and UTF-16 selections. No account, sync or exchange-rate download.
The app copies the normal formatted Omacus answer, not a Swift calculation.

The embedded **Quick calculation** widget is a small, static WidgetKit shortcut.
Add it from the Home Screen widget gallery, or test its exact link on a running
simulator with `xcrun simctl openurl booted omacus://quick`. No URL parameters
are accepted. The extension has no notebook access or shared storage. Only the
app opens the reserved local page (`local-quick-calculation`), reusing a blank
last line or adding a newline. Keep that page out of future sync sets. Back
and a normal relaunch return to the previous page. The simulator tests render
the widget content in a host and open the URL, not the Home Screen gallery.
