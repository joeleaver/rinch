//! Rendering the canvas and the navigator into a surface's pixel buffer.

use crate::state::PaintState;

// ── Canvas rendering ─────────────────────────────────────────────────────────

pub(crate) fn render_canvas_view(s: &PaintState, output: &mut [u8], out_w: u32, out_h: u32) {
    let zoom = s.zoom;
    let pan_x = s.pan_x;
    let pan_y = s.pan_y;
    let cw = s.canvas_w;
    let ch = s.canvas_h;

    let left = pan_x - out_w as f32 / (2.0 * zoom);
    let top = pan_y - out_h as f32 / (2.0 * zoom);

    for sy in 0..out_h {
        for sx in 0..out_w {
            let cx = left + sx as f32 / zoom;
            let cy = top + sy as f32 / zoom;
            let out_idx = ((sy * out_w + sx) * 4) as usize;

            if cx >= 0.0 && cy >= 0.0 && (cx as u32) < cw && (cy as u32) < ch {
                let ci = ((cy as u32 * cw + cx as u32) * 4) as usize;
                output[out_idx] = s.canvas[ci];
                output[out_idx + 1] = s.canvas[ci + 1];
                output[out_idx + 2] = s.canvas[ci + 2];
                output[out_idx + 3] = 255;
            } else {
                let check = ((cx as i32 / 16) + (cy as i32 / 16)) & 1;
                let v = if check == 0 { 200u8 } else { 230u8 };
                output[out_idx] = v;
                output[out_idx + 1] = v;
                output[out_idx + 2] = v;
                output[out_idx + 3] = 255;
            }
        }
    }
}

pub(crate) fn render_navigator_view(
    s: &PaintState,
    output: &mut [u8],
    out_w: u32,
    out_h: u32,
    view_w: u32,
    view_h: u32,
) {
    let cw = s.canvas_w;
    let ch = s.canvas_h;
    let scale_x = cw as f32 / out_w as f32;
    let scale_y = ch as f32 / out_h as f32;

    for ny in 0..out_h {
        for nx in 0..out_w {
            let cx = (nx as f32 * scale_x) as u32;
            let cy = (ny as f32 * scale_y) as u32;
            let ci = ((cy.min(ch - 1) * cw + cx.min(cw - 1)) * 4) as usize;
            let ni = ((ny * out_w + nx) * 4) as usize;
            output[ni] = s.canvas[ci];
            output[ni + 1] = s.canvas[ci + 1];
            output[ni + 2] = s.canvas[ci + 2];
            output[ni + 3] = 255;
        }
    }

    // Viewport rectangle
    let zoom = s.zoom;
    let pan_x = s.pan_x;
    let pan_y = s.pan_y;

    let vp_left = ((pan_x - view_w as f32 / (2.0 * zoom)) / cw as f32 * out_w as f32) as i32;
    let vp_top = ((pan_y - view_h as f32 / (2.0 * zoom)) / ch as f32 * out_h as f32) as i32;
    let vp_right = ((pan_x + view_w as f32 / (2.0 * zoom)) / cw as f32 * out_w as f32) as i32;
    let vp_bottom = ((pan_y + view_h as f32 / (2.0 * zoom)) / ch as f32 * out_h as f32) as i32;

    let red = [255u8, 60, 60, 255];
    for t in 0..2i32 {
        for x in vp_left..=vp_right {
            set_pixel_safe(output, x, vp_top + t, out_w, out_h, red);
            set_pixel_safe(output, x, vp_bottom - t, out_w, out_h, red);
        }
        for y in vp_top..=vp_bottom {
            set_pixel_safe(output, vp_left + t, y, out_w, out_h, red);
            set_pixel_safe(output, vp_right - t, y, out_w, out_h, red);
        }
    }
}

fn set_pixel_safe(output: &mut [u8], x: i32, y: i32, w: u32, h: u32, color: [u8; 4]) {
    if x >= 0 && y >= 0 && (x as u32) < w && (y as u32) < h {
        let idx = ((y as u32 * w + x as u32) * 4) as usize;
        output[idx] = color[0];
        output[idx + 1] = color[1];
        output[idx + 2] = color[2];
        output[idx + 3] = color[3];
    }
}
