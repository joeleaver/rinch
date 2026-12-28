//! **A program of its own**: its tests hold up the one storage thread of the
//! process, and one ends its process.
//!
//! Issue #3936: an `FsStore` does its file work on a worker thread, so a busy
//! disk never holds the thread that polls. The slow disk here is a FIFO in the
//! store's directory: a `get` of that key stays in the kernel until the test
//! writes to it, and everything started after it waits behind it.
#![cfg(all(unix, not(target_os = "android")))]

use std::fs::{self, File, OpenOptions};
use std::io::{BufRead, BufReader};
use std::os::unix::ffi::OsStrExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::OnceLock;
use std::sync::mpsc::channel;
use std::task::{Context, Poll, Waker};
use std::time::{Duration, Instant};

use rinch_storage::{FsStore, StorageError, StorageFuture, Store, finish_writes};

mod support;
use support::block_on;

const GATE: &str = "gate";

/// How long a step that takes no time may take before the test fails instead
/// of hanging. No test passes by waiting for it.
const STUCK: Duration = Duration::from_secs(60);

/// The storage thread, held up in a read until this is dropped.
struct Held(PathBuf);

impl Held {
    fn new(store: &FsStore, dir: &Path) -> Self {
        let path = dir.join(GATE);
        let c_path = std::ffi::CString::new(path.as_os_str().as_bytes()).unwrap();
        // SAFETY: a valid C string, which outlives the call.
        assert_eq!(unsafe { libc::mkfifo(c_path.as_ptr(), 0o600) }, 0);
        // On a thread of its own: file work done by the poll would never come
        // back from it.
        let (polled, answer) = channel();
        let store = store.clone();
        std::thread::spawn(move || {
            let pending = start(&mut store.get(GATE));
            let _ = polled.send(pending);
        });
        assert_eq!(
            answer.recv_timeout(STUCK),
            Ok(true),
            "the poll returns while the file work is held up"
        );
        Self(path)
    }
}

impl Drop for Held {
    fn drop(&mut self) {
        // Opening waits for the storage thread to be at the read, closing ends it.
        let opened = OpenOptions::new().write(true).open(&self.0);
        drop(opened.expect("the gate opens"));
    }
}

/// Poll once, with a waker that does nothing; whether it is pending.
fn start<T>(future: &mut StorageFuture<T>) -> bool {
    let mut cx = Context::from_waker(Waker::noop());
    matches!(future.as_mut().poll(&mut cx), Poll::Pending)
}

fn store() -> (tempfile::TempDir, FsStore) {
    let dir = tempfile::tempdir().unwrap();
    let store = FsStore::open(dir.path()).unwrap();
    (dir, store)
}

#[test]
fn the_polling_thread_goes_on_while_the_disk_holds_up_the_work() {
    let (dir, store) = store();
    let held = Held::new(&store, dir.path());

    let mut put = store.put("k", b"v");
    assert!(start(&mut put));
    let mut get = store.get("k");
    let mut list = store.list("");
    let mut delete = store.delete("absent");
    assert!(start(&mut get) && start(&mut list) && start(&mut delete));
    assert!(start(&mut put), "still not done");
    assert!(!dir.path().join("k").exists());

    drop(held);
    // A plain blocking executor, and no event loop.
    block_on(put).unwrap();
    assert_eq!(fs::read(dir.path().join("k")).unwrap(), b"v");
    assert_eq!(block_on(get).unwrap(), Some(b"v".to_vec()));
    assert!(block_on(list).unwrap().contains(&"k".to_string()));
    block_on(delete).unwrap();
}

#[test]
fn operations_take_effect_in_the_order_of_their_first_polls() {
    let (dir, store) = store();
    let clone = store.clone();
    let other = FsStore::open(dir.path()).unwrap();
    let held = Held::new(&store, dir.path());

    // Made first and started last: making a future starts nothing.
    let mut last = store.put("k", b"last");
    let mut first = store.put("k", b"first");
    let mut second = clone.put("k", b"second");
    let mut seen = other.get("k");
    let mut gone = other.put("gone", b"x");
    let mut delete = store.delete("gone");
    assert!(start(&mut first) && start(&mut second) && start(&mut seen));
    assert!(start(&mut gone) && start(&mut delete) && start(&mut last));

    drop(held);
    // Awaited in another order than started.
    block_on(last).unwrap();
    assert_eq!(block_on(seen).unwrap(), Some(b"second".to_vec()));
    block_on(second).unwrap();
    block_on(first).unwrap();
    block_on(gone).unwrap();
    block_on(delete).unwrap();
    assert_eq!(block_on(store.get("k")).unwrap(), Some(b"last".to_vec()));
    assert_eq!(block_on(store.get("gone")).unwrap(), None);
}

