//! The cube's GPU resources: its WGSL shader, the instanced cube's vertex data,
//! the uniforms' layout, the depth buffer and the render pipeline.

use super::math::Mat4;

pub(super) const SHADER_SRC: &str = r#"
struct Uniforms {
    mvp: mat4x4<f32>,
    model: mat4x4<f32>,
    time: f32,
    grid_size: u32,
    spacing: f32,
    amplitude: f32,
};

@group(0) @binding(0) var<uniform> uniforms: Uniforms;

struct VertexInput {
    @location(0) position: vec3<f32>,
    @location(1) normal: vec3<f32>,
    @builtin(instance_index) instance_index: u32,
};

struct VertexOutput {
    @builtin(position) clip_position: vec4<f32>,
    @location(0) normal: vec3<f32>,
    @location(1) color: vec3<f32>,
};

fn hue_to_rgb(h: f32) -> vec3<f32> {
    let r = abs(h * 6.0 - 3.0) - 1.0;
    let g = 2.0 - abs(h * 6.0 - 2.0);
    let b = 2.0 - abs(h * 6.0 - 4.0);
    return saturate(vec3<f32>(r, g, b));
}

@vertex
fn vs_main(in: VertexInput) -> VertexOutput {
    let ix = i32(in.instance_index % uniforms.grid_size);
    let iz = i32(in.instance_index / uniforms.grid_size);
    let half = f32(uniforms.grid_size) * 0.5;

    let world_x = (f32(ix) - half) * uniforms.spacing;
    let world_z = (f32(iz) - half) * uniforms.spacing;

    // Layered sine waves for organic motion
    let wave1 = sin(world_x * 0.8 + uniforms.time * 2.0)
              * cos(world_z * 0.6 + uniforms.time * 1.5);
    let wave2 = sin(world_x * 0.3 - world_z * 0.5 + uniforms.time) * 0.5;
    let wave = wave1 + wave2;
    let world_y = wave * uniforms.amplitude;

    // Per-cube rotation around Y for visual richness
    let cube_angle = f32(in.instance_index) * 0.37 + uniforms.time * 0.8;
    let cs = cos(cube_angle);
    let sn = sin(cube_angle);
    let rotated = vec3<f32>(
        in.position.x * cs - in.position.z * sn,
        in.position.y,
        in.position.x * sn + in.position.z * cs,
    );

    let scale = uniforms.spacing * 0.35;
    let world_pos = vec3<f32>(world_x, world_y, world_z) + rotated * scale;

    var out: VertexOutput;
    out.clip_position = uniforms.mvp * vec4<f32>(world_pos, 1.0);

    // Rotate normal to match per-cube rotation, then by camera model
    let rot_normal = vec3<f32>(
        in.normal.x * cs - in.normal.z * sn,
        in.normal.y,
        in.normal.x * sn + in.normal.z * cs,
    );
    out.normal = normalize((uniforms.model * vec4<f32>(rot_normal, 0.0)).xyz);

    // Color from wave height — rainbow gradient
    let t = saturate((wave + 1.5) / 3.0);
    out.color = hue_to_rgb(t * 0.75 + 0.55);

    return out;
}

@fragment
fn fs_main(in: VertexOutput) -> @location(0) vec4<f32> {
    let light_dir = normalize(vec3<f32>(0.3, 0.7, 0.5));
    let diff = max(dot(in.normal, light_dir), 0.0);
    let ambient = 0.3;
    let color = in.color * (ambient + diff * 0.7);
    return vec4<f32>(color, 1.0);
}
"#;

pub(super) const FACE_DEFS: [([usize; 4], [f32; 3]); 6] = [
    ([4, 5, 6, 7], [0.0, 0.0, 1.0]),
    ([1, 0, 3, 2], [0.0, 0.0, -1.0]),
    ([0, 4, 7, 3], [-1.0, 0.0, 0.0]),
    ([5, 1, 2, 6], [1.0, 0.0, 0.0]),
    ([7, 6, 2, 3], [0.0, 1.0, 0.0]),
    ([0, 1, 5, 4], [0.0, -1.0, 0.0]),
];

