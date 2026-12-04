//! The one "UI" thread every test of this program runs its body on.
//!
//! The thread registers itself as the process's main thread
//! (`register_main_thread`, a process-wide `OnceLock`) with a queue-only
//! cross-thread dispatcher, before any test runs, exactly what
//! `RinchContext::new` does on its first call (`set_cross_thread_dispatcher_if_unset`,
//! then `register_main_thread`). libtest gives each `#[test]` a thread of its
//! own, and `Signal::set` panics on any thread but the registered one, so every
//! body is marshalled here (which also runs the bodies one at a time). A
//! worker's `run_on_main_thread` is then queued for this thread, the only one
//! in the process that drains the queue.
//!
//! **Every body leaves the thread as it found it.** Thread-local state is
//! shared by the tests that run here, one after another, in whatever order
//! libtest picks (`--shuffle` picks a different one per seed). So each test
//! drops or unregisters what it made: contexts, players, workers, and any
//! surface it registered by hand (`mount_render_surface` keeps a clone until
//! `unregister_render_surface`). [`on_ui_thread`] checks that after each body
//! ([`Leftovers`]) and fails the test that left something, naming it, rather
//! than the later test that would count it.
//!
//! **A body that hangs blocks every later test**: they queue behind it on this
//! one thread. A test that waits on something (a worker, a channel) bounds the
//! wait with a timeout and fails when it runs out.
//!
//! **Panic messages.** The UI thread is spawned from the first test that runs,
//! and inherits that test's output capture, so the panic hook writes every
//! later body's panic message into the first test's buffer, which libtest
//! shows for none of them. [`on_ui_thread`] therefore re-raises a body's panic
//! on the calling test thread as a new panic carrying the message, which lands
//! in that test's own output.
//!
//! With `clipboard`, the clipboard is the in-memory test backend, for every
//! module (`editor_paste_hook`, `embed_input_paste`): the backend is
//! process-wide, and no test of this program may reach the system clipboard.

use std::any::Any;
use std::sync::mpsc;
use std::sync::{Mutex, OnceLock};

type Job = Box<dyn FnOnce() + Send>;

/// Run `f` on the shared UI thread and propagate its panic (if any) back to
/// the calling test thread. Fails the calling test if `f` returned leaving
/// state behind on the thread (see [`Leftovers`]).
pub fn on_ui_thread<T: Send + 'static>(f: impl FnOnce() -> T + Send + 'static) -> T {
    static SENDER: OnceLock<Mutex<mpsc::Sender<Job>>> = OnceLock::new();
    let sender = SENDER.get_or_init(|| {
        let (tx, rx) = mpsc::channel::<Job>();
        std::thread::Builder::new()
            .name("rinch-test-ui".into())
            .spawn(move || {
                // Dispatcher first, as `RinchContext::new` does: a worker's
                // send between the two would otherwise find a main thread
                // registered and no dispatcher, and panic.
                rinch_core::set_cross_thread_dispatcher_if_unset(|f| {
                    rinch_core::queue_main_callback(f);
                });
                rinch_core::register_main_thread();
                #[cfg(feature = "clipboard")]
                rinch_clipboard::use_in_memory_clipboard();
                // The GPU antialiasing mode is latched, for the process, by
                // the first GPU renderer made. `embed_host_texture_2082` and
                // `embed_game_viewport_base_layer_1866` compare renders
                // exactly and need MSAA (an area-coverage render is not
                // repeatable on a parallel GPU, #2286); set here, it holds
                // whichever GPU test of this program runs first.
                #[cfg(feature = "gpu-renderer")]
                rinch::set_gpu_antialiasing(rinch::GpuAntialiasing::Msaa16);
                for job in rx {
                    job();
                }
            })
            .expect("spawn ui worker");
        Mutex::new(tx)
    });

    let (result_tx, result_rx) = mpsc::channel();
    let job: Job = Box::new(move || {
        let before = Leftovers::now();
        let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(f));
        // A body that panicked is reported as it is; what it left behind is
        // the panic's consequence, not a second finding.
        let leaked = match &result {
            Ok(_) => Leftovers::now().grown_since(&before),
            Err(_) => None,
        };
        let _ = result_tx.send((result, leaked));
    });
    sender
        .lock()
        .expect("ui sender lock")
        .send(job)
        .expect("ui worker alive");
    match result_rx.recv().expect("ui worker responded") {
        (Ok(v), None) => v,
        (Ok(_), Some(leaked)) => panic!(
            "this test left state on the shared UI thread, which a later test \
             would count; drop or unregister it before the body returns: {leaked}"
        ),
        (Err(payload), _) => panic!("{}", panic_message(payload.as_ref())),
    }
}

