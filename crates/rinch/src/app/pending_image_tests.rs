//! An image that finishes decoding while the app is idle has to reach the
//! screen it was idle on.
//!
//! The decoding thread cannot know which nodes carry that `src` — working that
//! out is `drain_pending_images`'s job, and it runs inside layout. So every
//! gate of the form "nothing is dirty, skip the frame" also skips the one thing
//! that would have discovered there was work, and the picture never arrives:
//! not late, *never*, until something unrelated happens to redraw the screen.
//! `RinchApp` has exactly two such gates — [`RinchApp::has_dirty_nodes`] (the
//! `AboutToWait` frame clock, `RinchContext::update`, `needs_update`) and
//! [`RinchApp::has_pending_layout`] (the desktop paint preamble and wake, the
//! Android loop) — and both are checked here, along with the thing they exist
//! to buy: the box actually growing to the decoded bitmap.

use super::*;
use rinch_core::image::{ImageLoadResult, ImageLoader};
use std::sync::{Arc, Condvar, Mutex};
use std::time::Duration;

/// A 3x2 opaque-red PNG, inline so the test needs neither a fixture file
/// nor an encoder dependency.
const RED_3X2_PNG: &[u8] = &[
    0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a, 0x00, 0x00, 0x00, 0x0d, 0x49, 0x48, 0x44, 0x52,
    0x00, 0x00, 0x00, 0x03, 0x00, 0x00, 0x00, 0x02, 0x08, 0x06, 0x00, 0x00, 0x00, 0x9d, 0x74, 0x66,
    0x1a, 0x00, 0x00, 0x00, 0x11, 0x49, 0x44, 0x41, 0x54, 0x78, 0xda, 0x63, 0xf8, 0xcf, 0xc0, 0xf0,
    0x1f, 0x86, 0x19, 0x90, 0x39, 0x00, 0x9b, 0x7e, 0x0b, 0xf5, 0x0f, 0x5f, 0x26, 0x22, 0x00, 0x00,
    0x00, 0x00, 0x49, 0x45, 0x4e, 0x44, 0xae, 0x42, 0x60, 0x82,
];

/// The same bitmap as a `data:` URI, which is decoded synchronously into
/// the cache and never goes near the pending queue.
const RED_3X2_DATA_URI: &str = "data:image/png;base64,iVBORw0KGgoAAAANSUhEUgAAAAMAAAACCAYAAACddGYaAAAAEUlEQVR42mP4z8DwH4YZkDkAm34L9Q9fJiIAAAAASUVORK5CYII=";

/// A loader that parks its decode thread until the test lets it go. The
/// window between "the app settled and went idle" and "the decode landed"
/// is then the test's to control, instead of a race with a thread spawn.
struct GatedLoader {
    gate: Arc<(Mutex<bool>, Condvar)>,
}

impl ImageLoader for GatedLoader {
    fn load(&self, _src: &str) -> ImageLoadResult {
        let (lock, cv) = &*self.gate;
        let mut open = lock.lock().unwrap_or_else(|e| e.into_inner());
        while !*open {
            open = cv.wait(open).unwrap_or_else(|e| e.into_inner());
        }
        ImageLoadResult::Loaded(RED_3X2_PNG.to_vec())
    }
}

fn img_box(app: &RinchApp, img: &NodeHandle) -> (f32, f32) {
    let doc = app.doc.as_ref().expect("mounted");
    let d = doc.borrow();
    let n = d
        .tree
        .nodes
        .get(img.node_id().0)
        .expect("img still in the tree");
    (n.layout.width, n.layout.height)
}

