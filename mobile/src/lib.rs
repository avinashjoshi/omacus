//! C entry points for the serial native API in `include/omacus_mobile.h`.

pub mod sync;
mod sync_bridge;

use std::panic::{AssertUnwindSafe, catch_unwind};
use std::ptr;
use std::sync::mpsc::{Receiver, Sender, channel};
use std::thread;

use omacus_doc::{Library, is_sealed};
use omacus_engine::{Engine, Rates, Sheet, monotonic_ms};
use serde::Serialize;

const OK: i32 = 0;
const INVALID_INPUT: i32 = 1;
const INVALID_BOOK: i32 = 2;
const NO_PAGE: i32 = 3;
const DUPLICATE_PAGE: i32 = 4;
const INTERNAL: i32 = 5;

type Result<T> = std::result::Result<T, i32>;

#[repr(C)]
struct Bytes {
    data: *const u8,
    len: usize,
}

impl Bytes {
    unsafe fn slice(&self) -> Result<&[u8]> {
        if self.len == 0 {
            return Ok(&[]);
        }
        if self.data.is_null() || self.len > isize::MAX as usize {
            return Err(INVALID_INPUT);
        }
        Ok(unsafe { std::slice::from_raw_parts(self.data, self.len) })
    }

    unsafe fn text(&self) -> Result<String> {
        std::str::from_utf8(unsafe { self.slice()? })
            .map(str::to_owned)
            .map_err(|_| INVALID_INPUT)
    }

    unsafe fn id(&self) -> Result<String> {
        if self.len > 128 {
            return Err(INVALID_INPUT);
        }
        let id = unsafe { self.text()? };
        if valid_id(&id) {
            Ok(id)
        } else {
            Err(INVALID_INPUT)
        }
    }
}

fn valid_id(id: &str) -> bool {
    (1..=128).contains(&id.len())
        && id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_'))
}

#[repr(C)]
struct Reply {
    status: i32,
    bytes: Bytes,
}

impl From<Result<Vec<u8>>> for Reply {
    fn from(result: Result<Vec<u8>>) -> Self {
        let (status, data, len) = match result {
            Ok(data) => {
                let len = data.len();
                (OK, Box::into_raw(data.into_boxed_slice()).cast::<u8>(), len)
            }
            Err(status) => (status, ptr::null_mut(), 0),
        };
        Self {
            status,
            bytes: Bytes { data, len },
        }
    }
}

enum Command {
    Add(String),
    Edit(String, String),
    Snapshot,
    Answers(String, u64),
    Save,
}

struct Book {
    requests: Sender<Command>,
    replies: Receiver<Result<Vec<u8>>>,
}

fn spawn_worker(run: impl FnOnce() + Send + 'static) -> std::io::Result<thread::JoinHandle<()>> {
    thread::Builder::new()
        .name("omacus-notebook".into())
        .stack_size(8 * 1024 * 1024)
        .spawn(move || {
            #[cfg(target_vendor = "apple")]
            unsafe {
                libc::pthread_set_qos_class_self_np(libc::qos_class_t::QOS_CLASS_USER_INITIATED, 0);
            }
            run();
        })
}

impl Book {
    fn start(saved: Option<Vec<u8>>) -> Result<Self> {
        let (requests, inbox) = channel();
        let (outbox, replies) = channel();
        spawn_worker(move || {
            let mut notebook = match Notebook::open(saved) {
                Ok(notebook) => notebook,
                Err(status) => {
                    let _ = outbox.send(Err(status));
                    return;
                }
            };
            if outbox.send(Ok(Vec::new())).is_err() {
                return;
            }
            for command in inbox {
                if outbox.send(notebook.run(command)).is_err() {
                    break;
                }
            }
        })
        .map_err(|_| INTERNAL)?;
        replies.recv().map_err(|_| INTERNAL)??;
        Ok(Self { requests, replies })
    }

    fn call(&self, command: Command) -> Result<Vec<u8>> {
        self.requests.send(command).map_err(|_| INTERNAL)?;
        self.replies.recv().map_err(|_| INTERNAL)?
    }
}

struct Notebook {
    library: Library,
    engine: Engine,
    sheet: Sheet,
}

#[derive(Serialize)]
struct Page {
    id: String,
    text: String,
}

#[derive(Serialize)]
struct Snapshot {
    pages: Vec<Page>,
}

