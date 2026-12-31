# Android foreground Sync

In **Pages → Sync**, enter the one-time code from a linked device. Check
the six digits and four words there and here, approve there, then confirm
the match here. Local pages start unchecked. Each checked page becomes
an independent shared copy. Quick calculation is never offered. New pages
are local. This version can’t add pages to an already linked notebook.

Choose a page under **Shared**. Tap the page heading for **Sync now**.
**Pending** means saved on this device, not yet exchanged. **Exchanged**
doesn’t mean another device has received the edit. Sync runs when joining
and on request; opening the app and typing don’t contact the relay.
Keep the app open to retry a failed save. Unsaved edits are in memory
only. Stale writes, conflicting text and deletions stop for review; there
is no conflict resolution screen yet.

`ForegroundSync.get(context)` is the in-process client, not an Android
background service. It owns a serial worker and has no timer, Activity or
widget dependency. Observe each `CompletableFuture` on the main executor
without blocking it. Handle `Failure.status`, not diagnostic strings. Keep
requests in order and retain input typed while a save or exchange is in flight.

1. Call `open()` before choosing an editor. Only `null` means no link.
   On `PROTECTION`, leave the file alone and offer retry or deliberate local
   access. Opening doesn’t contact the relay.
2. `request(code, name)` returns a single-use invitation. Show its six digits
   and four words. Poll `approved(invitation)` while visible, more frequently
   than the 30-second heartbeat. Call `cancel(invitation)` when abandoned.
   Never log or save invites, comparisons, request contents or snapshots.
3. Only after the person verifies the match on both devices, call
   `confirm(invitation, numbers, words, offline, selectedIDs)`. Start with
   **nothing selected**. On the local notebook worker, finish the reviewed
   save and obtain `Book.savedDocument()` for exactly those pages before
   confirmation. Pass the Rust document, not the local envelope. Exclude
   `local-quick-calculation` by ID, never by title; the service also rejects
   the whole selection if it includes that ID. Selected pages are independent
   copies. A first write failure after successful confirmation can be retried
   with `saveConfirmation(invitation)` while the process lives.
4. The exact returned `Shared` instance is the revision token. Use its
   `pages` in a separate in-memory calculator, never the local `Book.State`,
   even for matching IDs. Coalesce `save(shared, id, text, position)` and
   await success before `exchange(shared)` on join or on user request.
   `pending` means saved here, not yet exchanged. A successful exchange is
   not a desktop receipt. Keep unsaved input on failure. Retry from the
   last committed revision, not a stale view; stop for `STALE`, `CONFLICT`
   or `REVIEW` without choosing a winner.
5. `move(shared, position)` seals a shared page ID, UTF-16 selection and
   editing state without changing the checkpoint or syncing. Pass `null`
   after saving an explicit local choice. Quick calculation should leave the
   prior position alone. Validate the returned position against the current
   shared pages and text before applying it; never fall back to a local
   namesake.

The Rust checkpoint includes device keys, base text and drafts. The service
seals it and the local position together using AES-256-GCM with a fresh
provider-generated IV and a non-exportable Android Keystore key.
`no_backup/sync.v1` contains IV, ciphertext and authentication tag. Only
sealed data goes into the synced temporary file before atomic replacement.
Missing keys or failed authentication stop reopening and replacement.
This does not require hardware-backed storage or a biometric prompt.
The separate local `notebook` file is not encrypted by Sync.

Rust provides signed requests. The app uses HTTPS to `sync.omacus.com`
only, no redirects or response cache. Limit each body to 8 MiB, with
10-second connection/read timeouts and a 20-second wait per request.
The sealed file limit is 16 MiB. This client is for small notebooks.

## Disposable emulator test

On a fresh, unlocked x86_64 emulator after `bash android/build.sh`, with
the SDK platform tools on `PATH`:

```sh
bash android/tests/build.sh
cargo test --locked -p omacus android_foreground_peer -- --ignored --nocapture
```

This installs a separate test APK with the same compiled client and JNI
library. Only its manifest permits cleartext to `127.0.0.1`. The Rust desktop
fixture and relay bind loopback. ADB reverse maps the disposable ports,
removes the relay route for the offline process and restores it for retry.
The test force-stops between phases and ends by corrupting the test copy and
deleting the test key. It then clears the fixture and drives the installed
editor with a second desktop peer. The fixture substitutes a sample code
and comparison on screen and compares the real values only in memory.
It checks opt-in transfer, force-stop and reopen with the route removed,
clipboard paste, Quick and Back, two-way exchange, save retry and review.
Destroy the emulator afterwards.
