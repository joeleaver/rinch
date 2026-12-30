//! [`ChildList`], what a node and a layout box keep their children in, and
//! [`LastRemoved`], where the last child was taken out of one (#3045).

/// A list of children: a contiguous slice (it derefs to one), as a `Vec` is
/// and in as many bytes, that may also start past the front of its buffer.
/// So a child leaves either end of the list without moving the others, where
/// a `Vec` moves every later one: removing N rows from the front moved N²/2
/// ids, half the time of removing 16,000.
///
/// A child taken out of the middle moves the shorter side by one. That part
/// stays proportional to the list: every reader takes the children as one
/// slice, so a hole cannot be left in it, and a list that drops many rows
/// scattered over it, one call at a time, moves eight bytes for each row
/// kept on the shorter side of each one dropped.
pub struct ChildList<T = super::RawNodeId> {
    /// The children at `start..end`; what else it holds is stale.
    buf: Box<[T]>,
    start: u32,
    end: u32,
}

impl<T> Default for ChildList<T> {
    fn default() -> Self {
        Self::new()
    }
}

impl<T> ChildList<T> {
    /// An empty list, which holds no memory.
    pub fn new() -> Self {
        Self {
            buf: Box::default(),
            start: 0,
            end: 0,
        }
    }
}

impl<T> ChildList<T> {
    /// The children, as `Vec::as_slice` answers.
    pub fn as_slice(&self) -> &[T] {
        self
    }
}

impl<T: Copy> ChildList<T> {
    /// The child at `index`, or `None` past the end: `get(index)` without
    /// making the slice first, for a loop that reads the list by index
    /// because it changes the tree around it.
    #[inline(always)]
    pub(crate) fn at(&self, index: usize) -> Option<T> {
        let at = self.start as usize + index;
        if at < self.end as usize {
            self.buf.get(at).copied()
        } else {
            None
        }
    }

    /// Add `child` at the end.
    #[inline]
    pub fn push(&mut self, child: T) {
        if self.end as usize == self.buf.len() {
            self.make_room(child);
        }
        self.buf[self.end as usize] = child;
        self.end += 1;
    }

    /// Put `child` at `index`, moving the later ones up by one. Panics past
    /// the end, as `Vec::insert` does.
    pub fn insert(&mut self, index: usize, child: T) {
        let len = self.len();
        assert!(index <= len, "insertion index {index} past the end {len}");
        self.push(child);
        self[index..].copy_within(..len - index, 1);
        self[index] = child;
    }

    /// Take the child at `index` out, moving the shorter side of the list by
    /// one. Panics past the end, as `Vec::remove` does.
    pub fn remove(&mut self, index: usize) -> T {
        let (start, end) = (self.start as usize, self.end as usize);
        let removed = self[index];
        let at = start + index;
        if Self::moved_by_remove(end - start, index) == index {
            self.buf.copy_within(start..at, start + 1);
            self.start += 1;
        } else {
            self.buf.copy_within(at + 1..end, at);
            self.end -= 1;
        }
        if self.start == self.end {
            (self.start, self.end) = (0, 0);
        }
        removed
    }

    /// How many children [`Self::remove`] moves to take the one at `index`
    /// out of `len`.
    pub(crate) fn moved_by_remove(len: usize, index: usize) -> usize {
        index.min(len - 1 - index)
    }

    /// Keep only the children `keep` says to.
    pub fn retain(&mut self, mut keep: impl FnMut(&T) -> bool) {
        let mut to = self.start as usize;
        for from in self.start as usize..self.end as usize {
            let child = self.buf[from];
            if keep(&child) {
                self.buf[to] = child;
                to += 1;
            }
        }
        self.end = to as u32;
    }

    /// Make the list exactly `children`, in the room it has if they fit.
    pub fn replace(&mut self, children: &[T]) {
        if children.len() > self.buf.len() {
            self.buf = children.into();
        } else {
            self.buf[..children.len()].copy_from_slice(children);
        }
        self.start = 0;
        self.end = children.len() as u32;
    }

