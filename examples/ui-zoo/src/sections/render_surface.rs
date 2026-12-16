//! RenderSurface section — demonstrates embedding custom renderers.

use std::cell::Cell;
use std::rc::Rc;
use std::sync::{Arc, Mutex};

use rinch::prelude::*;
use rinch::render_surface::{SurfaceEvent, SurfaceMouseButton, create_render_surface};

// ── wgpu Instanced Cube Wave (cross-platform) ──────────────────────────────

#[cfg(feature = "gpu")]
#[allow(dead_code)]
mod gpu_cube;

// ── Cube State ──────────────────────────────────────────────────────────────

#[allow(dead_code)]
struct CubeState {
    angle_x: f32,
    angle_y: f32,
    zoom: f32,
    dragging: bool,
    last_mouse: (f32, f32),
}

impl Default for CubeState {
    fn default() -> Self {
        Self {
            angle_x: 0.8,
            angle_y: 0.0,
            zoom: 1.0,
            dragging: false,
            last_mouse: (0.0, 0.0),
        }
    }
}

// ── Section ─────────────────────────────────────────────────────────────────

#[component]
pub fn render_surface_section() -> NodeHandle {
    let spinning = Signal::new(true);
    let speed = Signal::new(1.0_f64);
    let grid_size = Signal::new(50_u32);
    let grid_size_f64 = Signal::new(50.0_f64);
    let fps = Signal::new(0_u32);

    // ── Cube Demo ───────────────────────────────────────────────────────

    let cube_surface = create_render_surface();
    let cube_state = Arc::new(Mutex::new(CubeState::default()));

    // Event handler for mouse interaction
    {
        let state = cube_state.clone();
        cube_surface.set_event_handler(move |event| {
            let mut s = state.lock().unwrap();
            match event {
                SurfaceEvent::MouseDown {
                    x,
                    y,
                    button: SurfaceMouseButton::Left,
                } => {
                    s.dragging = true;
                    s.last_mouse = (x, y);
                }
                SurfaceEvent::MouseUp {
                    button: SurfaceMouseButton::Left,
                    ..
                } => {
                    s.dragging = false;
                }
                SurfaceEvent::MouseMove { x, y } if s.dragging => {
                    let dx = x - s.last_mouse.0;
                    let dy = y - s.last_mouse.1;
                    s.angle_y += dx * 0.01;
                    s.angle_x += dy * 0.01;
                    s.last_mouse = (x, y);
                }
                SurfaceEvent::MouseWheel { delta_y, .. } => {
                    s.zoom = (s.zoom - delta_y * 0.001).clamp(0.3, 3.0);
                }
                _ => {}
            }
        });
    }

    // Render callback — runs every frame
    #[allow(unused_variables)]
    {
        let state = cube_state.clone();

        #[cfg(all(target_arch = "wasm32", feature = "gpu"))]
        {
            use std::cell::RefCell;

            let gpu_state: Rc<RefCell<Option<gpu_cube::GpuCube>>> = Rc::new(RefCell::new(None));
            let init_started = Rc::new(Cell::new(false));
            let cube_surface_inner = cube_surface.clone();
            let time = Rc::new(Cell::new(0.0_f32));
            let frame_count = Rc::new(Cell::new(0_u32));
            let last_fps_time = Rc::new(Cell::new(0.0_f64));

            cube_surface.set_render_callback(move |_writer, w, h| {
                // FPS tracking
                let now = js_sys::Date::now() / 1000.0; // seconds
                let fc = frame_count.get() + 1;
                frame_count.set(fc);
                let elapsed = now - last_fps_time.get();
                if elapsed >= 1.0 {
                    fps.set((fc as f64 / elapsed) as u32);
                    frame_count.set(0);
                    last_fps_time.set(now);
                }
                let is_spinning = spinning.get();
                let spd = speed.get() as f32;
                let gs = grid_size.get();

                let mut s = state.lock().unwrap();
                if is_spinning {
                    s.angle_y += 0.005 * spd;
                }
                let angle_x = s.angle_x;
                let angle_y = s.angle_y;
                let zoom = s.zoom;
                drop(s);

                let t = time.get();
                time.set(t + 0.016 * spd);

                if let Ok(mut gc) = gpu_state.try_borrow_mut() {
                    if let Some(ref mut cube) = *gc {
                        cube.render(angle_x, angle_y, zoom, t, gs, w, h);
                        return;
                    }
                }

                if !init_started.get() {
                    if let Some(canvas) = cube_surface_inner.canvas_element() {
                        init_started.set(true);
                        let gpu_state_clone = gpu_state.clone();
                        wasm_bindgen_futures::spawn_local(async move {
                            let cube = gpu_cube::GpuCube::new(canvas).await;
                            *gpu_state_clone.borrow_mut() = Some(cube);
                        });
                    }
                }
            });
        }

        #[cfg(feature = "gpu")]
        {
            // The surface's GPU render callback: rinch hands it a target on
            // its own device each frame, at the surface's size, and draws the
            // result as the element's content (#1768), composited outside the
            // scene when it can be (#1865). Continuous: a frame every paint.
            cube_surface.set_continuous(true);
            let mut cube: Option<gpu_cube::GpuCube> = None;
            let mut time = 0.0_f32;
            let mut frame_count = 0u32;
            let mut last_fps_time = std::time::Instant::now();
            cube_surface.set_gpu_render_callback(move |frame| {
                let cube =
                    cube.get_or_insert_with(|| gpu_cube::GpuCube::new(frame.device, frame.queue));
                let spd = speed.get() as f32;
                let (angle_x, angle_y, zoom) = {
                    let mut s = state.lock().unwrap();
                    if spinning.get() {
                        s.angle_y += 0.005 * spd;
                    }
                    (s.angle_x, s.angle_y, s.zoom)
                };
                time += 0.016 * spd;
                cube.render(
                    frame.texture,
                    angle_x,
                    angle_y,
                    zoom,
                    time,
                    grid_size.get(),
                    frame.size,
                );

                frame_count += 1;
                let elapsed = last_fps_time.elapsed().as_secs_f64();
                if elapsed >= 1.0 {
                    fps.set((frame_count as f64 / elapsed) as u32);
                    frame_count = 0;
                    last_fps_time = std::time::Instant::now();
                }
            });
        }
    }

    // ── Animated Gradient Demo ───────────────────────────────────────────

    let gradient_surface = create_render_surface();
    {
        let frame = Rc::new(Cell::new(0u64));
        gradient_surface.set_render_callback(move |writer, w, h| {
            let f = frame.get();
            frame.set(f + 1);
            let t = f as f32 * 0.02;

            let size = (w * h * 4) as usize;
            let mut buf = vec![0u8; size];

            for y in 0..h {
                for x in 0..w {
                    let u = x as f32 / w as f32;
                    let v = y as f32 / h as f32;
                    let r = ((u + t).sin() * 0.5 + 0.5) * 255.0;
                    let g = ((v + t * 0.7).cos() * 0.5 + 0.5) * 255.0;
                    let b = (((u + v) * 2.0 + t * 1.3).sin() * 0.5 + 0.5) * 255.0;
                    let idx = ((y * w + x) * 4) as usize;
                    buf[idx] = r as u8;
                    buf[idx + 1] = g as u8;
                    buf[idx + 2] = b as u8;
                    buf[idx + 3] = 255;
                }
            }

            writer.submit_frame(&buf, w, h);
        });
    }

    // ── Layout ───────────────────────────────────────────────────────────

    rsx! {
        Fragment {
            Stack { gap: "xs",
                Title { order: 1, "RenderSurface" }
                Text { size: "lg", color: "dimmed",
                    "Embed custom renderers into the rinch layout. RenderSurface accepts raw RGBA pixels from any source — game engines, terminal emulators, video decoders, or software rasterizers. Mouse and keyboard events are forwarded to the surface."
                }
            }
            Space { h: "xl" }

            // ── Cube Demo ─────────────────────────────────────────────
            Title { order: 2, "GPU Cube Wave" }
            Text { size: "sm", color: "dimmed",
                "Thousands of cubes animated by layered sine waves, rendered in a single GPU draw call via wgpu instancing. Each cube rotates independently and is colored by wave height. Drag to orbit, scroll to zoom."
            }
            Space { h: "sm" }

            Paper { p: "0", radius: "md", with_border: true,
                style: "overflow: hidden;",

                div { style: "position: relative; width: 100%; height: 400px;",
                    RenderSurface { surface: Some(cube_surface), style: "width: 100%; height: 100%;" }

                    // FPS counter
                    div { style: "position: absolute; bottom: 12px; left: 12px;",
                        Paper { p: "4px 10px", radius: "sm",
                            style: "background: rgba(0, 0, 0, 0.7); color: white;",
                            Text { size: "xs", weight: "700", color: "white",
                                {|| format!("{} FPS", fps.get())}
                            }
                        }
                    }

                    // Overlay controls
                    div { style: "position: absolute; top: 12px; right: 12px; width: 200px;",
                        Paper { p: "sm", radius: "md",
                            style: "background: rgba(0, 0, 0, 0.7); color: white;",

                            Stack { gap: "xs",
                                Text { size: "xs", weight: "700", color: "white", "Controls" }

                                Switch {
                                    label: "Animate",
                                    checked_fn: move || spinning.get(),
                                    onchange: move || spinning.update(|v| *v = !*v)
                                }

                                Slider {
                                    label: "Speed",
                                    min: 0.1,
                                    max: 5.0,
                                    step: 0.1,
                                    value_signal: Some(speed),
                                    onchange: move |v: f64| speed.set(v)
                                }

                                Slider {
                                    label: "Grid Size",
                                    min: 5.0,
                                    max: 100.0,
                                    step: 1.0,
                                    value_signal: Some(grid_size_f64),
                                    onchange: move |v: f64| {
                                        grid_size.set(v as u32);
                                        grid_size_f64.set(v);
                                    }
                                }

                                Text { size: "xs", color: "dimmed",
                                    {|| {
                                        let gs = grid_size.get();
                                        format!("{} cubes ({gs} x {gs})", gs * gs)
                                    }}
                                }

                                Button {
                                    variant: "subtle",
                                    size: "xs",
                                    full_width: true,
                                    onclick: move || {
                                        let mut s = cube_state.lock().unwrap();
                                        s.zoom = 1.0;
                                        s.angle_x = 0.8;
                                        s.angle_y = 0.0;
                                        grid_size.set(50);
                                        grid_size_f64.set(50.0);
                                    },
                                    "Reset View"
                                }
                            }
                        }
                    }
                }
            }

            Space { h: "xl" }

            // ── Animated Gradient ────────────────────────────────────
            Title { order: 2, "Animated Gradient" }
            Text { size: "sm", color: "dimmed",
                "A minimal example showing the render callback API. Each frame computes an animated color gradient and submits it as RGBA pixels."
            }
            Space { h: "sm" }

            Paper { p: "0", radius: "md", with_border: true,
                style: "overflow: hidden;",
                div { style: "width: 100%; height: 200px;",
                    RenderSurface { surface: Some(gradient_surface), style: "width: 100%; height: 100%;" }
                }
            }

            Space { h: "lg" }

            // ── Code example ─────────────────────────────────────────
            Title { order: 2, "Usage" }
            Code {
                "let surface = create_render_surface();\n\nsurface.set_render_callback(|writer, w, h| {\n    let mut pixels = vec![0u8; (w * h * 4) as usize];\n    // ... fill pixels ...\n    writer.submit_frame(&pixels, w, h);\n});\n\nsurface.set_event_handler(|event| match event {\n    SurfaceEvent::MouseDown { x, y, .. } => { /* handle */ }\n    _ => {}\n});\n\nrsx! {\n    RenderSurface { surface: Some(surface) }\n}"
            }
        }
    }
}
