//! A thread that draws into three textures of its own and hands each finished
//! one to a `GameViewport` (#3894): `publish` never waits, `take_free` says
//! which may be drawn into again, and the interface's work delays neither.

use std::sync::mpsc::{Receiver, RecvTimeoutError, sync_channel};
use std::thread;
use std::time::{Duration, Instant};

use rinch::prelude::*;
use rinch::wgpu;

const FRAME: Duration = Duration::from_millis(16);

/// Start the thread, its colours `phase` seconds ahead. It ends when the last
/// handle of the surface is gone.
pub fn start(registrar: GpuTextureRegistrar, phase: f64) {
    // Room for one: the thread only needs to know that there is something.
    let (freed, wait) = sync_channel(1);
    registrar.on_free(move || {
        let _ = freed.try_send(());
    });
    thread::spawn(move || run(&registrar, &wait, phase));
}

fn run(registrar: &GpuTextureRegistrar, freed: &Receiver<()>, phase: f64) {
    let start = Instant::now();
    loop {
        // None until the window's renderer has started, and between a lost
        // device and the next; always under the software renderer.
        let (Some(gpu), (w, h)) = (gpu_handle(), registrar.layout_size()) else {
            if surface_gone_within(freed, Duration::from_millis(100)) {
                return;
            }
            continue;
        };
        if w == 0 || h == 0 {
            if surface_gone_within(freed, FRAME) {
                return;
            }
            continue;
        }
        // For this device and size: three textures. The ones of the last
        // round are dropped as they come back.
        let ours = |t: &SurfaceTexture| t.generation == gpu.generation() && t.size == (w, h);
        let mut free: Vec<_> = (0..3).map(|token| make(&gpu, (w, h), token)).collect();
        while registrar.layout_size() == (w, h) {
            free.extend(registrar.take_free().into_iter().filter(ours));
            let Some(target) = free.pop() else {
                // While the window is hidden one comes free a second.
                if freed.recv().is_err() {
                    return; // the surface is gone
                }
                continue;
            };
            draw(&gpu, &target, phase + start.elapsed().as_secs_f64());
            if registrar.publish(target).is_err() {
                break; // the device was replaced
            }
            thread::sleep(FRAME); // this producer's own pace
        }
    }
}

/// Wait up to `pause` with nothing to draw: whether the surface went away,
/// which drops the callback and with it the channel's sender.
fn surface_gone_within(freed: &Receiver<()>, pause: Duration) -> bool {
    freed.recv_timeout(pause) == Err(RecvTimeoutError::Disconnected)
}

fn make(gpu: &GpuHandle, size: (u32, u32), token: u64) -> SurfaceTexture {
    let texture = gpu.device.create_texture(&wgpu::TextureDescriptor {
        label: Some("producer"),
        size: wgpu::Extent3d {
            width: size.0,
            height: size.1,
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::Rgba8Unorm,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING,
        view_formats: &[],
    });
    SurfaceTexture {
        view: texture.create_view(&Default::default()),
        texture,
        size,
        generation: gpu.generation(),
        token,
    }
}

/// One frame: a colour that goes round.
fn draw(gpu: &GpuHandle, target: &SurfaceTexture, t: f64) {
    let wave = |phase: f64| 0.5 + 0.5 * (t + phase).sin();
    let color = wgpu::Color {
        r: wave(0.0),
        g: wave(2.1),
        b: wave(4.2),
        a: 1.0,
    };
    let mut encoder = gpu.device.create_command_encoder(&Default::default());
    drop(encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
        label: Some("producer"),
        color_attachments: &[Some(wgpu::RenderPassColorAttachment {
            view: &target.view,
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
    }));
    // rinch may be configuring the window's surface meanwhile (#3891).
    let _guard = rinch::gpu_submit_guard();
    gpu.queue.submit(Some(encoder.finish()));
}
