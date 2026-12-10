//! Devices: the pickers' lists, the output remote audio plays on (#3206),
//! and the events for devices coming and going.
//!
//! Remote audio plays on one output for the whole process (desktop: the
//! mixer's one stream; web: every remote `<audio>` element's sink), so the
//! choice and its events are global, not per peer.

use super::*;

/// Cameras, for a picker (`enumerateDevices` on the web; rinch-av on desktop).
///
/// Every list holds what a browser's `enumerateDevices` gives a page: each
/// device an app can open, the system's default first with
/// [`DeviceInfo::is_default`] set. On Linux that means every V4L2 node
/// that captures video (a UVC camera's metadata node is left out) and,
/// where PulseAudio or PipeWire runs, every sink and source of the sound
/// server, without the monitors of the sinks.
pub fn video_inputs() -> impl Future<Output = Vec<DeviceInfo>> {
    let list = backend::devices(MediaKind::Video);
    async move { default_first(list.await) }
}

/// Microphones, for a picker (see [`video_inputs`] for what is listed).
pub fn audio_inputs() -> impl Future<Output = Vec<DeviceInfo>> {
    let list = backend::devices(MediaKind::Audio);
    async move { default_first(list.await) }
}

/// Speakers and headphones, for a picker of where remote audio plays (see
/// [`video_inputs`] for what is listed).
///
/// On the web this is `enumerateDevices`' `audiooutput` entries; Firefox
/// lists none until the page has had microphone permission (and some
/// versions never list them).
pub fn audio_outputs() -> impl Future<Output = Vec<DeviceInfo>> {
    let list = backend::audio_output_devices();
    async move { default_first(list.await) }
}

/// The default device first (the order a browser lists them in), the rest
/// in the backend's order; only the first device flagged default stays
/// flagged.
pub(crate) fn default_first(mut list: Vec<DeviceInfo>) -> Vec<DeviceInfo> {
    if let Some(i) = list.iter().position(|d| d.is_default) {
        let d = list.remove(i);
        list.insert(0, d);
    }
    for d in list.iter_mut().skip(1) {
        d.is_default = false;
    }
    list
}

/// Play remote audio on `device` (an id from [`audio_outputs`]), or on the
/// system default with `None`.
///
/// It applies to every remote track, playing or not, and to tracks that
/// arrive later. Moving it during a call drops no track: the tracks' buffers
/// stay, and playback carries on from the new device (desktop opens the new
/// stream before closing the old; the web sets `setSinkId` on each remote
/// `<audio>`). An id that is not an output now fails with
/// [`MediaError::DeviceNotFound`] and changes nothing. Nothing changes
/// until the future is awaited (on every platform).
///
/// If the chosen device goes away later, playback falls back to the default
/// and [`on_audio_output_lost`] fires.
pub fn set_audio_output(device: Option<&str>) -> impl Future<Output = Result<(), MediaError>> {
    let device = device.map(str::to_owned);
    async move {
        let watched = device.is_some();
        backend::set_audio_output(device).await?;
        if watched {
            // Noticing the device go away needs the watcher on (a device
            // that is chosen but not open yet reports nothing itself).
            backend::watch_devices(true);
        } else {
            stop_watching_if_idle();
        }
        Ok(())
    }
}

/// The output chosen with [`set_audio_output`]; `None` is the default.
pub fn audio_output() -> Option<String> {
    backend::audio_output()
}

thread_local! {
    static CHANGED: RefCell<Vec<Slot<()>>> = const { RefCell::new(Vec::new()) };
    static OUTPUT_LOST: RefCell<Vec<Slot<String>>> = const { RefCell::new(Vec::new()) };
}

/// Call `cb` when the chosen output (see [`set_audio_output`]) goes away.
/// It gets the lost device's id; by then [`audio_output`] is `None`, and
/// remote audio that was playing has moved to the default output (if the
/// default opens). A device chosen but not playing yet just stops being
/// chosen: the next remote audio plays on the default.
///
/// Callbacks are kept until the component that registered them unmounts
/// (one registered outside a component, for the life of the process).
pub fn on_audio_output_lost(cb: impl FnMut(String) + 'static) {
    let slot = Slot::new(Box::new(cb));
    OUTPUT_LOST.with(|l| l.borrow_mut().push(slot));
}

/// Call `cb` when a microphone, camera or audio output is plugged in or
/// removed: the moment to list them again. The browser's `devicechange`.
///
/// Desktop has no device notification that covers every system, so rinch
/// lists the devices every 2 seconds while anything listens (or an output
/// is chosen). Listing opens no device. Callbacks are kept until the
/// component that registered them unmounts.
pub fn on_devices_changed(mut cb: impl FnMut() + 'static) {
    let slot = Slot::new(Box::new(move |()| cb()));
    CHANGED.with(|l| l.borrow_mut().push(slot));
    backend::watch_devices(true);
}

/// Run every slot in `list` with `arg`, dropping those whose owner is
/// gone. Slots registered while they run are kept. Returns how many are
/// left.
fn run_all<T: Clone + 'static>(
    list: &'static std::thread::LocalKey<RefCell<Vec<Slot<T>>>>,
    arg: T,
) -> usize {
    let taken: Vec<Slot<T>> = list.with(|l| std::mem::take(&mut *l.borrow_mut()));
    let kept: Vec<Slot<T>> = taken
        .into_iter()
        .filter_map(|s| registry::run_slot(s, arg.clone()))
        .collect();
    list.with(|l| {
        let mut l = l.borrow_mut();
        let added = std::mem::replace(&mut *l, kept);
        l.extend(added);
        l.len()
    })
}

/// The backend saw the device lists change (main thread).
pub(crate) fn devices_changed() {
    if run_all(&CHANGED, ()) > 0 {
        // A handler that cleared the output ran while the list was taken
        // out, and may have stopped the watcher: its listeners still need it.
        backend::watch_devices(true);
    } else {
        stop_watching_if_idle();
    }
}

/// Stop the watcher when nothing needs it: no listener and no chosen
/// output. (A listener whose owner unmounted is found at the next change.)
fn stop_watching_if_idle() {
    let listeners = CHANGED.with(|l| !l.borrow().is_empty());
    if !listeners && backend::audio_output().is_none() {
        backend::watch_devices(false);
    }
}

/// The chosen output `id` went away and playback moved to the default
/// (main thread).
pub(crate) fn output_lost(id: String) {
    tracing::info!("audio output {id:?} went away; remote audio plays on the default");
    run_all(&OUTPUT_LOST, id);
    stop_watching_if_idle();
}
