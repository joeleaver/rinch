//! The byte format: the yrs index, then (from [`CollabDoc::sticky_index_with`](crate::CollabDoc::sticky_index_with)) a
//! trailer of the block's entries in each parent array, checked by hand before yrs
//! decodes any of it.

use yrs::StickyIndex;
use yrs::updates::decoder::Decode;

/// The first two bytes of the trailer [`CollabDoc::sticky_index_with`](crate::CollabDoc::sticky_index_with) appends after
/// the yrs bytes, then its version.
pub(super) const TRAILER_MAGIC: [u8; 2] = *b"RS";
pub(super) const TRAILER_VERSION: u8 = 1;

/// Unsigned LEB128, as lib0 writes it.
pub(super) fn write_uvarint(out: &mut Vec<u8>, mut v: u64) {
    loop {
        let byte = (v & 0x7f) as u8;
        v >>= 7;
        if v == 0 {
            out.push(byte);
            return;
        }
        out.push(byte | 0x80);
    }
}

/// Read an unsigned LEB128 at `*at`, at most `max`; `None` past the input or `max`.
fn read_uvarint(bytes: &[u8], at: &mut usize, max: u64) -> Option<u64> {
    let mut value = 0u64;
    for shift in (0..64).step_by(7) {
        let byte = *bytes.get(*at)?;
        *at += 1;
        value |= u64::from(byte & 0x7f).checked_shl(shift)?;
        if value > max {
            return None;
        }
        if byte & 0x80 == 0 {
            return Some(value);
        }
    }
    None
}

/// 32-bit FNV-1a.
pub(super) fn fnv1a(bytes: &[u8]) -> u32 {
    bytes.iter().fold(0x811c_9dc5u32, |h, b| {
        (h ^ u32::from(*b)).wrapping_mul(0x0100_0193)
    })
}

/// The length of the v1 yrs [`StickyIndex`] at the start of `bytes`, checked by hand
/// before yrs decodes it: a scope this crate writes (an item, tag 0, or a text,
/// tag 2), a client id yrs accepts (53 bits: yrs asserts it in debug builds), a
/// 32-bit clock and a one-byte association. `None` for anything else.
fn yrs_index_len(bytes: &[u8]) -> Option<usize> {
    let mut at = 0;
    let tag = read_uvarint(bytes, &mut at, 2)?;
    if tag == 1 {
        return None;
    }
    read_uvarint(bytes, &mut at, (1u64 << 53) - 1)?;
    read_uvarint(bytes, &mut at, u64::from(u32::MAX))?;
    let assoc = *bytes.get(at)?;
    if assoc & 0x80 != 0 {
        return None;
    }
    Some(at + 1)
}

/// The yrs index at the start of `bytes`, decoded only once [`yrs_index_len`] has
/// checked it, and the length it takes.
pub(super) fn decode_yrs_index(bytes: &[u8]) -> Option<(StickyIndex, usize)> {
    let len = yrs_index_len(bytes)?;
    let index = StickyIndex::decode_v1(&bytes[..len]).ok()?;
    Some((index, len))
}

/// The yrs index of `bytes` and its trailer's entries, innermost first (none for a
/// plain index); `None` when either does not check out.
pub(super) fn parse_anchor(bytes: &[u8]) -> Option<(StickyIndex, Vec<StickyIndex>)> {
    let (primary, len) = decode_yrs_index(bytes)?;
    if len == bytes.len() {
        return Some((primary, Vec::new()));
    }
    let (body, hash) = bytes.split_last_chunk::<4>()?;
    if body.len() < len + 3 || fnv1a(body) != u32::from_be_bytes(*hash) {
        return None;
    }
    if body[len..len + 2] != TRAILER_MAGIC || body[len + 2] != TRAILER_VERSION {
        return None;
    }
    let mut at = len + 3;
    let count = read_uvarint(body, &mut at, body.len() as u64)?;
    let mut entries = Vec::new();
    for _ in 0..count {
        let entry_len = read_uvarint(body, &mut at, body.len() as u64)? as usize;
        let entry = body.get(at..at.checked_add(entry_len)?)?;
        // An entry names a block's entry in an array: an item, never a text.
        if entry.first() != Some(&0) {
            return None;
        }
        let (index, used) = decode_yrs_index(entry)?;
        if used != entry_len {
            return None;
        }
        entries.push(index);
        at += entry_len;
    }
    (at == body.len()).then_some((primary, entries))
}
