//! Rendering backends: a fixture to PNG bytes, through tiny-skia or Vello.

use rinch::prelude::*;

fn encode_png(pixels: &[u8], w: u32, h: u32) -> Vec<u8> {
    let mut png_data = Vec::new();
    {
        let mut encoder = png::Encoder::new(&mut png_data, w, h);
        encoder.set_color(png::ColorType::Rgba);
        encoder.set_depth(png::BitDepth::Eight);
        let mut writer = encoder.write_header().expect("PNG header");
        writer.write_image_data(pixels).expect("PNG data");
    }
    png_data
}

/// Software renderer: RinchApp → TinySkiaPainter → RGBA pixels → PNG
#[cfg(not(feature = "gpu"))]
pub(crate) fn render_to_png(
    component: fn(&mut RenderScope) -> NodeHandle,
    width: u32,
    height: u32,
) -> Vec<u8> {
    use rinch::app::RinchApp;

    let mut app = RinchApp::new(component);
    app.mount_component(width as f32, height as f32);
    app.mark_scene_dirty();

    let (pixels, w, h) = app.build_pixels(1.0, (width, height), false);
    encode_png(pixels, w, h)
}

/// GPU renderer: RinchApp → Vello Scene → wgpu texture → readback → PNG
#[cfg(feature = "gpu")]
pub(crate) fn render_to_png(
    component: fn(&mut RenderScope) -> NodeHandle,
    width: u32,
    height: u32,
) -> Vec<u8> {
    use rinch::app::RinchApp;
    use rinch::shell::screenshot::capture_texture_rgba;
    use rinch::vello;
    use wgpu::TextureFormat;

    // Create headless wgpu device
    let instance = wgpu::Instance::new(wgpu::InstanceDescriptor {
        backends: wgpu::Backends::all(),
        flags: wgpu::InstanceFlags::from_build_config().with_env(),
        ..wgpu::InstanceDescriptor::new_without_display_handle()
    });

    let adapter = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
        power_preference: wgpu::PowerPreference::HighPerformance,
        compatible_surface: None,
        force_fallback_adapter: false,
        apply_limit_buckets: false,
    }))
    .expect("No suitable GPU adapter found");

    let (device, queue) = pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor {
        label: Some("render-test"),
        required_features: wgpu::Features::empty(),
        required_limits: wgpu::Limits::default(),
        ..Default::default()
    }))
    .expect("Failed to create device");

    // Build the component and scene
    let mut app = RinchApp::new(component);
    app.mount_component(width as f32, height as f32);
    app.mark_scene_dirty();

    let scene = app.build_scene(1.0, (width, height));

    // Render scene to texture via Vello. (Not `RinchOverlayRenderer`, which
    // renders a `RinchContext`'s frame since #1866: this is a bare app.)
    let format = TextureFormat::Rgba8Unorm;
    let texture = device.create_texture(&wgpu::TextureDescriptor {
        label: Some("render-test target"),
        size: wgpu::Extent3d {
            width,
            height,
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format,
        usage: wgpu::TextureUsages::STORAGE_BINDING
            | wgpu::TextureUsages::TEXTURE_BINDING
            | wgpu::TextureUsages::COPY_SRC,
        view_formats: &[],
    });
    let mut renderer = vello::Renderer::new(
        &device,
        vello::RendererOptions {
            antialiasing_support: rinch::gpu_antialiasing().aa_support(),
            use_cpu: false,
            num_init_threads: None,
            pipeline_cache: None,
        },
    )
    .expect("Failed to create Vello renderer");
    renderer
        .render_to_texture(
            &device,
            &queue,
            scene,
            &texture.create_view(&wgpu::TextureViewDescriptor::default()),
            &vello::RenderParams {
                base_color: vello::peniko::Color::TRANSPARENT,
                width,
                height,
                // The window's own antialiasing (#2286).
                antialiasing_method: rinch::gpu_antialiasing().aa_config(),
            },
        )
        .expect("Vello render_to_texture failed");

    // Read back pixels from the render texture
    let rgba = capture_texture_rgba(&device, &queue, &texture, width, height, format)
        .expect("Failed to capture texture");

    encode_png(&rgba, width, height)
}
