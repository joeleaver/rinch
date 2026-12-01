//! Decoded tray icon images.

use super::{TrayError, TrayResult};
use std::sync::Arc;

/// A decoded tray icon image, for [`TrayIcon::set_icon`](super::TrayIcon::set_icon).
///
/// Decode each image once and keep it: an app that swaps its icon several
/// times a second (a recording indicator, a progress glyph) then pays no PNG
/// decode per swap. Cloning is cheap (the pixels are shared).
#[derive(Clone, Debug)]
pub struct TrayIconImage {
    pub(super) rgba: Arc<[u8]>,
    pub(super) width: u32,
    pub(super) height: u32,
}

impl TrayIconImage {
    /// An image from straight (non-premultiplied) RGBA pixels, row by row.
    ///
    /// Fails when `rgba` is not `width * height * 4` bytes.
    pub fn from_rgba(rgba: Vec<u8>, width: u32, height: u32) -> TrayResult<Self> {
        let want = (width as usize)
            .checked_mul(height as usize)
            .and_then(|n| n.checked_mul(4));
        if want != Some(rgba.len()) || width == 0 || height == 0 {
            return Err(TrayError::IconLoadFailed(format!(
                "{} bytes of RGBA is not a {width}x{height} image",
                rgba.len()
            )));
        }
        Ok(Self {
            rgba: rgba.into(),
            width,
            height,
        })
    }

    /// An image decoded from PNG bytes (e.g. from `include_bytes!`).
    pub fn from_png(png_data: &[u8]) -> TrayResult<Self> {
        let (rgba, width, height) = crate::shell::rinch_runtime::decode_png_to_rgba(png_data)
            .map_err(|e| TrayError::IconLoadFailed(e.to_string()))?;
        Self::from_rgba(rgba, width, height)
    }

    /// An image decoded from a PNG file.
    pub fn from_path(path: impl AsRef<std::path::Path>) -> TrayResult<Self> {
        let data =
            std::fs::read(path.as_ref()).map_err(|e| TrayError::IconLoadFailed(e.to_string()))?;
        Self::from_png(&data)
    }

    /// Width in pixels.
    pub fn width(&self) -> u32 {
        self.width
    }

    /// Height in pixels.
    pub fn height(&self) -> u32 {
        self.height
    }

    /// The pixels in the network-order ARGB32 a StatusNotifierItem carries.
    #[cfg(target_os = "linux")]
    pub(super) fn to_ksni(&self) -> Vec<ksni::Icon> {
        let mut argb = Vec::with_capacity(self.rgba.len());
        for pixel in self.rgba.as_chunks::<4>().0 {
            argb.push(pixel[3]); // A
            argb.push(pixel[0]); // R
            argb.push(pixel[1]); // G
            argb.push(pixel[2]); // B
        }
        vec![ksni::Icon {
            width: self.width as i32,
            height: self.height as i32,
            data: argb,
        }]
    }

    #[cfg(not(target_os = "linux"))]
    pub(super) fn to_tray_icon(&self) -> TrayResult<tray_icon::Icon> {
        tray_icon::Icon::from_rgba(self.rgba.to_vec(), self.width, self.height)
            .map_err(|e| TrayError::IconLoadFailed(e.to_string()))
    }
}
