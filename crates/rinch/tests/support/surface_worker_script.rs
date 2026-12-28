//! A surface worker, what an app does to it, and what it hears: one script for
//! the desktop (`shell/rinch_runtime/raw_events_tests/surface_worker_3894.rs`)
//! and a browser (`crates/rinch-web/tests/it/surface_worker_3894.rs`), so that
//! the two are held to the same answers.

use rinch::raw_input::RawInput;
use rinch::render_surface::GpuSurfaceFrame;
use rinch::surface_worker::{Next, SurfaceWorker, SurfaceWorkerContext};
use rinch::wgpu;

/// Tells all it hears, and is told what to do by message.
pub struct Script {
    cx: SurfaceWorkerContext<String>,
    /// Another frame after each.
    animate: bool,
    color: wgpu::Color,
    /// The device is destroyed after the next frame.
    destroy: bool,
    frames: u32,
    /// This one's own: a panic, an end and a start again would lose it.
    messages: u32,
}

impl Drop for Script {
    fn drop(&mut self) {
        // On the desktop the value ends on its thread; its replies are silenced.
        self.cx.reply("dropped".into());
    }
}

impl SurfaceWorker for Script {
    type Init = String;
    type Message = String;
    type Reply = String;

    fn start(init: String, cx: &SurfaceWorkerContext<String>) -> Self {
        cx.reply(format!("start {init}"));
        Self {
            cx: cx.clone(),
            animate: false,
            color: wgpu::Color::GREEN,
            destroy: false,
            frames: 0,
            messages: 0,
        }
    }

    fn input(&mut self, input: &RawInput) {
        if let Some(line) = say(input) {
            self.cx.reply(line);
        }
    }

    fn message(&mut self, message: String) {
        self.messages += 1;
        self.cx
            .reply(format!("message {} {message}", self.messages));
        match message.as_str() {
            "animate" => self.animate = true,
            "still" => self.animate = false,
            "blue" => self.color = wgpu::Color::BLUE,
            "destroy" => self.destroy = true,
            "panic" => panic!("as the script says"),
            _ => {}
        }
    }

    fn frame(&mut self, frame: &GpuSurfaceFrame<'_>) -> Next {
        self.frames += 1;
        assert_eq!((frame.texture.width(), frame.texture.height()), frame.size);
        clear(frame, self.color);
        if std::mem::take(&mut self.destroy) {
            frame.device.destroy();
        }
        let (w, h) = frame.size;
        self.cx.reply(format!(
            "frame {} {w}x{h} device {}",
            self.frames, frame.generation
        ));
        if self.animate {
            Next::Frame
        } else {
            Next::Wait
        }
    }
}

/// A frame of one colour.
pub fn clear(frame: &GpuSurfaceFrame<'_>, color: wgpu::Color) {
    let mut encoder = frame.device.create_command_encoder(&Default::default());
    encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
        label: None,
        color_attachments: &[Some(wgpu::RenderPassColorAttachment {
            view: frame.target,
            resolve_target: None,
            ops: wgpu::Operations {
                load: wgpu::LoadOp::Clear(color),
                store: wgpu::StoreOp::Store,
            },
            depth_slice: None,
        })],
        depth_stencil_attachment: None,
        timestamp_writes: None,
        occlusion_query_set: None,
        multiview_mask: None,
    });
    frame.submit([encoder.finish()]);
}

fn say(input: &RawInput) -> Option<String> {
    Some(match input {
        RawInput::PointerMoved { at, .. } => format!("move {},{}", at.0, at.1),
        RawInput::Button {
            button,
            pressed,
            at,
            ..
        } => {
            let way = if *pressed { "down" } else { "up" };
            format!("{way} {button:?} {},{}", at.0, at.1)
        }
        RawInput::Wheel { delta, at, .. } => format!("wheel {} at {},{}", delta.1, at.0, at.1),
        RawInput::Key {
            code,
            text,
            pressed,
            ..
        } => {
            let way = if *pressed { "down" } else { "up" };
            format!("key {way} {code} {}", text.as_deref().unwrap_or("-"))
        }
        // It comes when the target measures the surface.
        RawInput::Resized { .. } => return None,
        other => format!("{other:?}"),
    })
}

/// What an app and its user do, in order. Positions are the surface's own.
pub enum Does {
    Send(&'static str),
    Move(f32, f32),
    /// The left button.
    Press(f32, f32),
    Release(f32, f32),
    /// One notch of a wheel towards the user, 40 pixels.
    Wheel(f32, f32),
    /// The W key.
    KeyDown,
    KeyUp,
}

pub const SCRIPT: &[Does] = &[
    Does::Send("one"),
    Does::Move(10.0, 20.0),
    Does::Send("two"),
    Does::Press(10.0, 20.0),
    Does::KeyDown,
    Does::Send("three"),
    Does::KeyUp,
    Does::Wheel(10.0, 20.0),
    Does::Move(12.0, 24.0),
    Does::Release(12.0, 24.0),
    Does::Send("four"),
];

/// What the worker answers to [`SCRIPT`], frames apart.
pub const HEARD: &[&str] = &[
    "start here",
    "message 1 one",
    "Entered",
    "move 10,20",
    "message 2 two",
    "KeyboardGained",
    "down Left 10,20",
    "key down KeyW w",
    "message 3 three",
    "key up KeyW -",
    "wheel 40 at 10,20",
    "move 12,24",
    "up Left 12,24",
    "message 4 four",
];
