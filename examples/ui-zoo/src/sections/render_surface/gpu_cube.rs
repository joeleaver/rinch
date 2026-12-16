//! The wgpu instanced cube wave, drawn on the web into a canvas surface of its
//! own and on the desktop into the texture a GPU render callback is handed.

mod math;
mod pipeline;

use wgpu::util::DeviceExt;

use math::*;
use pipeline::*;

// ── Web backend ─────────────────────────────────────────────────────────

#[cfg(target_arch = "wasm32")]
pub struct GpuCube {
    device: wgpu::Device,
    queue: wgpu::Queue,
    surface: wgpu::Surface<'static>,
    pipeline: wgpu::RenderPipeline,
    vertex_buffer: wgpu::Buffer,
    uniform_buffer: wgpu::Buffer,
    bind_group: wgpu::BindGroup,
    depth_view: wgpu::TextureView,
    surface_format: wgpu::TextureFormat,
    current_size: (u32, u32),
}

#[cfg(target_arch = "wasm32")]
impl GpuCube {
    pub async fn new(canvas: wgpu::web_sys::HtmlCanvasElement) -> Self {
        let instance = wgpu::util::new_instance_with_webgpu_detection(
            wgpu::InstanceDescriptor::new_without_display_handle(),
        )
        .await;

        let surface: wgpu::Surface<'static> = instance
            .create_surface(wgpu::SurfaceTarget::Canvas(canvas))
            .unwrap();

        let adapter = instance
            .request_adapter(&wgpu::RequestAdapterOptions {
                compatible_surface: Some(&surface),
                ..Default::default()
            })
            .await
            .expect("No WebGPU or WebGL2 adapter found");

        let info = adapter.get_info();
        wgpu::web_sys::console::log_1(
            &format!(
                "RenderSurface: wgpu backend = {:?}, adapter = {}",
                info.backend, info.name
            )
            .into(),
        );

        let (device, queue) = adapter
            .request_device(&wgpu::DeviceDescriptor {
                required_limits: wgpu::Limits::downlevel_webgl2_defaults(),
                ..Default::default()
            })
            .await
            .unwrap();

        let caps = surface.get_capabilities(&adapter);
        let surface_format = caps.formats[0];

        let vertex_data = build_vertex_data();
        let vertex_buffer = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("cube vertices"),
            contents: &vertex_data,
            usage: wgpu::BufferUsages::VERTEX,
        });

        let uniform_buffer = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("cube uniforms"),
            size: UNIFORM_SIZE as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });

        let bind_group_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: None,
            entries: &[wgpu::BindGroupLayoutEntry {
                binding: 0,
                visibility: wgpu::ShaderStages::VERTEX,
                ty: wgpu::BindingType::Buffer {
                    ty: wgpu::BufferBindingType::Uniform,
                    has_dynamic_offset: false,
                    min_binding_size: None,
                },
                count: None,
            }],
        });

        let bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: None,
            layout: &bind_group_layout,
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: uniform_buffer.as_entire_binding(),
            }],
        });

        let pipeline = create_pipeline(&device, &bind_group_layout, surface_format);
        let depth_view = create_depth_view(&device, 1, 1);

        Self {
            device,
            queue,
            surface,
            pipeline,
            vertex_buffer,
            uniform_buffer,
            bind_group,
            depth_view,
            surface_format,
            current_size: (0, 0),
        }
    }

    pub fn render(
        &mut self,
        angle_x: f32,
        angle_y: f32,
        zoom: f32,
        time: f32,
        grid_size: u32,
        w: u32,
        h: u32,
    ) {
        if w == 0 || h == 0 {
            return;
        }

        if (w, h) != self.current_size {
            self.surface.configure(
                &self.device,
                &wgpu::SurfaceConfiguration {
                    usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
                    format: self.surface_format,
                    width: w,
                    height: h,
                    present_mode: wgpu::PresentMode::AutoVsync,
                    alpha_mode: wgpu::CompositeAlphaMode::Auto,
                    view_formats: vec![],
                    color_space: wgpu::SurfaceColorSpace::Auto,
                    desired_maximum_frame_latency: 2,
                },
            );
            self.depth_view = create_depth_view(&self.device, w, h);
            self.current_size = (w, h);
        }

        let (mvp, model) = compute_matrices(angle_x, angle_y, zoom, w, h);
        let uniform_bytes = uniforms_to_bytes(&mvp, &model, time, grid_size, 0.5, 2.0);
        self.queue
            .write_buffer(&self.uniform_buffer, 0, &uniform_bytes);

        let frame = match self.surface.get_current_texture() {
            wgpu::CurrentSurfaceTexture::Success(f)
            | wgpu::CurrentSurfaceTexture::Suboptimal(f) => f,
            _ => return,
        };
        let view = frame
            .texture
            .create_view(&wgpu::TextureViewDescriptor::default());

        let mut encoder = self
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor::default());

        encode_render_pass(
            &mut encoder,
            &view,
            &self.depth_view,
            &self.pipeline,
            &self.bind_group,
            &self.vertex_buffer,
            grid_size,
        );

        self.queue.submit([encoder.finish()]);
        self.queue.present(frame);
    }
}

// ── Desktop backend (the surface's GPU render callback) ──────────────

