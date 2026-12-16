//! The AV section's building blocks: the toolbar toggles, the mic test's
//! record/play controls, the level bar and the device selectors.

use rinch::prelude::*;
use rinch_av::DeviceInfo;
use rinch_tabler_icons::{TablerIcon, TablerIconStyle, render_tabler_icon};

// ── Helper: toolbar toggle button ──

pub(super) fn toolbar_button(
    __scope: &mut RenderScope,
    icon_on: TablerIcon,
    icon_off: TablerIcon,
    toggled: Signal<bool>,
    active_color: &'static str,
) -> NodeHandle {
    let on_icon = render_tabler_icon(__scope, icon_on, TablerIconStyle::Outline);
    let off_icon = render_tabler_icon(__scope, icon_off, TablerIconStyle::Outline);

    // Reactive icon visibility via effects on the pre-rendered icon handles
    let on_clone = on_icon.clone();
    let off_clone = off_icon.clone();
    __scope.create_effect(move || {
        if toggled.get() {
            on_clone.set_attribute("style", "display: none");
            off_clone.set_attribute("style", "");
        } else {
            on_clone.set_attribute("style", "");
            off_clone.set_attribute("style", "display: none");
        }
    });

    rsx! {
        button {
            r#type: "button",
            class: {|| if toggled.get() {
                "rinch-action-icon rinch-action-icon--filled rinch-action-icon--xl rinch-action-icon--radius-xl"
            } else {
                "rinch-action-icon rinch-action-icon--default rinch-action-icon--xl rinch-action-icon--radius-xl"
            }},
            style: {
                let active_color = active_color.to_string();
                move || if toggled.get() {
                    format!("--rinch-action-icon-color: var(--rinch-color-{}-6)", active_color)
                } else {
                    String::new()
                }
            },
            onclick: move || toggled.update(|v| *v = !*v),
            {on_icon}
            {off_icon}
        }
    }
}

// ── Helper: mic test record/play controls ──
// Extracted to its own function so Callback values are passed as owned args
// (avoids FnOnce issues from reactive `if` blocks capturing non-Copy closures).

#[allow(clippy::too_many_arguments)] // the signals it reads, each by name
pub(super) fn mic_test_controls(
    __scope: &mut RenderScope,
    start_recording: Callback,
    stop_recording: Callback,
    play_recording: Callback,
    mic_on: Signal<bool>,
    recording: Signal<bool>,
    playing: Signal<bool>,
    has_clip: Signal<bool>,
) -> NodeHandle {
    // Build record button with reactive class/text via effects on handles
    let record_btn = rsx! {
        button {
            class: {|| if recording.get() {
                "rinch-Button rinch-Button--filled rinch-Button--xs rinch-Button--red"
            } else {
                "rinch-Button rinch-Button--light rinch-Button--xs"
            }},
            onclick: {
                let start = start_recording;
                let stop = stop_recording;
                move || {
                    if recording.get() {
                        stop.invoke();
                    } else if mic_on.get() {
                        start.invoke();
                    }
                }
            },
            {|| if recording.get() { "Stop" } else { "Record" }}
        }
    };

    // Reactive disabled state for record button
    let record_clone = record_btn.clone();
    __scope.create_effect(move || {
        if playing.get() || !mic_on.get() {
            record_clone.set_attribute("data-disabled", "true");
        } else {
            record_clone.remove_attribute("data-disabled");
        }
    });

    // Build play button with reactive class/text via effects on handles
    let play_btn = rsx! {
        button {
            class: "rinch-Button rinch-Button--light rinch-Button--xs",
            onclick: move || play_recording.invoke(),
            {|| if playing.get() { "Playing\u{2026}" } else { "Play" }}
        }
    };

    // Reactive disabled state for play button
    let play_clone = play_btn.clone();
    __scope.create_effect(move || {
        if playing.get() || !has_clip.get() || recording.get() {
            play_clone.set_attribute("data-disabled", "true");
        } else {
            play_clone.remove_attribute("data-disabled");
        }
    });

    rsx! {
        Fragment {
            Group { gap: "sm",
                {record_btn}
                {play_btn}
            }
            if recording.get() {
                Text { size: "xs", color: "red", "Recording\u{2026} (max 5s)" }
            }
        }
    }
}

// ── Helper: audio level bar ──

pub(super) fn audio_level_bar(
    __scope: &mut RenderScope,
    level: Signal<f32>,
    muted: Signal<bool>,
) -> NodeHandle {
    rsx! {
        div { style: "height: 8px; border-radius: 4px; background: var(--rinch-color-border); overflow: hidden;",
            div {
                style: {|| {
                    let pct = if muted.get() { 0.0 } else { level.get() * 100.0 };
                    let color = if pct > 80.0 { "var(--rinch-color-red-6)" } else if pct > 50.0 { "var(--rinch-color-yellow-6)" } else { "var(--rinch-color-green-6)" };
                    format!(
                        "height: 100%; width: {pct}%; background: {color}; border-radius: 4px; transition: width 0.1s ease;",
                    )
                }},
            }
        }
    }
}

// ── Helper: device selector from real DeviceInfo list ──

pub(super) fn device_selector(
    __scope: &mut RenderScope,
    selected: Signal<String>,
    devices: Signal<Vec<DeviceInfo>>,
) -> NodeHandle {
    let device_list = devices.get();
    if device_list.is_empty() {
        return rsx! {
            div { style: "display: flex; flex-direction: column; gap: 4px;",
                Text { size: "sm", color: "dimmed", style: "padding: 8px 12px;",
                    "No devices found"
                }
            }
        };
    }

    let container = rsx! {
        div { style: "display: flex; flex-direction: column; gap: 4px;" }
    };

    for device in device_list {
        let dev_name = device.name.clone();
        let dev_name2 = dev_name.clone();
        let dev_name3 = dev_name.clone();
        let dev_name_display = dev_name.clone();

        let item = rsx! {
            div {
                style: {
                    let d = dev_name.clone();
                    move || {
                        if selected.get() == d {
                            "padding: 8px 12px; border-radius: 6px; border: 1px solid var(--rinch-primary-color); background: var(--rinch-primary-color-light); cursor: pointer; display: flex; align-items: center; gap: 8px;"
                        } else {
                            "padding: 8px 12px; border-radius: 6px; border: 1px solid var(--rinch-color-border); cursor: pointer; display: flex; align-items: center; gap: 8px;"
                        }
                    }
                },
                onclick: {
                    let d = dev_name2.clone();
                    move || selected.set(d.clone())
                },
                div {
                    style: {
                        let d = dev_name3.clone();
                        move || {
                            let is_sel = selected.get() == d;
                            if is_sel {
                                "width: 16px; height: 16px; border-radius: 50%; border: 2px solid var(--rinch-primary-color); background: var(--rinch-primary-color);"
                            } else {
                                "width: 16px; height: 16px; border-radius: 50%; border: 2px solid var(--rinch-color-border);"
                            }
                        }
                    },
                }
                span { {dev_name_display.as_str()} }
            }
        };
        container.append_child(&item);
    }

    container
}
