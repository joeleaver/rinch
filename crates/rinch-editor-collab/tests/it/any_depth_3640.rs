//! Nested `Any` values from a peer (#3640). yrs decodes, encodes, compares and
//! drops an `Any` by recursing once per level of nested arrays and maps, and a
//! level costs two bytes on the wire, so a v1 update of about 1.2 KB
//! overflowed a 1 MiB stack in a debug build while the host decoded it. The
//! yrs fork refuses values nested more than `yrs::any::MAX_NESTING_DEPTH`
//! (256) levels as a decode error, which leaves the CRDT untouched: the host
//! reports it and carries on, not poisoned.
//!
//! Each case runs on a 1 MiB stack, a browser's wasm stack and a Windows main
//! thread.

use std::rc::Rc;
use std::sync::Arc;

use rinch_editor_collab::{CollabError, CollabSession};
use rinch_editor_core::{EditorState, Fragment, Schema, default_plugins};
use yrs::encoding::write::Write;
use yrs::types::Attrs;
use yrs::types::text::YChange;
use yrs::updates::decoder::Decode;
use yrs::{Any, Array, ArrayRef, Doc, Map, MapRef, Out, ReadTxn, Text, TextRef, Transact, Update};

const STACK: usize = 1 << 20;

/// The deepest a value may nest: yrs's `any::MAX_NESTING_DEPTH`.
const LIMIT: usize = 256;

/// How deep serde_json, which reads a v1 update's JSON content, lets arrays
/// nest: its recursion limit of 128 refuses the 128th.
const SERDE_JSON_LIMIT: usize = 127;

/// The issue's update: about 1.2 KB of nested arrays, which overflowed
/// [`STACK`] while being decoded in a debug build.
const SMALL_UPDATE: usize = 600;

/// Levels that overflowed [`STACK`] in any build.
const HUGE: usize = 100_000;

/// A string that marks where the nested bytes go in an encoded update.
const MARK: &str = "nested-any-goes-here";

fn on_small_stack(f: impl FnOnce() + Send + 'static) {
    std::thread::Builder::new()
        .stack_size(STACK)
        .spawn(f)
        .unwrap()
        .join()
        .unwrap();
}

/// A host session on one paragraph, its initial projection drained, and the
/// state it is on.
fn host() -> (EditorState, CollabSession) {
    let schema = Rc::new(Schema::starter_kit());
    let para = schema
        .branch("paragraph", Fragment::from_node(schema.text("ab").unwrap()))
        .unwrap();
    let doc = schema
        .branch("doc", Fragment::from_children(vec![para]))
        .unwrap();
    let state = EditorState::create(schema.clone(), doc, default_plugins());
    let mut session = CollabSession::new(&state).unwrap();
    let _ = session.save_incremental().unwrap();
    (state, session)
}

/// `levels` arrays nested in each other around `null`, as yrs's binary `Any`
/// encoding writes them. Built as bytes, so no deep value exists until the
/// host decodes one.
fn nested_bytes(levels: usize) -> Vec<u8> {
    let mut out = vec![117, 1].repeat(levels);
    out.push(126);
    out
}

/// The same value as JSON, which is how a v1 update carries a mark's value
/// (a var-int length, then the text).
fn nested_json(levels: usize) -> Vec<u8> {
    let json = "[".repeat(levels) + "null" + &"]".repeat(levels);
    let mut out = Vec::new();
    out.write_string(&json);
    out
}

/// The value [`nested_bytes`] and [`nested_json`] encode.
fn nested_any(levels: usize) -> Any {
    let mut any = Any::Null;
    for _ in 0..levels {
        any = Any::Array(Arc::from(vec![any]));
    }
    any
}

/// Where a peer puts the value.
#[derive(Clone, Copy, Debug)]
enum Place {
    /// An attribute of the paragraph's `attrs` map.
    BlockAttr,
    /// The value of a mark (a formatting attribute) on the paragraph's text.
    MarkValue,
}

/// The first top-level block. The root array is fetched before `txn` is
/// opened: `get_or_insert_array` waits for the document's lock, which an open
/// transaction holds.
fn first_block<T: ReadTxn>(content: &ArrayRef, txn: &T) -> MapRef {
    content.get(txn, 0).unwrap().cast::<MapRef>().unwrap()
}

