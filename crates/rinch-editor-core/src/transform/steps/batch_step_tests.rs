//! Tests for [`BatchStep`](super::BatchStep) (`batch_step.rs`).

use super::*;
use crate::model::Attrs;
use crate::schema::Schema;
use crate::transform::step_map::Mapping;
use crate::transform::steps::ReplaceStep;

/// xorshift64*: deterministic, no dependency.
struct Rng(u64);
impl Rng {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 >> 12;
        self.0 ^= self.0 << 25;
        self.0 ^= self.0 >> 27;
        self.0.wrapping_mul(0x2545_f491_4f6c_dd1d)
    }
    fn below(&mut self, n: usize) -> usize {
        (self.next() % n as u64) as usize
    }
}

fn para(s: &Schema, text: &str) -> Node {
    let content = if text.is_empty() {
        Fragment::empty()
    } else {
        Fragment::from_node(s.text(text).unwrap())
    };
    s.branch("paragraph", content).unwrap()
}

fn cell(s: &Schema, text: &str) -> Node {
    s.create_node(
        "table_cell",
        Attrs::new(),
        Fragment::from_node(para(s, text)),
    )
    .unwrap()
}

/// Paragraphs, a heading, a list and a table: nodes at several depths.
fn doc(s: &Schema, rng: &mut Rng) -> Node {
    let mut blocks = Vec::new();
    for b in 0..1 + rng.below(4) {
        match rng.below(4) {
            0 => blocks.push(para(s, &"ab".repeat(rng.below(3)))),
            1 => blocks.push(
                s.create_node(
                    "heading",
                    Attrs::from_iter([("level", AttrValue::Int(1))]),
                    Fragment::from_node(s.text("h").unwrap()),
                )
                .unwrap(),
            ),
            2 => {
                let item = s
                    .create_node(
                        "list_item",
                        Attrs::new(),
                        Fragment::from_node(para(s, "li")),
                    )
                    .unwrap();
                blocks.push(
                    s.create_node("bullet_list", Attrs::new(), Fragment::from_node(item))
                        .unwrap(),
                )
            }
            _ => {
                let rows = (0..1 + rng.below(3))
                    .map(|r| {
                        let cells = (0..1 + rng.below(3))
                            .map(|c| cell(s, if (r + c + b) % 2 == 0 { "x" } else { "" }))
                            .collect();
                        s.create_node("table_row", Attrs::new(), Fragment::from_children(cells))
                            .unwrap()
                    })
                    .collect();
                blocks.push(
                    s.create_node("table", Attrs::new(), Fragment::from_children(rows))
                        .unwrap(),
                )
            }
        }
    }
    s.branch("doc", Fragment::from_children(blocks)).unwrap()
}

/// Random disjoint edits of `doc`, adjacent ones included.
fn edits(s: &Schema, rng: &mut Rng, doc: &Node) -> Vec<BatchEdit> {
    let size = doc.content_size();
    let mut points: Vec<usize> = (0..2 * (1 + rng.below(4)))
        .map(|_| rng.below(size + 1))
        .collect();
    points.sort_unstable();
    let mut out = Vec::new();
    for pair in points.chunks(2) {
        let (from, mut to) = (pair[0], pair[1]);
        if rng.below(3) == 0 {
            to = from;
        }
        let content = match rng.below(5) {
            0 => Fragment::from_node(s.text("zz").unwrap()),
            1 => Fragment::from_node(para(s, "p")),
            2 => Fragment::from_node(cell(s, "c")),
            _ => Fragment::empty(),
        };
        if rng.below(4) == 0 {
            out.push(BatchEdit::SetAttr {
                pos: from,
                attr: "level".into(),
                value: Some(AttrValue::Int(2)),
            });
        } else {
            out.push(BatchEdit::replace(from, to, content));
        }
    }
    out
}

