use super::sync::{Error, Pairing, Request, Session};
use super::{Bytes, INVALID_INPUT, OK, Page, Reply, Result, guard};
use serde_json::{Value, json};
use std::ffi::c_void;
use std::ptr;

fn status(error: Error) -> i32 {
    match error {
        Error::Invalid => INVALID_INPUT,
        Error::Offline => 10,
        Error::Waiting => 11,
        Error::Mismatch => 12,
        Error::Rejected => 13,
        Error::Stale => 14,
        Error::Conflict => 15,
        Error::NeedsReview => 16,
        Error::Http(_) => 17,
    }
}

#[repr(C)]
struct Relay {
    context: *mut c_void,
    send: Option<unsafe extern "C" fn(*mut c_void, Bytes, Bytes, Bytes, Bytes, *mut Bytes) -> u16>,
}

fn borrowed(bytes: &[u8]) -> Bytes {
    Bytes {
        data: bytes.as_ptr(),
        len: bytes.len(),
    }
}

impl Relay {
    fn send(&self, request: Request) -> std::result::Result<(u16, Value), Error> {
        let send = self.send.ok_or(Error::Offline)?;
        let headers = serde_json::to_vec(&request.headers).map_err(|_| Error::Invalid)?;
        let mut reply = borrowed(&[]);
        let code = unsafe {
            send(
                self.context,
                borrowed(request.method.as_bytes()),
                borrowed(request.path.as_bytes()),
                borrowed(&headers),
                borrowed(&request.body),
                &mut reply,
            )
        };
        if code == 0 {
            return Err(Error::Offline);
        }
        if reply.len > 8 * 1024 * 1024 {
            return Err(Error::Invalid);
        }
        let bytes = unsafe { reply.slice() }.map_err(|_| Error::Invalid)?;
        let json = serde_json::from_slice(bytes).map_err(|_| Error::Invalid)?;
        Ok((code, json))
    }
}

unsafe fn create<T>(out: *mut *mut T, f: impl FnOnce() -> Result<T>) -> i32 {
    guard(|| {
        let out = unsafe { out.as_mut() }.ok_or(INVALID_INPUT)?;
        *out = ptr::null_mut();
        *out = Box::into_raw(Box::new(f()?));
        Ok(OK)
    })
    .unwrap_or_else(|e| e)
}

#[unsafe(no_mangle)]
unsafe extern "C" fn omacus_pair(
    relay: Relay,
    code: Bytes,
    name: Bytes,
    out: *mut *mut Pairing,
) -> i32 {
    unsafe {
        create(out, || {
            Pairing::request(&mut |r| relay.send(r), &code.text()?, &name.text()?).map_err(status)
        })
    }
}

#[unsafe(no_mangle)]
extern "C" fn omacus_pair_match(pair: Option<&Pairing>) -> Reply {
    guard(|| {
        let pair = pair.ok_or(INVALID_INPUT)?;
        Ok(json!({"numbers":pair.numbers(), "words":pair.four_words()})
            .to_string()
            .into_bytes())
    })
    .into()
}

#[unsafe(no_mangle)]
extern "C" fn omacus_pair_poll(pair: Option<&Pairing>, relay: Relay) -> i32 {
    guard(|| {
        if pair
            .ok_or(INVALID_INPUT)?
            .approved(&mut |r| relay.send(r))
            .map_err(status)?
        {
            Ok(OK)
        } else {
            Err(status(Error::Waiting))
        }
    })
    .unwrap_or_else(|e| e)
}

#[unsafe(no_mangle)]
unsafe extern "C" fn omacus_pair_confirm(
    pair: Option<&mut Pairing>,
    relay: Relay,
    numbers: Bytes,
    words: Bytes,
    offline: Bytes,
    selected: Bytes,
    out: *mut *mut Session,
) -> i32 {
    unsafe {
        create(out, || {
            let ids: Vec<String> =
                serde_json::from_slice(selected.slice()?).map_err(|_| INVALID_INPUT)?;
            pair.ok_or(INVALID_INPUT)?
                .confirm(
                    &mut |r| relay.send(r),
                    &numbers.text()?,
                    &words.text()?,
                    offline.slice()?,
                    &ids.iter().map(String::as_str).collect::<Vec<_>>(),
                )
                .map_err(status)
        })
    }
}

#[unsafe(no_mangle)]
unsafe extern "C" fn omacus_sync_open(checkpoint: Bytes, out: *mut *mut Session) -> i32 {
    unsafe { create(out, || Session::reopen(checkpoint.slice()?).map_err(status)) }
}

#[unsafe(no_mangle)]
extern "C" fn omacus_sync_checkpoint(session: Option<&Session>) -> Reply {
    guard(|| {
        let checkpoint = session.ok_or(INVALID_INPUT)?.checkpoint().map_err(status)?;
        Ok(checkpoint.as_bytes().to_vec())
    })
    .into()
}

#[unsafe(no_mangle)]
extern "C" fn omacus_sync_snapshot(session: Option<&Session>) -> Reply {
    #[derive(serde::Serialize)]
    struct SharedSnapshot {
        pages: Vec<Page>,
        pending: bool,
    }

    guard(|| {
        let session = session.ok_or(INVALID_INPUT)?;
        let pages = session
            .page_ids()
            .map(|id| Page {
                id: id.into(),
                text: session.page(id).unwrap().into(),
            })
            .collect();
        serde_json::to_vec(&SharedSnapshot {
            pages,
            pending: session.has_pending_changes(),
        })
        .map_err(|_| INVALID_INPUT)
    })
    .into()
}

#[unsafe(no_mangle)]
unsafe extern "C" fn omacus_sync_edit(
    session: Option<&mut Session>,
    id: Bytes,
    text: Bytes,
) -> i32 {
    guard(|| {
        session
            .ok_or(INVALID_INPUT)?
            .edit(&unsafe { id.id()? }, &unsafe { text.text()? })
            .map_err(status)
    })
    .map_or_else(|e| e, |_| OK)
}

#[unsafe(no_mangle)]
extern "C" fn omacus_sync_exchange(session: Option<&mut Session>, relay: Relay) -> i32 {
    guard(|| {
        session
            .ok_or(INVALID_INPUT)?
            .sync(&mut |r| relay.send(r))
            .map_err(status)
    })
    .map_or_else(|e| e, |_| OK)
}

unsafe fn close<T>(handle: *mut T) {
    if !handle.is_null() {
        let _ = guard(|| {
            drop(unsafe { Box::from_raw(handle) });
            Ok(())
        });
    }
}

#[unsafe(no_mangle)]
unsafe extern "C" fn omacus_pair_close(pair: *mut Pairing) {
    unsafe { close(pair) }
}

#[unsafe(no_mangle)]
unsafe extern "C" fn omacus_sync_close(session: *mut Session) {
    unsafe { close(session) }
}