#[derive(Serialize)]
struct Answers {
    id: String,
    revision: u64,
    lines: Vec<Option<String>>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    limited: Vec<usize>,
}

const ANDROID_ANSWERS: bool = cfg!(any(target_os = "android", test));

impl Notebook {
    fn open(saved: Option<Vec<u8>>) -> Result<Self> {
        let library = match saved {
            None => Library::new(),
            Some(bytes) => {
                let library = Library::load_saved(&bytes).map_err(|_| INVALID_BOOK)?;
                if library.vault_json().is_some() || !library.conflicts().is_empty() {
                    return Err(INVALID_BOOK);
                }
                for id in library.page_ids() {
                    if !valid_id(&id) || library.snapshot(&id).is_none_or(|s| is_sealed(&s)) {
                        return Err(INVALID_BOOK);
                    }
                }
                library
            }
        };
        let sheet = if ANDROID_ANSWERS {
            Sheet::default().with_arithmetic_retry()
        } else {
            Sheet::default()
        };
        Ok(Self {
            library,
            engine: Engine::new(Rates::default()).with_clock(monotonic_ms),
            sheet,
        })
    }

    fn run(&mut self, command: Command) -> Result<Vec<u8>> {
        match command {
            Command::Add(id) => {
                if self.library.snapshot(&id).is_some() {
                    return Err(DUPLICATE_PAGE);
                }
                self.write(&id, "")
            }
            Command::Edit(id, text) => {
                if is_sealed(&text) {
                    return Err(INVALID_INPUT);
                }
                let current = self.library.snapshot(&id).ok_or(NO_PAGE)?;
                if current == text {
                    return Ok(Vec::new());
                }
                self.write(&id, &text)
            }
            Command::Snapshot => {
                let mut pages = Vec::new();
                for id in self.library.page_ids() {
                    let text = self.library.snapshot(&id).ok_or(INTERNAL)?;
                    pages.push(Page { id, text });
                }
                serde_json::to_vec(&Snapshot { pages }).map_err(|_| INTERNAL)
            }
            Command::Answers(id, revision) => {
                let text = self.library.snapshot(&id).ok_or(NO_PAGE)?;
                let mut limited = Vec::new();
                let lines = self
                    .engine
                    .eval_sheet(&text, &mut self.sheet)
                    .into_iter()
                    .enumerate()
                    .map(|(i, r)| {
                        if ANDROID_ANSWERS && !r.stale && r.hit_limit() {
                            limited.push(i);
                        }
                        (!r.stale && !r.display.is_empty()).then_some(r.display)
                    })
                    .collect();
                serde_json::to_vec(&Answers {
                    id,
                    revision,
                    lines,
                    limited,
                })
                .map_err(|_| INTERNAL)
            }
            Command::Save => Ok(self.library.save()),
        }
    }

    fn write(&mut self, id: &str, text: &str) -> Result<Vec<u8>> {
        if !self.library.reconcile(id, text, None).is_empty()
            || self.library.snapshot(id).as_deref() != Some(text)
        {
            return Err(INTERNAL);
        }
        Ok(Vec::new())
    }
}

fn guard<T>(f: impl FnOnce() -> Result<T>) -> Result<T> {
    catch_unwind(AssertUnwindSafe(f)).unwrap_or(Err(INTERNAL))
}

unsafe fn open(out: *mut *mut Book, saved: Option<Bytes>) -> i32 {
    guard(|| {
        if out.is_null() {
            return Err(INVALID_INPUT);
        }
        unsafe { out.write(ptr::null_mut()) };
        let saved = saved
            .map(|bytes| unsafe { bytes.slice().map(<[u8]>::to_vec) })
            .transpose()?;
        let book = Box::new(Book::start(saved)?);
        unsafe { out.write(Box::into_raw(book)) };
        Ok(OK)
    })
    .unwrap_or_else(|e| e)
}

#[unsafe(no_mangle)]
unsafe extern "C" fn omacus_new(out: *mut *mut Book) -> i32 {
    unsafe { open(out, None) }
}

#[unsafe(no_mangle)]
unsafe extern "C" fn omacus_load(saved: Bytes, out: *mut *mut Book) -> i32 {
    unsafe { open(out, Some(saved)) }
}

#[unsafe(no_mangle)]
unsafe extern "C" fn omacus_close(book: *mut Book) {
    if !book.is_null() {
        let _ = catch_unwind(|| drop(unsafe { Box::from_raw(book) }));
    }
}

