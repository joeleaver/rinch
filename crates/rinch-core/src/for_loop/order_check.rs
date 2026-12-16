//! A property check for keyed `for` order (issue #2129), shared by every
//! backend's tests (`test-util`).
//!
//! It drives one keyed list through a long run of random updates (random
//! permutations, inserts, removes, several moves at once) and, after each
//! update, compares the order the backend's DOM shows with the new list. The
//! cases are generated from a seed by a small xorshift generator, so a failure
//! names the seed and step that reproduce it, and each backend runs exactly the
//! same cases: the mock and `RinchDocument` on the desktop, the browser's own
//! DOM on `rinch-web`.
//!
//! It also checks that the reconcile kept every surviving row: a row is
//! rendered once, when its key first appears, and never again while its key
//! stays in the list. Order fixed by rebuilding rows would pass the order check
//! and fail this one.

use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;

use crate::dom::{NodeHandle, RenderScope};
use crate::reactive::Signal;

/// The attribute each row carries its key in.
pub const KEY_ATTRIBUTE: &str = "data-order-key";

/// A seeded xorshift64* generator: deterministic, so a failing case can be
/// replayed from its seed on any backend.
#[derive(Debug, Clone)]
pub struct Rng(u64);

impl Rng {
    /// A generator for `seed`. Any seed works, zero included.
    pub fn new(seed: u64) -> Self {
        // Spread the seed (splitmix64's finaliser) so neighbouring seeds give
        // unrelated streams, and keep the state non-zero as xorshift needs.
        let mut z = seed.wrapping_add(0x9E37_79B9_7F4A_7C15);
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        Self((z ^ (z >> 31)) | 1)
    }

    /// The next 64 random bits.
    pub fn next_u64(&mut self) -> u64 {
        let mut x = self.0;
        x ^= x >> 12;
        x ^= x << 25;
        x ^= x >> 27;
        self.0 = x;
        x.wrapping_mul(0x2545_F491_4F6C_DD1D)
    }

    /// A number in `0..n` (`0` when `n` is `0`).
    pub fn below(&mut self, n: usize) -> usize {
        if n == 0 {
            0
        } else {
            (self.next_u64() % n as u64) as usize
        }
    }
}

/// The list after one random update of `old`.
///
/// One update in eight is a whole random permutation (with inserts and removes
/// on top); the rest remove up to a third of the rows, move up to four, and
/// insert up to three. An inserted key is new (from `fresh`, which counts up)
/// two times in three, and otherwise one that left the list earlier, coming
/// back. Lists stay at 14 rows or fewer, where every interleaving of moves and
/// inserts is reached quickly.
pub fn next_list(rng: &mut Rng, old: &[u32], fresh: &mut u32) -> Vec<u32> {
    let mut list = old.to_vec();

    let removes = rng.below(list.len() / 3 + 1);
    for _ in 0..removes {
        let at = rng.below(list.len());
        list.remove(at);
    }

    if rng.below(8) == 0 {
        for i in (1..list.len()).rev() {
            list.swap(i, rng.below(i + 1));
        }
    } else {
        for _ in 0..rng.below(5) {
            if list.len() < 2 {
                break;
            }
            let row = list.remove(rng.below(list.len()));
            let to = rng.below(list.len() + 1);
            list.insert(to, row);
        }
    }

    let room = 14usize.saturating_sub(list.len());
    for _ in 0..rng.below(4).min(room) {
        let at = rng.below(list.len() + 1);
        let departed = (0..*fresh).filter(|k| !list.contains(k)).count();
        let key = if departed > 0 && rng.below(3) == 0 {
            let pick = rng.below(departed);
            (0..*fresh).filter(|k| !list.contains(k)).nth(pick).unwrap()
        } else {
            *fresh += 1;
            *fresh - 1
        };
        list.insert(at, key);
    }
    list
}