#[test]
fn a_started_write_finishes_though_its_future_is_dropped() {
    let (dir, store) = store();
    block_on(store.put("old", b"x")).unwrap();
    let held = Held::new(&store, dir.path());

    let mut put = store.put("started", b"v");
    let mut delete = store.delete("old");
    assert!(start(&mut put) && start(&mut delete));
    drop((put, delete));
    drop(store.put("never-polled", b"v"));
    assert!(!finish_writes(Duration::ZERO), "they are held up");

    drop(held);
    assert!(finish_writes(Duration::MAX));
    assert_eq!(fs::read(dir.path().join("started")).unwrap(), b"v");
    assert!(!dir.path().join("old").exists());
    assert!(!dir.path().join("never-polled").exists());
}

/// The close handler's case, on an interface thread that is not the process's
/// main one: saves start with `spawn_local`, and nobody holds their futures.
#[test]
fn an_interface_thread_waits_for_the_saves_it_spawned() {
    use rinch_core::task::spawn_local;
    rinch_core::mark_host_thread();
    let this = std::thread::current();
    let _waker = rinch_core::add_host_waker(move || this.unpark());
    let (dir, store) = store();
    let file = dir.path().join("k");
    let held = Held::new(&store, dir.path());

    let save = |value: &'static [u8]| {
        let put = store.put("k", value);
        spawn_local(async move { put.await.unwrap() })
    };
    save(b"earlier");
    let task = save(b"later");
    // The next turn of the loop starts them; the handler then waits, and the
    // storage thread needs nothing of this one to finish.
    rinch_core::drain_main_callbacks();
    assert!(!finish_writes(Duration::ZERO));
    drop(held);
    assert!(finish_writes(Duration::MAX));
    assert_eq!(fs::read(&file).unwrap(), b"later");

    // The wake came from the storage thread and is enough to run the task to
    // its end: this thread sleeps until its waker is called.
    while !task.is_finished() {
        std::thread::park();
        rinch_core::drain_main_callbacks();
    }
}

/// The pattern the docs warn of, by itself: spawned and waited for in one
/// handler, with no turn of the loop between.
#[test]
fn a_save_spawned_in_the_same_handler_has_not_started() {
    rinch_core::mark_host_thread();
    let (dir, store) = store();
    let put = store.put("k", b"v");
    rinch_core::task::spawn_local(async move { put.await.unwrap() });
    assert!(finish_writes(Duration::MAX), "it is not among the started");
    assert!(!dir.path().join("k").exists());

    rinch_core::drain_main_callbacks();
    assert!(finish_writes(Duration::MAX));
    assert_eq!(fs::read(dir.path().join("k")).unwrap(), b"v");
}

#[test]
fn a_failed_operation_answers_its_error_and_the_next_one_works() {
    let (dir, store) = store();
    // A directory in the file's place: it can be neither read nor replaced.
    fs::create_dir(dir.path().join("k")).unwrap();
    for failed in [
        block_on(store.put("k", b"v")),
        block_on(store.get("k")).map(drop),
        block_on(store.delete("k")),
    ] {
        assert!(matches!(failed, Err(StorageError::Io(_))), "{failed:?}");
    }
    assert!(finish_writes(Duration::MAX), "a failed write is finished");
    block_on(store.put("fine", b"v")).unwrap();
    let mut keys = block_on(store.list("")).unwrap();
    keys.sort();
    assert_eq!(keys, ["fine", "k"], "and no temp file is left");
    assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 2);
}

// ---------------------------------------------------------------- the exit

const CHILD_DIR: &str = "RINCH_STORAGE_3936_DIR";
const CHILD_MODE: &str = "RINCH_STORAGE_3936_MODE";
const EXITING: &str = "<<the exit has begun>>";