#[test]
fn a_decode_landing_on_an_idle_app_reaches_the_box() {
    let captured: Rc<RefCell<Option<NodeHandle>>> = Rc::new(RefCell::new(None));
    let captured_in = captured.clone();
    let mut app = RinchApp::new(move |scope: &mut RenderScope| {
        let root = scope.create_element("div");
        let img = scope.create_element("img");
        root.append_child(&img);
        *captured_in.borrow_mut() = Some(img);
        root
    });
    app.mount_component(800.0, 600.0);

    // Swap in the gated loader before the `src` that triggers the load.
    let gate = Arc::new((Mutex::new(false), Condvar::new()));
    {
        let doc = app.doc.as_ref().expect("mounted");
        doc.borrow_mut().tree.image_loader = Some(Arc::new(GatedLoader { gate: gate.clone() }));
    }

    let img = captured.borrow().clone().expect("img captured at mount");
    img.set_attribute("src", "gated://red.png");

    // Settle, the way an app that sets a `src` and then sits still settles:
    // the load is requested, the tree goes clean, the frame loop sleeps.
    for _ in 0..8 {
        if !app.has_pending_layout() {
            break;
        }
        app.resolve_and_repaint(800.0, 600.0);
    }
    assert!(
        !app.has_pending_layout() && !app.has_dirty_nodes(),
        "the app has to actually be idle for this test to mean anything"
    );
    assert_eq!(
        img_box(&app, &img),
        (0.0, 0.0),
        "no pixels yet, so no box yet"
    );

    // The decode lands. Nothing else happens — no input, no signal write.
    {
        let (lock, cv) = &*gate;
        *lock.lock().unwrap_or_else(|e| e.into_inner()) = true;
        cv.notify_all();
    }
    let deadline = Instant::now() + Duration::from_secs(10);
    while !app.has_pending_images() && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(1));
    }
    assert!(
        app.has_pending_images(),
        "the decode never reached the queue"
    );

    assert!(
        app.has_pending_layout(),
        "the desktop paint preamble / wake and the Android loop gate on this \
             — without it the frame loop goes back to sleep for ever"
    );
    assert!(
        app.has_dirty_nodes(),
        "the AboutToWait frame clock and RinchContext::update gate on this \
             one instead — it is a different predicate and needs its own answer"
    );

    // And the resolve those gates ask for is the one that gives the `<img>`
    // the intrinsic size it was created without.
    app.resolve_and_repaint(800.0, 600.0);
    assert_eq!(
        img_box(&app, &img),
        (3.0, 2.0),
        "the decoded bitmap's size must reach the box"
    );

    // Drained: this costs one frame, not every frame from here on.
    assert!(!app.has_pending_images());
}

/// A `background-image` decode changes no box — `drain_pending_images`
/// reports it as *not* needing a Taffy recompute — but its users' pixels did
/// change, so they have to be in the dirty region the next paint clears, or
/// the software renderer's dirty-region path repaints some other node's rect
/// and skips the freshly decoded background entirely.
#[test]
fn a_background_image_decode_marks_its_users_paint_dirty() {
    let captured: Rc<RefCell<Option<NodeHandle>>> = Rc::new(RefCell::new(None));
    let captured_in = captured.clone();
    let mut app = RinchApp::new(move |scope: &mut RenderScope| {
        let root = scope.create_element("div");
        root.set_attribute("style", "width: 50px; height: 50px");
        *captured_in.borrow_mut() = Some(root.clone());
        root
    });
    app.mount_component(800.0, 600.0);

    // Swap the loader in before the style that triggers the load, so the
    // default `FileImageLoader` never gets a chance to fail it first.
    let gate = Arc::new((Mutex::new(false), Condvar::new()));
    {
        let doc = app.doc.as_ref().expect("mounted");
        doc.borrow_mut().tree.image_loader = Some(Arc::new(GatedLoader { gate: gate.clone() }));
    }
    captured
        .borrow()
        .clone()
        .expect("root captured at mount")
        .set_attribute(
            "style",
            "width: 50px; height: 50px; background-image: url(gated://bg.png)",
        );
    for _ in 0..8 {
        if !app.has_pending_layout() {
            break;
        }
        app.resolve_and_repaint(800.0, 600.0);
    }

    // A paint consumes the dirty region, so drop what the settle frames
    // left behind: what the decode adds has to stand on its own.
    {
        let doc = app.doc.as_ref().expect("mounted");
        doc.borrow_mut().tree.damage.paint_dirty_nodes.clear();
    }

    {
        let (lock, cv) = &*gate;
        *lock.lock().unwrap_or_else(|e| e.into_inner()) = true;
        cv.notify_all();
    }
    let deadline = Instant::now() + Duration::from_secs(10);
    while !app.has_pending_images() && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(1));
    }
    assert!(
        app.has_pending_images(),
        "the background-image decode never reached the queue"
    );

    app.resolve_and_repaint(800.0, 600.0);
    assert!(!app.has_pending_images(), "drained");

    let bg_id = captured
        .borrow()
        .clone()
        .expect("root captured at mount")
        .node_id()
        .0;
    let doc = app.doc.as_ref().expect("mounted");
    let d = doc.borrow();
    assert!(
        d.tree.damage.paint_dirty_nodes.contains(&bg_id),
        "the background's own node must be in the region the next paint \
             clears, or the dirty-region path repaints around it"
    );
}

