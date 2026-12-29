//! #3895: a window's thread and a `RinchContext`'s own thread, in one process,
//! each running its timers, signals, pictures and workers by itself.
//!
//! The window is played by a context on a thread that claims the main role and
//! installs a waking dispatcher, as the desktop shell does (a real window needs
//! a display). Both threads sleep until they are woken: nothing here polls, so
//! an answer whose wake went to the wrong thread hangs its test.
//!
//! **A program of its own**: the main interface thread, the dispatcher, the font
//! defaults and the colour scheme are the process's. The tests take turns. CI runs
//! it from a line of its own in `landing.yml`: nothing in the workspace turns
//! `worker` on.

#![cfg(all(feature = "embed", feature = "worker", not(target_arch = "wasm32")))]

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::Rc;
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{LazyLock, Mutex, MutexGuard, Once};
use std::thread::JoinHandle;
use std::time::Duration;

use rinch::embed::{RinchContext, RinchContextConfig};
use rinch::prelude::*;
use rinch::worker::{Replies, Worker, WorkerEvent};
use rinch_core::image::{ImageLoadResult, register_image_scheme};

/// Long enough that only a hang reaches it.
const HANG: Duration = Duration::from_secs(30);

static TURN: Mutex<()> = Mutex::new(());
/// Says that a load started, and waits to let it go on.
type Gate = (Sender<()>, Receiver<()>);

/// The sources whose loads wait for the test.
static GATES: LazyLock<Mutex<HashMap<String, Gate>>> = LazyLock::new(Default::default);

/// Take this test's turn.
fn turn() -> MutexGuard<'static, ()> {
    static SCHEME: Once = Once::new();
    SCHEME.call_once(|| {
        register_image_scheme("threads", |src: &str| {
            let gate = GATES.lock().unwrap().remove(src);
            if let Some((entered, open)) = gate {
                entered.send(()).unwrap();
                open.recv_timeout(HANG).expect("the test opens the gate");
            }
            ImageLoadResult::Decoded {
                rgba: vec![255; 3 * 2 * 4].into(),
                width: 3,
                height: 2,
            }
        });
    });
    TURN.lock().unwrap_or_else(|e| e.into_inner())
}

/// Have the load of `src` say when it starts, and wait to be let go.
fn gate(src: &str) -> (Receiver<()>, Sender<()>) {
    let (entered, was_entered) = mpsc::channel();
    let (open, opened) = mpsc::channel();
    GATES
        .lock()
        .unwrap()
        .insert(src.to_string(), (entered, opened));
    (was_entered, open)
}

fn double(n: String, replies: &Replies<String>) {
    replies.send((n.parse::<u32>().unwrap() * 2).to_string());
}

/// What an interface has seen arrive.
#[derive(Clone, Copy)]
struct Seen {
    /// Timers fired, each armed by the one before.
    ticks: Signal<u32>,
    /// Written by a thread the interface started.
    sent: Signal<u32>,
    /// A worker's reply.
    reply: Signal<String>,
}

type Job = Box<dyn FnOnce(&mut Interface) + Send>;

struct Interface {
    ctx: RinchContext,
    seen: Seen,
    woken: Receiver<()>,
    _worker: Worker<String, String>,
}

impl Interface {
    fn new(src: &str) -> Self {
        let src = src.to_string();
        let slot = Rc::new(Cell::new(None));
        let out = slot.clone();
        let config = RinchContextConfig {
            width: 200,
            height: 100,
            scale_factor: 1.0,
            theme: None,
            fonts: Vec::new(),
        };
        let mut ctx = RinchContext::new(config, move |__scope: &mut RenderScope| {
            let seen = Seen {
                ticks: Signal::new(0),
                sent: Signal::new(0),
                reply: Signal::new(String::new()),
            };
            out.set(Some(seen));
            rsx! {
                div {
                    img { src: src.clone() }
                    p { {move || format!("{} {} {}", seen.ticks.get(), seen.sent.get(), seen.reply.get())} }
                }
            }
        });
        let seen = slot.get().expect("mounted");
        let (wake, woken) = mpsc::channel();
        ctx.set_waker(move || {
            let _ = wake.send(());
        });
        let worker = Worker::<String, String>::spawn(double);
        worker.on_event(move |event| match event {
            WorkerEvent::Message(n) => seen.reply.set(n),
            other => panic!("the worker: {other:?}"),
        });
        worker.send("21".into());
        tick(seen.ticks);
        std::thread::spawn(move || seen.sent.send(7));
        Self {
            ctx,
            seen,
            woken,
            _worker: worker,
        }
    }

