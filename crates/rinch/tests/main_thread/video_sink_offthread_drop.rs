//! Issue #363: a video frame sink whose release cannot reach the surface
//! registry at the moment it drops still gives its surface back.
//!
//! Two such moments: a drop on another thread (the sink is `Send + Sync`, the
//! registry thread-local), and a drop from inside a walk of the registry (a
//! render callback letting go of a player). Both queue the release for the main
//! thread. The main-thread queue is process-global, so a test draining it on
//! another thread would run the release there, whose registry does not hold
//! the surface; these run on `tests/main_thread/`'s one UI thread
//! (`ui_thread::on_ui_thread`), the only thread of the program that drains it,
//! one test at a time.

use crate::ui_thread::on_ui_thread;
use std::cell::RefCell;
use std::rc::Rc;

use rinch::render_surface::{
    create_render_surface, create_video_frame_sink, invoke_render_callbacks, mount_render_surface,
    registered_viewport_names, unregister_render_surface, update_layout_size_by_id,
};

fn surfaces_named(name: &str) -> usize {
    registered_viewport_names()
        .iter()
        .filter(|n| n.as_str() == name)
        .count()
}

#[test]
fn a_sink_dropped_off_thread_releases_its_surface_on_the_next_drain() {
    on_ui_thread(|| {
        let name = "video-363-offthread";
        let sink = create_video_frame_sink(name);
        assert_eq!(surfaces_named(name), 1);

        std::thread::spawn(move || drop(sink)).join().unwrap();
        // Positive control: the drop did not reach this thread's registry itself.
        assert_eq!(
            surfaces_named(name),
            1,
            "released before the main thread ran anything"
        );

        rinch_core::drain_main_callbacks();
        assert_eq!(
            surfaces_named(name),
            0,
            "a sink dropped off-thread leaked its surface: {:?}",
            registered_viewport_names()
        );
    });
}

/// A render callback runs while the registry is borrowed; a sink it drops
/// there must not try to take the registry mutably (a `BorrowMutError` panic
/// inside `Drop`), and still releases its surface.
#[test]
fn a_sink_dropped_inside_a_render_callback_releases_its_surface() {
    on_ui_thread(|| {
        let name = "video-363-in-callback";
        let held = Rc::new(RefCell::new(Some(create_video_frame_sink(name))));

        let host = create_render_surface();
        mount_render_surface(&host);
        update_layout_size_by_id(host.id(), 10, 10); // a callback runs only once measured
        let held_in_cb = held.clone();
        host.set_render_callback(move |_, _, _| {
            held_in_cb.borrow_mut().take();
        });

        invoke_render_callbacks();
        assert!(
            held.borrow().is_none(),
            "the callback ran and dropped the sink"
        );
        rinch_core::drain_main_callbacks();
        assert_eq!(
            surfaces_named(name),
            0,
            "a sink dropped inside a render callback leaked its surface: {:?}",
            registered_viewport_names()
        );
        // The host was registered by hand, so it is unregistered by hand: the
        // registry holds a clone, and an inline surface left there turns on
        // every later context's surface pass on this shared thread.
        unregister_render_surface(host.id());
    });
}

/// review-1015: a release queued for an old sink must not unregister a new
/// surface of the same name registered before the drain (ids are never reused).
#[test]
fn a_queued_release_does_not_take_a_new_surface_of_the_same_name() {
    on_ui_thread(|| {
        let name = "video-363-reuse";
        let old = create_video_frame_sink(name);
        std::thread::spawn(move || drop(old)).join().unwrap();
        let new = create_video_frame_sink(name);
        assert_eq!(
            surfaces_named(name),
            2,
            "old not yet released, new registered"
        );
        rinch_core::drain_main_callbacks();
        assert_eq!(
            surfaces_named(name),
            1,
            "the queued release took the wrong one"
        );
        drop(new);
        assert_eq!(surfaces_named(name), 0);
    });
}