/// The synchronous path this is measured against: a `data:` URI is decoded
/// straight into the cache, so the `<img>` is sized on its first layout.
/// Both paths set the same Taffy node context — the asynchronous one just
/// does it after the inline boxes have already been measured, which is the
/// whole difficulty.
#[test]
fn a_data_uri_is_sized_on_the_first_layout() {
    let captured: Rc<RefCell<Option<NodeHandle>>> = Rc::new(RefCell::new(None));
    let captured_in = captured.clone();
    let mut app = RinchApp::new(move |scope: &mut RenderScope| {
        let root = scope.create_element("div");
        let img = scope.create_element("img");
        img.set_attribute("src", RED_3X2_DATA_URI);
        root.append_child(&img);
        *captured_in.borrow_mut() = Some(img);
        root
    });
    app.mount_component(800.0, 600.0);
    app.resolve_and_repaint(800.0, 600.0);

    let img = captured.borrow().clone().expect("img captured at mount");
    assert_eq!(img_box(&app, &img), (3.0, 2.0));
    assert!(
        !app.has_pending_images(),
        "a data: URI never goes near the pending queue"
    );
}

/// A picture whose bytes arrive after it was first asked for: the app's
/// scheme loader said "not here", the app went idle, and
/// `rinch::image::reload_image` is all that happens next. The two idle
/// gates have to come round to it exactly as they do for a decode, or the
/// reload sits queued behind a frame loop that is asleep.
#[test]
fn a_reload_of_a_missed_source_on_an_idle_app_reaches_the_box() {
    let held: Arc<Mutex<Option<Vec<u8>>>> = Arc::new(Mutex::new(None));
    let held_in = held.clone();
    crate::image::register_image_scheme("app-idle-reload", move |src: &str| {
        match held_in.lock().unwrap_or_else(|e| e.into_inner()).clone() {
            Some(bytes) => ImageLoadResult::Loaded(bytes),
            None => ImageLoadResult::Failed(format!("{src} is not here yet")),
        }
    });

    let captured: Rc<RefCell<Option<NodeHandle>>> = Rc::new(RefCell::new(None));
    let captured_in = captured.clone();
    let mut app = RinchApp::new(move |scope: &mut RenderScope| {
        let root = scope.create_element("div");
        let img = scope.create_element("img");
        img.set_attribute("src", "app-idle-reload:picture");
        root.append_child(&img);
        *captured_in.borrow_mut() = Some(img);
        root
    });
    app.mount_component(800.0, 600.0);
    let img = captured.borrow().clone().expect("img captured at mount");

    // The miss lands and is drained; then the app is idle with an empty box.
    let failed = |app: &RinchApp| {
        let doc = app.doc.as_ref().expect("mounted");
        doc.borrow()
            .tree
            .image_cache
            .is_failed("app-idle-reload:picture")
    };
    let deadline = Instant::now() + Duration::from_secs(10);
    while !failed(&app) && Instant::now() < deadline {
        app.resolve_and_repaint(800.0, 600.0);
        std::thread::sleep(Duration::from_millis(1));
    }
    assert!(
        failed(&app),
        "the scheme loader's miss is what the cache holds"
    );
    for _ in 0..8 {
        if !app.has_pending_layout() {
            break;
        }
        app.resolve_and_repaint(800.0, 600.0);
    }
    assert!(!app.has_pending_layout() && !app.has_dirty_nodes());
    assert_eq!(img_box(&app, &img), (0.0, 0.0));

    // The bytes arrive and the app says so.
    *held.lock().unwrap_or_else(|e| e.into_inner()) = Some(RED_3X2_PNG.to_vec());
    crate::image::reload_image("app-idle-reload:picture");
    assert!(app.has_pending_layout(), "the paint preamble's gate");
    assert!(app.has_dirty_nodes(), "the frame clock's gate");

    let deadline = Instant::now() + Duration::from_secs(10);
    while img_box(&app, &img) != (3.0, 2.0) && Instant::now() < deadline {
        app.resolve_and_repaint(800.0, 600.0);
        std::thread::sleep(Duration::from_millis(1));
    }
    assert_eq!(img_box(&app, &img), (3.0, 2.0));
}

