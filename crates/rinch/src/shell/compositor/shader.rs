//! The compositor's WGSL shader and its uniforms.

/// WGSL shader with these fragment entry points:
/// - `fs_layer`: blits a layer into a viewport rect, discards outside
/// - `fs_ui`: alpha-blends the Vello UI on top. Vello (0.7 to 0.11) stores straight
///   (not premultiplied) alpha (`fine.wgsl` divides by alpha at the final
///   store), so the colour is premultiplied here and blended `One,
///   OneMinusSrcAlpha`: the target then holds premultiplied pixels.
/// - `fs_present_*`: one full-surface `REPLACE` pass converting the
///   alpha encoding on the way to the window surface ([`PresentAlpha`](super::PresentAlpha)).
pub(super) const LAYER_BLIT_SHADER: &str = r#"
struct VertexOutput {
    @builtin(position) position: vec4<f32>,
    @location(0) uv: vec2<f32>,
};

@vertex
fn vs_main(@builtin(vertex_index) idx: u32) -> VertexOutput {
    var out: VertexOutput;
    let x = f32(i32(idx & 1u)) * 4.0 - 1.0;
    let y = f32(i32(idx >> 1u)) * 4.0 - 1.0;
    out.position = vec4<f32>(x, -y, 0.0, 1.0);
    out.uv = vec2<f32>(x * 0.5 + 0.5, y * 0.5 + 0.5);
    return out;
}

struct Uniforms {
    layer_rect: vec4<f32>,
    surface_size: vec2<f32>,
    _pad: vec2<f32>,
    // Border radii in pixels: (top-left, top-right, bottom-right, bottom-left)
    border_radius: vec4<f32>,
    // Clip rect in UV coords: (x, y, w, h). When w > 0, pixels outside are discarded.
    clip_rect: vec4<f32>,
};

@group(0) @binding(0) var layer_tex: texture_2d<f32>;
@group(0) @binding(1) var ui_tex: texture_2d<f32>;
@group(0) @binding(2) var tex_sampler: sampler;
@group(0) @binding(3) var<uniform> uniforms: Uniforms;

// SDF for a rounded rectangle centered at origin with half-size `b` and
// per-corner radii `r` = (tl, tr, br, bl).
fn sd_rounded_rect(p: vec2<f32>, b: vec2<f32>, r: vec4<f32>) -> f32 {
    // Select radius based on quadrant
    var rx: vec2<f32>;
    if p.x > 0.0 {
        rx = vec2<f32>(r.y, r.z); // right side: tr, br
    } else {
        rx = vec2<f32>(r.x, r.w); // left side: tl, bl
    }
    var radius: f32;
    if p.y > 0.0 {
        radius = rx.y; // bottom
    } else {
        radius = rx.x; // top
    }
    let q = abs(p) - b + vec2<f32>(radius, radius);
    return min(max(q.x, q.y), 0.0) + length(max(q, vec2<f32>(0.0, 0.0))) - radius;
}

// Blit layer into viewport rect, discard pixels outside.
// Multiple layers can be composited by running this pass
// multiple times with different viewport rects.
@fragment
fn fs_layer(in: VertexOutput) -> @location(0) vec4<f32> {
    let uv = in.uv;
    let vr = uniforms.layer_rect;

    // Clip to overflow ancestor bounds when set (clip_rect.z > 0 means active)
    let cr = uniforms.clip_rect;
    if cr.z > 0.0 {
        if uv.x < cr.x || uv.x > cr.x + cr.z || uv.y < cr.y || uv.y > cr.y + cr.w {
            discard;
        }
    }

    // Only write inside the layer viewport rect
    if uv.x >= vr.x && uv.x <= vr.x + vr.z && uv.y >= vr.y && uv.y <= vr.y + vr.w {
        // Rounded corner clipping
        let r = uniforms.border_radius;
        if r.x > 0.0 || r.y > 0.0 || r.z > 0.0 || r.w > 0.0 {
            // Convert UV to pixel coordinates relative to viewport center
            let pixel = uv * uniforms.surface_size;
            let center = vec2<f32>(
                (vr.x + vr.z * 0.5) * uniforms.surface_size.x,
                (vr.y + vr.w * 0.5) * uniforms.surface_size.y,
            );
            let half_size = vec2<f32>(
                vr.z * 0.5 * uniforms.surface_size.x,
                vr.w * 0.5 * uniforms.surface_size.y,
            );
            let d = sd_rounded_rect(pixel - center, half_size, r);
            if d > 0.0 {
                discard;
            }
        }

        let layer_uv = vec2<f32>(
            (uv.x - vr.x) / vr.z,
            (uv.y - vr.y) / vr.w,
        );
        let layer_color = textureSample(layer_tex, tex_sampler, layer_uv);
        return layer_color;
    }
    discard;
}

// Alpha-blend UI on top of composited layers. Vello stores straight
// alpha: premultiply, then blend One / OneMinusSrcAlpha.
@fragment
fn fs_ui(in: VertexOutput) -> @location(0) vec4<f32> {
    let ui = textureSample(ui_tex, tex_sampler, in.uv);
    return vec4<f32>(ui.rgb * ui.a, ui.a);
}

// Present passes (REPLACE, full surface): the source as it is, ...
@fragment
fn fs_present_straight(in: VertexOutput) -> @location(0) vec4<f32> {
    return textureSample(ui_tex, tex_sampler, in.uv);
}

// ... straight alpha premultiplied (Vello's output to a PreMultiplied surface), ...
@fragment
fn fs_present_premultiply(in: VertexOutput) -> @location(0) vec4<f32> {
    let c = textureSample(ui_tex, tex_sampler, in.uv);
    return vec4<f32>(c.rgb * c.a, c.a);
}

// ... or premultiplied alpha made straight (the composited layers to a
// PostMultiplied surface).
@fragment
fn fs_present_unpremultiply(in: VertexOutput) -> @location(0) vec4<f32> {
    let c = textureSample(ui_tex, tex_sampler, in.uv);
    if c.a <= 0.0 {
        return vec4<f32>(0.0, 0.0, 0.0, 0.0);
    }
    return vec4<f32>(min(c.rgb / c.a, vec3<f32>(1.0)), c.a);
}
"#;

/// Uniforms for the compositor shader.
#[repr(C)]
#[derive(Copy, Clone, bytemuck::Pod, bytemuck::Zeroable)]
pub(super) struct Uniforms {
    pub(super) layer_rect: [f32; 4],
    pub(super) surface_size: [f32; 2],
    pub(super) _pad: [f32; 2],
    /// Border radii in physical pixels: [top-left, top-right, bottom-right, bottom-left].
    pub(super) border_radius: [f32; 4],
    /// Clip rect in UV coords: [x, y, w, h]. w > 0 means active.
    pub(super) clip_rect: [f32; 4],
}
