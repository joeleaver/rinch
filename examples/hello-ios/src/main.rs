//! Rinch on iOS: taps, a text field with the on-screen keyboard, the clipboard,
//! files, scrolling and the safe area.
//!
//! `examples/hello-ios/run-sim.sh` builds it, wraps it in an `.app` and starts
//! it on the booted simulator. It also runs on the desktop, with
//! `cargo run -p hello-ios`.

use rinch::file::{FileAnswer, FilePicker, save_bytes};
use rinch::prelude::*;

/// Files bigger than this are not read.
const LIMIT: u64 = 1024 * 1024;

#[component]
fn app() -> NodeHandle {
    let taps = Signal::new(0);
    let name = Signal::new(String::new());
    let pasted = Signal::new(String::new());
    let file = Signal::new(String::from("none yet"));

    let opened = move |answer: FileAnswer<Vec<LocalFile>>| match answer {
        FileAnswer::Chosen(files) => {
            let sizes: Vec<String> = files
                .iter()
                .map(|f| format!("{} ({} bytes)", f.name(), f.size()))
                .collect();
            file.set(sizes.join(", "));
            // One small file: show how it starts.
            if let [only] = &files[..]
                && only.size() <= LIMIT
            {
                only.read(move |bytes| match bytes {
                    Ok(bytes) => {
                        let start = String::from_utf8_lossy(&bytes[..bytes.len().min(80)]);
                        file.update(|f| *f = format!("{f}: {start}"));
                    }
                    Err(e) => file.set(format!("could not read it: {e}")),
                });
            }
        }
        FileAnswer::Cancelled => file.set("cancelled".into()),
        FileAnswer::Failed(e) => file.set(format!("failed: {e}")),
    };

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
            // The keyboard, its Return key and its capitals are the field's
            // attributes', as in a browser.
            div { style: "display: flex; gap: 10px; flex-shrink: 0",
                input {
                    style: "flex: 1; min-width: 0; padding: 10px; font-size: 17px; \
                            border: 1px solid #999; border-radius: 8px",
                    "type": "email",
                    enterkeyhint: "next",
                    placeholder: "Email",
                }
                input {
                    style: "flex: 1; min-width: 0; padding: 10px; font-size: 17px; \
                            border: 1px solid #999; border-radius: 8px",
                    "type": "password",
                    enterkeyhint: "done",
                    placeholder: "Password",
                }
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
            div { style: "display: flex; gap: 10px",
                button {
                    onclick: move || FilePicker::new().try_open(opened),
                    "Open"
                }
                button {
                    onclick: move || {
                        FilePicker::new()
                            .add_filter("Text", &["txt"])
                            .multiple(true)
                            .try_open(opened);
                    },
                    "Open .txt files"
                }
                button {
                    onclick: move || {
                        let text = format!("Hello, {}", name.get());
                        save_bytes("hello.txt", text.into_bytes(), move |answer| {
                            file.set(match answer {
                                FileAnswer::Chosen(()) => "saved".into(),
                                FileAnswer::Cancelled => "cancelled".into(),
                                FileAnswer::Failed(e) => format!("failed: {e}"),
                            });
                        });
                    },
                    "Save"
                }
            }
            div { style: "color: #666", "File: " {|| file.get()} }
            for i in (1..=40).collect::<Vec<i32>>() {
                div {
                    key: i,
                    style: "flex-shrink: 0; padding: 12px; background: #eef3f8; border-radius: 8px",
                    {format!("Row {i}")}
                }
            }
            // At the very end: the keyboard has to lift the page to show it.
            textarea {
                style: "flex-shrink: 0; height: 90px; padding: 10px; font-size: 17px; \
                        border: 1px solid #999; border-radius: 8px; background: #fff; color: #222",
                placeholder: "Notes, under the keyboard but for rinch",
            }
            div { style: "flex-shrink: 0; color: #666",
                "The keyboard covers " {|| format!("{:.0}", keyboard_inset())} "px"
            }
        }
    }
}

fn main() {
    App::new(app).title("Rinch on iOS").size(390, 760).run();
}