    /// Update each time this thread is woken, until `done`.
    fn run_until(&mut self, done: impl Fn(&Self) -> bool) {
        self.ctx.update(&[]);
        while !done(self) {
            self.woken
                .recv_timeout(HANG)
                .unwrap_or_else(|_| panic!("never woken; the document: {}", self.text()));
            self.ctx.update(&[]);
        }
    }

    fn all_arrived(&self) -> bool {
        self.text().contains("3 7 42") && self.picture() == 3.0
    }

    fn text(&self) -> String {
        let doc = self.ctx.app().doc().expect("mounted").clone();
        let doc = doc.borrow();
        rinch_dom::testing::get_text_content(&doc.tree, doc.tree.root_id)
    }

    /// The picture's laid-out width: its own once it has loaded.
    fn picture(&self) -> f32 {
        let doc = self.ctx.app().doc().expect("mounted").clone();
        let doc = doc.borrow();
        let img = rinch_dom::testing::query_selector(&doc.tree, "img")[0];
        doc.tree.get(img).expect("the img").layout.width
    }
}

/// Three timers, each armed when the last one fires.
fn tick(ticks: Signal<u32>) {
    set_timeout(1, move || {
        ticks.update(|n| *n += 1);
        if ticks.get() < 3 {
            tick(ticks);
        }
    });
}

/// A thread with one interface on it, running what the test hands it.
struct Host {
    jobs: Option<Sender<Job>>,
    thread: Option<JoinHandle<()>>,
}

impl Host {
    /// As a host that embeds rinch on a thread of its own.
    fn embedded(src: &'static str) -> Self {
        Self::start(src, || ())
    }

    /// As the desktop shell: the main interface thread, with a dispatcher.
    fn window(src: &'static str) -> Self {
        Self::start(src, || {
            rinch_core::set_cross_thread_dispatcher(|f| {
                rinch_core::queue_main_callback(f);
            });
            rinch_core::claim_main_thread();
        })
    }

    fn start(src: &'static str, before: fn()) -> Self {
        let (jobs, rx) = mpsc::channel::<Job>();
        let thread = std::thread::spawn(move || {
            before();
            let mut interface = Interface::new(src);
            while let Ok(job) = rx.recv() {
                job(&mut interface);
            }
        });
        Self {
            jobs: Some(jobs),
            thread: Some(thread),
        }
    }

    /// Start `job` on the thread; its answer comes on the receiver.
    fn begin<T: Send + 'static>(
        &self,
        job: impl FnOnce(&mut Interface) -> T + Send + 'static,
    ) -> Receiver<T> {
        let (tx, rx) = mpsc::channel();
        self.jobs
            .as_ref()
            .unwrap()
            .send(Box::new(move |interface| {
                let _ = tx.send(job(interface));
            }))
            .expect("the thread runs");
        rx
    }

    fn run<T: Send + 'static>(&self, job: impl FnOnce(&mut Interface) -> T + Send + 'static) -> T {
        self.begin(job)
            .recv_timeout(HANG)
            .expect("the thread answers")
    }

    /// End the thread, and wait until it has.
    fn end(mut self) {
        self.finish().expect("the thread ends without a panic");
    }

    fn finish(&mut self) -> std::thread::Result<()> {
        self.jobs = None;
        self.thread.take().map_or(Ok(()), JoinHandle::join)
    }
}

impl Drop for Host {
    fn drop(&mut self) {
        let _ = self.finish();
    }
}

fn everything_arrives(interface: &mut Interface) {
    interface.run_until(Interface::all_arrived);
}

