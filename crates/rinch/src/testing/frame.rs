//! The frame the main window last presented, as pixels, for visual tests
//! (#3200).
//!
//! The harness paints each frame with the software renderer, as
//! `ShellWindow::paint_software` does, and presents it to a surface that shows
//! nothing. [`TestApp::frame`] reads the presented frame back, without
//! painting again, so a test can check what was drawn: that a picture is
//! drawn and not a blank box, that a badge's text has ink against its
//! background, or a whole frame against a golden image.
//!
//! See [Frames](super#frames) for what is and is not deterministic.

use super::*;

/// A frame the window presented: `width` x `height` physical pixels, RGBA8,
/// rows top to bottom.
///
/// Alpha is premultiplied, as the software renderer paints it. An opaque
/// window's frame (every window that is not
/// [`transparent`](WindowProps::transparent)) has alpha 255 everywhere, so its
/// pixels are plain RGBA.
#[derive(Clone, PartialEq, Eq)]
pub struct Frame {
    width: u32,
    height: u32,
    pixels: Vec<u8>,
}

impl std::fmt::Debug for Frame {
    /// Its size only: a frame's pixels are hundreds of thousands of bytes.
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Frame")
            .field("width", &self.width)
            .field("height", &self.height)
            .finish_non_exhaustive()
    }
}

impl Frame {
    /// Its width in physical pixels.
    pub fn width(&self) -> u32 {
        self.width
    }

    /// Its height in physical pixels.
    pub fn height(&self) -> u32 {
        self.height
    }

    /// Its pixels: `width * height * 4` bytes, RGBA, rows top to bottom.
    pub fn pixels(&self) -> &[u8] {
        &self.pixels
    }

    /// Its pixels, owned.
    pub fn into_pixels(self) -> Vec<u8> {
        self.pixels
    }

    /// The pixel at (`x`, `y`), in physical pixels from the top-left.
    ///
    /// Panics outside the frame.
    pub fn pixel(&self, x: u32, y: u32) -> [u8; 4] {
        assert!(
            x < self.width && y < self.height,
            "pixel ({x}, {y}) is outside the {}x{} frame",
            self.width,
            self.height
        );
        let i = (y as usize * self.width as usize + x as usize) * 4;
        [
            self.pixels[i],
            self.pixels[i + 1],
            self.pixels[i + 2],
            self.pixels[i + 3],
        ]
    }

    /// The `width` x `height` pixels from (`x`, `y`), in physical pixels, as
    /// a frame of their own: the part inside this frame (`0` x `0` when none
    /// is).
    pub fn crop(&self, x: u32, y: u32, width: u32, height: u32) -> Frame {
        let x0 = x.min(self.width);
        let y0 = y.min(self.height);
        let x1 = x.saturating_add(width).min(self.width);
        let y1 = y.saturating_add(height).min(self.height);
        if x0 == x1 || y0 == y1 {
            return Frame {
                width: 0,
                height: 0,
                pixels: Vec::new(),
            };
        }
        let row = self.width as usize * 4;
        let mut pixels = Vec::with_capacity((x1 - x0) as usize * (y1 - y0) as usize * 4);
        for y in y0..y1 {
            let start = y as usize * row + x0 as usize * 4;
            pixels.extend_from_slice(&self.pixels[start..start + (x1 - x0) as usize * 4]);
        }
        Frame {
            width: x1 - x0,
            height: y1 - y0,
            pixels,
        }
    }
}

impl TestApp {
    /// The frame the window last presented, read back without painting:
    /// what is on screen after the last input or turn. `None` while the
    /// window is hidden (a hidden window presents nothing; a prepared one is
    /// painted but not presented) and before its first frame.
    ///
    /// Its size is the window's surface in physical pixels: the logical
    /// size times the [scale factor](Self::set_scale_factor), rounded.
    ///
    /// The main window only: the windows a component opens are laid out but
    /// not painted by the harness (see
    /// [Windows a component opens](super#windows-a-component-opens)), so they
    /// have no frame.
    pub fn frame(&self) -> Option<Frame> {
        if !self.visible || self.presentation.is_none() {
            return None;
        }
        let (pixels, width, height) = self.app.software_pixels()?;
        Some(Frame {
            width,
            height,
            pixels: pixels.to_vec(),
        })
    }

    /// The part of [`Self::frame`] that `target` is painted in: its
    /// [`bounds`](Self::bounds) in physical pixels, rounded outwards to whole
    /// pixels, and cut to the frame (empty when the box is outside it).
    /// `None` when there is no frame.
    pub fn frame_region(&self, target: impl Target) -> Option<Frame> {
        let bounds = self.bounds(target);
        let frame = self.frame()?;
        let (x0, y0, x1, y1) = device_box(bounds, self.scale);
        Some(frame.crop(x0, y0, x1.saturating_sub(x0), y1.saturating_sub(y0)))
    }
}

/// `bounds` (logical pixels) at `scale`, rounded outwards to whole device
/// pixels: `(x0, y0, x1, y1)`, the left and top clamped at `0`.
fn device_box(bounds: ElementBounds, scale: f64) -> (u32, u32, u32, u32) {
    let scale = scale as f32;
    let at = |v: f32, round: fn(f32) -> f32| round(v * scale).max(0.0) as u32;
    (
        at(bounds.x, f32::floor),
        at(bounds.y, f32::floor),
        at(bounds.x + bounds.width, f32::ceil),
        at(bounds.y + bounds.height, f32::ceil),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn frame(width: u32, height: u32) -> Frame {
        let pixels = (0..width * height)
            .flat_map(|i| [i as u8, (i >> 8) as u8, 7, 255])
            .collect();
        Frame {
            width,
            height,
            pixels,
        }
    }

    #[test]
    fn a_crop_is_the_pixels_inside_both_boxes() {
        let f = frame(10, 8);
        let c = f.crop(2, 3, 4, 2);
        assert_eq!((c.width(), c.height()), (4, 2));
        assert_eq!(c.pixel(0, 0), f.pixel(2, 3));
        assert_eq!(c.pixel(3, 1), f.pixel(5, 4));
        let past_the_edge = f.crop(8, 6, 10, 10);
        assert_eq!((past_the_edge.width(), past_the_edge.height()), (2, 2));
        assert_eq!(past_the_edge.pixel(1, 1), f.pixel(9, 7));
        let outside = f.crop(20, 20, 5, 5);
        assert_eq!((outside.width(), outside.height()), (0, 0));
        assert!(outside.pixels().is_empty());
        let beside = f.crop(20, 2, 5, 5);
        assert_eq!(
            (beside.width(), beside.height()),
            (0, 0),
            "inside rows only"
        );
    }

    #[test]
    #[should_panic(expected = "outside the 10x8 frame")]
    fn a_pixel_outside_the_frame_panics() {
        frame(10, 8).pixel(10, 0);
    }

    #[test]
    fn a_box_is_rounded_outwards_to_device_pixels() {
        let b = ElementBounds {
            x: 10.25,
            y: -3.0,
            width: 20.5,
            height: 10.0,
        };
        assert_eq!(device_box(b, 1.0), (10, 0, 31, 7));
        assert_eq!(device_box(b, 2.0), (20, 0, 62, 14));
    }
}