#[unsafe(no_mangle)]
unsafe extern "C" fn omacus_add(book: Option<&Book>, id: Bytes) -> i32 {
    guard(|| {
        book.ok_or(INVALID_INPUT)?
            .call(Command::Add(unsafe { id.id()? }))
    })
    .map_or_else(|e| e, |_| OK)
}

#[unsafe(no_mangle)]
unsafe extern "C" fn omacus_edit(book: Option<&Book>, id: Bytes, text: Bytes) -> i32 {
    guard(|| {
        book.ok_or(INVALID_INPUT)?
            .call(Command::Edit(unsafe { id.id()? }, unsafe { text.text()? }))
    })
    .map_or_else(|e| e, |_| OK)
}

#[unsafe(no_mangle)]
unsafe extern "C" fn omacus_snapshot(book: Option<&Book>) -> Reply {
    guard(|| book.ok_or(INVALID_INPUT)?.call(Command::Snapshot)).into()
}

#[unsafe(no_mangle)]
unsafe extern "C" fn omacus_answers(book: Option<&Book>, id: Bytes, revision: u64) -> Reply {
    guard(|| {
        book.ok_or(INVALID_INPUT)?
            .call(Command::Answers(unsafe { id.id()? }, revision))
    })
    .into()
}

#[unsafe(no_mangle)]
unsafe extern "C" fn omacus_save(book: Option<&Book>) -> Reply {
    guard(|| book.ok_or(INVALID_INPUT)?.call(Command::Save)).into()
}