#[test]
fn both_run_timers_signals_pictures_and_workers_at_once() {
    let _turn = turn();
    // The same picture on both: one load answers two threads.
    let (started, open) = gate("threads:shared");
    let window = Host::window("threads:shared");
    let context = Host::embedded("threads:shared");
    started.recv_timeout(HANG).expect("the load starts");
    // Both documents wait for it before it answers.
    window.run(|_| ());
    context.run(|_| ());
    let (a, b) = (
        window.begin(everything_arrives),
        context.begin(everything_arrives),
    );
    open.send(()).unwrap();
    a.recv_timeout(HANG).expect("the window has everything");
    b.recv_timeout(HANG).expect("the context has everything");
}

/// Hold one thread inside a job while the other gets everything it waits for.
fn holding(held: &Host, other: &Host) {
    let (release, released) = mpsc::channel::<()>();
    let (holding, is_held) = mpsc::channel();
    let after = held.begin(move |interface| {
        holding.send(()).unwrap();
        released.recv_timeout(HANG).expect("released");
        everything_arrives(interface);
    });
    is_held.recv_timeout(HANG).unwrap();
    other.run(everything_arrives);
    release.send(()).unwrap();
    after
        .recv_timeout(HANG)
        .expect("the held thread catches up");
}

#[test]
fn holding_the_window_does_not_delay_the_context() {
    let _turn = turn();
    let window = Host::window("threads:held-window");
    let context = Host::embedded("threads:beside-held-window");
    holding(&window, &context);
}

#[test]
fn holding_the_context_does_not_delay_the_window() {
    let _turn = turn();
    let window = Host::window("threads:beside-held-context");
    let context = Host::embedded("threads:held-context");
    holding(&context, &window);
}

/// The last thing to arrive is the picture, so only its own wake can show it.
#[test]
fn a_picture_wakes_the_thread_that_waits_for_it() {
    let _turn = turn();
    let window = Host::window("threads:beside-late-picture");
    window.run(everything_arrives);
    let (started, open) = gate("threads:late-picture");
    let context = Host::embedded("threads:late-picture");
    started.recv_timeout(HANG).expect("the load starts");
    context.run(move |interface| {
        interface.run_until(|i| i.text().contains("3 7 42"));
        // Drained with nothing queued: no wake is owed.
        while interface.woken.try_recv().is_ok() {}
        interface.ctx.update(&[]);
        open.send(()).unwrap();
        interface
            .woken
            .recv_timeout(HANG)
            .expect("woken for the picture");
        everything_arrives(interface);
    });
}

/// So does a frame for a `RenderSurface`, submitted by a render thread.
#[test]
fn a_surfaces_frame_wakes_the_thread_the_surface_is_on() {
    let _turn = turn();
    let _window = Host::window("threads:beside-surface");
    let context = Host::embedded("threads:surface");
    context.run(|interface| {
        everything_arrives(interface);
        while interface.woken.try_recv().is_ok() {}
        interface.ctx.update(&[]);
        let writer = rinch::render_surface::create_render_surface().writer();
        std::thread::spawn(move || writer.submit_frame(&[255; 4], 1, 1))
            .join()
            .unwrap();
        interface
            .woken
            .recv_timeout(HANG)
            .expect("woken for the frame");
    });
}

