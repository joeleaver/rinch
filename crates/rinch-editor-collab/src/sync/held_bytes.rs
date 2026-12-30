//! A saved document with the updates that wait beside it.
//!
//! What waits cannot be merged into the document's own bytes: the document would not read
//! ([`crate::session`], "Updates that wait"). It is put after them:
//!
//! ```text
//! the document, a v1 update | each update that waits | what was dropped, 12 bytes a writer
//!     | the length of each of these, u32 LE | how many lengths, u32 LE | MARK
//! ```
//!
//! What was dropped for want of room is kept as a client, u64 LE, and up to which of its
//! clocks, u32 LE, so that a session reloaded from the bytes still says that it lacks
//! something.
//!
//! A v1 update says itself where it ends, and yrs and yjs read no further. So a program that
//! knows nothing of this, an older build of this crate included, has a good document in these
//! bytes, only without what waits; its state vector says it lacks that, so a peer sends it
//! again.

use std::collections::BTreeMap;

use yrs::ClientID;

const MARK: &[u8; 8] = b"\0rnwait\x01";

/// `document` with the updates `waiting` after it, and up to where what was `dropped` went.
pub(crate) fn join(
    mut document: Vec<u8>,
    waiting: &[Vec<u8>],
    dropped: &BTreeMap<ClientID, u32>,
) -> Vec<u8> {
    if waiting.is_empty() && dropped.is_empty() {
        return document;
    }
    let mut ends = Vec::new();
    for (client, end) in dropped {
        ends.extend_from_slice(&client.get().to_le_bytes());
        ends.extend_from_slice(&end.to_le_bytes());
    }
    let mut lengths: Vec<u8> = Vec::new();
    let mut count: u32 = 0;
    for part in waiting.iter().chain([&ends]) {
        let Ok(len) = u32::try_from(part.len()) else {
            // Over 4 GiB. The state vector still asks a peer for it.
            continue;
        };
        document.extend_from_slice(part);
        lengths.extend_from_slice(&len.to_le_bytes());
        count += 1;
    }
    document.extend_from_slice(&lengths);
    document.extend_from_slice(&count.to_le_bytes());
    document.extend_from_slice(MARK);
    document
}

/// The document in some bytes, the updates that wait beside it, and what was dropped.
type Split<'a> = (&'a [u8], Vec<&'a [u8]>, Vec<(ClientID, u32)>);

pub(crate) fn split(bytes: &[u8]) -> Split<'_> {
    parts(bytes).unwrap_or((bytes, Vec::new(), Vec::new()))
}

fn parts(bytes: &[u8]) -> Option<Split<'_>> {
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
    // Read from the end, so this is the last part.
    let ends = (!waiting.is_empty()).then(|| waiting.remove(0))?;
    waiting.reverse();
    let (entries, _) = ends.as_chunks::<12>();
    let dropped = entries.iter().filter_map(|entry| {
        let (client, end) = entry.split_first_chunk::<8>()?;
        let client = u64::from_le_bytes(*client);
        let end = u32::from_le_bytes(end.try_into().ok()?);
        (client >> 53 == 0).then(|| (ClientID::new(client), end))
    });
    // An update is two bytes at least.
    (rest.len() >= 2).then(|| (rest, waiting, dropped.collect()))
}
