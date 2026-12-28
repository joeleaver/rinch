//! Mouse look on a `RenderSurface` (issues #2092, #3893): click the surface to
//! lock the pointer, move the mouse to turn, press Escape (or switch windows)
//! to let go. The readout shows what the lock is (`Locked`, or `Confined` on
//! X11) and the camera's yaw and pitch, which turn by the mouse's raw motion
//! and do not stop at the edge of the screen. Held W, A, S and D show too: the
//! click that locks the pointer gives the surface the keyboard as well.
//!
//! All of it is one raw input handler (`set_raw_input_handler`): a `Send`
//! closure that hears the surface's input in order, before the interface does,
//! and hands the interface what it shows with `Signal::send`.
//!
//! `cargo run -p pointer-lock`
//!
//! `POINTER_LOCK_LOG=1` prints each request, lock change, key and motion step
//! to stdout; `POINTER_LOCK_AUTO=1` asks for the lock 500 ms (or
//! `POINTER_LOCK_AUTO_MS`) after start, with no click (a desktop grants it
//! without a gesture, to a focused window). Both are what the live check
//! of #2092 drives.

use rinch::prelude::*;
use rinch::raw_input::{RawInput, RawInputControl, RawInputOptions};

/// Degrees the camera turns per unit of motion.
const SENSITIVITY: f64 = 0.15;

fn log(line: String) {
    if std::env::var_os("POINTER_LOCK_LOG").is_some() {
        println!("pointer-lock: {line}");
    }
}

#[component]
fn app() -> NodeHandle {
    let yaw = Signal::new(0.0_f64);
    let pitch = Signal::new(0.0_f64);
    let surface = create_render_surface();
    let held = Signal::new(String::new());
    // The handler asks for the lock through its own control, which it can only
    // have once it is set.
    let control = std::sync::Arc::new(std::sync::OnceLock::<RawInputControl>::new());
    let own = control.clone();
    let (mut turn, mut tilt, mut keys) = (0.0_f64, 0.0_f64, Vec::<String>::new());
    let mut locked = false;
    let set = surface.set_raw_input_handler(RawInputOptions::default(), move |input| match input {
        RawInput::Button { pressed: true, .. } if !locked => {
            log("request".to_string());
            if let Some(control) = own.get() {
                control.request_lock();
            }
        }
        RawInput::Motion {
            delta: (dx, dy), ..
        } => {
            log(format!("motion {dx} {dy}"));
            turn = (turn + dx * SENSITIVITY).rem_euclid(360.0);
            tilt = (tilt - dy * SENSITIVITY).clamp(-89.0, 89.0);
            yaw.send(turn);
            pitch.send(tilt);
        }
        RawInput::LockGained => locked = true,
        RawInput::LockLost => locked = false,
        RawInput::Key {
            code,
            pressed,
            repeat: false,
            ..
        } if ["KeyW", "KeyA", "KeyS", "KeyD"].contains(&code.as_str()) => {
            log(format!("{code} {}", if *pressed { "down" } else { "up" }));
            keys.retain(|k| k != code);
            if *pressed {
                keys.push(code.clone());
            }
            held.send(keys.join(" "));
        }
        _ => {}
    });
    let _ = control.set(set.clone());
    // Every change of the lock, granted or lost.
    let _ = rinch::Effect::new(|| log(format!("lock {:?}", pointer_lock())));
    if std::env::var_os("POINTER_LOCK_AUTO").is_some() {
        let delay = std::env::var("POINTER_LOCK_AUTO_MS")
            .ok()
            .and_then(|ms| ms.parse().ok())
            .unwrap_or(500);
        set_timeout(delay, move || {
            log("request".to_string());
            set.request_lock();
        });
    }

    rsx! {
        div {
            style: "display: flex; flex-direction: column; height: 100%; font-family: sans-serif",
            div {
                style: "padding: 8px 12px; background: #1d2330; color: #e6e9ef",
                p {
                    {|| match pointer_lock() {
                        Some(PointerLockMode::Locked) => "Locked: move to look, Escape to let go".to_string(),
                        Some(PointerLockMode::Confined) => "Confined (X11): move to look, Escape to let go".to_string(),
                        _ => "Click the view to lock the pointer".to_string(),
                    }}
                }
                p { {|| format!("yaw {:6.1}°   pitch {:5.1}°   {}", yaw.get(), pitch.get(), held.get())} }
            }
            div {
                style: {|| format!(
                    "flex: 1; background: linear-gradient(hsl({:.0}, 45%, 35%), hsl({:.0}, 45%, 15%))",
                    yaw.get(),
                    yaw.get() + 40.0
                )},
                RenderSurface { surface: Some(surface) }
            }
        }
    }
}

fn main() {
    App::new(app).title("Pointer lock").size(640, 420).run();
}