/// A context made in a worker's handler (#3908). What its component starts, and
/// what is started in an `update()`, runs in an `update()` and only there; what the
/// handler starts, between messages and only there, so it may borrow the context.
#[test]
fn a_context_on_a_workers_thread_and_the_workers_loop_keep_to_their_own_work() {
    thread_local! {
        static HUD: RefCell<Option<RinchContext>> = const { RefCell::new(None) };
        static LOG: RefCell<Vec<&'static str>> = const { RefCell::new(Vec::new()) };
    }
    fn note(what: &'static str) {
        LOG.with_borrow_mut(|log| log.push(what));
    }
    fn log() -> String {
        LOG.with_borrow(|log| log.join(", "))
    }
    /// What a handler's timer does with its context.
    fn frame(what: &'static str) {
        HUD.with_borrow_mut(|hud| hud.as_mut().unwrap().update(&[]));
        note(what);
    }
    /// As the editor's paste and a third party's request do.
    fn ask(what: &'static str) {
        let id = rinch_core::park_main_callback::<()>(move |()| note(what));
        let home = rinch_core::HostThread::current();
        std::thread::spawn(move || home.run(move || rinch_core::resume_main_callback(id, ())));
    }
    fn handler(step: String, replies: &Replies<String>) {
        if step == "make" {
            let config = RinchContextConfig {
                width: 200,
                height: 100,
                scale_factor: 1.0,
                theme: None,
                fonts: Vec::new(),
            };
            let mut ctx = RinchContext::new(config, move |__scope: &mut RenderScope| {
                set_timeout(1, || note("context timer"));
                ask("context answer");
                // Runs in an `update()`, but in no document.
                let home = rinch_core::HostThread::current();
                std::thread::spawn(move || {
                    home.run(|| {
                        set_timeout(1, || note("sent timer"));
                    })
                });
                rsx! { div {} }
            });
            let (wake, woken) = mpsc::channel();
            ctx.set_waker(move || {
                let _ = wake.send(());
            });
            // `HUD` is empty until this handler is about to return.
            set_timeout(1, || frame("handler timer"));
            spawn_local(async { frame("handler task") });
            // Sent to the thread by name, so an `update()`'s.
            ask("handler answer");
            let here = std::thread::current().id();
            rinch_core::run_on_main_thread(move || {
                assert_eq!(std::thread::current().id(), here);
            });
            ctx.update(&[]);
            while LOG.with_borrow(Vec::len) < 4 {
                woken.recv_timeout(HANG).expect("woken");
                ctx.update(&[]);
            }
            std::thread::sleep(Duration::from_millis(20));
            ctx.update(&[]);
            let mut got = LOG.take();
            got.sort_unstable();
            HUD.set(Some(ctx));
            replies.send(got.join(", "));
        } else if step == "leave" {
            // Due with no `update()` until the next message.
            HUD.with_borrow(|hud| {
                let doc = hud.as_ref().unwrap().app().doc().unwrap();
                let _in_context = rinch_core::push_context_root(doc.borrow().doc_key());
                set_timeout(1, || note("context timer"));
            });
            let r = replies.clone();
            set_timeout(20, move || r.send(log()));
        } else {
            // Comes due while this handler works, before its own `update()`.
            let r = replies.clone();
            set_timeout(1, move || {
                frame("handler timer");
                r.send(log());
            });
            std::thread::sleep(Duration::from_millis(20));
            LOG.take();
            frame("handler");
            replies.send(log());
        }
    }

    let _turn = turn();
    let window = Host::window("threads:beside-worker-context");
    let got = window.run(|interface| {
        let worker = Worker::<String, String>::spawn(handler);
        let got = Rc::new(RefCell::new(Vec::new()));
        let g = got.clone();
        worker.on_event(move |event| g.borrow_mut().push(event));
        let mut replies = Vec::new();
        // The last answer is the timer's that "update" left behind.
        for (n, step) in ["make", "leave", "update", ""].into_iter().enumerate() {
            if !step.is_empty() {
                worker.send(step.into());
            }
            interface.run_until(|_| got.borrow().len() > n);
            match &got.borrow()[n] {
                WorkerEvent::Message(m) => replies.push(m.clone()),
                other => panic!("{step}: {other:?}"),
            }
        }
        replies
    });
    assert_eq!(
        got,
        [
            "context answer, context timer, handler answer, sent timer",
            "handler task, handler timer",
            "context timer, handler",
            "context timer, handler, handler timer",
        ]
    );
}

/// The app starts after the context: its thread still becomes the main one.
#[test]
fn a_context_made_before_the_window_keeps_its_own_work() {
    let _turn = turn();
    let context = Host::embedded("threads:first");
    context.run(|_| ());
    let window = Host::window("threads:second");
    window.run(everything_arrives);
    context.run(everything_arrives);
    let (tx, ran_on) = mpsc::channel();
    let window_thread = window.run(|_| std::thread::current().id());
    std::thread::spawn(move || {
        rinch_core::run_on_main_thread(move || tx.send(std::thread::current().id()).unwrap());
    });
    window.run(move |interface| {
        interface.run_until(|_| !rinch_core::main_callbacks_pending());
        let mut ran = ran_on.try_recv().ok();
        while ran.is_none() {
            interface.woken.recv_timeout(HANG).expect("woken for it");
            interface.ctx.update(&[]);
            ran = ran_on.try_recv().ok();
        }
        assert_eq!(ran, Some(window_thread));
    });
}

