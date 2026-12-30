//! An update taken apart: its blocks, what each builds on, and what it deletes.
//!
//! yrs shows no caller what a decoded update builds on, and takes back nothing it applied. So
//! this reads the bytes, as `yrs::Update::decode` does.

use std::cell::LazyCell;

use yrs::block::{
    BLOCK_GC_REF_NUMBER, BLOCK_ITEM_DELETED_REF_NUMBER, BLOCK_SKIP_REF_NUMBER, HAS_ORIGIN,
    HAS_PARENT_SUB, HAS_RIGHT_ORIGIN, ItemContent,
};
use yrs::encoding::read::Read;
use yrs::encoding::write::Write;
use yrs::updates::decoder::{Decoder, DecoderV1};
use yrs::updates::encoder::{Encode, Encoder, EncoderV1};
use yrs::{Any, ClientID, ID, IdSet, StateVector};

use crate::error::{CollabError, Result};
use crate::projection::{ATOM_MARK, ATOM_PLACEHOLDER};
use crate::sync::spared::named_atom;

/// The low bits of a block's first byte, which say what kind of content it has.
const CONTENT_KIND: u8 = 0b1_1111;

/// What an update brings, and what it deletes.
#[derive(Debug, Default)]
pub(crate) struct Parts<'a> {
    pub blocks: Vec<Block<'a>>,
    pub deletes: IdSet,
}

/// One block of an update: an insertion, or a range that was collected.
#[derive(Debug, Clone)]
pub(crate) struct Block<'a> {
    pub client: ClientID,
    pub links: Links,
    /// The clocks of the characters in it that stand for an atom.
    pub atoms: Vec<u32>,
    pub bytes: &'a [u8],
}

/// Which clocks of its writer a block has, and what it is written beside or in.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Links {
    pub clock: u32,
    pub end: u32,
    pub origin: Option<ID>,
    pub right_origin: Option<ID>,
    /// The type it is in, where its bytes name one: only without either neighbour.
    pub parent: Option<ID>,
    /// Its bytes say that it is the value of a key of a map. One with a neighbour can be that
    /// too: yrs says so of what it has in a document, and not of what it merged.
    pub entry: bool,
    /// Its content was deleted before the update was written.
    pub gone: bool,
    /// It is formatting that makes a character an atom.
    pub atom_mark: bool,
    /// The character that formatting was written for, if it says so.
    pub atom_for: Option<ID>,
}

impl Links {
    /// The items it cannot be integrated without, beside what its writer wrote before.
    pub(crate) fn needs(&self) -> impl Iterator<Item = ID> {
        [self.origin, self.right_origin, self.parent]
            .into_iter()
            .flatten()
    }
}

impl Parts<'_> {
    pub(crate) fn of(bytes: &[u8]) -> Result<Parts<'_>> {
        let mut decoder = DecoderV1::from(bytes);
        let d = &mut decoder;
        let mut blocks = Vec::new();
        let clients: u32 = d.read_var()?;
        for _ in 0..clients {
            let count: u32 = d.read_var()?;
            let client = read_client(d)?;
            let mut clock: u32 = d.read_var()?;
            for _ in 0..count {
                let start = d.position();
                let info = d.read_info()?;
                if info == BLOCK_SKIP_REF_NUMBER {
                    clock = later(clock, d.read_var()?)?;
                    continue;
                }
                let mut links = Links {
                    clock,
                    end: clock,
                    origin: None,
                    right_origin: None,
                    parent: None,
                    entry: false,
                    gone: false,
                    atom_mark: false,
                    atom_for: None,
                };
                let mut atoms = Vec::new();
                let len = if info == BLOCK_GC_REF_NUMBER {
                    d.read_len()?
                } else {
                    read_item(d, info, &mut links, &mut atoms)?
                };
                links.end = later(clock, len)?;
                clock = links.end;
                if len > 0 {
                    let bytes = &bytes[start..d.position()];
                    blocks.push(Block {
                        client,
                        links,
                        atoms,
                        bytes,
                    });
                }
            }
        }
        let deletes = read_deletes(d)?;
        Ok(Parts { blocks, deletes })
    }

    /// The ids of what it brings.
    pub(crate) fn insertions(&self) -> IdSet {
        let mut ids = IdSet::new();
        for Block { client, links, .. } in &self.blocks {
            ids.insert(ID::new(*client, links.clock), links.end - links.clock);
        }
        ids
    }

    /// Whether the update can be applied whole to a document with everything `seen` says and
    /// all of `with`: each item it is written beside, or in, or deletes is there or in the
    /// update itself, and so is all its writers wrote before.
    pub(crate) fn lacks_nothing(&self, seen: &StateVector, with: &IdSet) -> bool {
        // `seen` alone answers for a peer's next keystroke: this is made only when asked.
        let known = LazyCell::new(|| {
            let mut known = with.clone();
            known.merge_with(self.insertions());
            known
        });
        let there = |id: ID| id.clock < seen.get(&id.client) || known.contains(&id);
        let complete = self.blocks.iter().all(|block| {
            let before = block.links.clock.checked_sub(1);
            block.links.needs().all(there)
                && before.is_none_or(|clock| there(ID::new(block.client, clock)))
        });
        let deletes = &self.deletes;
        complete
            && (deletes.is_empty()
                || deletes
                    .diff(&all_known(deletes.client_ids(), seen, &known))
                    .is_empty())
    }

    /// Whether a value of a map's key may be in it that is deleted already, going by what each
    /// block says and `is_entry` says of the item in the document that it comes after. The
    /// value in its place can then be missing, though no block names it.
    pub(crate) fn may_lack_a_value(&self, is_entry: impl Fn(&ID) -> bool) -> bool {
        let own = LazyCell::new(|| self.insertions());
        let mut gone = self.blocks.iter().filter(|block| block.links.gone);
        gone.any(|Block { links, .. }| {
            links.entry || (links.origin).is_some_and(|id| own.contains(&id) || is_entry(&id))
        })
    }
}