/// A peer's v1 update writing a value nested `levels` deep at `place`, made
/// by splicing [`nested_bytes`] in where the peer wrote [`MARK`].
fn hostile_update(host: &CollabSession, place: Place, levels: usize) -> Vec<u8> {
    let peer = Doc::new();
    peer.transact_mut()
        .apply_update(Update::decode_v1(&host.snapshot()).unwrap())
        .unwrap();
    let sent = peer.transact().state_vector();
    let content = peer.get_or_insert_array("content");
    {
        let mut txn = peer.transact_mut();
        let block = first_block(&content, &txn);
        match place {
            Place::BlockAttr => {
                let attrs = block.get(&txn, "attrs").unwrap().cast::<MapRef>().unwrap();
                attrs.insert(&mut txn, "deep", Any::from(MARK));
            }
            Place::MarkValue => {
                let text = block.get(&txn, "text").unwrap().cast::<TextRef>().unwrap();
                let attrs = Attrs::from([(Arc::from("bold"), Any::from(MARK))]);
                text.format(&mut txn, 0, 1, attrs);
            }
        }
    }
    let delta = peer.transact().encode_state_as_update_v1(&sent);
    // Where the peer wrote `MARK`, and what goes there instead: a map entry
    // holds a binary `Any` (tag 119 is a string), a v1 text format value is
    // JSON text.
    let (marker, nested) = match place {
        Place::BlockAttr => {
            let mut marker = vec![119];
            marker.write_string(MARK);
            (marker, nested_bytes(levels))
        }
        Place::MarkValue => {
            let mut marker = Vec::new();
            marker.write_string(&format!("\"{MARK}\""));
            (marker, nested_json(levels))
        }
    };
    let at = delta
        .windows(marker.len())
        .position(|w| w == marker)
        .expect("the marker is in the update");
    let mut out = delta[..at].to_vec();
    out.extend_from_slice(&nested);
    out.extend_from_slice(&delta[at + marker.len()..]);
    out
}

fn assert_refused(r: Result<impl Sized, CollabError>, what: &str) {
    match r {
        Err(CollabError::Engine(e)) => assert!(
            e.contains(&format!("nested more than {LIMIT} arrays or maps deep")),
            "{what}: {e}"
        ),
        Err(e) => panic!("{what}: refused for another reason: {e}"),
        Ok(_) => panic!("{what}: integrated a value nested past the limit"),
    }
}

/// The issue's 1.2 KB update, and one far bigger, are refused as a decode
/// error: nothing is applied and the session is not poisoned.
#[test]
fn a_small_update_nesting_values_too_deep_is_refused() {
    on_small_stack(|| {
        for place in [Place::BlockAttr, Place::MarkValue] {
            let (state, mut session) = host();
            let small = hostile_update(&session, place, SMALL_UPDATE);
            assert!(small.len() < 1400, "{place:?}: {} bytes", small.len());
            assert_refused(session.integrate_incremental(&state, &small), "1.2 KB");
            let huge = hostile_update(&session, place, HUGE);
            assert_refused(session.integrate_incremental(&state, &huge), "huge");
            assert!(!session.is_poisoned(), "{place:?}");
            // Joining from such bytes fails the same way.
            assert_refused(CollabSession::from_bytes(&small), "join");
        }
    });
}

/// A value at the limit is integrated, read past (rinch keeps only scalar
/// attributes, and refuses a mark value that is not `true` or a map of
/// scalars), sent on in a full-state sync, and dropped, all on a small stack;
/// one level past the fork's limit is refused. A mark's value travels in a v1
/// update as JSON, which serde_json reads no deeper than 127 levels, so 127 is
/// the most a mark reaches through v1; the fork's check refuses 257 before
/// serde_json parses anything.
#[test]
fn values_at_the_limit_integrate_and_one_level_more_does_not() {
    on_small_stack(|| {
        for place in [Place::BlockAttr, Place::MarkValue] {
            let (state, mut session) = host();
            let levels = match place {
                Place::BlockAttr => LIMIT,
                Place::MarkValue => SERDE_JSON_LIMIT,
            };
            let at_limit = hostile_update(&session, place, levels);
            match session.integrate_incremental(&state, &at_limit) {
                Ok(_) => {}
                // The mark is refused by rinch's read, which prints the value.
                Err(CollabError::SessionPoisoned(e)) if matches!(place, Place::MarkValue) => {
                    assert!(e.contains("mark value must be"), "{e}")
                }
                Err(e) => panic!("{place:?}: {e}"),
            }
            // The full state carries the value as the peer sent it.
            let snapshot = session.snapshot();
            let replica = Doc::new();
            replica
                .transact_mut()
                .apply_update(Update::decode_v1(&snapshot).unwrap())
                .unwrap();
            let content = replica.get_or_insert_array("content");
            let txn = replica.transact();
            let block = first_block(&content, &txn);
            let value = match place {
                Place::BlockAttr => {
                    let attrs = block.get(&txn, "attrs").unwrap().cast::<MapRef>().unwrap();
                    match attrs.get(&txn, "deep") {
                        Some(Out::Any(any)) => any,
                        other => panic!("attrs.deep: {other:?}"),
                    }
                }
                Place::MarkValue => {
                    let text = block.get(&txn, "text").unwrap().cast::<TextRef>().unwrap();
                    let diff = text.diff(&txn, YChange::identity);
                    diff[0].attributes.as_ref().unwrap()["bold"].clone()
                }
            };
            assert_eq!(value, nested_any(levels), "{place:?}");

            let (state, mut fresh) = host();
            let over = hostile_update(&fresh, place, LIMIT + 1);
            assert_refused(fresh.integrate_incremental(&state, &over), "257");
        }
    });
}

/// [`LIMIT`] is the fork's limit (kept as a literal so the cases above also
/// build, and overflow, on a yrs without one).
#[test]
fn the_limit_is_the_forks() {
    assert_eq!(LIMIT, yrs::any::MAX_NESTING_DEPTH);
}
