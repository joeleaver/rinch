//! The app: a triangle turned by its own thread, and the interface around it.

use rinch::prelude::*;
use rinch::surface_worker::{
    Next, SurfaceWorker, SurfaceWorkerContext, SurfaceWorkerHandle, SurfaceWorkerStatus,
};
use rinch::wgpu;
use rinch::worker::WorkerEvent;

/// The worker's side. What it is told and what it tells are text.
struct Turning {
    cx: SurfaceWorkerContext<String>,
    speed: f32,
    angle: f32,
    /// Where the pointer is across the surface, 0 to 1: the colour.
    pointer: f32,
    width: f32,
    frames: u64,
    gpu: Option<Gpu>,
}

impl SurfaceWorker for Turning {
    type Init = String;
    type Message = String;
    type Reply = String;

    fn start(speed: String, cx: &SurfaceWorkerContext<String>) -> Self {
        Self {
            cx: cx.clone(),
            speed: speed.parse().unwrap_or(1.0),
            angle: 0.0,
            pointer: 0.5,
            width: 1.0,
            frames: 0,
            gpu: None,
        }
    }

    fn input(&mut self, input: &RawInput) {
        match input {
            RawInput::PointerMoved { at, .. } => self.pointer = (at.0 / self.width).clamp(0.0, 1.0),
            RawInput::Resized { width, scale, .. } => {
                self.width = (f64::from(*width) / scale).max(1.0) as f32;
            }
            RawInput::Key {
                code,
                pressed: true,
                ..
            } => match code.as_str() {
                "ArrowLeft" => self.angle += 0.2,
                "ArrowRight" => self.angle -= 0.2,
                _ => {}
            },
            _ => {}
        }
    }

    fn message(&mut self, speed: String) {
        self.speed = speed.parse().unwrap_or(self.speed);
    }

    fn frame(&mut self, frame: &GpuSurfaceFrame<'_>) -> Next {
        // A device can be replaced: what was made on the old one goes with it.
        if self
            .gpu
            .as_ref()
            .is_none_or(|g| g.generation != frame.generation)
        {
            self.gpu = Some(Gpu::new(frame));
        }
        self.angle += 0.02 * self.speed;
        self.frames += 1;
        if self.frames.is_multiple_of(30) {
            self.cx.reply(self.frames.to_string());
        }
        if let Some(gpu) = &self.gpu {
            gpu.draw(frame, self.angle, self.pointer);
        }
        if self.speed == 0.0 {
            Next::Wait
        } else {
            Next::Frame
        }
    }
}

#[component]
pub fn app() -> NodeHandle {
    let worker = SurfaceWorkerHandle::<Turning>::new("1".into());
    let frames = Signal::new("0".to_string());
    let place = Signal::new("starting");
    let news = Signal::new(String::new());
    let asked = worker.clone();
    worker.on_event(move |event| match event {
        WorkerEvent::Message(n) => {
            frames.set(n);
            place.set(match asked.status() {
                SurfaceWorkerStatus::OwnThread => "on a thread of its own",
                SurfaceWorkerStatus::InterfaceThread => "in turn on the interface's thread",
                _ => "nowhere",
            });
        }
        WorkerEvent::Error(why) => news.set(why),
        _ => {}
    });
    let speed = |speed: &'static str| {
        let worker = worker.clone();
        move || worker.send(speed.into())
    };
    rsx! {
        div {
            style: "display: flex; flex-direction: column; gap: 12px; height: 100vh; padding: 16px; box-sizing: border-box;",
            Group {
                gap: "sm",
                Button { onclick: speed("0"), "Stop" }
                Button { onclick: speed("1"), "Slow" }
                Button { onclick: speed("4"), "Fast" }
                Button { variant: "light", onclick: keep_busy, "Keep the interface busy" }
            }
            Text { {|| format!("{} frames, drawn {}", frames.get(), place.get())} }
            Text { color: "red", {|| news.get()} }
            div {
                style: "flex: 1; min-height: 0;",
                RenderSurface { surface: worker.surface() }
            }
        }
    }
}

/// Two seconds in which the interface does nothing else.
fn keep_busy() {
    let until = web_time::Instant::now() + web_time::Duration::from_secs(2);
    while web_time::Instant::now() < until {}
}

const SHADER: &str = r#"
struct U { angle: f32, aspect: f32, hue: f32, _p: f32 };
@group(0) @binding(0) var<uniform> u: U;

@vertex
fn vs(@builtin(vertex_index) i: u32) -> @builtin(position) vec4<f32> {
    var p = array<vec2<f32>, 3>(vec2(0.0, 0.8), vec2(-0.7, -0.4), vec2(0.7, -0.4));
    let c = cos(u.angle);
    let s = sin(u.angle);
    let v = p[i];
    return vec4((v.x * c - v.y * s) / u.aspect, v.x * s + v.y * c, 0.0, 1.0);
}

@fragment
fn fs() -> @location(0) vec4<f32> {
    return vec4(u.hue, 0.6, 1.0 - u.hue, 1.0);
}
"#;

/// What is made on one device.
struct Gpu {
    generation: u64,
    pipeline: wgpu::RenderPipeline,
    uniform: wgpu::Buffer,
    bind_group: wgpu::BindGroup,
}

impl Gpu {
    fn new(frame: &GpuSurfaceFrame<'_>) -> Self {
        let device = frame.device;
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("triangle"),
            source: wgpu::ShaderSource::Wgsl(SHADER.into()),
        });
        let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("triangle"),
            layout: None,
            vertex: wgpu::VertexState {
                module: &shader,
                entry_point: Some("vs"),
                compilation_options: Default::default(),
                buffers: &[],
            },
            primitive: Default::default(),
            depth_stencil: None,
            multisample: Default::default(),
            fragment: Some(wgpu::FragmentState {
                module: &shader,
                entry_point: Some("fs"),
                compilation_options: Default::default(),
                targets: &[Some(frame.format.into())],
            }),
            multiview_mask: None,
            cache: None,
        });
        let uniform = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("angle"),
            size: 16,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: None,
            layout: &pipeline.get_bind_group_layout(0),
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: uniform.as_entire_binding(),
            }],
        });
        Self {
            generation: frame.generation,
            pipeline,
            uniform,
            bind_group,
        }
    }

    fn draw(&self, frame: &GpuSurfaceFrame<'_>, angle: f32, hue: f32) {
        let (w, h) = frame.size;
        let values = [angle, w as f32 / h as f32, hue, 0.0];
        let bytes: Vec<u8> = values.iter().flat_map(|v| v.to_le_bytes()).collect();
        frame.queue.write_buffer(&self.uniform, 0, &bytes);
        let mut encoder = frame.device.create_command_encoder(&Default::default());
        {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: None,
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: frame.target,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color {
                            r: 0.05,
                            g: 0.06,
                            b: 0.09,
                            a: 1.0,
                        }),
                        store: wgpu::StoreOp::Store,
                    },
                    depth_slice: None,
                })],
                depth_stencil_attachment: None,
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            });
            pass.set_pipeline(&self.pipeline);
            pass.set_bind_group(0, &self.bind_group, &[]);
            pass.draw(0..3, 0..1);
        }
        frame.submit([encoder.finish()]);
    }
}
