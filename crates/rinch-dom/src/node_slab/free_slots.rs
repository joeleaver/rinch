//! The vacant slots of a [`super::NodeSlab`], lowest first (#3231).
//!
//! A bit a slot, and a second level with a bit a word of the first that has
//! any slot free, so finding the lowest free slot reads one summary word per
//! 4096 slots and then one word: constant work for marking a slot free or
//! used, and a few words for the lowest. It replaced a `BTreeSet<u32>`, whose
//! insert per freed node cost 2.4% on `shell::branch_hide` (1000 rows freed).

/// The vacant slots below the slab's end. A slot at or past the end is not
/// in it: the slab drops vacant slots from its end ([`Self::truncate`]).
#[derive(Debug, Default)]
pub(super) struct FreeSlots {
    /// Bit `s % 64` of word `s / 64` is set when slot `s` is vacant.
    words: Vec<u64>,
    /// Bit `w % 64` of word `w / 64` is set when `words[w]` is not zero.
    summary: Vec<u64>,
    /// How many bits are set.
    count: usize,
}

impl FreeSlots {
    /// The lowest vacant slot.
    #[inline]
    pub(super) fn first(&self) -> Option<usize> {
        if self.count == 0 {
            return None;
        }
        let (si, &sw) = self
            .summary
            .iter()
            .enumerate()
            .find(|&(_, &w)| w != 0)
            .expect("count says a bit is set");
        let w = si * 64 + sw.trailing_zeros() as usize;
        Some(w * 64 + self.words[w].trailing_zeros() as usize)
    }

    /// Mark `slot` vacant.
    #[inline]
    pub(super) fn insert(&mut self, slot: usize) {
        let (w, bit) = (slot / 64, 1u64 << (slot % 64));
        if w >= self.words.len() {
            self.words.resize(w + 1, 0);
            self.summary.resize(w / 64 + 1, 0);
        }
        debug_assert_eq!(self.words[w] & bit, 0, "slot {slot} is already free");
        self.words[w] |= bit;
        self.summary[w / 64] |= 1 << (w % 64);
        self.count += 1;
    }

    /// Mark `slot`, which is vacant, used.
    #[inline]
    pub(super) fn remove(&mut self, slot: usize) {
        let (w, bit) = (slot / 64, 1u64 << (slot % 64));
        debug_assert_ne!(self.words[w] & bit, 0, "slot {slot} is not free");
        self.words[w] &= !bit;
        if self.words[w] == 0 {
            self.summary[w / 64] &= !(1 << (w % 64));
        }
        self.count -= 1;
    }

    /// Forget every slot at or past `end`, which the slab has just dropped
    /// (each of them vacant), and give back the capacity no longer needed.
    pub(super) fn truncate(&mut self, end: usize) {
        // Words wholly past `end` go; the word `end` falls in loses its bits
        // from `end` on. The words may already end before `end`'s word (no
        // slot that high was ever freed), and then nothing is past it.
        if end / 64 < self.words.len() {
            let keep = end.div_ceil(64);
            for w in keep..self.words.len() {
                self.count -= self.words[w].count_ones() as usize;
            }
            self.words.truncate(keep);
            if !end.is_multiple_of(64) {
                let last = &mut self.words[end / 64];
                let kept = *last & ((1u64 << (end % 64)) - 1);
                self.count -= (*last ^ kept).count_ones() as usize;
                *last = kept;
            }
        }
        // The summary follows the words that remain.
        let words = self.words.len();
        self.summary.truncate(words.div_ceil(64));
        if let Some(w) = words.checked_sub(1)
            && self.words[w] == 0
        {
            self.summary[w / 64] &= !(1 << (w % 64));
        }
        if let Some(last) = self.summary.last_mut()
            && !words.is_multiple_of(64)
        {
            *last &= (1u64 << (words % 64)) - 1;
        }
        super::shrink(&mut self.words);
        super::shrink(&mut self.summary);
    }

    /// The bytes it holds on the heap.
    pub(super) fn heap_bytes(&self) -> usize {
        (self.words.capacity() + self.summary.capacity()) * std::mem::size_of::<u64>()
    }
}

#[cfg(test)]
mod tests {
    use super::FreeSlots;

    /// The set the bitset holds, listed by walking it with `first`/`remove`
    /// on a copy, so every level is exercised.
    fn drain(f: &FreeSlots) -> Vec<usize> {
        let mut f = FreeSlots {
            words: f.words.clone(),
            summary: f.summary.clone(),
            count: f.count,
        };
        let mut out = vec![];
        while let Some(s) = f.first() {
            f.remove(s);
            out.push(s);
        }
        assert!(f.count == 0 && f.summary.iter().all(|&w| w == 0));
        out
    }

    #[test]
    fn lowest_first_across_words_and_summary_words() {
        let mut f = FreeSlots::default();
        assert_eq!(f.first(), None);
        // Past one summary word (4096 slots) and inside the first.
        for s in [9000, 70, 4097, 3, 64] {
            f.insert(s);
        }
        assert_eq!(f.count, 5);
        assert_eq!(drain(&f), vec![3, 64, 70, 4097, 9000]);
        f.remove(3);
        f.remove(64);
        assert_eq!(f.first(), Some(70));
        f.remove(70);
        assert_eq!(f.first(), Some(4097), "an emptied word leaves the summary");
    }

    #[test]
    fn truncate_forgets_the_dropped_slots_inside_and_across_words() {
        let mut f = FreeSlots::default();
        for s in [1, 63, 64, 100, 127, 128, 5000] {
            f.insert(s);
        }
        f.truncate(101);
        assert_eq!(drain(&f), vec![1, 63, 64, 100]);
        assert_eq!(f.count, 4);
        f.truncate(64);
        assert_eq!(drain(&f), vec![1, 63]);
        f.truncate(63);
        assert_eq!(drain(&f), vec![1]);
        f.insert(130);
        assert_eq!(drain(&f), vec![1, 130], "the words grow again after a cut");
        f.truncate(0);
        assert!(f.count == 0 && f.first().is_none());
    }

    /// The slab's end can lie past every slot ever freed: nothing is cut,
    /// and the slots below keep their bits.
    #[test]
    fn truncate_past_the_highest_freed_slot_keeps_everything() {
        let mut f = FreeSlots::default();
        f.truncate(500);
        assert_eq!(f.first(), None, "empty, end past it");
        f.insert(3);
        f.insert(40);
        f.truncate(200);
        assert_eq!(drain(&f), vec![3, 40]);
        f.truncate(64);
        assert_eq!(drain(&f), vec![3, 40], "end on the word's own boundary");
    }

    #[test]
    fn truncate_on_a_word_boundary_clears_the_summary_bit_of_an_emptied_word() {
        let mut f = FreeSlots::default();
        f.insert(10);
        f.insert(64 * 64 + 5); // second summary word
        f.truncate(64 * 64 + 3);
        assert_eq!(drain(&f), vec![10]);
        f.remove(10);
        assert_eq!(f.first(), None);
    }
}
