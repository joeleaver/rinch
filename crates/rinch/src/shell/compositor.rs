//! Compositing render pass for layered content + Vello UI.
//!
//! When composite layers are present (video, render surfaces, etc.), the
//! simple `copy_texture_to_texture` in the render pipeline is replaced with
//! a compositing pass that:
//! 1. Clears the output with black
//! 2. Blits each layer texture into its viewport region (N passes)
//! 3. Alpha-blends the Vello UI texture on top (1 pass)
//!
//! This uses a fullscreen quad with two texture samplers and two
//! separate render pipelines (layer blit + UI overlay).

use wgpu::{
    BindGroupLayout, BindGroupLayoutDescriptor, BindGroupLayoutEntry, BindingType, BlendComponent,
    BlendFactor, BlendOperation, BlendState, ColorTargetState, ColorWrites, Device, FragmentState,
    MultisampleState, PipelineLayoutDescriptor, PrimitiveState, RenderPipeline,
    RenderPipelineDescriptor, Sampler, SamplerBindingType, SamplerDescriptor,
    ShaderModuleDescriptor, ShaderSource, ShaderStages, TextureFormat, TextureSampleType,
    TextureViewDimension, VertexState,
};

mod blit;
mod shader;

use shader::LAYER_BLIT_SHADER;

/// How a present pass converts the pixels it copies to the window surface
/// (#1523): the surface's `CompositeAlphaMode` says how the compositor reads
/// them, and Vello's own output is straight alpha while the composited layers
/// are premultiplied.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PresentAlpha {
    /// As they are (and in the surface's channel order).
    Straight,
    /// Straight alpha made premultiplied.
    Premultiply,
    /// Premultiplied alpha made straight.
    Unpremultiply,
}

/// GPU pipeline for compositing RGBA layers with the Vello UI.
///
/// Two pipelines share the same bind group layout and vertex shader:
/// - `layer_pipeline`: uses `fs_layer`, `BlendState::REPLACE` — blits layer into viewport rect
/// - `ui_pipeline`: uses `fs_ui`, premultiplied alpha blending — overlays Vello UI on top
/// - `present_pipelines`: `fs_present_*`, `BlendState::REPLACE` — the copy to the surface
pub struct LayerCompositor {
    /// Pipeline for blitting a layer into a viewport rect.
    layer_pipeline: RenderPipeline,
    /// Pipeline for alpha-blending UI on top.
    ui_pipeline: RenderPipeline,
    /// Present passes, by [`PresentAlpha`] (`Straight`, `Premultiply`,
    /// `Unpremultiply`).
    present_pipelines: [RenderPipeline; 3],
    bind_group_layout: BindGroupLayout,
    sampler: Sampler,
}

