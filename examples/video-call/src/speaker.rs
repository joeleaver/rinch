//! The speaker picker (#3206): where the other side's audio plays.
//!
//! Nothing is listed until "Find speakers" is pressed. After that the list
//! follows devices being plugged in and out (`on_devices_changed`), and if
//! the chosen speaker goes away, the audio carries on through the default
//! and the picker says so (`on_audio_output_lost`).

use rinch::prelude::*;
use rinch_rtc::media::{self, DeviceInfo};

/// The picker's value for the system default.
const DEFAULT: &str = "default-output";

#[component]
pub fn speaker_picker() -> NodeHandle {
    let outputs: Signal<Vec<DeviceInfo>> = Signal::new(Vec::new());
    let listed = Signal::new(false);
    let chosen = Signal::new(DEFAULT.to_string());
    let note = Signal::new(String::new());

    let list = move || {
        spawn_local(async move {
            outputs.set(media::audio_outputs().await);
            listed.set(true);
        });
    };
    media::on_devices_changed(move || {
        if listed.get() {
            list();
        }
    });
    media::on_audio_output_lost(move |id| {
        chosen.set(DEFAULT.into());
        note.set(format!("{id} went away: playing on the default"));
    });
    let pick = move |value: String| {
        let device = (value != DEFAULT).then_some(value.clone());
        spawn_local(async move {
            match media::set_audio_output(device.as_deref()).await {
                Ok(()) => {
                    chosen.set(value);
                    note.set(String::new());
                }
                Err(e) => note.set(format!("Cannot play there: {e}")),
            }
        });
    };

    rsx! {
        div { style: "display: flex; flex-direction: column; gap: 6px;",
            if listed.get() {
                Select {
                    label: "Speaker",
                    value_fn: move || chosen.get(),
                    data: {move || options(outputs.get())},
                    onchange: move |v: String| pick(v),
                }
            } else {
                Button { variant: "light", onclick: list, "Find speakers" }
            }
            Text { size: "xs", color: "dimmed", {move || note.get()} }
        }
    }
}

/// The picker's entries: the default, then each output by name.
fn options(outputs: Vec<DeviceInfo>) -> Vec<SelectOption> {
    let mut d = vec![SelectOption::new(DEFAULT, "System default")];
    d.extend(outputs.into_iter().map(|o| {
        let name = if o.name.is_empty() {
            o.id.clone()
        } else {
            o.name
        };
        SelectOption::new(o.id, name)
    }));
    d
}
