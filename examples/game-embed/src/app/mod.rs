//! The application: the winit window, the wgpu device and pipelines, the rinch
//! overlay, and the per-frame rendering.

mod handler;

use std::collections::HashMap;
use std::sync::Arc;
use std::time::Instant;

use wgpu::util::DeviceExt;
use winit::keyboard::PhysicalKey;
use winit::window::Window;

use rinch::prelude::*;
use rinch_platform::{KeyCode, PlatformEvent};

use crate::gpu::{BLIT_WGSL, CUBE_WGSL, Uniforms, Vertex, cube_vertices};
use crate::matrix::{mat4_mul, perspective, rotate_x, rotate_y, translate};
use crate::ui::{GAME_STATE, game_ui};

pub(crate) struct App {
    // winit
    window: Option<Arc<dyn Window>>,

    // wgpu core
    device: Option<wgpu::Device>,
    queue: Option<wgpu::Queue>,
    surface: Option<wgpu::Surface<'static>>,
    surface_format: wgpu::TextureFormat,
    surface_config: Option<wgpu::SurfaceConfiguration>,

    // cube pipeline
    cube_pipeline: Option<wgpu::RenderPipeline>,
    cube_vbuf: Option<wgpu::Buffer>,
    cube_ubuf: Option<wgpu::Buffer>,
    cube_bind_group: Option<wgpu::BindGroup>,
    depth_view: Option<wgpu::TextureView>,

    // blit pipeline (composites UI over cube)
    blit_pipeline: Option<wgpu::RenderPipeline>,
    blit_layout: Option<wgpu::BindGroupLayout>,
    blit_sampler: Option<wgpu::Sampler>,

    // rinch embed
    rinch_ctx: Option<RinchContext>,
    overlay: Option<RinchOverlayRenderer>,

    // game state
    rot_y: f32,
    rot_x: f32,
    zoom: f32,
    dragging: bool,
    mouse_phys: (f32, f32),
    prev_mouse: (f32, f32),
    modifiers: winit::keyboard::ModifiersState,
    /// The keys held down whose press went to the interface: rinch's key and
    /// `code` for each, for its release.
    ui_keys: HashMap<PhysicalKey, (KeyCode, String)>,
    last_frame: Instant,

    // collected per-frame events for rinch
    pending_events: Vec<PlatformEvent>,
}

impl App {
    pub(crate) fn new() -> Self {
        Self {
            window: None,
            device: None,
            queue: None,
            surface: None,
            surface_format: wgpu::TextureFormat::Bgra8Unorm,
            surface_config: None,
            cube_pipeline: None,
            cube_vbuf: None,
            cube_ubuf: None,
            cube_bind_group: None,
            depth_view: None,
            blit_pipeline: None,
            blit_layout: None,
            blit_sampler: None,
            rinch_ctx: None,
            overlay: None,
            rot_y: 0.4,
            rot_x: 0.3,
            zoom: 3.0,
            dragging: false,
            mouse_phys: (0.0, 0.0),
            prev_mouse: (0.0, 0.0),
            modifiers: winit::keyboard::ModifiersState::empty(),
            ui_keys: HashMap::new(),
            last_frame: Instant::now(),
            pending_events: Vec::new(),
        }
    }

    fn scale_factor(&self) -> f64 {
        self.window
            .as_ref()
            .map(|w: &Arc<dyn Window>| w.scale_factor())
            .unwrap_or(1.0)
    }

    fn size(&self) -> (u32, u32) {
        self.window
            .as_ref()
            .map(|w: &Arc<dyn Window>| {
                let s = w.surface_size();
                (s.width.max(1), s.height.max(1))
            })
            .unwrap_or((800, 600))
    }

    fn logical_mouse(&self) -> (f32, f32) {
        let sf = self.scale_factor() as f32;
        (self.mouse_phys.0 / sf, self.mouse_phys.1 / sf)
    }

    // ── Create depth texture ────────────────────────────────────────────────

    fn create_depth_texture(device: &wgpu::Device, w: u32, h: u32) -> wgpu::TextureView {
        device
            .create_texture(&wgpu::TextureDescriptor {
                label: Some("depth"),
                size: wgpu::Extent3d {
                    width: w.max(1),
                    height: h.max(1),
                    depth_or_array_layers: 1,
                },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: wgpu::TextureFormat::Depth32Float,
                usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
                view_formats: &[],
            })
            .create_view(&wgpu::TextureViewDescriptor::default())
    }