    /// Room for one more at the end: the room in front, where that is at
    /// least half the buffer (so each child moved was paid for by one taken
    /// out), or else a buffer twice as long. `fill` is what the new room
    /// holds until it is used.
    #[cold]
    fn make_room(&mut self, fill: T) {
        let (start, end) = (self.start as usize, self.end as usize);
        if start > 0 && start * 2 >= self.buf.len() {
            self.buf.copy_within(start..end, 0);
            self.start = 0;
            self.end = (end - start) as u32;
            return;
        }
        let room = (self.buf.len() * 2).max(4);
        assert!(u32::try_from(room).is_ok(), "too many children");
        let mut grown = std::mem::take(&mut self.buf).into_vec();
        grown.reserve_exact(room - grown.len());
        grown.resize(room, fill);
        self.buf = grown.into_boxed_slice();
    }
}

impl<T> std::ops::Deref for ChildList<T> {
    type Target = [T];

    #[inline(always)]
    fn deref(&self) -> &[T] {
        &self.buf[self.start as usize..self.end as usize]
    }
}

impl<T> std::ops::DerefMut for ChildList<T> {
    #[inline(always)]
    fn deref_mut(&mut self) -> &mut [T] {
        &mut self.buf[self.start as usize..self.end as usize]
    }
}

impl<T> From<Vec<T>> for ChildList<T> {
    /// Panics on more than `u32::MAX` children.
    fn from(children: Vec<T>) -> Self {
        let end = u32::try_from(children.len()).expect("too many children");
        Self {
            buf: children.into(),
            start: 0,
            end,
        }
    }
}

/// The children alone, not the room around them.
impl<T: Copy> Clone for ChildList<T> {
    fn clone(&self) -> Self {
        Self {
            buf: (**self).into(),
            start: 0,
            end: self.end - self.start,
        }
    }
}

impl<T> IntoIterator for ChildList<T> {
    type Item = T;
    type IntoIter = std::iter::Skip<std::iter::Take<std::vec::IntoIter<T>>>;

    fn into_iter(self) -> Self::IntoIter {
        let (start, end) = (self.start as usize, self.end as usize);
        self.buf.into_vec().into_iter().take(end).skip(start)
    }
}

impl<'a, T> IntoIterator for &'a ChildList<T> {
    type Item = &'a T;
    type IntoIter = std::slice::Iter<'a, T>;

    #[inline]
    fn into_iter(self) -> Self::IntoIter {
        self.iter()
    }
}

impl<T: std::fmt::Debug> std::fmt::Debug for ChildList<T> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        (**self).fmt(f)
    }
}

impl<T: PartialEq> PartialEq for ChildList<T> {
    fn eq(&self, other: &Self) -> bool {
        **self == **other
    }
}

impl<T: Eq> Eq for ChildList<T> {}

/// Equal to anything that is the same children as a slice.
macro_rules! equal_to_slices {
    ($([$($n:tt)*] $other:ty),* $(,)?) => {$(
        impl<T: PartialEq, $($n)*> PartialEq<$other> for ChildList<T> {
            fn eq(&self, other: &$other) -> bool {
                **self == other[..]
            }
        }
        impl<T: PartialEq, $($n)*> PartialEq<ChildList<T>> for $other {
            fn eq(&self, other: &ChildList<T>) -> bool {
                self[..] == **other
            }
        }
    )*};
}

equal_to_slices!([] Vec<T>, [] [T], [] &[T], [const N: usize] [T; N]);

/// As a sequence, as a `Vec` is written.
impl<T: serde::Serialize> serde::Serialize for ChildList<T> {
    fn serialize<S: serde::Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        (**self).serialize(s)
    }
}