#[test]
fn a_context_that_ends_mid_load_leaves_the_rest_running() {
    let _turn = turn();
    let window = Host::window("threads:outlives");
    let (started, open) = gate("threads:orphan");
    let context = Host::embedded("threads:orphan");
    started.recv_timeout(HANG).expect("the load starts");
    context.end();
    open.send(()).unwrap();
    window.run(everything_arrives);
    // A later thread takes the ended one's place, and the same picture.
    let next = Host::embedded("threads:orphan");
    next.run(everything_arrives);
}

#[test]
fn writing_the_contexts_signal_from_the_window_panics_and_says_what_to_call() {
    let _turn = turn();
    let window = Host::window("threads:writer");
    let context = Host::embedded("threads:owner");
    let theirs = context.run(|interface| interface.seen.sent);
    let said = window.run(move |_| {
        let panic = std::panic::catch_unwind(move || theirs.set(9)).expect_err("it panics");
        panic
            .downcast_ref::<String>()
            .cloned()
            .or_else(|| panic.downcast_ref::<&str>().map(|s| s.to_string()))
            .expect("a message")
    });
    assert!(said.contains("signal.send("), "{said}");
    context.run(everything_arrives);
}

#[test]
fn a_change_of_the_systems_colour_scheme_reaches_every_interface() {
    let _turn = turn();
    rinch::set_system_color_scheme(Some(rinch::ColorScheme::Light));
    let window = Host::window("threads:scheme-a");
    let context = Host::embedded("threads:scheme-b");
    let dark = |host: &Host| {
        host.run(|interface| {
            everything_arrives(interface);
            let dark = Rc::new(Cell::new(None));
            let out = dark.clone();
            let effect =
                rinch_core::Effect::new(move || out.set(Some(rinch::color_scheme().is_dark())));
            assert_eq!(dark.get(), Some(false));
            std::mem::forget(effect);
            DARK.with(|d| *d.borrow_mut() = Some(dark));
        });
    };
    thread_local! {
        static DARK: std::cell::RefCell<Option<Rc<Cell<Option<bool>>>>> =
            const { std::cell::RefCell::new(None) };
    }
    dark(&window);
    dark(&context);
    rinch::set_system_color_scheme(Some(rinch::ColorScheme::Dark));
    for host in [&window, &context] {
        host.run(|interface| {
            interface
                .run_until(|_| DARK.with(|d| d.borrow().as_ref().unwrap().get()) == Some(true));
        });
    }
    // Told on the window's thread, as macOS and Windows tell the event loop.
    window.run(|_| rinch::set_system_color_scheme_here(Some(rinch::ColorScheme::Light)));
    for host in [&window, &context] {
        host.run(|interface| {
            interface
                .run_until(|_| DARK.with(|d| d.borrow().as_ref().unwrap().get()) == Some(false));
        });
    }
    rinch::set_system_color_scheme(None);
}

#[test]
fn font_defaults_set_once_hold_on_every_later_thread() {
    let _turn = turn();
    let on_a_thread = |f: fn() -> Option<String>| std::thread::spawn(f).join().unwrap();
    let serif = || rinch_dom::fonts::font_defaults().serif;
    let before = on_a_thread(serif);
    let set = |name: &str| rinch::font::FontDefaults::default().with_serif(Some(name));
    // One thread's own setting is that thread's alone.
    rinch_dom::fonts::set_font_defaults(set("Only Here"));
    assert_eq!(on_a_thread(serif), before);
    // An app's is every thread's that sets none.
    rinch::font::set_font_defaults(set("Everywhere"));
    assert_eq!(serif().as_deref(), Some("Everywhere"));
    assert_eq!(on_a_thread(serif).as_deref(), Some("Everywhere"));
    rinch::font::set_font_defaults(Default::default());
}
