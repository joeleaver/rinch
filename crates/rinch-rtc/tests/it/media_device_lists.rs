//! The device lists on the desktop (#3272), on fake devices
//! (`testing::fake_devices`): no real device is listed or opened.
//!
//! - Each list flags the system's default and puts it first, as a
//!   browser's `enumerateDevices` does.
//! - `device: None` opens the flagged default.
//! - The default moving fires `on_devices_changed` (a browser fires
//!   `devicechange` for it).
//!
//! What rinch-av lists on Linux (no V4L2 metadata nodes, whole camera
//! names, every PulseAudio/PipeWire sink and source but the monitors) is
//! tested in rinch-av on fixtures.

use crate::common;

use std::cell::Cell;
use std::future::Future;
use std::rc::Rc;
use std::time::Duration;

use common::init;
use rinch_rtc::media::{
    CameraOptions, DeviceInfo, LocalTrack, audio_inputs, audio_outputs, on_devices_changed,
    video_inputs,
};
use rinch_rtc::testing;

/// The desktop backend's device futures finish on their first poll.
fn now<F: Future>(f: F) -> F::Output {
    let mut f = std::pin::pin!(f);
    let mut cx = std::task::Context::from_waker(std::task::Waker::noop());
    match f.as_mut().poll(&mut cx) {
        std::task::Poll::Ready(v) => v,
        std::task::Poll::Pending => panic!("a desktop device future was pending"),
    }
}

fn flags(list: &[DeviceInfo]) -> Vec<(&str, bool)> {
    list.iter().map(|d| (d.id.as_str(), d.is_default)).collect()
}

#[test]
fn the_default_is_flagged_and_listed_first() {
    let _main = init();
    let fake = testing::fake_devices();
    for id in ["mic-a", "mic-b", "mic-c"] {
        fake.add_audio_input(id);
    }
    fake.add_audio_output("spk-a");
    fake.add_audio_output("spk-b");
    fake.add_camera("cam-a");
    fake.add_camera("cam-b");

    assert_eq!(
        flags(&now(audio_inputs())),
        [("mic-a", true), ("mic-b", false), ("mic-c", false)]
    );
    fake.set_default("mic-c");
    fake.set_default("spk-b");
    fake.set_default("cam-b");
    assert_eq!(
        flags(&now(audio_inputs())),
        [("mic-c", true), ("mic-a", false), ("mic-b", false)]
    );
    assert_eq!(
        flags(&now(audio_outputs())),
        [("spk-b", true), ("spk-a", false)]
    );
    assert_eq!(
        flags(&now(video_inputs())),
        [("cam-b", true), ("cam-a", false)]
    );
    // Unplugging the default leaves one: the system picks another.
    fake.remove("mic-c");
    assert_eq!(
        flags(&now(audio_inputs())),
        [("mic-a", true), ("mic-b", false)]
    );
}

#[test]
fn no_device_opens_the_default_camera() {
    let _main = init();
    let fake = testing::fake_devices();
    fake.add_camera("cam-a");
    fake.add_camera("cam-b");
    fake.set_default("cam-b");
    let camera = common::drive(
        LocalTrack::camera(CameraOptions {
            device: None,
            width: 32,
            height: 32,
            fps: 15,
        }),
        common::T,
    )
    .expect("the default camera opens");
    assert_eq!(fake.open_cameras(), ["cam-b"]);
    drop(camera);
    assert!(common::pump_until(
        || fake.open_cameras().is_empty(),
        Duration::from_secs(5)
    ));
}

#[test]
fn the_default_moving_fires_devices_changed() {
    let _main = init();
    testing::device_poll_ms(50);
    let fake = testing::fake_devices();
    fake.add_audio_input("mic-a");
    fake.add_audio_input("mic-b");
    let changes = Rc::new(Cell::new(0));
    let c = changes.clone();
    on_devices_changed(move || c.set(c.get() + 1));
    assert!(common::pump_until(
        testing::device_watcher_ready,
        Duration::from_secs(5)
    ));
    common::pump_until(|| false, Duration::from_millis(200));
    assert_eq!(changes.get(), 0, "fired with nothing changed");

    fake.set_default("mic-b");
    assert!(
        common::pump_until(|| changes.get() >= 1, Duration::from_secs(5)),
        "a new default was not reported"
    );
    assert_eq!(now(audio_inputs())[0].id, "mic-b");
}