#[unsafe(no_mangle)]
unsafe extern "C" fn omacus_free_reply(reply: Reply) {
    let Bytes { data, len } = reply.bytes;
    if !data.is_null() {
        let bytes = ptr::slice_from_raw_parts_mut(data.cast_mut(), len);
        let mut bytes = unsafe { Box::from_raw(bytes) };
        zeroize::Zeroize::zeroize(&mut *bytes);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::{Value, json};
    use std::cell::Cell;

    thread_local! {
        static TICKS: Cell<u32> = const { Cell::new(0) };
    }

    fn tick() -> f64 {
        let n = TICKS.get();
        TICKS.set(n + 1);
        f64::from(n) * 200.0
    }

    fn calculate(book: &mut Notebook, id: &str, text: &str, revision: u64) -> Value {
        book.run(Command::Edit(id.into(), text.into())).unwrap();
        let reply = book.run(Command::Answers(id.into(), revision)).unwrap();
        serde_json::from_slice(&reply).unwrap()
    }

    #[test]
    fn transient_limit_recovers_before_dependencies_and_cache() {
        for id in ["ferry", "current"] {
            let mut book = Notebook::open(None).unwrap();
            book.run(Command::Add(id.into())).unwrap();
            book.engine = Engine::new(Rates::default()).with_clock(|| 0.0);
            assert_eq!(
                calculate(&mut book, id, "Ferry\n9 × 7", 1)["lines"][1],
                "63"
            );
            TICKS.set(0);
            book.engine = book.engine.clone().with_clock(|| tick().min(200.0));
            let text = "Ferry\n5 × 6\nprev + 2\ntotal";
            let expected = json!([null, "30", "32", "62"]);
            assert_eq!(
                calculate(&mut book, id, text, 2),
                json!({"id":id, "revision":2, "lines":expected})
            );
            let reads = TICKS.get();
            assert_eq!(calculate(&mut book, id, text, 3)["lines"], expected);
            assert_eq!(TICKS.get(), reads);
            assert_eq!(book.library.snapshot(id).unwrap(), text);
        }
    }

    #[test]
    fn persistent_limit_is_not_copyable_and_retries_only_one_simple_line() {
        let mut book = Notebook::open(None).unwrap();
        book.run(Command::Add("current".into())).unwrap();
        TICKS.set(0);
        book.engine = Engine::new(Rates::default()).with_clock(tick);
        let text = "5 * 6\n3 + 7\n100000!\nx = 7\n// comment";
        let reply = calculate(&mut book, "current", text, 1);
        assert_eq!(reply["lines"], json!([null, null, null, null, null]));
        assert_eq!(reply["limited"], json!([0, 1, 2, 3]));
        assert_eq!(TICKS.get(), 10);
        assert_eq!(
            calculate(&mut book, "current", text, 2)["limited"],
            reply["limited"]
        );
        assert_eq!(TICKS.get(), 10);
        book.engine = book.engine.clone().with_clock(|| 0.0);
        let next = calculate(&mut book, "current", "5 * 7\n1 / 0", 3);
        assert_eq!(
            next,
            json!({"id":"current","revision":3,"lines":["35",null]})
        );
    }

    #[test]
    fn limits_on_expensive_expressions_and_assignments_are_final() {
        for text in ["100000!", "10^10^7", "10**999999", "a = 5 * 6", "7; 5 * 6"] {
            let mut book = Notebook::open(None).unwrap();
            book.run(Command::Add("a".into())).unwrap();
            TICKS.set(0);
            book.engine = Engine::new(Rates::default()).with_clock(tick);
            let reply = calculate(&mut book, "a", text, 1);
            assert_eq!(reply["limited"], json!([0]), "{text}");
            assert_eq!(TICKS.get(), 2, "{text}");
        }
    }

    #[test]
    fn bridge_contains_a_panic_and_can_still_calculate() {
        extern "C" fn probe() -> i32 {
            guard(|| panic!("mobile bridge unwind probe")).unwrap_or_else(|status| status)
        }

        let book = Book::start(None).unwrap();
        book.call(Command::Add("a".into())).unwrap();
        assert_eq!(probe(), INTERNAL);
        book.call(Command::Edit("a".into(), "6 * 7".into()))
            .unwrap();
        let id = Bytes {
            data: b"a".as_ptr(),
            len: 1,
        };
        let reply = unsafe { omacus_answers(Some(&book), id, 1) };
        assert_eq!(reply.status, OK);
        let answer: Value =
            serde_json::from_slice(unsafe { reply.bytes.slice().unwrap() }).unwrap();
        unsafe { omacus_free_reply(reply) };
        assert_eq!(answer["lines"], json!(["42"]));
    }

    #[cfg(target_vendor = "apple")]
    #[test]
    fn worker_matches_user_initiated_bridge_and_keeps_large_stack() {
        spawn_worker(|| {
            let mut qos = libc::qos_class_t::QOS_CLASS_UNSPECIFIED;
            let worker = unsafe { libc::pthread_self() };
            let status =
                unsafe { libc::pthread_get_qos_class_np(worker, &mut qos, ptr::null_mut()) };
            assert_eq!(status, 0);
            assert!(matches!(qos, libc::qos_class_t::QOS_CLASS_USER_INITIATED));
            assert!(unsafe { libc::pthread_get_stacksize_np(worker) } >= 8 * 1024 * 1024);
        })
        .unwrap()
        .join()
        .unwrap();
    }

    #[test]
    fn editing_and_switching_pages_never_copies_an_old_dependency() {
        let book = Book::start(None).unwrap();
        for id in ["a", "b"] {
            book.call(Command::Add(id.into())).unwrap();
        }
        for (revision, id, rate, total) in [(1, "a", 7, "21"), (2, "b", 9, "27"), (3, "a", 4, "12")]
        {
            let text = format!("// café\nprice = {rate}\nprice × 3\n");
            book.call(Command::Edit(id.into(), text)).unwrap();
            let bytes = book.call(Command::Answers(id.into(), revision)).unwrap();
            assert_eq!(
                serde_json::from_slice::<Value>(&bytes).unwrap(),
                json!({"id":id, "revision":revision, "lines":[null,rate.to_string(),total,null]})
            );
        }
        let bytes = book.call(Command::Save).unwrap();
        let library = Library::load(&bytes).unwrap();
        assert_eq!(library.page_ids(), ["a", "b"]);
        assert_eq!(
            library.snapshot("b").unwrap(),
            "// café\nprice = 9\nprice × 3\n"
        );
    }

    #[test]
    fn reserved_lock_content_cannot_be_opened_or_edited_as_plain_text() {
        let mut library = Library::new();
        library.reconcile("a", "2 + 3", None);
        let book = Book::start(Some(library.save())).unwrap();
        let locked = "OMACUS-LOCK/1\nexample";
        assert_eq!(
            book.call(Command::Edit("a".into(), locked.into())),
            Err(INVALID_INPUT)
        );
        let saved = Library::load(&book.call(Command::Save).unwrap()).unwrap();
        assert_eq!(saved.snapshot("a").unwrap(), "2 + 3");
        assert_eq!(saved.doc_id(), library.doc_id());
        library.reconcile("a", locked, None);
        assert!(matches!(
            Book::start(Some(library.save())),
            Err(INVALID_BOOK)
        ));
    }
}
