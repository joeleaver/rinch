//! The painting state: the canvas pixels, brush settings, view transform and
//! undo history, and the brush strokes that draw into it.

// ── Constants ────────────────────────────────────────────────────────────────

pub(crate) const CANVAS_W: u32 = 2048;
pub(crate) const CANVAS_H: u32 = 2048;
pub(crate) const NAV_SIZE: u32 = 200;
const MAX_UNDO: usize = 20;

// ── Types ────────────────────────────────────────────────────────────────────

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum BrushType {
    Round,
    Square,
    Spray,
    Eraser,
}

pub(crate) struct PaintState {
    pub(crate) canvas: Vec<u8>,
    pub(crate) canvas_w: u32,
    pub(crate) canvas_h: u32,

    pub(crate) zoom: f32,
    pub(crate) pan_x: f32,
    pub(crate) pan_y: f32,

    pub(crate) brush: BrushType,
    pub(crate) brush_size: u32,
    pub(crate) color: [u8; 4],
    pub(crate) drawing: bool,
    pub(crate) last_draw_pos: Option<(f32, f32)>,

    pub(crate) panning: bool,
    pub(crate) pan_anchor_screen: Option<(f32, f32)>,
    pub(crate) pan_anchor_canvas: Option<(f32, f32)>,

    pub(crate) undo_stack: Vec<Vec<u8>>,
    pub(crate) redo_stack: Vec<Vec<u8>>,

    pub(crate) canvas_dirty: bool,
    pub(crate) nav_dirty: bool,
}

impl PaintState {
    pub(crate) fn new() -> Self {
        let size = (CANVAS_W * CANVAS_H * 4) as usize;
        let mut canvas = vec![255u8; size];
        for chunk in canvas.as_chunks_mut::<4>().0 {
            chunk[3] = 255;
        }
        Self {
            canvas,
            canvas_w: CANVAS_W,
            canvas_h: CANVAS_H,
            zoom: 1.0,
            pan_x: CANVAS_W as f32 / 2.0,
            pan_y: CANVAS_H as f32 / 2.0,
            brush: BrushType::Round,
            brush_size: 8,
            color: [0, 0, 0, 255],
            drawing: false,
            last_draw_pos: None,
            panning: false,
            pan_anchor_screen: None,
            pan_anchor_canvas: None,
            undo_stack: Vec::new(),
            redo_stack: Vec::new(),
            canvas_dirty: true,
            nav_dirty: true,
        }
    }

    pub(crate) fn push_undo(&mut self) {
        if self.undo_stack.len() >= MAX_UNDO {
            self.undo_stack.remove(0);
        }
        self.undo_stack.push(self.canvas.clone());
        self.redo_stack.clear();
    }

    pub(crate) fn undo(&mut self) {
        if let Some(prev) = self.undo_stack.pop() {
            self.redo_stack.push(self.canvas.clone());
            self.canvas = prev;
            self.canvas_dirty = true;
            self.nav_dirty = true;
        }
    }

    pub(crate) fn redo(&mut self) {
        if let Some(next) = self.redo_stack.pop() {
            self.undo_stack.push(self.canvas.clone());
            self.canvas = next;
            self.canvas_dirty = true;
            self.nav_dirty = true;
        }
    }

    pub(crate) fn clear(&mut self) {
        self.push_undo();
        for chunk in self.canvas.as_chunks_mut::<4>().0 {
            chunk[0] = 255;
            chunk[1] = 255;
            chunk[2] = 255;
            chunk[3] = 255;
        }
        self.canvas_dirty = true;
        self.nav_dirty = true;
    }

    pub(crate) fn screen_to_canvas(
        &self,
        sx: f32,
        sy: f32,
        view_w: f32,
        view_h: f32,
    ) -> (f32, f32) {
        let cx = (sx - view_w / 2.0) / self.zoom + self.pan_x;
        let cy = (sy - view_h / 2.0) / self.zoom + self.pan_y;
        (cx, cy)
    }

    fn set_pixel(&mut self, x: i32, y: i32, color: [u8; 4]) {
        if x >= 0 && y >= 0 && (x as u32) < self.canvas_w && (y as u32) < self.canvas_h {
            let idx = ((y as u32 * self.canvas_w + x as u32) * 4) as usize;
            self.canvas[idx] = color[0];
            self.canvas[idx + 1] = color[1];
            self.canvas[idx + 2] = color[2];
            self.canvas[idx + 3] = color[3];
        }
    }
}

// ── Drawing ──────────────────────────────────────────────────────────────────

pub(crate) fn draw_at(state: &mut PaintState, cx: f32, cy: f32) {
    let r = state.brush_size as i32;
    let color = if state.brush == BrushType::Eraser {
        [255, 255, 255, 255]
    } else {
        state.color
    };
    let ix = cx as i32;
    let iy = cy as i32;

    match state.brush {
        BrushType::Round | BrushType::Eraser => {
            for dy in -r..=r {
                for dx in -r..=r {
                    if dx * dx + dy * dy <= r * r {
                        state.set_pixel(ix + dx, iy + dy, color);
                    }
                }
            }
        }
        BrushType::Square => {
            for dy in -r..=r {
                for dx in -r..=r {
                    state.set_pixel(ix + dx, iy + dy, color);
                }
            }
        }
        BrushType::Spray => {
            let count = (r * r) as usize;
            for _ in 0..count {
                let angle = fastrand::f32() * std::f32::consts::TAU;
                let dist = fastrand::f32().sqrt() * r as f32;
                let dx = (angle.cos() * dist) as i32;
                let dy = (angle.sin() * dist) as i32;
                state.set_pixel(ix + dx, iy + dy, color);
            }
        }
    }
}

pub(crate) fn draw_stroke(state: &mut PaintState, from: (f32, f32), to: (f32, f32)) {
    let dx = to.0 - from.0;
    let dy = to.1 - from.1;
    let dist = (dx * dx + dy * dy).sqrt();
    let step = (state.brush_size as f32 / 3.0).max(1.0);
    let steps = (dist / step).ceil() as usize;

    for i in 0..=steps {
        let t = if steps == 0 {
            1.0
        } else {
            i as f32 / steps as f32
        };
        let x = from.0 + dx * t;
        let y = from.1 + dy * t;
        draw_at(state, x, y);
    }
}
