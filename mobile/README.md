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
