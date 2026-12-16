//! The rinch HUD, and the game state its signals share with the game loop.

use std::cell::Cell;

use rinch::prelude::*;

// ── Shared game state (signals created in UI, read by game loop) ────────────

#[derive(Clone, Copy)]
pub(crate) struct GameState {
    pub(crate) bg_color: Signal<[f32; 3]>,
    pub(crate) cube_tint: Signal<[f32; 3]>,
    pub(crate) rotation_speed: Signal<f32>,
    pub(crate) auto_rotate: Signal<bool>,
}

thread_local! {
    pub(crate) static GAME_STATE: Cell<Option<GameState>> = const { Cell::new(None) };
}

// ── UI component ────────────────────────────────────────────────────────────

const SWATCH: &str = "width:32px;height:32px;border-radius:6px;\
    border:2px solid rgba(255,255,255,0.2);cursor:pointer;";

const SMALL_BTN: &str = "width:28px;height:28px;border-radius:6px;\
    border:1px solid rgba(255,255,255,0.2);background:rgba(255,255,255,0.1);\
    color:white;cursor:pointer;font-size:16px;";

#[component]
pub(crate) fn game_ui() -> NodeHandle {
    let bg_color = Signal::new([0.1f32, 0.1, 0.15]);
    let cube_tint = Signal::new([1.0f32, 1.0, 1.0]);
    let rotation_speed = Signal::new(1.0f32);
    let auto_rotate = Signal::new(true);
    let label = Signal::new(String::new());

    // Export signals so the game loop can read them
    GAME_STATE.set(Some(GameState {
        bg_color,
        cube_tint,
        rotation_speed,
        auto_rotate,
    }));

    // Build the control panel with rsx
    let panel = rsx! {
        div {
            style: "position:absolute;top:16px;right:16px;width:260px;\
                    background:rgba(20,20,30,0.88);border-radius:12px;padding:20px;\
                    color:white;border:1px solid rgba(255,255,255,0.08);",

            // ── Title ──
            div {
                style: "font-size:16px;font-weight:bold;margin-bottom:16px;",
                "Game Embed Demo"
            }

            // ── Background color ──
            div {
                style: "margin-bottom:12px;",
                div { style: "font-size:11px;opacity:0.6;margin-bottom:6px;", "Background" }
                div {
                    style: "display:flex;gap:8px;",
                    button {
                        style: {format!("{SWATCH}background:#191926;")},
                        onclick: move || bg_color.set([0.1, 0.1, 0.15]),
                    }
                    button {
                        style: {format!("{SWATCH}background:#0d1a33;")},
                        onclick: move || bg_color.set([0.05, 0.1, 0.2]),
                    }
                    button {
                        style: {format!("{SWATCH}background:#0d261a;")},
                        onclick: move || bg_color.set([0.05, 0.15, 0.1]),
                    }
                    button {
                        style: {format!("{SWATCH}background:#261a14;")},
                        onclick: move || bg_color.set([0.15, 0.1, 0.08]),
                    }
                }
            }

            // ── Cube tint ──
            div {
                style: "margin-bottom:12px;",
                div { style: "font-size:11px;opacity:0.6;margin-bottom:6px;", "Cube Color" }
                div {
                    style: "display:flex;gap:8px;",
                    button {
                        style: {format!("{SWATCH}background:#ffffff;")},
                        onclick: move || cube_tint.set([1.0, 1.0, 1.0]),
                    }
                    button {
                        style: {format!("{SWATCH}background:#ff8080;")},
                        onclick: move || cube_tint.set([1.0, 0.5, 0.5]),
                    }
                    button {
                        style: {format!("{SWATCH}background:#80b3ff;")},
                        onclick: move || cube_tint.set([0.5, 0.7, 1.0]),
                    }
                    button {
                        style: {format!("{SWATCH}background:#80ff99;")},
                        onclick: move || cube_tint.set([0.5, 1.0, 0.6]),
                    }
                }
            }

            // ── Rotation speed ──
            div {
                style: "margin-bottom:12px;",
                div { style: "font-size:11px;opacity:0.6;margin-bottom:6px;", "Rotation Speed" }
                div {
                    style: "display:flex;align-items:center;gap:8px;",
                    button {
                        style: SMALL_BTN,
                        onclick: move || rotation_speed.update(|s| *s = (*s - 0.25).max(0.0)),
                        "\u{2212}" // minus sign
                    }
                    div {
                        style: "flex:1;text-align:center;font-size:14px;",
                        {|| format!("{:.2}x", rotation_speed.get())}
                    }
                    button {
                        style: SMALL_BTN,
                        onclick: move || rotation_speed.update(|s| *s = (*s + 0.25).min(5.0)),
                        "+"
                    }
                }
            }

            // ── Auto-rotate toggle ──
            div {
                style: "margin-bottom:12px;",
                button {
                    style: {|| if auto_rotate.get() {
                        "width:100%;padding:6px 0;border-radius:6px;cursor:pointer;\
                         border:1px solid rgba(76,154,255,0.4);background:rgba(76,154,255,0.25);\
                         color:white;font-size:13px;"
                    } else {
                        "width:100%;padding:6px 0;border-radius:6px;cursor:pointer;\
                         border:1px solid rgba(255,255,255,0.2);background:rgba(255,255,255,0.08);\
                         color:rgba(255,255,255,0.6);font-size:13px;"
                    }},
                    onclick: move || auto_rotate.update(|v| *v = !*v),
                    {|| if auto_rotate.get() {
                        String::from("\u{2713} Auto-rotate")
                    } else {
                        String::from("Auto-rotate")
                    }}
                }
            }

            // ── Text input (proves wants_keyboard routing) ──
            div {
                style: "margin-bottom:16px;",
                div { style: "font-size:11px;opacity:0.6;margin-bottom:6px;", "Label (keyboard test)" }
                TextInput {
                    placeholder: "Type here\u{2026}",
                    value_fn: move || label.get(),
                    oninput: move |val: String| label.set(val),
                }
            }

            // ── Help text ──
            div {
                style: "font-size:11px;opacity:0.45;line-height:1.5;",
                "Drag to rotate \u{00b7} Space: toggle spin"
                br {}
                "R: reset rotation \u{00b7} Scroll: zoom"
            }
        }
    };

    rsx! {
        div {
            style: "width:100%;height:100%;position:relative;",
            div {
                data-viewport: "main",
                style: "position:absolute;top:0;left:0;width:100%;height:100%;",
            }
            {panel}
        }
    }
}
