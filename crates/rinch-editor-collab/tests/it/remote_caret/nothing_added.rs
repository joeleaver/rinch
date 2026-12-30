//! Random edits by two and three peers, checked against the shared document itself: every
//! letter and block of it by the id the CRDT gave it, read here straight from the bytes a
//! session sends. A selection that is still one after an update holds just what it held
//! before it, unchanged. Few letters and equal paragraphs, so that nothing but the ids tells
//! what is whose.

use super::differential::{edit, peers, roller, take};
use super::*;
use rinch_editor_core::serialize::node_to_html;
use rinch_editor_core::{AttrValue, SetNodeAttrStep};
use yrs::branch::{Branch, BranchID};
use yrs::types::text::YChange;
use yrs::updates::decoder::Decode;
use yrs::{
    Any, Array, ArrayRef, Assoc, Doc, ID, IndexedSequence, Map, MapRef, OffsetKind, Options, Out,
    ReadTxn, Text, TextRef, Transact, Update,
};

/// A letter, an inline atom or a block of a document.
#[derive(Debug)]
pub(super) struct Item {
    id: ID,
    /// Where it is; for a block, its start, which carries its type and attributes.
    at: usize,
    /// Whether it stands in a textblock.
    is_inline: bool,
    /// What it is, with its marks and attributes.
    what: String,
}

fn id_of(map: &MapRef) -> ID {
    match AsRef::<Branch>::as_ref(map).id() {
        BranchID::Nested(id) => id,
        BranchID::Root(name) => panic!("{name} is no block"),
    }
}

/// Everything `peer`'s document holds, in order.
fn items(peer: &Peer) -> Vec<Item> {
    items_of(&shared_copy(peer), &peer.state.doc)
}

/// A document of its own with what `peer` shares.
pub(super) fn shared_copy(peer: &Peer) -> Doc {
    let doc = blank_copy();
    receive(&doc, &peer.session.snapshot());
    doc
}

pub(super) fn blank_copy() -> Doc {
    let doc = Doc::with_options(Options {
        offset_kind: OffsetKind::Utf16,
        ..Options::default()
    });
    doc.get_or_insert_array("content");
    doc
}

pub(super) fn receive(shared: &Doc, update: &[u8]) {
    let update = Update::decode_v1(update).unwrap();
    shared.transact_mut().apply_update(update).unwrap();
}

/// Everything `shared` holds, in order, which reads as `model`.
pub(super) fn items_of(shared: &Doc, model: &Node) -> Vec<Item> {
    let content = shared.get_or_insert_array("content");
    let mut out = Vec::new();
    read_list(&shared.transact(), &content, model, 0, &mut out);
    out
}

fn array<T: ReadTxn>(txn: &T, map: &MapRef, key: &str) -> Option<ArrayRef> {
    match map.get(txn, key) {
        Some(Out::YArray(array)) => Some(array),
        _ => None,
    }
}

fn maps<T: ReadTxn>(txn: &T, list: &ArrayRef) -> Vec<MapRef> {
    let map = |item| match item {
        Out::YMap(map) => map,
        other => panic!("{other:?} is no block"),
    };
    list.iter(txn).map(map).collect()
}

/// A table's rows or columns that are not deleted.
fn lines<T: ReadTxn>(txn: &T, table: &MapRef, key: &str) -> Vec<MapRef> {
    let mut lines = maps(txn, &array(txn, table, key).unwrap());
    lines.retain(|line| !matches!(line.get(txn, "deleted"), Some(Out::Any(Any::Bool(true)))));
    lines
}

/// A container the editor shows nothing of, for nothing is in it.
fn is_void<T: ReadTxn>(txn: &T, map: &MapRef) -> bool {
    if array(txn, map, "rows").is_some() {
        return lines(txn, map, "rows").is_empty() || lines(txn, map, "cols").is_empty();
    }
    array(txn, map, "content").is_some_and(|list| maps(txn, &list).iter().all(|m| is_void(txn, m)))
}

fn read_list<T: ReadTxn>(
    txn: &T,
    list: &ArrayRef,
    parent: &Node,
    start: usize,
    out: &mut Vec<Item>,
) {
    let mut shown = maps(txn, list);
    shown.retain(|map| !is_void(txn, map));
    if shown.is_empty() && parent.child_count() == 1 && parent.child(0).content_size() == 0 {
        // All that was in it is gone: the editor shows an empty paragraph nothing stands for.
        return;
    }
    assert_eq!(
        shown.len(),
        parent.child_count(),
        "{}",
        node_to_html(parent)
    );
    let mut at = start;
    for (i, map) in shown.iter().enumerate() {
        read_block(txn, map, parent.child(i), at, out);
        at += parent.child(i).node_size();
    }
}

