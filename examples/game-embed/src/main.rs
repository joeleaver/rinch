//! Spinning cube with rinch UI overlay — demonstrates the embed API.
//!
//! The game owns the winit window and wgpu device. Rinch provides a HUD-style
//! UI overlay rendered via Vello onto a texture, then composited on top of the
//! cube with a fullscreen blit pass using premultiplied alpha blending.
//!
//! Run: `cargo run -p game-embed`

mod app;
mod gpu;
mod input;
mod matrix;
mod ui;

use winit::event_loop::{ControlFlow, EventLoop};

use app::App;

// ── Entry point ─────────────────────────────────────────────────────────────

fn main() {
    let event_loop = EventLoop::new().unwrap();
    event_loop.set_control_flow(ControlFlow::Poll);
    let app = App::new();
    event_loop.run_app(app).unwrap();
}