/// Issue #1493: a reload asked for by one document's picture leaves every
/// other document asleep. `reload_image` reaches every live document in
/// the process, and it used to queue the source for each of them, so an
/// idle app that never named it laid itself out and asked for a redraw at
/// its next `AboutToWait`, to find nothing to reload. Under `cargo test`
/// that was the `paused_animation_frames_tests` flake: another test's
/// reload, on another thread, landing between two idle frames.
#[test]
fn a_reload_of_another_documents_picture_asks_an_idle_app_for_no_frame() {
    crate::image::register_image_scheme("app-1493-reload", |src: &str| {
        ImageLoadResult::Failed(format!("{src} is not here yet"))
    });
    let mut holder = RinchApp::new(|scope: &mut RenderScope| {
        let root = scope.create_element("div");
        let img = scope.create_element("img");
        img.set_attribute("src", "app-1493-reload:picture");
        root.append_child(&img);
        root
    });
    holder.mount_component(800.0, 600.0);
    let failed = |app: &RinchApp| {
        app.doc
            .as_ref()
            .expect("mounted")
            .borrow()
            .tree
            .image_cache
            .is_failed("app-1493-reload:picture")
    };
    let deadline = Instant::now() + Duration::from_secs(10);
    while !failed(&holder) && Instant::now() < deadline {
        holder.resolve_and_repaint(800.0, 600.0);
        std::thread::sleep(Duration::from_millis(1));
    }
    assert!(failed(&holder), "precondition: the miss is cached");

    let mut idle = RinchApp::new(|scope: &mut RenderScope| {
        let root = scope.create_element("div");
        root.set_text("no pictures here");
        root
    });
    idle.mount_component(800.0, 600.0);
    for _ in 0..4 {
        idle.resolve_and_repaint(800.0, 600.0);
    }
    let about_to_wait = |app: &mut RinchApp| {
        app.handle_event(PlatformEvent::AboutToWait, (800, 600), 1.0)
            .contains(&AppAction::RequestRedraw)
    };
    assert!(!about_to_wait(&mut idle), "precondition: idle");

    crate::image::reload_image("app-1493-reload:picture");
    assert!(
        holder.has_dirty_nodes(),
        "control: the app showing the picture is told"
    );
    assert!(
        !idle.has_dirty_nodes() && !idle.has_pending_layout(),
        "an app that never named the source has nothing to do"
    );
    assert!(
        !about_to_wait(&mut idle),
        "so its frame clock asks for no frame"
    );
}
