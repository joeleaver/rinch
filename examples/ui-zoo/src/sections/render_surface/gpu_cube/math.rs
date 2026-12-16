//! The column-major 4×4 matrix math the cube's transforms need.

// Column-major 4×4 matrix
pub(super) type Mat4 = [f32; 16];

pub(super) fn identity() -> Mat4 {
    [
        1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0,
    ]
}

pub(super) fn perspective(fovy: f32, aspect: f32, near: f32, far: f32) -> Mat4 {
    let f = 1.0 / (fovy * 0.5).tan();
    let nf = 1.0 / (near - far);
    [
        f / aspect,
        0.0,
        0.0,
        0.0,
        0.0,
        f,
        0.0,
        0.0,
        0.0,
        0.0,
        (far + near) * nf,
        -1.0,
        0.0,
        0.0,
        2.0 * far * near * nf,
        0.0,
    ]
}

pub(super) fn translate(m: &Mat4, x: f32, y: f32, z: f32) -> Mat4 {
    let mut out = *m;
    out[12] = m[0] * x + m[4] * y + m[8] * z + m[12];
    out[13] = m[1] * x + m[5] * y + m[9] * z + m[13];
    out[14] = m[2] * x + m[6] * y + m[10] * z + m[14];
    out[15] = m[3] * x + m[7] * y + m[11] * z + m[15];
    out
}

pub(super) fn mat4_rotate_x(m: &Mat4, angle: f32) -> Mat4 {
    let (s, c) = angle.sin_cos();
    let mut out = *m;
    out[4] = m[4] * c + m[8] * s;
    out[5] = m[5] * c + m[9] * s;
    out[6] = m[6] * c + m[10] * s;
    out[7] = m[7] * c + m[11] * s;
    out[8] = m[8] * c - m[4] * s;
    out[9] = m[9] * c - m[5] * s;
    out[10] = m[10] * c - m[6] * s;
    out[11] = m[11] * c - m[7] * s;
    out
}

pub(super) fn mat4_rotate_y(m: &Mat4, angle: f32) -> Mat4 {
    let (s, c) = angle.sin_cos();
    let mut out = *m;
    out[0] = m[0] * c - m[8] * s;
    out[1] = m[1] * c - m[9] * s;
    out[2] = m[2] * c - m[10] * s;
    out[3] = m[3] * c - m[11] * s;
    out[8] = m[0] * s + m[8] * c;
    out[9] = m[1] * s + m[9] * c;
    out[10] = m[2] * s + m[10] * c;
    out[11] = m[3] * s + m[11] * c;
    out
}

pub(super) fn multiply(a: &Mat4, b: &Mat4) -> Mat4 {
    let mut out = [0.0f32; 16];
    for col in 0..4 {
        for row in 0..4 {
            let mut sum = 0.0;
            for k in 0..4 {
                sum += a[k * 4 + row] * b[col * 4 + k];
            }
            out[col * 4 + row] = sum;
        }
    }
    out
}
