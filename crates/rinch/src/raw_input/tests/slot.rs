//! The handler's slot and its control.

use super::*;
use crate::render_surface::{SurfaceEvent, SurfaceKeyData};

#[test]
fn an_event_routed_from_inside_a_handler_waits_its_turn() {
    let log = Log::default();
    let second = slot(2, RawInputOptions::default(), &log);
    let mine = log.clone();
    let from_inside = second.clone();
    let first = Arc::new(RawSlot::new(
        1,
        RawInputOptions::default(),
        Box::new(move |input| {
            mine.lock().unwrap().push(format!("in {}", say(1, input)));
            deliver(vec![(from_inside.clone(), RawInput::Entered)]);
            mine.lock().unwrap().push(format!("out {}", say(1, input)));
        }),
    ));
    deliver(vec![
        (first, RawInput::KeyboardLost),
        (second, RawInput::KeyboardGained),
    ]);
    assert_eq!(
        *log.lock().unwrap(),
        [
            "in 1:KeyboardLost",
            "out 1:KeyboardLost",
            "2:KeyboardGained",
            "2:Entered"
        ]
    );
}

#[test]
fn a_handler_can_take_itself_off() {
    let control: Arc<Mutex<Option<RawInputControl>>> = Arc::default();
    let calls = Arc::new(Mutex::new(0));
    let (mine, count) = (control.clone(), calls.clone());
    let slot = Arc::new(RawSlot::new(
        1,
        RawInputOptions::default(),
        Box::new(move |_| {
            *count.lock().unwrap() += 1;
            mine.lock().unwrap().as_ref().unwrap().remove();
        }),
    ));
    *control.lock().unwrap() = Some(RawInputControl { slot: slot.clone() });
    deliver(vec![
        (slot.clone(), RawInput::Entered),
        (slot, RawInput::Left),
    ]);
    assert_eq!(*calls.lock().unwrap(), 1);
}

#[test]
fn the_control_is_send_and_sync_and_events_can_be_sent() {
    fn send_sync<T: Send + Sync>() {}
    send_sync::<RawInputControl>();
    send_sync::<RawInput>();
    fn send<T: Send>() {}
    // What is on the event thread with an interface thread.
    send::<Router>();
    send::<Facts>();
    #[cfg(any(feature = "windowing", feature = "android", feature = "embed"))]
    send::<super::map::SurfaceMap>();
}

#[test]
fn what_the_stream_carries_is_kept_from_the_ordinary_handler() {
    let key = || SurfaceKeyData {
        key: "w".into(),
        code: "KeyW".into(),
        ctrl: false,
        shift: false,
        alt: false,
        meta: false,
    };
    let log = Log::default();
    let of = |keys| {
        slot(
            1,
            RawInputOptions {
                keys,
                ..RawInputOptions::default()
            },
            &log,
        )
    };
    let (shared, none) = (of(RawKeys::Shared), of(RawKeys::None));
    let keyboard = [
        SurfaceEvent::KeyDown(key()),
        SurfaceEvent::KeyUp(key()),
        SurfaceEvent::TextInput("w".into()),
        SurfaceEvent::FocusGained,
        SurfaceEvent::FocusLost,
    ];
    for event in &keyboard {
        assert!(RawSlot::carries(shared.hears_keys(), event), "{event:?}");
        assert!(!RawSlot::carries(none.hears_keys(), event), "{event:?}");
    }
    let pinch = SurfaceEvent::Pinch {
        x: 0.0,
        y: 0.0,
        scale: 1.0,
    };
    assert!(!RawSlot::carries(shared.hears_keys(), &pinch));
    for event in [
        SurfaceEvent::MouseMove { x: 0.0, y: 0.0 },
        SurfaceEvent::PointerMotion { dx: 1.0, dy: 0.0 },
        SurfaceEvent::MouseLeave,
    ] {
        assert!(
            RawSlot::carries(shared.hears_keys(), &event)
                && RawSlot::carries(none.hears_keys(), &event),
            "{event:?}"
        );
    }
}

/// The page's thread may not wait for the size while a worker has it.
#[test]
fn a_locked_size_reads_as_the_last_one() {
    let slot = slot(1, RawInputOptions::default(), &Log::default());
    let size = Mutex::new((300, 200));
    assert_eq!(slot.size(&size), (300, 200));
    let mut held = size.lock().unwrap();
    *held = (640, 480);
    assert_eq!(slot.size(&size), (300, 200));
    drop(held);
    assert_eq!(slot.size(&size), (640, 480));
}
