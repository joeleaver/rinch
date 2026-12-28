//! What is copied into the ring's textures.

use super::test_target::picture;
use super::{Painted, UiRing};
use crate::render_surface::free_answers_3894_tests::noop_gpu;
use crate::shell::desktop::GpuHandle;

const SIZE: (u32, u32) = (10, 10);
const ALL: u64 = 100;

fn copy(ring: &mut UiRing, gpu: &GpuHandle, of: &wgpu::Texture) -> (super::ui_ring::UiSlot, u64) {
    let mut encoder = gpu.device.create_command_encoder(&Default::default());
    let copied = ring.copy(&gpu.device, &mut encoder, of);
    let _ = encoder.finish();
    copied
}

/// A texture gets the rectangles painted since it was last written, those of
/// the frames that went to the others included.
#[test]
fn a_texture_gets_what_it_lacks() {
    let gpu = noop_gpu();
    let picture = picture(&gpu, SIZE);
    let mut ring = UiRing::default();
    let one = |x| Painted::Rects(vec![(x, 0, 2, 3)]);
    ring.note_painted(&Painted::All);
    let (a, pixels) = copy(&mut ring, &gpu, &picture);
    assert_eq!(pixels, ALL);
    ring.note_painted(&one(0));
    let (b, pixels) = copy(&mut ring, &gpu, &picture);
    assert_eq!(pixels, ALL, "a new texture");
    assert!(a.texture() != b.texture());
    let first = a.texture().clone();
    drop(a);
    ring.note_painted(&one(4));
    let (a, pixels) = copy(&mut ring, &gpu, &picture);
    assert!(*a.texture() == first, "the one no frame has");
    assert_eq!(pixels, 12, "both paints it missed");
    drop(a);
    ring.note_painted(&Painted::Rects(vec![]));
    let (_a, pixels) = copy(&mut ring, &gpu, &picture);
    assert_eq!(pixels, 0, "nothing painted");
    // Damage reaches past the edge, or lies outside.
    drop(b);
    ring.note_painted(&Painted::Rects(vec![(8, 9, 5, 5), (10, 0, 4, 4)]));
    let (_b, pixels) = copy(&mut ring, &gpu, &picture);
    assert_eq!(pixels, 6 + 2, "the second paint, and what is inside");
}

/// It never waits for a texture, and never writes one a frame has.
#[test]
fn a_texture_a_frame_has_is_not_written() {
    let gpu = noop_gpu();
    let picture = picture(&gpu, SIZE);
    let mut ring = UiRing::default();
    let mut frames = Vec::new();
    for _ in 0..3 {
        assert!(ring.has_free());
        frames.push(copy(&mut ring, &gpu, &picture).0);
    }
    assert!(!ring.has_free());
    let (fourth, _) = copy(&mut ring, &gpu, &picture);
    assert!(frames.iter().all(|f| f.texture() != fourth.texture()));
}

#[test]
fn a_new_size_starts_over() {
    let gpu = noop_gpu();
    let mut ring = UiRing::default();
    let _ = copy(&mut ring, &gpu, &picture(&gpu, SIZE));
    let (slot, pixels) = copy(&mut ring, &gpu, &picture(&gpu, (5, 4)));
    assert_eq!(pixels, 20);
    assert_eq!(slot.texture().width(), 5);
}

/// More rectangles than are worth keeping: the whole picture.
#[test]
fn many_rectangles_become_the_whole() {
    let gpu = noop_gpu();
    let picture = picture(&gpu, SIZE);
    let mut ring = UiRing::default();
    let _ = copy(&mut ring, &gpu, &picture);
    for _ in 0..33 {
        ring.note_painted(&Painted::Rects(vec![(0, 0, 1, 1)]));
    }
    assert_eq!(copy(&mut ring, &gpu, &picture).1, ALL);
}