/// A normal exit waits for a write that was started and left alone.
#[test]
fn a_normal_exit_waits_for_the_started_writes() {
    for mode in ["exit", "return"] {
        let dir = tempfile::tempdir().unwrap();
        let mut child = Command::new(std::env::current_exe().unwrap())
            .args(["the_child_that_exits", "--exact", "--nocapture"])
            .env(CHILD_DIR, dir.path())
            .env(CHILD_MODE, mode)
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        let mut out = BufReader::new(child.stdout.take().unwrap()).lines();

        // The child says it is at its exit; its write is held up until then.
        let exiting = out.any(|line| line.unwrap().contains(EXITING));
        assert!(exiting, "{mode}: the child got to its exit");
        let gate = dir.path().join(GATE);
        let (opened, file) = channel::<File>();
        std::thread::spawn(move || {
            let _ = opened.send(OpenOptions::new().write(true).open(gate).unwrap());
        });
        // A child that did not wait is gone, and nobody reads the gate.
        let file = file.recv_timeout(STUCK);
        drop(file.unwrap_or_else(|_| panic!("{mode}: the child ended without its write")));

        out.for_each(drop);
        let status = child.wait().unwrap();
        assert_eq!(status.code(), Some(0), "{mode}: saved when the wait ended");
        assert_eq!(fs::read(dir.path().join("k")).unwrap(), b"v", "{mode}");
    }
}

/// The wait has an end: a disk that hangs for good does not keep the process.
/// It takes the whole ten seconds.
#[test]
fn an_exit_gives_up_on_a_write_that_never_finishes() {
    let dir = tempfile::tempdir().unwrap();
    let mut child = Command::new(std::env::current_exe().unwrap())
        .args(["the_child_that_exits", "--exact", "--nocapture"])
        .env(CHILD_DIR, dir.path())
        .env(CHILD_MODE, "exit")
        .stdout(Stdio::null())
        .spawn()
        .unwrap();
    let begun = Instant::now();
    let status = loop {
        if let Some(status) = child.try_wait().unwrap() {
            break status;
        }
        if begun.elapsed() > STUCK {
            child.kill().unwrap();
            child.wait().unwrap();
            panic!("the exit waits without an end");
        }
        std::thread::sleep(Duration::from_millis(20));
    };
    assert_eq!(status.code(), Some(3), "it ended with the write undone");
}

/// A forked child has the exit handler but no storage thread: it must not wait
/// for the write its parent has under way.
#[test]
fn a_forked_child_does_not_wait_at_its_exit() {
    let dir = tempfile::tempdir().unwrap();
    let status = Command::new(std::env::current_exe().unwrap())
        .args(["the_child_that_exits", "--exact", "--nocapture"])
        .env(CHILD_DIR, dir.path())
        .env(CHILD_MODE, "fork")
        .stdout(Stdio::null())
        .status()
        .unwrap();
    assert_eq!(status.code(), Some(0), "4: the forked child waited");
}

/// Not a test by itself: the process the test above starts.
#[test]
fn the_child_that_exits() {
    static SAVED: OnceLock<PathBuf> = OnceLock::new();
    extern "C" fn exiting() {
        let line = format!("{EXITING}\n");
        // SAFETY: the buffer is `line`'s. Not `print!`, which may already be
        // shut down at this point.
        unsafe { libc::write(1, line.as_ptr().cast(), line.len()) };
    }
    extern "C" fn waited() {
        let saved = SAVED.get().is_some_and(|file| file.exists());
        // SAFETY: no preconditions; it ends the process.
        unsafe { libc::_exit(if saved { 0 } else { 3 }) };
    }

    let Some(dir) = std::env::var_os(CHILD_DIR).map(PathBuf::from) else {
        return;
    };
    SAVED.set(dir.join("k")).unwrap();
    // Handlers run last registered first, and the store registers its own with
    // its first operation: `exiting`, the store's, `waited`.
    // SAFETY: plain functions with no captures.
    unsafe { libc::atexit(waited) };
    let store = FsStore::open(&dir).unwrap();
    std::mem::forget(Held::new(&store, &dir));
    assert!(start(&mut store.put("k", b"v")));
    let mode = std::env::var(CHILD_MODE).unwrap();
    if mode == "fork" {
        let forked = Instant::now();
        let mut status = 0;
        // SAFETY: the child only runs the exit handlers.
        unsafe {
            let child = libc::fork();
            if child == 0 {
                libc::exit(0);
            }
            assert_eq!(libc::waitpid(child, &mut status, 0), child);
        }
        // `waited` ran in the child, before the write was done.
        assert_eq!(libc::WEXITSTATUS(status), 3);
        // A child that waits does so for the whole ten seconds.
        let waited = forked.elapsed() >= Duration::from_secs(10);
        // SAFETY: no preconditions. This process's own write stays held up.
        unsafe { libc::_exit(if waited { 4 } else { 0 }) };
    }
    // SAFETY: as above.
    unsafe { libc::atexit(exiting) };
    if mode == "exit" {
        std::process::exit(0);
    }
}
