# Omacus offline notebook

`cargo build --locked -p omacus-mobile` builds `libomacus_mobile.a`. Import
`mobile/include/omacus_mobile.h` directly. No files, UI or networking in Rust.

* One serial background owner per `OmacusBook` (Swift `OpaquePointer`).
  Pass `OmacusBytes` as pointer and byte count, never a NUL-terminated string.
  Keep inputs alive until return. Check every status; errors return no bytes.
  Copy successful replies into `Data` before `omacus_free_reply`. After an
  internal error discard the handle, retaining the last good save and edits.
* On first launch only, `omacus_new` creates zero pages. `omacus_add` takes
  a unique ID (1–128 ASCII letters, digits, `_` or `-`; use `UUID().uuidString`).
  Add two pages e.g. `a` and `b`. `omacus_edit` takes ID and full UTF-8 text.
  Use LF for line breaks. Open pages by matching ID in `omacus_snapshot`:
  `{"pages":[{"id":"a","text":"12 × 50\n18 × 24\n"},{"id":"b","text":""}]}`.
* After a successful edit, `omacus_answers(book, id, 7)` for page `a` gives
  `{"id":"a","revision":7,"lines":["600","432",null]}`. `lines` is
  `[String?]`: one display/copy string or null per LF-delimited line, including
  trailing empty lines. No fallback. Copy line index 1 as `432`. Invalidate
  answers immediately on editing. Use a new UInt64 request revision for each
  edit/open, evaluate the corresponding text in serial order and only display
  or copy if the active ID and revision still match. Skip superseded requests.
  On Android only, an optional `limited` array lists zero-based indices of
  lines stopped by the engine limit. Those entries in `lines` remain null.
* `omacus_save` returns the entire offline library, not JSON or a delta.
  Atomically save that data with local UI state (selection, active ID, etc.).
  `omacus_load` accepts only previously saved library bytes; do not substitute
  a new book on failure. Preserve unreadable data and report the error.

The worker keeps one incremental engine sheet and uses an 8 MiB stack, not
the calling thread's stack. Requests block until complete; coalesce typing
before submitting work. Different books share no results. This first client
has no live exchange rates, page handles, locks, vault state or sync. Only
load its own saves. It rejects reserved `OMACUS-LOCK/` content and libraries
with shared vault state or unresolved conflicts rather than editing them.

Run `cargo test -p omacus-mobile` and, on Linux, `bash mobile/tests/smoke.sh`.
The latter builds and links a C caller, saves two pages, then checks them
again in a second process.

## Foreground sync

`omacus_mobile::sync` is a separate owner for a shared notebook. It does not
change an offline book. The `omacus_pair_*` and `omacus_sync_*` calls in
`include/omacus_mobile.h` expose it separately. Run them on one serial
background worker, not the editor thread.

1. Supply a `Relay` callback that sends each request to the same trusted
   origin, with its exact path, method, headers and body bytes. Never follow
   redirects or log requests. Return the status and parsed JSON, including
   for HTTP errors. Bound response sizes and timeouts in the transport.
2. Call `Pairing::request` with the other device's invite code and a device
   name. Poll `approved` while waiting in the foreground (the relay's
   heartbeat expires after 30 seconds). Compare `numbers()` and `four_words()`
   on both devices. Only after
   the person confirms the match, call `confirm` with the matching values,
   the current `omacus_save` bytes and explicit page IDs. `Waiting` means
   the other device hasn't approved yet. Drop canceled pairings.
3. `confirm` returns a `Session` containing the received pages and pending
   copies of the selected pages. An empty selection shares nothing local.
   Use `page_ids`, `page` and `edit` on this session, not the source book.
   IDs belong to that session; do not overlay them on local pages by ID.
4. **The checkpoint contains unencrypted device keys and private text.**
   Before the first `sync`, after edits and after each successful exchange,
   atomically replace the whole checkpoint under authenticated platform
   encryption. Keep it out of logs, UI state, offline saves and backups.
   `Session::reopen` takes only previously authenticated plaintext. Retain
   the last good save on failure; never reset it. See `apple/README.md` for
   the Apple host and simulator test.

Each `sync` reads the signed v2 record and all its encrypted objects before
publishing any changes. This restores the current object revisions and key
wraps after restart. Only pending text is reconciled into that document,
not a merge of the entire offline library or its history. A stale write
gets one fresh read and retry. On error the session keeps its previous
base and pending edits. Stop for `Conflict` or `NeedsReview`: no automatic
choice between competing lines, deletion, lock handling or recovery fork.
This is intended for small notebooks, not background or live sync.

`cargo test -p omacus native_mobile_joins` exercises the Rust API against
two desktop sessions and the repository's disposable loopback relay.