/// The edits one at a time from the last position to the first: what a
/// batch means.
fn one_at_a_time(doc: &Node, step: &BatchStep) -> Result<(Node, Mapping), StepError> {
    let mut steps: Vec<(usize, bool, Box<dyn Step>)> = Vec::new();
    for (i, r) in step.reps.iter().enumerate() {
        steps.push((
            r.from,
            false,
            Box::new(ReplaceStep::new(r.from, r.to, r.slice.clone())),
        ));
        let _ = i;
    }
    for a in &step.attrs {
        steps.push((
            a.pos,
            true,
            Box::new(SetNodeAttrStep {
                pos: a.pos,
                attr: a.attr.clone(),
                value: a.value.clone(),
            }),
        ));
    }
    // Descending position; at one position an attribute change first,
    // then the replaces from last to first.
    let n_reps = step.reps.len();
    let mut order: Vec<usize> = (0..steps.len()).collect();
    order.sort_by(|&x, &y| {
        let kx = (steps[x].0, steps[x].1, if x < n_reps { x } else { 0 });
        let ky = (steps[y].0, steps[y].1, if y < n_reps { y } else { 0 });
        ky.cmp(&kx)
    });
    let mut doc = doc.clone();
    let mut mapping = Mapping::new();
    for i in order {
        doc = steps[i].2.apply(&doc)?;
        mapping.append_map(steps[i].2.get_map());
    }
    Ok((doc, mapping))
}

/// The edits as separate steps, each mapped over `over` on its own (the
/// steps that map to nothing dropped), applied to `doc` (the document
/// `over` leads to) from the last position to the first. Mapping keeps
/// the order of positions, so the order is the original one.
fn sequence_mapped(doc: &Node, step: &BatchStep, over: &Mapping) -> Result<Node, StepError> {
    type Keyed = ((usize, bool, usize), Box<dyn Step>);
    let mut keyed: Vec<Keyed> = Vec::new();
    for (i, r) in step.reps.iter().enumerate() {
        let s = ReplaceStep::new(r.from, r.to, r.slice.clone());
        keyed.push(((r.from, false, i), Box::new(s)));
    }
    for a in &step.attrs {
        let s = SetNodeAttrStep {
            pos: a.pos,
            attr: a.attr.clone(),
            value: a.value.clone(),
        };
        keyed.push(((a.pos, true, 0), Box::new(s)));
    }
    keyed.sort_by_key(|k| std::cmp::Reverse(k.0));
    let mut doc = doc.clone();
    for (_, s) in keyed {
        if let Some(m) = s.map(over) {
            doc = m.apply(&doc)?;
        }
    }
    Ok(doc)
}

/// A batch applies as its edits one at a time, maps positions as they
/// did, inverts, and shares the subtrees it does not edit.
#[test]
fn a_batch_is_its_edits_one_at_a_time() {
    let s = Schema::starter_kit();
    let mut rng = Rng(0x1200_ba7c_0000_0001);
    let (mut same, mut stricter, mut refused, mut mapped) = (0, 0, 0, 0);
    for case in 0..20000 {
        let doc = doc(&s, &mut rng);
        let Ok(step) = BatchStep::new(edits(&s, &mut rng, &doc)) else {
            refused += 1;
            continue;
        };
        let got = step.apply(&doc);
        match (got, one_at_a_time(&doc, &step)) {
            (Ok(g), Ok((w, mapping))) => {
                assert!(g == w, "case {case}: {step:?}\n got {g:?}\n want {w:?}");
                let map = step.get_map();
                for p in 0..=doc.content_size() {
                    for a in [-1, 1] {
                        assert_eq!(
                            map.map(p, a),
                            mapping.map(p, a),
                            "case {case}: {p} {a} {step:?}"
                        );
                    }
                }
                let inv = step.invert(&doc);
                let back = inv.apply(&g).unwrap_or_else(|e| {
                    panic!("case {case}: {e} {step:?} inverse {inv:?} doc {doc:?}")
                });
                assert!(back == doc, "case {case}: invert {step:?}");
                same += 1;
                // Mapped over another change (a random deletion), the
                // batch makes the document its edits make as separate
                // steps mapped one by one, wherever both apply.
                let size = doc.content_size();
                let x = rng.below(size + 1);
                let y = (x + rng.below(5)).min(size);
                let other = ReplaceStep::new(x, y, Slice::empty());
                if let Ok(doc1) = other.apply(&doc) {
                    let mut over = Mapping::new();
                    over.append_map(other.get_map());
                    let seq = sequence_mapped(&doc1, &step, &over);
                    match (step.map(&over), seq) {
                        (Some(m), Ok(w)) => {
                            let got = m.apply(&doc1).unwrap_or_else(|e| {
                                panic!("case {case}: {m:?} refused ({e}); the edits apply")
                            });
                            assert!(
                                got == w,
                                "case {case}: mapped over {x}..{y}: {step:?}\n \
                                 as {m:?}\n got {got:?}\n want {w:?}"
                            );
                            mapped += 1;
                        }
                        (None, Ok(w)) => assert!(
                            w == doc1,
                            "case {case}: the batch mapped over {x}..{y} to nothing, \
                             where its edits change the document: {step:?}"
                        ),
                        _ => {}
                    }
                }
            }
            // The batch checks each node's content once, on the result;
            // one at a time can pass through an invalid state.
            (Ok(_), Err(_)) => stricter += 1,
            (Err(_), Ok((w, _))) => {
                panic!("case {case}: the batch refused {step:?}, giving {w:?}")
            }
            (Err(_), Err(_)) => refused += 1,
        }
    }
    eprintln!(
        "same {same} (mapped {mapped}), one at a time refused {stricter}, \
         both refused {refused}"
    );
    assert!(same > 2000, "positive control: {same}");
    assert!(mapped > 600, "positive control: {mapped} mapped");
}

