//! The mask cache's bound and eviction order.

use super::{MASK_CACHE_BYTES, MaskCache};

/// The cache holds at most [`MASK_CACHE_BYTES`], and what leaves first
/// is what was used longest ago — a hit renews an entry.
///
/// Kills: no eviction; evicting the newest; a hit that does not renew.
#[test]
fn it_is_bounded_and_evicts_the_least_recently_used() {
    let mut c = MaskCache::default();
    let mb = 1 << 20;
    for k in 0..40u64 {
        c.insert(k, (mb, 1, 0), Some(vec![0; mb]));
        assert!(c.bytes <= MASK_CACHE_BYTES, "{} bytes after {k}", c.bytes);
        // Keep key 0 in use throughout.
        assert!(
            c.get(0, (mb, 1, 0)).is_some(),
            "the entry in use left at {k}"
        );
    }
    assert!(
        c.get(1, (mb, 1, 0)).is_none(),
        "the oldest unused entry is gone"
    );
    assert!(c.get(39, (mb, 1, 0)).is_some(), "the newest is kept");
    assert!(c.bytes <= MASK_CACHE_BYTES);
}

/// A hit is served only for the size and blur the mask was made for.
#[test]
fn a_hit_needs_the_same_shape() {
    let mut c = MaskCache::default();
    c.insert(7, (4, 4, 1), Some(vec![1; 16]));
    assert!(c.get(7, (4, 4, 1)).is_some());
    assert!(c.get(7, (4, 5, 1)).is_none());
    assert!(c.get(7, (4, 4, 2)).is_none());
}