pub(super) const CUBE_VERTS: [[f32; 3]; 8] = [
    [-1.0, -1.0, -1.0],
    [1.0, -1.0, -1.0],
    [1.0, 1.0, -1.0],
    [-1.0, 1.0, -1.0],
    [-1.0, -1.0, 1.0],
    [1.0, -1.0, 1.0],
    [1.0, 1.0, 1.0],
    [-1.0, 1.0, 1.0],
];

// Uniform buffer: MVP(64) + model(64) + time(4) + grid_size(4) + spacing(4) + amplitude(4) = 144
pub(super) const UNIFORM_SIZE: usize = 144;

pub(super) fn uniforms_to_bytes(
    mvp: &Mat4,
    model: &Mat4,
    time: f32,
    grid_size: u32,
    spacing: f32,
    amplitude: f32,
) -> [u8; UNIFORM_SIZE] {
    let mut buf = [0u8; UNIFORM_SIZE];
    for (i, &v) in mvp.iter().chain(model.iter()).enumerate() {
        buf[i * 4..i * 4 + 4].copy_from_slice(&v.to_le_bytes());
    }
    buf[128..132].copy_from_slice(&time.to_le_bytes());
    buf[132..136].copy_from_slice(&grid_size.to_le_bytes());
    buf[136..140].copy_from_slice(&spacing.to_le_bytes());
    buf[140..144].copy_from_slice(&amplitude.to_le_bytes());
    buf
}

pub(super) fn build_vertex_data() -> Vec<u8> {
    let mut data: Vec<f32> = Vec::with_capacity(36 * 6);
    for (indices, normal) in &FACE_DEFS {
        for &tri in &[[0, 1, 2], [0, 2, 3]] {
            for &vi in &tri {
                let pos = CUBE_VERTS[indices[vi]];
                data.extend_from_slice(&pos);
                data.extend_from_slice(normal);
            }
        }
    }
    let bytes: &[u8] = unsafe {
        std::slice::from_raw_parts(
            data.as_ptr() as *const u8,
            data.len() * std::mem::size_of::<f32>(),
        )
    };
    bytes.to_vec()
}

pub(super) fn create_depth_view(device: &wgpu::Device, w: u32, h: u32) -> wgpu::TextureView {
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
            format: wgpu::TextureFormat::Depth24Plus,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
            view_formats: &[],
        })
        .create_view(&Default::default())
}

pub(super) fn create_pipeline(
    device: &wgpu::Device,
    bind_group_layout: &wgpu::BindGroupLayout,
    color_format: wgpu::TextureFormat,
) -> wgpu::RenderPipeline {
    let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
        label: Some("cube wave shader"),
        source: wgpu::ShaderSource::Wgsl(SHADER_SRC.into()),
    });

    let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
        label: None,
        bind_group_layouts: &[Some(bind_group_layout)],
        immediate_size: 0,
    });

    device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: Some("cube wave pipeline"),
        layout: Some(&pipeline_layout),
        vertex: wgpu::VertexState {
            module: &shader,
            entry_point: Some("vs_main"),
            buffers: &[Some(wgpu::VertexBufferLayout {
                array_stride: 6 * 4,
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
            compilation_options: Default::default(),
        },
        fragment: Some(wgpu::FragmentState {
            module: &shader,
            entry_point: Some("fs_main"),
            targets: &[Some(wgpu::ColorTargetState {
                format: color_format,
                blend: None,
                write_mask: wgpu::ColorWrites::ALL,
            })],
            compilation_options: Default::default(),
        }),
        primitive: wgpu::PrimitiveState {
            topology: wgpu::PrimitiveTopology::TriangleList,
            cull_mode: Some(wgpu::Face::Back),
            front_face: wgpu::FrontFace::Ccw,
            ..Default::default()
        },
        depth_stencil: Some(wgpu::DepthStencilState {
            format: wgpu::TextureFormat::Depth24Plus,
            depth_write_enabled: Some(true),
            depth_compare: Some(wgpu::CompareFunction::Less),
            stencil: Default::default(),
            bias: Default::default(),
        }),
        multisample: Default::default(),
        multiview_mask: None,
        cache: None,
    })
}