#[test]
fn inserts_at_one_position_keep_their_order_and_merge() {
    let s = Schema::starter_kit();
    let doc = s
        .branch(
            "doc",
            Fragment::from_children(vec![para(&s, "a"), para(&s, "b")]),
        )
        .unwrap();
    let step = BatchStep::new(vec![
        BatchEdit::insert(3, Fragment::from_node(para(&s, "1"))),
        BatchEdit::delete(4, 5),
        BatchEdit::insert(3, Fragment::from_node(para(&s, "2"))),
    ])
    .unwrap();
    // The two inserts are one range; the deletion (the text "b") its own.
    assert_eq!(step.len(), 2);
    let got = step.apply(&doc).unwrap();
    let texts: Vec<String> = got
        .content()
        .children()
        .iter()
        .map(|p| {
            p.content()
                .maybe_child(0)
                .and_then(Node::text)
                .unwrap_or("")
                .to_string()
        })
        .collect();
    assert_eq!(texts, ["a", "1", "2", ""]);
    // The inserts map their point as one after the other did.
    assert_eq!(step.get_map().map(3, -1), 3);
    assert_eq!(step.get_map().map(3, 1), 9);
    assert_eq!(step.get_map().map(4, -1), 10);
    // Deletions end to end are one range, and map as two did.
    let del = BatchStep::new(vec![BatchEdit::delete(0, 3), BatchEdit::delete(3, 6)]).unwrap();
    assert_eq!(del.len(), 1);
    assert!(del.get_map().map_result(3, -1).deleted());
}

#[test]
fn overlaps_and_attributes_on_replaced_nodes_are_refused() {
    assert!(BatchStep::new(vec![BatchEdit::delete(2, 5), BatchEdit::delete(4, 6)]).is_err());
    let p = || Fragment::from_node(para(&Schema::starter_kit(), "p"));
    // Meeting end to end: only inserts at a point, or deletions.
    assert!(BatchStep::new(vec![BatchEdit::delete(2, 5), BatchEdit::insert(5, p())]).is_err());
    assert!(BatchStep::new(vec![BatchEdit::insert(2, p()), BatchEdit::delete(2, 5)]).is_err());
    assert!(BatchStep::new(vec![BatchEdit::replace(2, 5, p()), BatchEdit::delete(5, 6)]).is_err());
    assert!(BatchStep::new(vec![BatchEdit::delete(2, 5), BatchEdit::delete(5, 6)]).is_ok());
    assert!(BatchStep::new(vec![BatchEdit::delete(5, 2)]).is_err());
    let attr = |pos| BatchEdit::set_attr(pos, "level", AttrValue::Int(2));
    assert!(BatchStep::new(vec![BatchEdit::delete(2, 5), attr(2)]).is_err());
    assert!(BatchStep::new(vec![BatchEdit::delete(2, 5), attr(4)]).is_err());
    // At the end of a deleted range, or under an insert, the node stays.
    assert!(BatchStep::new(vec![BatchEdit::delete(2, 5), attr(5)]).is_ok());
    assert!(BatchStep::new(vec![BatchEdit::insert(2, Fragment::empty()), attr(2)]).is_ok());
}

