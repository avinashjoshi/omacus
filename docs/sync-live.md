# Live sync

A device keeps one WebSocket to its mailbox. The socket is on the same Durable Object that already stores the sealed library. When a write is accepted, that object tells every connected device the new revision number. The message is `{ "rev": N }`. It does not include the sealed library.

The device then pulls that library and merges it. The desktop window sleeps between frames, so the notice wakes it. Without that, an idle window only looked again on its fallback poll. The merge is the same one a poll already used. Page text, the sidebar, Recently deleted, handles, folder locks, and the shared settings are inside the library, so the server still sees only ciphertext.

A desktop edit waits about half a second after the last change, then one write carries it. The other open app hears the revision in that write and pulls. With the socket down, a visible app asks every couple of seconds, and again when it comes to the front or back online. The wait grows if the socket keeps failing, up to half a minute.

A page can be typed in while the pull is under way. The pull reads the page, merges, and installs the result, and a key can land between any two of those. The text typed since the read is folded into the merged page as a third copy: the text that was read is the start, the typed page is one side, the merged page is the other. The editor is then changed only where the page differs, so the cursor and undo stay. The desktop does the same when its window holds an edit that sync has not seen.

A device that joins has its own sidebar, handles, and settings, with revision numbers that were only ever counted on that device. On the first merge those numbers are set aside, so the copy already syncing wins where both have the same item, and anything only the new device has is kept. After that the two share one document and a later change wins as usual. The background pull does not run on the web while that first copy is being installed.

The folders, the order, and the short names sync too. Changing one of them changes no page text, so the web app tells sync when its saved sidebar differs from the one it last sent. It keeps the document it sent, so the next change is numbered after it.

Each device writes when it was last opened into the sealed library, beside the sidebar and the settings, at most once in ten minutes. It is seconds since 1970, keyed by the device id on the list. A merge keeps the later time for each device. The server cannot read it. An older app that rewrites the sidebar leaves the times out, and each newer device writes its own again the next time it opens.

Sync now, on the Sync card, reads the server's copy and sends this device's. Nothing depends on it.

The status says Live while the socket is up, Syncing while a save is going out, and Offline when this device is not connected. It does not say Synced.

## Reopening and reconnecting

The socket is a hint, not the saved copy. A returning web app opens a fresh connection and checks the mailbox even if no notice arrived. The relay records the socket's signed request in the same transaction as other mailbox changes. It must not put back an older revision or erase an invite that was just created.

Each client keeps the revision with the device state, page object versions and last synced pages it belongs to. A pull does not advance the saved revision before the pages and keys are saved. A pending delete or restore survives reopening the app. A missing page alone is not a delete.

## Test the round trip locally

With the desktop dependencies, Rust WebAssembly target, matching `wasm-bindgen`, Node and a display available, run from the repository root:

```sh
npm ci
npx playwright install chromium webkit
cargo build --locked
.github/scripts/build-web.sh --into site
unset OMACUS_LIVE_SYNC OMACUS_LIVE_APP OMACUS_LIVE_ACCESS
export OMACUS_JOINED=1 OMACUS_BIN="$PWD/target/debug/omacus" OMACUS_ART="$(mktemp -d)"
node tests/e2e/joined-native.mjs
npx playwright test tests/e2e/joined-{live,typing,mobile}.spec.mjs
```

On headless Linux, prefix the last command with `xvfb-run -a -s '-screen 0 1700x1100x24'`. Use a fresh scratch directory for the screenshots; pairing screens can contain private codes. These tests run the Worker with in-memory storage on loopback, not the deployed service. Publishing the app does not [deploy the Worker](sync-ops.md).

The native-only check also runs in macOS CI. It needs just the debug binary and Node, not a display or browser. It pairs two fresh profiles, exchanges edits in both directions and verifies the saved page after restarting each process. Each profile has a different temporary passphrase; the check never asks for a personal login or key.

The mobile test uses a real service worker and emulated touch screens. Chromium goes offline; in WebKit the test server drops requests. Both reload offline, reconnect and check that each line arrived exactly once. Then both sides edit the same line. The test picks the desktop version on the phone and checks that it survives a reload.

## Later: more than one person in a page

Not in this version. The wire unit is already an encrypted change to the library document. A later version can send that sealed change on the same socket, instead of only the revision number. Each device merges the change into its own copy. The server still cannot read it. Presence, cursors, and more than one person typing in a page are a separate step on top of that merge. They are not part of this connection.