/// Where in `text` each character is that the editor shows. A code block shows no picture,
/// though its text may hold one from before it was code.
fn shown_offsets<T: ReadTxn>(txn: &T, text: &TextRef, is_code: bool) -> Vec<u32> {
    let mut out = Vec::new();
    let mut at = 0;
    for chunk in text.diff(txn, YChange::identity) {
        let Out::Any(Any::String(letters)) = chunk.insert else {
            panic!("{:?} is no text", chunk.insert);
        };
        let atom = chunk.attributes.as_ref().and_then(|a| a.get("@atom"));
        let is_picture = matches!(atom, Some(Any::Map(atom))
            if atom.get("@type") == Some(&Any::from("image")));
        for letter in letters.chars() {
            if !(is_code && is_picture && letter == '\u{FFFC}') {
                out.push(at);
            }
            at += letter.len_utf16() as u32;
        }
    }
    out
}

fn read_block<T: ReadTxn>(txn: &T, map: &MapRef, node: &Node, at: usize, out: &mut Vec<Item>) {
    out.push(Item {
        id: id_of(map),
        at,
        is_inline: false,
        what: format!("{} {:?}", node.type_name(), node.attrs()),
    });
    if let Some(Out::YText(text)) = map.get(txn, "text") {
        let mut shown = shown_offsets(txn, &text, node.type_name() == "code_block").into_iter();
        let mut pos = at + 1;
        for i in 0..node.child_count() {
            let child = node.child(i);
            let letters: Vec<String> = match child.text() {
                Some(text) => text.chars().map(String::from).collect(),
                // A block made code shows its breaks as the ends of its lines.
                None if child.type_name() == "hard_break" => vec!["\n".into()],
                None => vec![format!(
                    "\u{FFFC} {} {:?}",
                    child.type_name(),
                    child.attrs()
                )],
            };
            for letter in letters {
                let offset = shown.next().expect("the text has every letter shown");
                let place = text.sticky_index(txn, offset, Assoc::After).unwrap();
                out.push(Item {
                    id: *place.id().unwrap(),
                    at: pos,
                    is_inline: true,
                    what: format!("{letter} {:?}", child.marks()),
                });
                pos += 1;
            }
        }
        assert_eq!(shown.next(), None, "{}", node_to_html(node));
    } else if let Some(list) = array(txn, map, "content") {
        read_list(txn, &list, node, at + 1, out);
    } else if array(txn, map, "rows").is_some() {
        let cols = lines(txn, map, "cols");
        let mut row_at = at + 1;
        for (r, row) in lines(txn, map, "rows").iter().enumerate() {
            let shown = node.child(r);
            out.push(Item {
                id: id_of(row),
                at: row_at,
                is_inline: false,
                what: "row".into(),
            });
            let Some(Out::YMap(cells)) = row.get(txn, "cells") else {
                panic!("a row without cells");
            };
            let mut cell_at = row_at + 1;
            for (c, col) in cols.iter().enumerate() {
                let Some(Out::Any(Any::String(id))) = col.get(txn, "id") else {
                    panic!("a column without an id");
                };
                if let Some(Out::YMap(cell)) = cells.get(txn, &id) {
                    read_block(txn, &cell, shown.child(c), cell_at, out);
                }
                cell_at += shown.child(c).node_size();
            }
            row_at += shown.node_size();
        }
    }
}

/// Where the innermost cell around `pos` starts.
pub(super) fn cell_around(doc: &Node, pos: usize) -> Option<usize> {
    let at = doc.resolve(Pos(pos)).unwrap();
    let is_cell = |depth: &usize| at.node(*depth).type_name().contains("cell");
    (1..=at.depth()).rev().find(is_cell).map(|d| at.start(d))
}

/// The first difference between what `was` held in the old document and what `is` holds in
/// the new one: something put in, taken out, changed or written again.
pub(super) fn difference(
    old: &[Item],
    new: &[Item],
    was: (usize, usize),
    is: (usize, usize),
) -> Option<String> {
    fn held(items: &[Item], (from, to): (usize, usize)) -> Vec<&Item> {
        let is_held = |item: &&Item| from <= item.at && item.at < to;
        items.iter().filter(is_held).collect()
    }
    let (old, new) = (held(old, was), held(new, is));
    let same = |i: usize| match (old.get(i), new.get(i)) {
        (Some(old), Some(new)) => old.id == new.id && old.what == new.what,
        _ => false,
    };
    let at = (0..old.len().max(new.len())).find(|i| !same(*i))?;
    Some(format!("{:?} was {:?}", new.get(at), old.get(at)))
}

/// Where the first and the last letter of the selection are now, if it began right before a
/// letter and ended right after one, and both are still there.
pub(super) fn ends_now(
    old: &[Item],
    new: &[Item],
    (from, to): (usize, usize),
) -> Option<(usize, usize)> {
    let now = |at: usize| {
        let letter = old.iter().find(|item| item.is_inline && item.at == at)?;
        new.iter().find(|item| item.id == letter.id)
    };
    let (first, last) = (now(from)?.at, now(to - 1)?.at + 1);
    (first < last).then_some((first, last))
}

