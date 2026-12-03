//! One `peniko::Blob` per live frame buffer, so Vello keeps one atlas image
//! for a frame repainted unchanged (#1955).
//!
//! Vello keys its image atlas on the blob's id, and keeps no image itself
//! (the fork's atlas holds an id and a place, not the pixels: see
//! `docs/internals/app-and-windows.md`, "Vello Fork"). So the id has to
//! outlive the paint that drew the frame without anything holding the
//! pixels for it. A blob made over the frame's `Arc` *is* that `Arc` (the
//! `Arc<Vec<u8>>` coerces to the blob's `Arc<dyn AsRef<[u8]>>`, one
//! allocation), so the weak blob kept here upgrades, with the same id, for
//! exactly as long as anything holds the buffer: the surface's own
//! `SurfaceBuffer` between paints. When the last holder lets go the buffer is
//! freed and the entry is dead.

use peniko::Blob;
use std::cell::RefCell;
use std::collections::HashMap;
use std::sync::Arc;

/// How many entries the map may hold before dead ones are swept out.
const SWEEP_AT: usize = 64;

thread_local! {
    /// Each live frame buffer's blob, by buffer address, held weakly. The weak
    /// reference keeps the `Arc`'s allocation, so the address cannot be reused
    /// while the entry is here, and it makes `Arc::get_mut` fail, so the
    /// surface writes a new frame into a new buffer (a new blob) rather than
    /// into one whose id the atlas already has. A dead entry is skipped and
    /// swept.
    static FRAME_BLOBS: RefCell<HashMap<usize, peniko::WeakBlob<u8>>> =
        RefCell::new(HashMap::new());
}

/// The blob for a live frame buffer: the same one for as long as anything
/// holds the buffer, so a frame repainted unchanged keeps one Vello image and
/// is not uploaded again; a new frame (a new buffer) is a new image. Shares
/// the buffer, copies nothing, and keeps nothing alive.
pub(crate) fn frame_blob(frame: &Arc<Vec<u8>>) -> Blob<u8> {
    let key = Arc::as_ptr(frame) as usize;
    FRAME_BLOBS.with(|cache| {
        let mut cache = cache.borrow_mut();
        if let Some(blob) = cache.get(&key).and_then(|weak| weak.upgrade())
            && std::ptr::eq(blob.data().as_ptr(), frame.as_ptr())
            && blob.len() == frame.len()
        {
            return blob;
        }
        if cache.len() >= SWEEP_AT {
            cache.retain(|_, weak| weak.upgrade().is_some());
        }
        let blob = Blob::new(frame.clone());
        cache.insert(key, blob.downgrade());
        blob
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The id outlives every blob, scene and atlas: only the buffer is held
    /// between the two paints, as the surface holds it, and the frame is the
    /// same image. Vello's atlas keeps no blob, so this is what spares an
    /// unchanged frame an upload on every paint.
    #[test]
    fn a_frame_keeps_its_id_while_only_its_buffer_is_held() {
        let frame = Arc::new(vec![9_u8; 16]);
        let first = frame_blob(&frame).id();
        assert_eq!(Arc::strong_count(&frame), 1, "a blob outlived the paint");
        assert_eq!(frame_blob(&frame).id(), first);
        assert_eq!(Arc::strong_count(&frame), 1);
    }

    /// Nothing here keeps a frame's pixels: once its holders let go, the
    /// buffer is freed, and a buffer at the same address is a new image.
    #[test]
    fn a_dropped_frame_is_freed_and_forgotten() {
        let frame = Arc::new(vec![1_u8; 16]);
        let weak = Arc::downgrade(&frame);
        let first = frame_blob(&frame).id();
        drop(frame);
        assert!(weak.upgrade().is_none(), "the map kept the pixels");
        let next = Arc::new(vec![1_u8; 16]);
        assert_ne!(frame_blob(&next).id(), first);
    }

    /// A buffer some blob's weak reference names cannot be written in place:
    /// the producer must take a new buffer, which is a new image.
    #[test]
    fn a_frame_with_an_id_is_not_written_in_place() {
        let mut frame = Arc::new(vec![2_u8; 16]);
        let _ = frame_blob(&frame);
        assert!(Arc::get_mut(&mut frame).is_none());
    }
}
