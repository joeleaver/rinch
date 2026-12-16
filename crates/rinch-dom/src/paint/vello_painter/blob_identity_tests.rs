//! Vello keys its image atlas on the blob's id, and Vello 0.9+ keeps an
//! image resident across renders: an image must reach it as the same
//! blob on every paint, or each repaint is a new image (#1955).
use super::*;
use crate::image_cache::DecodedImage;
use crate::paint::painter::{PaintImage, Painter};
use std::sync::Arc;
use vello::low_level::vello_encoding::Patch;

fn image_ids(p: &VelloPainter) -> Vec<u64> {
    p.scene()
        .encoding()
        .resources
        .patches
        .iter()
        .filter_map(|patch| match patch {
            Patch::Image { image, .. } => Some(image.data.id()),
            _ => None,
        })
        .collect()
}

fn paint(image: PaintImage<'_>) -> Vec<u64> {
    let mut p = VelloPainter::new();
    p.draw_image(&image, Affine::IDENTITY);
    image_ids(&p)
}

fn pixels() -> Vec<u8> {
    vec![255; 2 * 2 * 4]
}

/// A decoded image (an `<img>`, a background image) is one blob for
/// good, painter after painter.
#[test]
fn a_decoded_image_is_the_same_blob_on_every_paint() {
    let decoded = DecodedImage::new(pixels(), 2, 2);
    let image = || PaintImage {
        data: &decoded.data,
        width: 2,
        height: 2,
        decoded: Some(&decoded),
        frame: None,
        opaque: true,
        sampling: Default::default(),
    };
    let (first, second) = (paint(image()), paint(image()));
    assert_eq!(first.len(), 1);
    assert_eq!(first, second);
}

/// A live frame is one blob while its buffer is the same one, shared
/// rather than copied; a new frame (a new buffer) is a new blob.
#[test]
fn a_live_frame_is_one_blob_per_buffer() {
    let frame = Arc::new(pixels());
    let image = |f: &Arc<Vec<u8>>| {
        let mut p = VelloPainter::new();
        p.draw_image(
            &PaintImage {
                data: f,
                width: 2,
                height: 2,
                decoded: None,
                frame: Some(f),
                opaque: true,
                sampling: Default::default(),
            },
            Affine::IDENTITY,
        );
        p
    };
    let kept = image(&frame);
    let again = image(&frame);
    assert_eq!(image_ids(&kept), image_ids(&again));
    let shared = kept
        .scene()
        .encoding()
        .resources
        .patches
        .iter()
        .any(|patch| {
            matches!(patch, Patch::Image { image, .. }
            if std::ptr::eq(image.data.data().as_ptr(), frame.as_ptr()))
        });
    assert!(shared, "the frame's buffer is shared, not copied");
    let next = Arc::new(pixels());
    assert_ne!(image_ids(&image(&next)), image_ids(&kept));
}

/// Pixels made for one draw (a shadow mask) carry no identity.
#[test]
fn pixels_made_per_draw_get_a_blob_each() {
    let data = pixels();
    let image = || PaintImage {
        data: &data,
        width: 2,
        height: 2,
        decoded: None,
        frame: None,
        opaque: true,
        sampling: Default::default(),
    };
    assert_ne!(paint(image()), paint(image()));
}