impl LayerCompositor {
    /// Create a new compositor for the given surface format.
    pub fn new(device: &Device, surface_format: TextureFormat) -> Self {
        let shader = device.create_shader_module(ShaderModuleDescriptor {
            label: Some("layer compositor shader"),
            source: ShaderSource::Wgsl(LAYER_BLIT_SHADER.into()),
        });

        let bind_group_layout = device.create_bind_group_layout(&BindGroupLayoutDescriptor {
            label: Some("layer compositor bind group layout"),
            entries: &[
                // Layer texture
                BindGroupLayoutEntry {
                    binding: 0,
                    visibility: ShaderStages::FRAGMENT,
                    ty: BindingType::Texture {
                        sample_type: TextureSampleType::Float { filterable: true },
                        view_dimension: TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
                // UI texture
                BindGroupLayoutEntry {
                    binding: 1,
                    visibility: ShaderStages::FRAGMENT,
                    ty: BindingType::Texture {
                        sample_type: TextureSampleType::Float { filterable: true },
                        view_dimension: TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
                // Sampler
                BindGroupLayoutEntry {
                    binding: 2,
                    visibility: ShaderStages::FRAGMENT,
                    ty: BindingType::Sampler(SamplerBindingType::Filtering),
                    count: None,
                },
                // Uniforms
                BindGroupLayoutEntry {
                    binding: 3,
                    visibility: ShaderStages::FRAGMENT,
                    ty: BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                },
            ],
        });

        let pipeline_layout = device.create_pipeline_layout(&PipelineLayoutDescriptor {
            label: Some("layer compositor pipeline layout"),
            bind_group_layouts: &[Some(&bind_group_layout)],
            immediate_size: 0,
        });

        // Shared vertex state (both pipelines use the same vertex shader)
        let vertex_state = VertexState {
            module: &shader,
            entry_point: Some("vs_main"),
            buffers: &[],
            compilation_options: Default::default(),
        };

        // Layer blit pipeline: opaque write into viewport rect (discard outside)
        let layer_pipeline = device.create_render_pipeline(&RenderPipelineDescriptor {
            label: Some("layer blit pipeline"),
            layout: Some(&pipeline_layout),
            vertex: vertex_state.clone(),
            fragment: Some(FragmentState {
                module: &shader,
                entry_point: Some("fs_layer"),
                targets: &[Some(ColorTargetState {
                    format: surface_format,
                    blend: Some(BlendState::REPLACE),
                    write_mask: ColorWrites::ALL,
                })],
                compilation_options: Default::default(),
            }),
            primitive: PrimitiveState::default(),
            depth_stencil: None,
            multisample: MultisampleState::default(),
            multiview_mask: None,
            cache: None,
        });

        // UI overlay pipeline: premultiplied alpha blending (fs_ui premultiplies)
        let ui_pipeline = device.create_render_pipeline(&RenderPipelineDescriptor {
            label: Some("layer UI overlay pipeline"),
            layout: Some(&pipeline_layout),
            vertex: vertex_state,
            fragment: Some(FragmentState {
                module: &shader,
                entry_point: Some("fs_ui"),
                targets: &[Some(ColorTargetState {
                    format: surface_format,
                    blend: Some(BlendState {
                        color: BlendComponent {
                            src_factor: BlendFactor::One,
                            dst_factor: BlendFactor::OneMinusSrcAlpha,
                            operation: BlendOperation::Add,
                        },
                        alpha: BlendComponent {
                            src_factor: BlendFactor::One,
                            dst_factor: BlendFactor::OneMinusSrcAlpha,
                            operation: BlendOperation::Add,
                        },
                    }),
                    write_mask: ColorWrites::ALL,
                })],
                compilation_options: Default::default(),
            }),
            primitive: PrimitiveState::default(),
            depth_stencil: None,
            multisample: MultisampleState::default(),
            multiview_mask: None,
            cache: None,
        });

        let present_pipelines = [
            "fs_present_straight",
            "fs_present_premultiply",
            "fs_present_unpremultiply",
        ]
        .map(|entry_point| {
            device.create_render_pipeline(&RenderPipelineDescriptor {
                label: Some(entry_point),
                layout: Some(&pipeline_layout),
                vertex: VertexState {
                    module: &shader,
                    entry_point: Some("vs_main"),
                    buffers: &[],
                    compilation_options: Default::default(),
                },
                fragment: Some(FragmentState {
                    module: &shader,
                    entry_point: Some(entry_point),
                    targets: &[Some(ColorTargetState {
                        format: surface_format,
                        blend: Some(BlendState::REPLACE),
                        write_mask: ColorWrites::ALL,
                    })],
                    compilation_options: Default::default(),
                }),
                primitive: PrimitiveState::default(),
                depth_stencil: None,
                multisample: MultisampleState::default(),
                multiview_mask: None,
                cache: None,
            })
        });

        let sampler = device.create_sampler(&SamplerDescriptor {
            label: Some("layer compositor sampler"),
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            ..Default::default()
        });

        Self {
            layer_pipeline,
            ui_pipeline,
            present_pipelines,
            bind_group_layout,
            sampler,
        }
    }
}

#[cfg(test)]
mod gpu_alpha_tests;
