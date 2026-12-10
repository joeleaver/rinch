//! `MediaView` of a local track on the desktop (#3271): it becomes ready
//! (`data-viewport-ready="true"`, which is what lets the compositor paint
//! its surface) on its first frame, and its sink gets the track's frames.
//! A local view used to get the frames and stay black for good: only a
//! remote track's views were ever readied.
//!
//! The camera is `FakeDevices`' synthetic one, and the views are mounted in
//! rinch-core's mock document with a recording sink factory standing in
//! for the shell's, so no real device or window is opened.

use crate::common;

use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;
use std::sync::{Arc, Mutex, Once};
use std::time::Duration;

use common::init;
use rinch_core::Component;
use rinch_core::dom::traits::DomTree;
use rinch_core::dom::{NodeHandle, RenderScope, mock::MockDomDocument};
use rinch_rtc::media::{CameraOptions, LocalTrack, MediaView, VideoSourceOptions};
use rinch_rtc::testing::{self, FakeDevices};

/// What one viewport's sink was given: frames, the last size, and the
/// last frame's first pixel.
#[derive(Clone, Copy, Debug)]
struct Painted {
    frames: u32,
    size: (u32, u32),
    pixel: [u8; 4],
}

static PAINTED: Mutex<Option<HashMap<String, Painted>>> = Mutex::new(None);

/// The sink factory is the process's (set once): each viewport's sink
/// records into `PAINTED`.
fn record_sinks() {
    static ONCE: Once = Once::new();
    ONCE.call_once(|| {
        testing::install_video_sink_factory(|viewport| {
            let viewport = viewport.to_owned();
            Arc::new(move |rgba: &[u8], w: u32, h: u32| {
                let mut p = PAINTED.lock().unwrap();
                let e = p
                    .get_or_insert_with(HashMap::new)
                    .entry(viewport.clone())
                    .or_insert(Painted {
                        frames: 0,
                        size: (0, 0),
                        pixel: [0; 4],
                    });
                e.frames += 1;
                e.size = (w, h);
                e.pixel.copy_from_slice(&rgba[..4]);
            })
        });
    });
}

fn painted(view: &NodeHandle) -> Option<Painted> {
    let id = view.get_attribute("data-viewport")?;
    PAINTED.lock().unwrap().as_ref()?.get(&id).copied()
}

fn ready(view: &NodeHandle) -> bool {
    view.get_attribute("data-viewport-ready").as_deref() == Some("true")
}

/// A `MediaView` of `track`, rendered into a mock document.
struct Mounted {
    _doc: Rc<RefCell<MockDomDocument>>,
    _scope: RenderScope,
    el: NodeHandle,
}

fn mount(track: &LocalTrack) -> Mounted {
    let doc = Rc::new(RefCell::new(MockDomDocument::new()));
    let body = doc.borrow().body();
    let mut scope = RenderScope::new(doc.clone(), body);
    let view = MediaView {
        track: track.into(),
        mirrored: true,
        ..Default::default()
    };
    let el = view.render(&mut scope, &[]);
    scope.parent().append_child(&el);
    Mounted {
        _doc: doc,
        _scope: scope,
        el,
    }
}

fn wait_ready(view: &NodeHandle, what: &str) {
    assert!(
        common::pump_until(|| ready(view), Duration::from_secs(5)),
        "{what}: never ready (data-viewport-ready={:?})",
        view.get_attribute("data-viewport-ready")
    );
}

#[test]
fn a_local_camera_view_becomes_ready_and_paints() {
    let _main = init();
    record_sinks();
    let fake = testing::fake_devices();
    fake.add_camera("cam-1");
    let camera = common::drive(
        LocalTrack::camera(CameraOptions {
            device: None,
            width: 64,
            height: 48,
            fps: 30,
        }),
        common::T,
    )
    .expect("the fake camera opens");
    assert_eq!(fake.open_cameras(), ["cam-1"]);

    let first = mount(&camera);
    assert_eq!(
        first.el.get_attribute("data-viewport-ready").as_deref(),
        Some("false"),
        "black until a frame"
    );
    wait_ready(&first.el, "the camera's view");
    let p = painted(&first.el).expect("its sink got frames");
    assert!(p.frames > 0);
    assert_eq!(p.size, (64, 48));
    assert_eq!(p.pixel, FakeDevices::CAMERA_RGBA);

    // A second view of the same track, added once the first is ready, is
    // readied by the next frame too.
    let second = mount(&camera);
    wait_ready(&second.el, "a second view");
    assert_eq!(painted(&second.el).unwrap().pixel, FakeDevices::CAMERA_RGBA);
    drop(camera);
}

#[test]
fn a_view_added_after_a_still_sources_only_frame_becomes_ready() {
    let _main = init();
    record_sinks();
    let (track, writer) = LocalTrack::video_source(VideoSourceOptions {
        width: 32,
        height: 32,
        fps: 30,
    })
    .unwrap();
    let pixel = [10u8, 20, 30, 255];
    writer.push_rgba(&pixel.repeat(32 * 32), 32, 32);
    // The pump takes its one frame before any view exists; the source
    // never pushes again.
    assert!(common::pump_until(
        || testing::video_frames_taken(&writer) >= 1,
        Duration::from_secs(5)
    ));
    common::pump_until(|| false, Duration::from_millis(100));

    let view = mount(&track);
    wait_ready(&view.el, "a still source's view");
    let p = painted(&view.el).expect("its sink got the still frame");
    assert_eq!(p.size, (32, 32));
    assert_eq!(p.pixel, pixel);
    drop(track);
}