/// The ids of `clients` that `seen` says are there, and all of `with`.
pub(crate) fn all_known(
    clients: impl Iterator<Item = ClientID>,
    seen: &StateVector,
    with: &IdSet,
) -> IdSet {
    let mut known = with.clone();
    for client in clients {
        let clock = seen.get(&client);
        if clock > 0 {
            known.insert(ID::new(client, 0), clock);
        }
    }
    known
}

/// A v1 update of `blocks`, each client's in the order of their clocks and none over another,
/// and `deletes`. Clocks between two blocks are left out as yrs does it, by a skip.
pub(crate) fn write_update<'a>(
    blocks: impl IntoIterator<Item = (ClientID, Vec<(Links, &'a [u8])>)>,
    deletes: &IdSet,
) -> Vec<u8> {
    let mut clients: Vec<_> = blocks.into_iter().filter(|(_, b)| !b.is_empty()).collect();
    // yjs reads the highest client first.
    clients.sort_by_key(|(client, _)| std::cmp::Reverse(client.get()));
    let mut encoder = EncoderV1::new();
    encoder.write_var(clients.len() as u32);
    for (client, blocks) in clients {
        let gaps = blocks.windows(2).filter(|w| w[0].0.end < w[1].0.clock);
        encoder.write_var((blocks.len() + gaps.count()) as u32);
        encoder.write_client(client);
        let mut clock = blocks[0].0.clock;
        encoder.write_var(clock);
        for (links, bytes) in blocks {
            if clock < links.clock {
                encoder.write_info(BLOCK_SKIP_REF_NUMBER);
                encoder.write_var(links.clock - clock);
            }
            encoder.write_all(bytes);
            clock = links.end;
        }
    }
    deletes.encode(&mut encoder);
    encoder.to_vec()
}

/// yrs adds clocks unchecked.
fn later(clock: u32, len: u32) -> Result<u32> {
    clock
        .checked_add(len)
        .ok_or_else(|| CollabError::Engine("decode failed: a clock past the last one".into()))
}

fn read_client(d: &mut DecoderV1) -> Result<ClientID> {
    let client: u64 = d.read_var()?;
    if client >> 53 != 0 {
        return Err(CollabError::Engine(
            "decode failed: a client id over 53 bits".into(),
        ));
    }
    Ok(ClientID::new(client))
}

fn read_item(d: &mut DecoderV1, info: u8, links: &mut Links, atoms: &mut Vec<u32>) -> Result<u32> {
    links.entry = info & HAS_PARENT_SUB != 0;
    links.gone = info & CONTENT_KIND == BLOCK_ITEM_DELETED_REF_NUMBER;
    if info & HAS_ORIGIN != 0 {
        links.origin = Some(d.read_left_id()?);
    }
    if info & HAS_RIGHT_ORIGIN != 0 {
        links.right_origin = Some(d.read_right_id()?);
    }
    if links.origin.is_none() && links.right_origin.is_none() {
        if d.read_parent_info()? {
            d.read_string()?;
        } else {
            links.parent = Some(d.read_left_id()?);
        }
        if links.entry {
            d.read_string()?;
        }
    }
    let content = ItemContent::decode(d, info)?;
    match &content {
        ItemContent::Format(key, value) => {
            links.atom_mark = **key == *ATOM_MARK && **value != Any::Null;
            links.atom_for = named_atom(value);
        }
        ItemContent::String(text) if text.as_str().contains(ATOM_PLACEHOLDER) => {
            let units = text.as_str().encode_utf16().zip(links.clock..);
            let placeholders =
                units.filter(|(unit, _)| u32::from(*unit) == ATOM_PLACEHOLDER as u32);
            atoms.extend(placeholders.map(|(_, clock)| clock));
        }
        _ => {}
    }
    Ok(content.len_utf16())
}

fn read_deletes(d: &mut DecoderV1) -> Result<IdSet> {
    let mut deletes = IdSet::new();
    let clients: u32 = d.read_var()?;
    for _ in 0..clients {
        let client = read_client(d)?;
        let ranges: u32 = d.read_var()?;
        for _ in 0..ranges {
            let (clock, len) = (d.read_ds_clock()?, d.read_ds_len()?);
            later(clock, len)?;
            if len > 0 {
                deletes.insert(ID::new(client, clock), len);
            }
        }
    }
    Ok(deletes)
}
