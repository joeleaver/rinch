//! Whether an update builds only on what a document has.

use yrs::block::{
    BLOCK_GC_REF_NUMBER, BLOCK_SKIP_REF_NUMBER, HAS_ORIGIN, HAS_PARENT_SUB, HAS_RIGHT_ORIGIN,
    ItemContent,
};
use yrs::encoding::read::{Error, Read};
use yrs::updates::decoder::{Decode, Decoder, DecoderV1};
use yrs::{ID, IdSet, StateVector};

/// What an update brings, and what it builds on.
///
/// yrs tells the second only after applying, and takes nothing back; and it shows no caller
/// what a decoded update builds on. So this reads the bytes, as `yrs::Update::decode` does.
#[derive(Debug)]
pub(crate) struct Contents {
    has: IdSet,
    needs: IdSet,
}

impl Contents {
    pub(crate) fn of(bytes: &[u8]) -> Result<Contents, Error> {
        let (has, needs) = read(bytes)?;
        Ok(Contents { has, needs })
    }

    /// Whether the update can be applied whole to a document with everything `seen` says and
    /// all of `with`: each item it is written beside, or in, or deletes is there or in the
    /// update itself, and so is all its writers wrote before. yrs keeps the rest of any other
    /// update waiting, but applies its deletions at once, which can leave a document that
    /// does not read.
    pub(crate) fn lacks_nothing(&self, seen: &StateVector, with: &IdSet) -> bool {
        let mut known = with.clone();
        known.merge_with(self.has.clone());
        for client in self.needs.client_ids() {
            let clock = seen.get(&client);
            if clock > 0 {
                known.insert(ID::new(client, 0), clock);
            }
        }
        self.needs.diff(&known).is_empty()
    }

    /// Put the ids of what the update brings into `ids`.
    pub(crate) fn add_to(&self, ids: &mut IdSet) {
        ids.merge_with(self.has.clone());
    }
}

/// The ids of what the update brings, and of what it refers to.
fn read(bytes: &[u8]) -> Result<(IdSet, IdSet), Error> {
    let mut decoder = DecoderV1::from(bytes);
    let d = &mut decoder;
    let (mut has, mut needs) = (IdSet::new(), IdSet::new());
    let clients: u32 = d.read_var()?;
    for _ in 0..clients {
        let blocks: u32 = d.read_var()?;
        let client = d.read_client()?;
        let mut clock: u32 = d.read_var()?;
        for _ in 0..blocks {
            if clock > 0 {
                needs.insert(ID::new(client, clock - 1), 1);
            }
            let info = d.read_info()?;
            let len = match info {
                // A hole: what comes after it needs what is in it.
                BLOCK_SKIP_REF_NUMBER => {
                    clock = clock.saturating_add(d.read_var()?);
                    continue;
                }
                BLOCK_GC_REF_NUMBER => d.read_len()?,
                _ => {
                    let mut has_neighbour = false;
                    if info & HAS_ORIGIN != 0 {
                        needs.insert(d.read_left_id()?, 1);
                        has_neighbour = true;
                    }
                    if info & HAS_RIGHT_ORIGIN != 0 {
                        needs.insert(d.read_right_id()?, 1);
                        has_neighbour = true;
                    }
                    if !has_neighbour {
                        if d.read_parent_info()? {
                            d.read_string()?;
                        } else {
                            needs.insert(d.read_left_id()?, 1);
                        }
                        if info & HAS_PARENT_SUB != 0 {
                            d.read_string()?;
                        }
                    }
                    ItemContent::decode(d, info)?.len_utf16()
                }
            };
            if len > 0 {
                has.insert(ID::new(client, clock), len);
                clock = clock.saturating_add(len);
            }
        }
    }
    needs.merge_with(IdSet::decode(d)?);
    Ok((has, needs))
}
