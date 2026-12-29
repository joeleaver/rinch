//! A saved document with the updates that wait beside it.
//!
//! What waits cannot be merged into the document's own bytes: the document would not read
//! ([`crate::session`], "Updates that wait"). It is put after them:
//!
//! ```text
//! the document, a v1 update | each update that waits | the length of each, u32 LE
//!     | how many there are, u32 LE | MARK
//! ```
//!
//! A v1 update says itself where it ends, and yrs and yjs read no further. So a program that
//! knows nothing of this, an older build of this crate included, has a good document in these
//! bytes, only without what waits; its state vector says it lacks that, so a peer sends it
//! again.

const MARK: &[u8; 8] = b"\0rnwait\x01";

/// `document` with the updates `waiting` after it.
pub(crate) fn join<'a>(mut document: Vec<u8>, waiting: impl Iterator<Item = &'a [u8]>) -> Vec<u8> {
    let mut lengths: Vec<u8> = Vec::new();
    let mut count: u32 = 0;
    for update in waiting {
        let Ok(len) = u32::try_from(update.len()) else {
            // Over 4 GiB. The state vector still asks a peer for it.
            continue;
        };
        document.extend_from_slice(update);
        lengths.extend_from_slice(&len.to_le_bytes());
        count += 1;
    }
    if count > 0 {
        document.extend_from_slice(&lengths);
        document.extend_from_slice(&count.to_le_bytes());
        document.extend_from_slice(MARK);
    }
    document
}

/// The document in `bytes`, and the updates that wait beside it.
pub(crate) fn split(bytes: &[u8]) -> (&[u8], Vec<&[u8]>) {
    parts(bytes).unwrap_or((bytes, Vec::new()))
}

fn parts(bytes: &[u8]) -> Option<(&[u8], Vec<&[u8]>)> {
    let rest = bytes.strip_suffix(MARK)?;
    let (rest, count) = rest.split_last_chunk::<4>()?;
    let lengths = (u32::from_le_bytes(*count) as usize).checked_mul(4)?;
    let (mut rest, lengths) = rest.split_at_checked(rest.len().checked_sub(lengths)?)?;
    let mut waiting = Vec::new();
    for len in lengths.rchunks_exact(4) {
        let len = u32::from_le_bytes(len.try_into().ok()?) as usize;
        let (before, update) = rest.split_at_checked(rest.len().checked_sub(len)?)?;
        waiting.push(update);
        rest = before;
    }
    waiting.reverse();
    // An update is two bytes at least.
    (rest.len() >= 2).then_some((rest, waiting))
}