/// An attribute change names the node that started at its position, not
/// what an insert there put before it.
#[test]
fn an_attribute_change_names_the_original_node() {
    let s = Schema::starter_kit();
    let heading = s
        .create_node(
            "heading",
            Attrs::from_iter([("level", AttrValue::Int(1))]),
            Fragment::from_node(s.text("h").unwrap()),
        )
        .unwrap();
    let doc = s
        .branch("doc", Fragment::from_node(heading.clone()))
        .unwrap();
    let other = s
        .create_node(
            "heading",
            Attrs::from_iter([("level", AttrValue::Int(5))]),
            Fragment::empty(),
        )
        .unwrap();
    for edits in [
        vec![
            BatchEdit::set_attr(0, "level", AttrValue::Int(3)),
            BatchEdit::insert(0, Fragment::from_node(other.clone())),
        ],
        vec![
            BatchEdit::insert(0, Fragment::from_node(other.clone())),
            BatchEdit::set_attr(0, "level", AttrValue::Int(3)),
        ],
    ] {
        let got = BatchStep::new(edits).unwrap().apply(&doc).unwrap();
        let levels: Vec<_> = got
            .content()
            .children()
            .iter()
            .map(|h| h.attrs().get_int("level"))
            .collect();
        assert_eq!(levels, [Some(5), Some(3)]);
    }
}

/// Mapped over a change before them, the edits move with it; mapped over
/// the deletion of a replaced range, that replace is dropped.
#[test]
fn a_batch_maps_over_other_changes() {
    let step = BatchStep::new(vec![
        BatchEdit::delete(10, 12),
        BatchEdit::set_attr(20, "level", AttrValue::Int(2)),
    ])
    .unwrap();
    let mut over = Mapping::new();
    over.append_map(StepMap::new(vec![0, 0, 3]));
    let moved = step.map(&over).unwrap();
    let moved = moved.as_any().downcast_ref::<BatchStep>().unwrap();
    assert_eq!(
        moved,
        &BatchStep::new(vec![
            BatchEdit::delete(13, 15),
            BatchEdit::set_attr(23, "level", AttrValue::Int(2)),
        ])
        .unwrap()
    );
    let mut gone = Mapping::new();
    gone.append_map(StepMap::new(vec![9, 4, 0]));
    let kept = step.map(&gone).unwrap();
    let kept = kept.as_any().downcast_ref::<BatchStep>().unwrap();
    assert_eq!(
        kept,
        &BatchStep::new(vec![BatchEdit::set_attr(16, "level", AttrValue::Int(2))]).unwrap()
    );
}

/// #1940: two of an inverse's inserts that a later deletion brings to meet
/// become one range of the mapped step; a position the original deleted in
/// the second is recovered after the first's content, not inside it.
#[test]
fn mapped_range_index_recovers_into_a_merged_range() {
    let s = Schema::starter_kit();
    let text = |t: &str| Slice::from_fragment(Fragment::from_node(s.text(t).unwrap()));
    // The original deleted 2..5 and 8..10; its inverse puts them back.
    let forward = StepMap::new(vec![2, 3, 0, 8, 2, 0]);
    let inverse = BatchStep::new(vec![
        BatchEdit::Replace {
            from: 2,
            to: 2,
            slice: text("abc"),
        },
        BatchEdit::Replace {
            from: 5,
            to: 5,
            slice: text("de"),
        },
    ])
    .unwrap();
    // A peer deleted what lay between the two points.
    let peer = StepMap::new(vec![2, 3, 0]);
    let mut after = Mapping::new();
    after.append_map(peer.clone());
    let index = inverse.mapped_range_index(&after);
    assert_eq!(index, vec![Some((0, 0)), Some((0, 3))]);
    let mapped = inverse.map(&after).expect("the inserts map");
    assert_eq!(mapped.get_map().ranges(), &[2, 0, 5]);

    let mut m = Mapping::new();
    m.append_map(forward);
    m.append_map(peer);
    m.append_map_mirrored(mapped.get_map().with_mirror_index(index), 0);
    // 9 is the second char of the second deleted range: "e".
    assert_eq!(m.map(9, 1), 2 + 3 + 1);
    // 3 is the second char of the first: "b".
    assert_eq!(m.map(3, 1), 2 + 1);
}
