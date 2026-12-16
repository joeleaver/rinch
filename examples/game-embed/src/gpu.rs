//! GPU side of the cube: vertex and uniform types, the cube's geometry and the
//! two WGSL shaders (the cube, and the blit that composites the UI over it).

use bytemuck::{Pod, Zeroable};

// ── GPU types ───────────────────────────────────────────────────────────────

#[repr(C)]
#[derive(Copy, Clone, Pod, Zeroable)]
pub(crate) struct Vertex {
    pos: [f32; 3],
    color: [f32; 3],
}

#[repr(C)]
#[derive(Copy, Clone, Pod, Zeroable)]
pub(crate) struct Uniforms {
    pub(crate) mvp: [[f32; 4]; 4],
    pub(crate) tint: [f32; 4],
}

// ── Cube geometry ───────────────────────────────────────────────────────────

pub(crate) fn cube_vertices() -> Vec<Vertex> {
    let p: [[f32; 3]; 8] = [
        [-0.5, -0.5, -0.5],
        [0.5, -0.5, -0.5],
        [0.5, 0.5, -0.5],
        [-0.5, 0.5, -0.5],
        [-0.5, -0.5, 0.5],
        [0.5, -0.5, 0.5],
        [0.5, 0.5, 0.5],
        [-0.5, 0.5, 0.5],
    ];
    let colors: [[f32; 3]; 6] = [
        [1.0, 0.4, 0.4], // front  — red
        [0.4, 0.8, 1.0], // back   — cyan
        [0.4, 1.0, 0.5], // top    — green
        [1.0, 0.8, 0.3], // bottom — yellow
        [0.8, 0.5, 1.0], // right  — purple
        [1.0, 0.6, 0.3], // left   — orange
    ];
    // face index → 6 vertex indices (two triangles)
    let faces: [[usize; 6]; 6] = [
        [4, 5, 6, 4, 6, 7], // front
        [1, 0, 3, 1, 3, 2], // back
        [3, 7, 6, 3, 6, 2], // top
        [0, 1, 5, 0, 5, 4], // bottom
        [5, 1, 2, 5, 2, 6], // right
        [0, 4, 7, 0, 7, 3], // left
    ];
    let mut verts = Vec::with_capacity(36);
    for (fi, indices) in faces.iter().enumerate() {
        for &i in indices {
            verts.push(Vertex {
                pos: p[i],
                color: colors[fi],
            });
        }
    }
    verts
}

// ── Shaders ─────────────────────────────────────────────────────────────────

pub(crate) const CUBE_WGSL: &str = "
struct Uniforms { mvp: mat4x4<f32>, tint: vec4<f32> }
@group(0) @binding(0) var<uniform> u: Uniforms;

struct VsOut { @builtin(position) pos: vec4<f32>, @location(0) color: vec3<f32> }

@vertex fn vs(@location(0) pos: vec3<f32>, @location(1) color: vec3<f32>) -> VsOut {
    var o: VsOut;
    o.pos = u.mvp * vec4(pos, 1.0);
    o.color = color * u.tint.rgb;
    return o;
}
@fragment fn fs(in: VsOut) -> @location(0) vec4<f32> {
    return vec4(in.color, 1.0);
}
";

pub(crate) const BLIT_WGSL: &str = "
@group(0) @binding(0) var t: texture_2d<f32>;
@group(0) @binding(1) var s: sampler;

struct VsOut { @builtin(position) pos: vec4<f32>, @location(0) uv: vec2<f32> }

@vertex fn vs(@builtin(vertex_index) i: u32) -> VsOut {
    // Fullscreen triangle from vertex index
    let x = f32(i32(i) / 2) * 4.0 - 1.0;
    let y = f32(i32(i) % 2) * 4.0 - 1.0;
    var o: VsOut;
    o.pos = vec4(x, y, 0.0, 1.0);
    o.uv = vec2((x + 1.0) / 2.0, 1.0 - (y + 1.0) / 2.0);
    return o;
}
@fragment fn fs(in: VsOut) -> @location(0) vec4<f32> {
    return textureSample(t, s, in.uv);
}
";
