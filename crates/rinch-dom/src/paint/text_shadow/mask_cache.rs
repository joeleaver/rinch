//! The blurred masks kept between paints.

/// The most bytes of blurred masks kept between paints.
#[cfg(feature = "software-renderer")]
const MASK_CACHE_BYTES: usize = 32 << 20;

/// Blurred shadow masks kept between paints, keyed by the hash of every call
/// that rasterised them ([`CallHasher`](super::call_hasher::CallHasher)) and the blur and size, least
/// recently used first out past [`MASK_CACHE_BYTES`]. `None` is a mask that
/// came out empty. A page of shadowed text is rasterised and blurred once, not
/// every frame — which matters most on the GPU path, where every frame paints
/// everything.
///
/// Each entry also carries the width, height and blur it was made for, and a
/// hit is served only when they match: a 64-bit hash collision then costs a
/// miss rather than a wrong mask of another size.
#[cfg(feature = "software-renderer")]
#[derive(Default)]
pub(super) struct MaskCache {
    entries: rustc_hash::FxHashMap<u64, MaskEntry>,
    bytes: usize,
    clock: u64,
}

/// `(width, height, sigma bits)` a mask was made for.
#[cfg(feature = "software-renderer")]
type MaskShape = (usize, usize, u64);

#[cfg(feature = "software-renderer")]
struct MaskEntry {
    shape: MaskShape,
    mask: Option<Vec<u8>>,
    used: u64,
}

#[cfg(feature = "software-renderer")]
impl MaskEntry {
    fn bytes(&self) -> usize {
        self.mask.as_ref().map_or(0, Vec::len) + 64
    }
}

#[cfg(feature = "software-renderer")]
impl MaskCache {
    pub(super) fn get(&mut self, key: u64, shape: MaskShape) -> Option<Option<&Vec<u8>>> {
        self.clock += 1;
        let clock = self.clock;
        let e = self.entries.get_mut(&key)?;
        if e.shape != shape {
            return None;
        }
        e.used = clock;
        Some(e.mask.as_ref())
    }

    pub(super) fn insert(&mut self, key: u64, shape: MaskShape, mask: Option<Vec<u8>>) {
        self.clock += 1;
        let entry = MaskEntry {
            shape,
            mask,
            used: self.clock,
        };
        let size = entry.bytes();
        if size > MASK_CACHE_BYTES {
            return;
        }
        if let Some(old) = self.entries.remove(&key) {
            self.bytes -= old.bytes();
        }
        while self.bytes + size > MASK_CACHE_BYTES {
            let Some((&oldest, _)) = self.entries.iter().min_by_key(|(_, e)| e.used) else {
                break;
            };
            if let Some(old) = self.entries.remove(&oldest) {
                self.bytes -= old.bytes();
            }
        }
        self.entries.insert(key, entry);
        self.bytes += size;
    }
}

#[cfg(all(test, feature = "software-renderer"))]
#[path = "mask_cache_tests.rs"]
mod cache_tests;