/// A panic payload as text: `panic!` with a format gives a `String`, with a
/// literal a `&str`.
fn panic_message(payload: &(dyn Any + Send)) -> String {
    if let Some(s) = payload.downcast_ref::<String>() {
        s.clone()
    } else if let Some(s) = payload.downcast_ref::<&str>() {
        (*s).to_string()
    } else {
        "the test body panicked with a non-string payload".to_string()
    }
}

/// What a test can leave on the UI thread that another test counts or trips
/// over, read before and after each body.
///
/// Not the main-thread callback queue: background threads a test started
/// (the spell checker a focused text field wakes, timers) post to it whenever
/// they finish, sometimes during the next test's body, so it is not a
/// per-test reading. What they post for a dropped context finds its app gone
/// and does nothing.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Leftovers {
    /// The thread's render-surface registry: inline `RenderSurface`s
    /// (`__render_surface_N`) and video sinks. An inline one left registered
    /// turns on every later context's surface pass (`embed_scene_no_surface`).
    surfaces: Vec<String>,
    /// Per-document caret blink clocks (`embed_caret_blink_clock_leak`).
    #[cfg(feature = "windowing")]
    blink_clocks: usize,
    /// Documents the thread's reactive counters track: one per live context
    /// (a `RinchContext` that outlived its test).
    counted_docs: usize,
    /// Effects stored on the thread outside any scope.
    stored_effects: usize,
    /// Child-insert observers (`on_child_inserted`).
    insert_observers: usize,
    /// Event handlers registered on the thread (a context's or editor's
    /// handlers outliving it).
    handlers: usize,
    /// Dismiss-stack entries (an overlay's Escape handler outliving it).
    dismiss_handlers: usize,
    /// App-level key listeners.
    app_key_listeners: usize,
    /// The process's GPU frames-in-flight limit (`embed_frames_in_flight_2688`
    /// sets it), which every later GPU renderer would read.
    #[cfg(feature = "gpu-renderer")]
    gpu_frames_in_flight: usize,
    /// Events in the process's native event queue, which nothing drains in a
    /// process with no desktop runtime (`embed_window_requests_2801`).
    #[cfg(feature = "windowing")]
    native_events: usize,
}

impl Leftovers {
    fn now() -> Self {
        Self {
            surfaces: rinch::render_surface::registered_viewport_names(),
            #[cfg(feature = "windowing")]
            blink_clocks: rinch::editor::blink_clock_count(),
            counted_docs: rinch_core::reactive::counted_doc_count(),
            stored_effects: rinch_core::stored_effect_count(),
            insert_observers: rinch_core::dom::insert_observer_count(),
            handlers: rinch_core::events::handler_count(),
            dismiss_handlers: rinch_core::events::dismiss_handler_count(),
            app_key_listeners: rinch_core::events::app_key_listener_count(),
            #[cfg(feature = "gpu-renderer")]
            gpu_frames_in_flight: rinch::gpu_frames_in_flight(),
            #[cfg(feature = "windowing")]
            native_events: rinch::shell::rinch_runtime::__native_events_queued(),
        }
    }

    /// What grew (or, for a setting, changed) since `before`, as a message,
    /// or `None` if nothing did.
    fn grown_since(&self, before: &Self) -> Option<String> {
        let mut grown = Vec::new();
        let new_surfaces: Vec<&String> = self
            .surfaces
            .iter()
            .filter(|n| !before.surfaces.contains(n))
            .collect();
        if !new_surfaces.is_empty() {
            grown.push(format!(
                "render surfaces still registered {new_surfaces:?} \
                 (a `mount_render_surface` needs its `unregister_render_surface`)"
            ));
        }
        #[cfg(feature = "windowing")]
        if self.blink_clocks > before.blink_clocks {
            grown.push(format!(
                "caret blink clocks {} -> {}",
                before.blink_clocks, self.blink_clocks
            ));
        }
        #[cfg(feature = "gpu-renderer")]
        if self.gpu_frames_in_flight != before.gpu_frames_in_flight {
            grown.push(format!(
                "the GPU frames-in-flight limit changed {} -> {}",
                before.gpu_frames_in_flight, self.gpu_frames_in_flight
            ));
        }
        #[cfg(feature = "windowing")]
        if self.native_events > before.native_events {
            grown.push(format!(
                "native events queued where nothing drains them {} -> {}",
                before.native_events, self.native_events
            ));
        }
        for (what, b, a) in [
            ("live documents", before.counted_docs, self.counted_docs),
            ("stored effects", before.stored_effects, self.stored_effects),
            (
                "child-insert observers",
                before.insert_observers,
                self.insert_observers,
            ),
            ("event handlers", before.handlers, self.handlers),
            (
                "dismiss handlers",
                before.dismiss_handlers,
                self.dismiss_handlers,
            ),
            (
                "app key listeners",
                before.app_key_listeners,
                self.app_key_listeners,
            ),
        ] {
            if a > b {
                grown.push(format!("{what} {b} -> {a}"));
            }
        }
        (!grown.is_empty()).then(|| grown.join("; "))
    }
}
