//! A small least-recently-used map, for the per-face caches (#3466).
//!
//! The per-face caches used to clear themselves whole once full, so a page
//! that used one more size of a face than they held rebuilt every entry in
//! turn, round after round. This keeps the entries in use and drops the one
//! used longest ago. The caches hold tens of entries, and each miss costs a
//! read of the face's tables (or a hinted outline), so finding the oldest by
//! a scan on the rare eviction costs nothing next to the miss that causes it.

use std::collections::HashMap;
use std::hash::Hash;

/// At most `capacity` entries; inserting past that drops the least recently
/// used one (read or written).
#[derive(Debug)]
pub(super) struct Lru<K, V> {
    entries: HashMap<K, (V, u64)>,
    /// Bumped on every use; an entry's stamp is the use it last had.
    clock: u64,
    capacity: usize,
}

impl<K: Eq + Hash + Clone, V: Clone> Lru<K, V> {
    pub(super) fn new(capacity: usize) -> Self {
        Self {
            entries: HashMap::new(),
            clock: 0,
            capacity: capacity.max(1),
        }
    }

    fn tick(&mut self) -> u64 {
        self.clock += 1;
        self.clock
    }

    /// `key`'s value, marking it used.
    pub(super) fn get(&mut self, key: &K) -> Option<V> {
        let now = self.tick();
        let (value, used) = self.entries.get_mut(key)?;
        *used = now;
        Some(value.clone())
    }

    /// Keep `value` under `key`, dropping the least recently used entry if
    /// the map is full and `key` is new.
    pub(super) fn insert(&mut self, key: K, value: V) {
        let now = self.tick();
        if self.entries.len() >= self.capacity && !self.entries.contains_key(&key) {
            let oldest = self
                .entries
                .iter()
                .min_by_key(|(_, (_, used))| *used)
                .map(|(k, _)| k.clone());
            if let Some(oldest) = oldest {
                self.entries.remove(&oldest);
            }
        }
        self.entries.insert(key, (value, now));
    }

    #[cfg(test)]
    pub(super) fn len(&self) -> usize {
        self.entries.len()
    }

    #[cfg(test)]
    pub(super) fn contains(&self, key: &K) -> bool {
        self.entries.contains_key(key)
    }
}

#[cfg(test)]
mod tests {
    use super::Lru;

    #[test]
    fn a_full_map_drops_only_the_least_recently_used_entry() {
        let mut lru = Lru::new(3);
        lru.insert(1, "one");
        lru.insert(2, "two");
        lru.insert(3, "three");
        // A read is a use: 1 is now the newest, 2 the oldest.
        assert_eq!(lru.get(&1), Some("one"));
        lru.insert(4, "four");
        assert_eq!(lru.len(), 3, "one entry dropped, not all of them");
        assert!(!lru.contains(&2), "the least recently used entry went");
        for kept in [1, 3, 4] {
            assert!(lru.contains(&kept), "{kept} is kept");
        }
    }

    #[test]
    fn rewriting_a_key_in_a_full_map_drops_nothing() {
        let mut lru = Lru::new(2);
        lru.insert(1, 10);
        lru.insert(2, 20);
        lru.insert(1, 11);
        assert_eq!(lru.len(), 2);
        assert_eq!(lru.get(&1), Some(11));
        assert_eq!(lru.get(&2), Some(20));
    }

    /// A key used between every new one stays, where a map cleared whole
    /// once full dropped it with the rest.
    #[test]
    fn a_key_in_steady_use_survives_a_stream_of_new_ones() {
        let mut lru = Lru::new(4);
        lru.insert(0, ());
        for key in 1..100 {
            assert_eq!(lru.get(&0), Some(()), "key 0 kept past key {key}");
            lru.insert(key, ());
        }
    }
}