/// Bold, another attribute of a picture or an embed, or what `edit` does.
pub(super) fn any_edit(
    peer: &mut Peer,
    roll: &mut dyn FnMut(usize) -> usize,
    fresh: &mut dyn FnMut(usize) -> String,
) {
    let mut atoms = Vec::new();
    let doc = peer.state.doc.clone();
    doc.nodes_between(0, doc.content_size(), &mut |node, at, _| {
        match node.type_name() {
            "embed" => atoms.push((at, "data-id")),
            "image" => atoms.push((at, "alt")),
            _ => {}
        }
        true
    });
    match roll(8) {
        0 => {
            let held = blocks(&doc);
            let (start, text) = &held[roll(held.len())];
            let len = text.chars().count();
            let from = roll(len + 1);
            peer.select(start + from, start + (from + 1 + roll(3)).min(len));
            if let Some(next) = peer.state.run("toggleBold") {
                peer.commit(next);
            }
        }
        1 if !atoms.is_empty() => {
            let (at, attr) = atoms[roll(atoms.len())];
            let value = AttrValue::from(["1", "2", "3"][roll(3)]);
            peer.edit(|tr| {
                tr.step(Box::new(SetNodeAttrStep::new(at, attr, value)))
                    .unwrap();
            });
        }
        _ => edit(peer, roll, fresh),
    }
}

/// A document with something of every kind in it.
pub(super) fn mixed() -> String {
    r#"<h1>ab ab</h1><p>ab ab ab ab</p><p>ab ab ab ab</p><p></p><p>ab<img src="a.png">ab</p>
    <div data-pm-type="embed" data-id="7"></div><p>ab</p><ul><li><p>ab ab</p></li><li>
    <p>ab ab</p></li></ul><hr><blockquote><p>ab ab</p><p>ab</p></blockquote><table><tbody>
    <tr><td><p>ab ab ab</p><p>ab</p></td><td><p>ab</p></td></tr></tbody></table><p>ab ab</p>"#
        .lines()
        .map(str::trim)
        .collect()
}

#[test]
fn a_selection_holds_just_what_it_held_before_an_update() {
    let (mut kept, mut elsewhere, mut lost, mut updates) = (0, 0, 0, 0);
    let mut bad = Vec::new();
    for seed in 1..=100 {
        let mut roll = roller(seed);
        let mut letters = roller(seed + 1000);
        let mut fresh = |n: usize| -> String {
            (0..n)
                .map(|_| ['a', 'b', ' ', '\u{1f600}'][letters(4)])
                .collect()
        };
        let mut peers = peers(&mixed(), 2 + seed % 2);
        for round in 0..12 {
            for who in 0..peers.len() {
                for _ in 0..roll(3) {
                    any_edit(&mut peers[who], &mut roll, &mut fresh);
                }
                let held = blocks(&peers[who].state.doc);
                let first = roll(held.len());
                let last = (first + [0, 0, 1, 2, held.len()][roll(5)]).min(held.len() - 1);
                let mut place =
                    |(start, text): &(usize, String)| start + roll(text.chars().count() + 1);
                let (a, b) = (place(&held[first]), place(&held[last]));
                let ends = if roll(2) == 0 { (a, b) } else { (b, a) };
                peers[who].select(ends.0, ends.1);
                let was = (a.min(b), a.max(b));
                let is_text = matches!(peers[who].state.selection, Selection::Text(_));
                if !is_text || was.0 == was.1 {
                    continue;
                }
                let (old_doc, old) = (peers[who].state.doc.clone(), items(&peers[who]));
                let from = (who + 1 + roll(peers.len() - 1)) % peers.len();
                take(&mut peers, who, from);
                let state = &peers[who].state;
                let new = items(&peers[who]);
                updates += 1;
                let is = (state.selection.from().0, state.selection.to().0);
                let what = |why: String| {
                    format!(
                        "seed {seed}/{round}: {was:?} is {is:?}: {why}\n  {}\n  {}",
                        node_to_html(&old_doc),
                        node_to_html(&state.doc)
                    )
                };
                if is.0 != is.1 {
                    kept += 1;
                    elsewhere += usize::from(old_doc != state.doc);
                    if let Some(why) = difference(&old, &new, was, is) {
                        bad.push(what(why));
                    }
                } else if let Some(now) = ends_now(&old, &new, was)
                    && cell_around(&state.doc, now.0) == cell_around(&state.doc, now.1)
                    && difference(&old, &new, was, now).is_none()
                {
                    lost += 1;
                    println!("{}", what(format!("could be {now:?}")));
                }
            }
        }
    }
    println!("{updates} updates, {kept} kept ({elsewhere} of a changed document), {lost} lost");
    let shown = bad[..bad.len().min(6)].join("\n");
    assert!(bad.is_empty(), "{} bad: {shown}", bad.len());
    assert!(elsewhere > updates / 5, "{elsewhere} kept of {updates}");
    // Changed and changed back in one update.
    assert!(lost * 50 < updates, "{lost} lost of {updates}");
}