/// Run `updates` random updates from `seed` through a keyed `for` built in
/// `parent`, checking after each one that the DOM order equals the list.
///
/// Each row's item is its key and a version. About one surviving row in ten
/// gets a new version at each update, which the `for` must render again in
/// place (its `PartialEq` re-render); every other surviving row must be kept.
///
/// `dom_order` reads the keys the backend shows, in order: the
/// [`KEY_ATTRIBUTE`] of each row, skipping anything that has none (the list's
/// marker). Read it from the backend's real tree where there is one (the
/// browser's DOM on the web), so the check covers what is on screen.
///
/// Returns a description of the first failure: the seed, the step, the old and
/// new lists and what the DOM showed.
pub fn check_random_updates(
    scope: &mut RenderScope,
    parent: &NodeHandle,
    seed: u64,
    updates: usize,
    dom_order: impl Fn() -> Vec<String>,
) -> Result<(), String> {
    let mut rng = Rng::new(seed);
    let mut fresh = 0u32;
    let first = next_list(&mut rng, &[], &mut fresh);
    let items = Signal::new(first.iter().map(|&k| (k, 0u32)).collect::<Vec<_>>());
    // Renders per key: what the `for` did, and what it should have done.
    let renders: Rc<RefCell<HashMap<u32, usize>>> = Rc::default();
    let mut expected: HashMap<u32, usize> = first.iter().map(|&k| (k, 1)).collect();

    let counted = renders.clone();
    crate::for_loop::for_each_dom_typed(
        scope,
        parent,
        move || items.get(),
        |&(key, _): &(u32, u32)| key.to_string(),
        move |(key, _): (u32, u32), s: &mut RenderScope| {
            *counted.borrow_mut().entry(key).or_insert(0) += 1;
            let row = s.create_element("div");
            row.set_attribute(KEY_ATTRIBUTE, &key.to_string());
            row
        },
    );

    let check = |step: usize,
                 old: &[u32],
                 new: &[u32],
                 expected: &HashMap<u32, usize>|
     -> Result<(), String> {
        let want: Vec<String> = new.iter().map(u32::to_string).collect();
        let dom = dom_order();
        if dom != want {
            return Err(format!(
                "seed {seed}, step {step}: DOM order is not the list order\n  \
                 old {old:?}\n  new {new:?}\n  dom {dom:?}"
            ));
        }
        if *renders.borrow() != *expected {
            return Err(format!(
                "seed {seed}, step {step}: rows rendered {:?} times, expected \
                 {expected:?}; a row whose key stays and whose item is equal \
                 must be kept, not rebuilt\n  old {old:?}\n  new {new:?}",
                renders.borrow()
            ));
        }
        Ok(())
    };

    check(0, &[], &first, &expected)?;
    let mut old = first;
    let mut versions: HashMap<u32, u32> = HashMap::new();
    for step in 1..=updates {
        let new = next_list(&mut rng, &old, &mut fresh);
        for key in &new {
            let render_again = if old.contains(key) {
                rng.below(10) == 0
            } else {
                // A key coming back is a fresh row, whatever its version.
                true
            };
            if render_again {
                *versions.entry(*key).or_insert(0) += 1;
                *expected.entry(*key).or_insert(0) += 1;
            }
        }
        items.set(
            new.iter()
                .map(|k| (*k, versions.get(k).copied().unwrap_or(0)))
                .collect(),
        );
        check(step, &old, &new, &expected)?;
        old = new;
    }
    Ok(())
}

/// The keys of `parent`'s children in order, read through [`NodeHandle`]: the
/// [`dom_order`](check_random_updates) of a backend whose tree *is* its nodes
/// (the mock, `RinchDocument`).
pub fn keys_of_children(parent: &NodeHandle) -> Vec<String> {
    parent
        .children()
        .into_iter()
        .filter_map(|child| child.get_attribute(KEY_ATTRIBUTE))
        .collect()
}
