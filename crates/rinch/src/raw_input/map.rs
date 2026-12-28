//! What is where in a window, for routing raw input: the published answer to
//! "which raw surface would a press here reach", as plain data.
//!
//! [`crate::app::hit_testing`]'s `surface_map` walks the document and lists
//! every box that takes the pointer, in paint order. The topmost shape that
//! holds a point decides, so whatever the interface has above a surface is a
//! hole in it, and a point maps to the surface exactly where the interface's
//! own hit test finds it.

use peniko::kurbo::{Affine, Point, Rect};

use super::route::Place;

/// A clip a shape is drawn under, and the next one out.
#[derive(Debug, Clone)]
pub(crate) struct Clip {
    /// Window to the clip's own space.
    pub(crate) to_local: Affine,
    pub(crate) rect: Rect,
    pub(crate) parent: Option<u32>,
}

/// A box, a line of text or a scrollbar that takes the pointer.
#[derive(Debug, Clone)]
pub(crate) struct Shape {
    /// Window to the shape's own space.
    pub(crate) to_local: Affine,
    pub(crate) rect: Rect,
    /// Its clip, an index into [`SurfaceMap::clips`].
    pub(crate) clip: Option<u32>,
    /// The raw surface it is, or is in.
    pub(crate) surface: Option<usize>,
}

#[derive(Debug, Clone, Default)]
pub(crate) struct SurfaceMap {
    /// Back to front.
    pub(crate) shapes: Vec<Shape>,
    pub(crate) clips: Vec<Clip>,
    /// Window to each raw surface's own space, from its top-left corner.
    pub(crate) surfaces: Vec<(usize, Affine)>,
}

/// Inclusive on every edge, as the hit test is.
fn holds(to_local: &Affine, rect: &Rect, at: Point) -> bool {
    let p = *to_local * at;
    p.x >= rect.x0 && p.x <= rect.x1 && p.y >= rect.y0 && p.y <= rect.y1
}

impl SurfaceMap {
    fn clipped_away(&self, shape: &Shape, at: Point) -> bool {
        let mut next = shape.clip;
        while let Some(clip) = next.and_then(|i| self.clips.get(i as usize)) {
            if !holds(&clip.to_local, &clip.rect, at) {
                return true;
            }
            next = clip.parent;
        }
        false
    }

    /// Drop what decides nothing: every shape below the first surface.
    pub(crate) fn trim(&mut self) {
        let first = self
            .shapes
            .iter()
            .position(|s| s.surface.is_some())
            .unwrap_or(self.shapes.len());
        self.shapes.drain(..first);
    }
}

impl Place for SurfaceMap {
    fn surface_at(&self, at: (f32, f32)) -> Option<usize> {
        let at = Point::new(at.0 as f64, at.1 as f64);
        self.shapes
            .iter()
            .rev()
            .find(|s| holds(&s.to_local, &s.rect, at) && !self.clipped_away(s, at))?
            .surface
    }

    fn local(&self, surface: usize, at: (f32, f32)) -> Option<(f32, f32)> {
        let (_, to_local) = self.surfaces.iter().find(|(id, _)| *id == surface)?;
        let p = *to_local * Point::new(at.0 as f64, at.1 as f64);
        Some((p.x as f32, p.y as f32))
    }
}