/// Draws into the target a GPU render callback is handed
/// (`RenderSurface::set_gpu_render_callback`): a texture on rinch's own
/// device, which the window draws as the surface element's content, in
/// paint order like an `<img>`, composited outside the scene when it can
/// be (#1865).
#[cfg(feature = "gpu")]
pub struct GpuCube {
    queue: wgpu::Queue,
    device: wgpu::Device,
    pipeline: wgpu::RenderPipeline,
    vertex_buffer: wgpu::Buffer,
    uniform_buffer: wgpu::Buffer,
    bind_group: wgpu::BindGroup,
    depth_view: wgpu::TextureView,
    current_size: (u32, u32),
}

/// The format the cube is drawn in: the frame's own (`Rgba8Unorm`), so
/// the shader's output is what shows, as it did when the cube was a
/// compositor layer.
#[cfg(feature = "gpu")]
const COLOR_FORMAT: wgpu::TextureFormat = rinch::render_surface::DESKTOP_GPU_FRAME_FORMAT;

#[cfg(feature = "gpu")]
impl GpuCube {
    pub fn new(device: &wgpu::Device, queue: &wgpu::Queue) -> Self {
        let device = device.clone();
        let queue = queue.clone();

        let vertex_data = build_vertex_data();
        let vertex_buffer = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("cube vertices"),
            contents: &vertex_data,
            usage: wgpu::BufferUsages::VERTEX,
        });

        let uniform_buffer = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("cube uniforms"),
            size: UNIFORM_SIZE as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });

        let bind_group_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: None,
            entries: &[wgpu::BindGroupLayoutEntry {
                binding: 0,
                visibility: wgpu::ShaderStages::VERTEX,
                ty: wgpu::BindingType::Buffer {
                    ty: wgpu::BufferBindingType::Uniform,
                    has_dynamic_offset: false,
                    min_binding_size: None,
                },
                count: None,
            }],
        });

        let bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: None,
            layout: &bind_group_layout,
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: uniform_buffer.as_entire_binding(),
            }],
        });

        let pipeline = create_pipeline(&device, &bind_group_layout, COLOR_FORMAT);
        let depth_view = create_depth_view(&device, 1, 1);

        Self {
            queue,
            device,
            pipeline,
            vertex_buffer,
            uniform_buffer,
            bind_group,
            depth_view,
            current_size: (0, 0),
        }
    }

    /// Draw one frame into `texture` (the callback's target), `w`x`h`.
    #[allow(clippy::too_many_arguments)]
    pub fn render(
        &mut self,
        texture: &wgpu::Texture,
        angle_x: f32,
        angle_y: f32,
        zoom: f32,
        time: f32,
        grid_size: u32,
        (w, h): (u32, u32),
    ) {
        if w == 0 || h == 0 {
            return;
        }
        if (w, h) != self.current_size {
            self.depth_view = create_depth_view(&self.device, w, h);
            self.current_size = (w, h);
        }
        let view = texture.create_view(&wgpu::TextureViewDescriptor::default());

        let (mvp, model) = compute_matrices(angle_x, angle_y, zoom, w, h);
        let uniform_bytes = uniforms_to_bytes(&mvp, &model, time, grid_size, 0.5, 2.0);
        self.queue
            .write_buffer(&self.uniform_buffer, 0, &uniform_bytes);

        let mut encoder = self
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor::default());
        encode_render_pass(
            &mut encoder,
            &view,
            &self.depth_view,
            &self.pipeline,
            &self.bind_group,
            &self.vertex_buffer,
            grid_size,
        );
        self.queue.submit([encoder.finish()]);
    }
}

// ── Shared helpers ──────────────────────────────────────────────────────

fn compute_matrices(angle_x: f32, angle_y: f32, zoom: f32, w: u32, h: u32) -> (Mat4, Mat4) {
    let aspect = w as f32 / h.max(1) as f32;
    let proj = perspective(std::f32::consts::FRAC_PI_4, aspect, 0.1, 200.0);

    let mut model = identity();
    model = translate(&model, 0.0, 0.0, -25.0 / zoom);
    model = mat4_rotate_x(&model, angle_x);
    model = mat4_rotate_y(&model, angle_y);

    let mvp = multiply(&proj, &model);
    (mvp, model)
}

fn encode_render_pass(
    encoder: &mut wgpu::CommandEncoder,
    color_view: &wgpu::TextureView,
    depth_view: &wgpu::TextureView,
    pipeline: &wgpu::RenderPipeline,
    bind_group: &wgpu::BindGroup,
    vertex_buffer: &wgpu::Buffer,
    grid_size: u32,
) {
    let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
        label: None,
        color_attachments: &[Some(wgpu::RenderPassColorAttachment {
            view: color_view,
            resolve_target: None,
            depth_slice: None,
            ops: wgpu::Operations {
                load: wgpu::LoadOp::Clear(wgpu::Color {
                    r: 24.0 / 255.0,
                    g: 24.0 / 255.0,
                    b: 32.0 / 255.0,
                    a: 1.0,
                }),
                store: wgpu::StoreOp::Store,
            },
        })],
        depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
            view: depth_view,
            depth_ops: Some(wgpu::Operations {
                load: wgpu::LoadOp::Clear(1.0),
                store: wgpu::StoreOp::Discard,
            }),
            stencil_ops: None,
        }),
        ..Default::default()
    });

    let num_instances = grid_size * grid_size;
    pass.set_pipeline(pipeline);
    pass.set_bind_group(0, bind_group, &[]);
    pass.set_vertex_buffer(0, vertex_buffer.slice(..));
    pass.draw(0..36, 0..num_instances);
}