    // ── Full GPU init ───────────────────────────────────────────────────────

    fn init_gpu(&mut self) {
        let window = self.window.as_ref().unwrap();
        let (w, h) = self.size();

        // Instance → adapter → device
        let instance = wgpu::Instance::default();
        let surface = instance.create_surface(window.clone()).unwrap();
        let adapter = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
            compatible_surface: Some(&surface),
            ..Default::default()
        }))
        .expect("No suitable GPU adapter");

        let (device, queue) = pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor {
            label: None,
            required_features: wgpu::Features::empty(),
            required_limits: wgpu::Limits::default(),
            memory_hints: Default::default(),
            trace: Default::default(),
            experimental_features: Default::default(),
        }))
        .expect("Failed to create device");

        // Configure surface
        let caps = surface.get_capabilities(&adapter);
        let format = caps
            .formats
            .iter()
            .find(|f| f.is_srgb())
            .copied()
            .unwrap_or(caps.formats[0]);
        self.surface_format = format;

        let config = wgpu::SurfaceConfiguration {
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
            format,
            width: w,
            height: h,
            present_mode: wgpu::PresentMode::AutoVsync,
            desired_maximum_frame_latency: 2,
            alpha_mode: caps.alpha_modes[0],
            view_formats: vec![],
            color_space: wgpu::SurfaceColorSpace::Auto,
        };
        surface.configure(&device, &config);

        // ── Cube pipeline ───────────────────────────────────────────────────

        let cube_shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("cube"),
            source: wgpu::ShaderSource::Wgsl(CUBE_WGSL.into()),
        });

        let cube_bind_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: None,
            entries: &[wgpu::BindGroupLayoutEntry {
                binding: 0,
                visibility: wgpu::ShaderStages::VERTEX | wgpu::ShaderStages::FRAGMENT,
                ty: wgpu::BindingType::Buffer {
                    ty: wgpu::BufferBindingType::Uniform,
                    has_dynamic_offset: false,
                    min_binding_size: None,
                },
                count: None,
            }],
        });

        let cube_pipe_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: None,
            bind_group_layouts: &[Some(&cube_bind_layout)],
            immediate_size: 0,
        });

        let cube_pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("cube"),
            layout: Some(&cube_pipe_layout),
            vertex: wgpu::VertexState {
                module: &cube_shader,
                entry_point: Some("vs"),
                compilation_options: Default::default(),
                buffers: &[Some(wgpu::VertexBufferLayout {
                    array_stride: std::mem::size_of::<Vertex>() as u64,
                    step_mode: wgpu::VertexStepMode::Vertex,
                    attributes: &[
                        wgpu::VertexAttribute {
                            format: wgpu::VertexFormat::Float32x3,
                            offset: 0,
                            shader_location: 0,
                        },
                        wgpu::VertexAttribute {
                            format: wgpu::VertexFormat::Float32x3,
                            offset: 12,
                            shader_location: 1,
                        },
                    ],
                })],
            },
            primitive: wgpu::PrimitiveState {
                topology: wgpu::PrimitiveTopology::TriangleList,
                front_face: wgpu::FrontFace::Ccw,
                cull_mode: Some(wgpu::Face::Back),
                ..Default::default()
            },
            depth_stencil: Some(wgpu::DepthStencilState {
                format: wgpu::TextureFormat::Depth32Float,
                depth_write_enabled: Some(true),
                depth_compare: Some(wgpu::CompareFunction::Less),
                stencil: Default::default(),
                bias: Default::default(),
            }),
            multisample: Default::default(),
            fragment: Some(wgpu::FragmentState {
                module: &cube_shader,
                entry_point: Some("fs"),
                compilation_options: Default::default(),
                targets: &[Some(wgpu::ColorTargetState {
                    format,
                    blend: None,
                    write_mask: wgpu::ColorWrites::ALL,
                })],
            }),
            multiview_mask: None,
            cache: None,
        });

        let verts = cube_vertices();
        let cube_vbuf = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("cube verts"),
            contents: bytemuck::cast_slice(&verts),
            usage: wgpu::BufferUsages::VERTEX,
        });

        let uniforms = Uniforms {
            mvp: [[0.0; 4]; 4],
            tint: [1.0, 1.0, 1.0, 1.0],
        };
        let cube_ubuf = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("cube uniforms"),
            contents: bytemuck::bytes_of(&uniforms),
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
        });

        let cube_bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: None,
            layout: &cube_bind_layout,
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: cube_ubuf.as_entire_binding(),
            }],
        });

        let depth_view = Self::create_depth_texture(&device, w, h);

        // ── Blit pipeline ───────────────────────────────────────────────────

        let blit_shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("blit"),
            source: wgpu::ShaderSource::Wgsl(BLIT_WGSL.into()),
        });

        let blit_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: None,
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                    count: None,
                },
            ],
        });

        let blit_pipe_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: None,
            bind_group_layouts: &[Some(&blit_layout)],
            immediate_size: 0,
        });

        let blit_pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("blit"),
            layout: Some(&blit_pipe_layout),
            vertex: wgpu::VertexState {
                module: &blit_shader,
                entry_point: Some("vs"),
                compilation_options: Default::default(),
                buffers: &[],
            },
            primitive: wgpu::PrimitiveState::default(),
            depth_stencil: None,
            multisample: Default::default(),
            fragment: Some(wgpu::FragmentState {
                module: &blit_shader,
                entry_point: Some("fs"),
                compilation_options: Default::default(),
                targets: &[Some(wgpu::ColorTargetState {
                    format,
                    // `RinchOverlayRenderer` writes straight (not premultiplied)
                    // alpha, so the overlay is blended `src * a + dst * (1 - a)`.
                    // Premultiplied blending added the full colour of every
                    // translucent UI pixel, washing out anti-aliased edges.
                    blend: Some(wgpu::BlendState::ALPHA_BLENDING),
                    write_mask: wgpu::ColorWrites::ALL,
                })],
            }),
            multiview_mask: None,
            cache: None,
        });

        let blit_sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            ..Default::default()
        });

        // ── Rinch embed ─────────────────────────────────────────────────────

        let mut rinch_ctx = RinchContext::new(
            RinchContextConfig {
                width: w,
                height: h,
                scale_factor: self.scale_factor(),
                theme: Some(ThemeProviderProps {
                    dark_mode: true,
                    primary_color: Some("blue".into()),
                    ..Default::default()
                }),
                // Desktop has system fonts; no embedded font needed here.
                fonts: Vec::new(),
            },
            game_ui,
        );

        // Attach debug server (game loop is polling, so no-op notify is fine)
        let _ = rinch_ctx.attach_debug("game-embed", || {});

        let overlay = RinchOverlayRenderer::new(&device, w, h, wgpu::TextureFormat::Rgba8Unorm);

        // Store everything
        self.surface = Some(surface);
        self.surface_config = Some(config);
        self.device = Some(device);
        self.queue = Some(queue);
        self.cube_pipeline = Some(cube_pipeline);
        self.cube_vbuf = Some(cube_vbuf);
        self.cube_ubuf = Some(cube_ubuf);
        self.cube_bind_group = Some(cube_bind_group);
        self.depth_view = Some(depth_view);
        self.blit_pipeline = Some(blit_pipeline);
        self.blit_layout = Some(blit_layout);
        self.blit_sampler = Some(blit_sampler);
        self.rinch_ctx = Some(rinch_ctx);
        self.overlay = Some(overlay);
    }

    // ── Render one frame ────────────────────────────────────────────────────

    fn render(&mut self) {
        let device = self.device.as_ref().unwrap();
        let queue = self.queue.as_ref().unwrap();
        let surface = self.surface.as_ref().unwrap();

        // Acquire surface texture
        let frame = match surface.get_current_texture() {
            wgpu::CurrentSurfaceTexture::Success(f)
            | wgpu::CurrentSurfaceTexture::Suboptimal(f) => f,
            wgpu::CurrentSurfaceTexture::Lost | wgpu::CurrentSurfaceTexture::Outdated => {
                // Reconfigure and retry next frame
                if let Some(cfg) = &self.surface_config {
                    surface.configure(device, cfg);
                }
                return;
            }
            other => {
                eprintln!("Surface error: {other:?}");
                return;
            }
        };
        let view = frame
            .texture
            .create_view(&wgpu::TextureViewDescriptor::default());

        // Read game state from signals
        let gs = GAME_STATE.get().unwrap();
        let bg = gs.bg_color.get();
        let tint = gs.cube_tint.get();
        let speed = gs.rotation_speed.get();
        let auto_rot = gs.auto_rotate.get();

        // Animate rotation
        let now = Instant::now();
        let dt = (now - self.last_frame).as_secs_f32();
        self.last_frame = now;
        if auto_rot {
            self.rot_y += speed * dt;
        }

        // Build MVP matrix
        let (w, h) = self.size();
        let aspect = w as f32 / h as f32;
        let proj = perspective(std::f32::consts::FRAC_PI_4, aspect, 0.1, 100.0);
        let view_mat = translate(0.0, 0.0, -self.zoom);
        // mat4_mul(a, b) computes B*A in standard math (column-major storage)
        let model = mat4_mul(&rotate_x(self.rot_x), &rotate_y(self.rot_y));
        let mv = mat4_mul(&model, &view_mat);
        let mvp = mat4_mul(&mv, &proj);

        let uniforms = Uniforms {
            mvp,
            tint: [tint[0], tint[1], tint[2], 1.0],
        };
        queue.write_buffer(
            self.cube_ubuf.as_ref().unwrap(),
            0,
            bytemuck::bytes_of(&uniforms),
        );

        // ── Pass 1: Cube ────────────────────────────────────────────────────

        let mut encoder = device.create_command_encoder(&Default::default());
        {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("cube"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &view,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color {
                            r: bg[0] as f64,
                            g: bg[1] as f64,
                            b: bg[2] as f64,
                            a: 1.0,
                        }),
                        store: wgpu::StoreOp::Store,
                    },
                    depth_slice: None,
                })],
                depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                    view: self.depth_view.as_ref().unwrap(),
                    depth_ops: Some(wgpu::Operations {
                        load: wgpu::LoadOp::Clear(1.0),
                        store: wgpu::StoreOp::Store,
                    }),
                    stencil_ops: None,
                }),
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            });
            pass.set_pipeline(self.cube_pipeline.as_ref().unwrap());
            pass.set_bind_group(0, self.cube_bind_group.as_ref().unwrap(), &[]);
            pass.set_vertex_buffer(0, self.cube_vbuf.as_ref().unwrap().slice(..));
            pass.draw(0..36, 0..1);
        }
        queue.submit(std::iter::once(encoder.finish()));

        // ── Rinch UI update + render to texture ─────────────────────────────

        let ctx = self.rinch_ctx.as_mut().unwrap();
        let events = std::mem::take(&mut self.pending_events);
        let _actions = ctx.update(&events);
        let overlay = self.overlay.as_mut().unwrap();
        let overlay_view = overlay.render(device, queue, ctx);

        // ── Pass 2: Blit (composite UI over cube) ───────────────────────────

        let blit_bg = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: None,
            layout: self.blit_layout.as_ref().unwrap(),
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: wgpu::BindingResource::TextureView(&overlay_view),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::Sampler(self.blit_sampler.as_ref().unwrap()),
                },
            ],
        });

        let mut encoder = device.create_command_encoder(&Default::default());
        {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("blit"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &view,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Load,
                        store: wgpu::StoreOp::Store,
                    },
                    depth_slice: None,
                })],
                depth_stencil_attachment: None,
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            });
            pass.set_pipeline(self.blit_pipeline.as_ref().unwrap());
            pass.set_bind_group(0, &blit_bg, &[]);
            pass.draw(0..3, 0..1);
        }
        queue.submit(std::iter::once(encoder.finish()));

        // Process debug commands (screenshots need the surface texture before present)
        let screenshot_reqs = self.rinch_ctx.as_mut().unwrap().process_debug_commands();
        if !screenshot_reqs.is_empty() {
            let fmt = self.surface_format;
            for req in screenshot_reqs {
                match rinch::embed::capture_texture_rgba(device, queue, &frame.texture, w, h, fmt) {
                    Ok(rgba) => req.respond(w, h, rgba),
                    Err(e) => req.fail(e),
                }
            }
        }

        queue.present(frame);
    }

    // ── Handle resize ───────────────────────────────────────────────────────

    fn handle_resize(&mut self, w: u32, h: u32) {
        let w = w.max(1);
        let h = h.max(1);
        if let Some(cfg) = &mut self.surface_config {
            cfg.width = w;
            cfg.height = h;
            if let (Some(device), Some(surface)) = (&self.device, &self.surface) {
                surface.configure(device, cfg);
                self.depth_view = Some(Self::create_depth_texture(device, w, h));
                if let Some(overlay) = &mut self.overlay {
                    overlay.resize(device, w, h);
                }
            }
        }
        if let Some(ctx) = &mut self.rinch_ctx {
            ctx.resize(w, h);
        }
    }
}
