//! Rinch on iOS: taps, a text field with the on-screen keyboard, the clipboard,
//! scrolling and the safe area.
//!
//! `examples/hello-ios/run-sim.sh` builds it, wraps it in an `.app` and starts
//! it on the booted simulator. It also runs on the desktop, with
//! `cargo run -p hello-ios`.

use rinch::prelude::*;

#[component]
fn app() -> NodeHandle {
    let taps = Signal::new(0);
    let name = Signal::new(String::new());
    let pasted = Signal::new(String::new());

    rsx! {
        div {
            style: {|| {
                let safe = safe_area_insets();
                format!(
                    "height: 100%; box-sizing: border-box; overflow: auto; background: #fff; \
                     color: #222; display: flex; flex-direction: column; gap: 14px; \
                     font-size: 17px; padding: {}px {}px {}px {}px",
                    16.0 + safe.top,
                    16.0 + safe.right,
                    16.0 + safe.bottom,
                    16.0 + safe.left,
                )
            }},
            div { style: "font-size: 28px; font-weight: bold; color: #1976d2", "Rinch on iOS" }
            button {
                style: "padding: 12px 20px; background: #1976d2; color: white; font-size: 17px; \
                        border: none; border-radius: 10px; align-self: flex-start",
                onclick: move || taps.update(|n| *n += 1),
                "Tapped " {|| taps.get().to_string()} " times"
            }
            input {
                style: "padding: 10px; font-size: 17px; border: 1px solid #999; border-radius: 8px; \
                        background: #fff; color: #222",
                placeholder: "Your name",
                oninput: move |v: String| name.set(v),
            }
            div { "Hello, " {|| if name.get().is_empty() { "world".to_string() } else { name.get() }} }
            div { style: "display: flex; gap: 10px",
                button {
                    onclick: move || { let _ = rinch::clipboard::copy_text(name.get()); },
                    "Copy name"
                }
                button {
                    onclick: move || {
                        pasted.set(rinch::clipboard::paste_text().unwrap_or_else(|e| e.to_string()));
                    },
                    "Paste"
                }
                button {
                    onclick: || { let _ = open_url("https://github.com/joeleaver/rinch"); },
                    "Open URL"
                }
            }
            div { style: "color: #666", "Pasted: " {|| pasted.get()} }
            for i in (1..=40).collect::<Vec<i32>>() {
                div {
                    key: i,
                    style: "flex-shrink: 0; padding: 12px; background: #eef3f8; border-radius: 8px",
                    {format!("Row {i}")}
                }
            }
        }
    }
}

fn main() {
    App::new(app).title("Rinch on iOS").size(390, 760).run();
}