/// Where the last child was taken out, and of which list: the next one out
/// of the same list is looked for from there. Rows go in order, whichever
/// order that is, so each is found beside the one before it; looked for from
/// the front, removing N rows from the back made N²/2 comparisons (#3045).
/// One per document for each kind of list, not one per list.
#[derive(Debug)]
pub(crate) struct LastRemoved<T> {
    list: Option<T>,
    at: usize,
    /// Children compared to find one, and moved to close the list behind it,
    /// over the document's life: a work count
    /// (`testing::child_removal_steps`).
    pub(crate) steps: u64,
}

impl<T> Default for LastRemoved<T> {
    fn default() -> Self {
        Self {
            list: None,
            at: 0,
            steps: 0,
        }
    }
}

impl<T: Copy + PartialEq> LastRemoved<T> {
    /// Take `child` out of `children`, the list of `list`: the index it held,
    /// or `None` if it was not there. A caller that reads the index before
    /// the child goes calls [`Self::find`] and [`Self::take`] itself.
    pub(crate) fn remove(
        &mut self,
        list: T,
        children: &mut ChildList<T>,
        child: T,
    ) -> Option<usize> {
        let index = self.find(list, children, child)?;
        self.take(list, children, index);
        Some(index)
    }

    /// Take the child at `index` out of `children`, the list of `list`.
    pub(crate) fn take(&mut self, list: T, children: &mut ChildList<T>, index: usize) {
        self.steps += ChildList::<T>::moved_by_remove(children.len(), index) as u64;
        children.remove(index);
        (self.list, self.at) = (Some(list), index);
    }

    /// The index of `child` in `children`, the list of `list`. In another
    /// list than the last one's, a search from the front. In the same one,
    /// outwards from the last place, with the search from the front beside
    /// it: a lone removal far from the last costs at most three times its
    /// distance from the front, whatever the list's length.
    pub(crate) fn find(&mut self, list: T, children: &[T], child: T) -> Option<usize> {
        if self.list != Some(list) {
            let found = children.iter().position(|&c| c == child);
            self.steps += found.map_or(children.len(), |i| i + 1) as u64;
            return found;
        }
        let from = self.at.min(children.len().checked_sub(1)?);
        for d in 0..children.len() {
            for i in [from.checked_add(d), from.checked_sub(d), Some(d)] {
                let Some((i, &c)) = i.and_then(|i| Some((i, children.get(i)?))) else {
                    continue;
                };
                self.steps += 1;
                if c == child {
                    return Some(i);
                }
            }
        }
        None
    }
}

#[cfg(test)]
mod tests {
    use super::{ChildList, LastRemoved};

    /// Every edit answers as a `Vec`'s does, wherever the list starts in its
    /// buffer.
    #[test]
    fn a_child_list_edits_as_a_vec_does() {
        let (mut list, mut vec) = (ChildList::new(), Vec::new());
        let mut last = LastRemoved::default();
        let mut seed = 7u64;
        for step in 0..20_000u64 {
            seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1);
            let pick = (seed >> 33) as usize;
            // Grows and drains in turn, from the ends as often as not.
            let growing = (step / 200) % 2 == 0;
            let at = match pick % 4 {
                0 => 0,
                1 => vec.len(),
                _ => (pick / 8) % (vec.len() + 1),
            };
            if growing {
                list.insert(at, step);
                vec.insert(at, step);
            } else if !vec.is_empty() {
                let at = at.min(vec.len() - 1);
                let child = vec.remove(at);
                assert_eq!(last.remove(0, &mut list, child), Some(at));
                assert_eq!(last.remove(0, &mut list, child), None);
            }
            match pick % 97 {
                1 => {
                    list.retain(|c| c % 3 != 0);
                    vec.retain(|c| c % 3 != 0);
                }
                2 => {
                    vec.truncate(vec.len() / 2);
                    list.replace(&vec);
                }
                _ => {}
            }
            assert_eq!(list, vec, "step {step}");
        }
        assert_eq!(list, list.clone());
        assert_eq!(serde_json::json!(list), serde_json::json!(vec));
        assert_eq!(
            std::mem::size_of::<ChildList<u64>>(),
            std::mem::size_of::<Vec<u64>>()
        );
    }
}
