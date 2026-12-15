//! The seeded random differential: random documents, stylesheet subsets and
//! mutation sequences, each step checked against a fresh document.

use super::*;

// ── Random differential ────────────────────────────────────────────────────

pub(super) struct Rng(pub(super) u64);

impl Rng {
    pub(super) fn next(&mut self) -> u64 {
        // xorshift64*
        self.0 ^= self.0 >> 12;
        self.0 ^= self.0 << 25;
        self.0 ^= self.0 >> 27;
        self.0.wrapping_mul(0x2545_F491_4F6C_DD1D)
    }
    pub(super) fn below(&mut self, n: usize) -> usize {
        (self.next() % n as u64) as usize
    }
    pub(super) fn pick<T: Copy>(&mut self, xs: &[T]) -> T {
        xs[self.below(xs.len())]
    }
}

const CLASSES: &[&str] = &["a", "b", "c", "d", "e"];
const TAGS: &[&str] = &["div", "span", "li", "input", "fieldset", "p"];

/// Whether an element of `tag` may be put under a `parent_tag` element: no
/// children for an `<input>`, and no blocks inside a `<span>`.
fn may_nest(parent_tag: &str, tag: &str) -> bool {
    parent_tag != "input" && (parent_tag != "span" || matches!(tag, "span" | "input"))
}

fn contains_block(s: &Spec, id: usize) -> bool {
    let mut sub = vec![];
    s.subtree(id, &mut sub);
    sub.iter()
        .any(|i| !matches!(s.els[i].tag, "span" | "input"))
}

pub(super) fn random_spec(rng: &mut Rng) -> Spec {
    let mut s = Spec::new();
    let n = 4 + rng.below(8);
    for _ in 0..n {
        let tag = rng.pick(TAGS);
        let parents: Vec<usize> = s
            .els
            .keys()
            .copied()
            .filter(|&p| may_nest(s.els[&p].tag, tag))
            .collect();
        let p = rng.pick(&parents);
        let idx = rng.below(4);
        let mut classes = vec![];
        for &c in CLASSES {
            if c != "e" && rng.below(3) == 0 {
                classes.push(c);
            }
        }
        let id = s.add(p, idx, tag, &classes);
        if rng.below(4) == 0 {
            s.els.get_mut(&id).unwrap().text = Some(if rng.below(2) == 0 {
                String::new()
            } else {
                "t".into()
            });
        }
    }
    s
}

pub(super) fn random_op(rng: &mut Rng, s: &Spec) -> Op {
    let ids: Vec<usize> = s.els.keys().copied().filter(|&i| i != 0).collect();
    if ids.len() < 2 {
        return Op::Insert {
            parent: 0,
            index: rng.below(4),
            tag: rng.pick(TAGS),
            classes: vec![rng.pick(CLASSES)],
        };
    }
    let any = |rng: &mut Rng| rng.pick(&ids);
    match rng.below(12) {
        0 | 1 => Op::ToggleClass(any(rng), rng.pick(CLASSES)),
        2 => Op::SetAttr(any(rng), "data-x", rng.pick(&["1", "2", "y", "Y", "12"])),
        3 => Op::RemoveAttr(any(rng), rng.pick(&["data-x", "id", "checked", "disabled"])),
        4 => Op::SetAttr(any(rng), "id", rng.pick(&["i1", "i2", "i3"])),
        5 => Op::SetAttr(any(rng), rng.pick(&["checked", "disabled"]), ""),
        6 => {
            let tag = rng.pick(TAGS);
            let parents: Vec<usize> = s
                .els
                .keys()
                .copied()
                .filter(|&p| may_nest(s.els[&p].tag, tag))
                .collect();
            Op::Insert {
                parent: rng.pick(&parents),
                index: rng.below(4),
                tag,
                classes: vec![rng.pick(CLASSES)],
            }
        }
        7 if ids.len() > 2 => Op::Remove(any(rng)),
        8 if ids.len() > 2 => {
            let node = any(rng);
            let mut sub = vec![];
            s.subtree(node, &mut sub);
            let parents: Vec<usize> = s
                .els
                .keys()
                .copied()
                .filter(|p| {
                    !sub.contains(p)
                        && s.els[p].tag != "input"
                        && (s.els[p].tag != "span" || !contains_block(s, node))
                })
                .collect();
            Op::Move {
                node,
                parent: rng.pick(&parents),
                index: rng.below(4),
            }
        }
        9 => Op::Hover(if rng.below(4) == 0 {
            None
        } else {
            Some(any(rng))
        }),
        10 => {
            if rng.below(2) == 0 {
                Op::Focus(if rng.below(3) == 0 {
                    None
                } else {
                    Some(any(rng))
                })
            } else {
                Op::Active(if rng.below(3) == 0 {
                    None
                } else {
                    Some(any(rng))
                })
            }
        }
        _ => Op::SetText(any(rng), rng.pick(&["", "t"])),
    }
}

/// Seeded random documents and mutation sequences; every step compared with a
/// fresh document. Deterministic: the seeds are fixed, and a failure names the
/// seed, the step and the op.
#[test]
fn random_mutation_sequences_match_a_fresh_document() {
    let seeds: u64 = std::env::var("RINCH_TWIN_SEEDS")
        .ok()
        .and_then(|s| s.parse().ok())
        .unwrap_or(20);
    let first: u64 = std::env::var("RINCH_TWIN_FIRST_SEED")
        .ok()
        .and_then(|s| s.parse().ok())
        .unwrap_or(1);
    for seed in first..=seeds {
        let mut rng = Rng(0x9E37_79B9_7F4A_7C15 ^ seed.wrapping_mul(0x1000_0001));
        let mut spec = random_spec(&mut rng);
        let mut l = live(&spec);
        check_random(&spec, &l, &format!("seed {seed}: initial"));
        for step in 0..10 {
            let op = random_op(&mut rng, &spec);
            if std::env::var_os("RINCH_TWIN_DEBUG").is_some() {
                eprintln!("seed {seed} step {step}: {op:?}\n  spec before: {spec:?}");
            }
            apply(&mut spec, &mut l, &op);
            check_random(&spec, &l, &format!("seed {seed} step {step}: {op:?}"));
        }
    }
}

/// [`random_mutation_sequences_match_a_fresh_document`] with every move made
/// in place — no detach between the old position and the new one, which is
/// the path a keyed `for` reorder takes (#914). Same generator and seeds, so
/// every other op is the same.
#[test]
fn random_in_place_moves_match_a_fresh_document() {
    let seeds: u64 = std::env::var("RINCH_TWIN_SEEDS")
        .ok()
        .and_then(|s| s.parse().ok())
        .unwrap_or(20);
    let first: u64 = std::env::var("RINCH_TWIN_FIRST_SEED")
        .ok()
        .and_then(|s| s.parse().ok())
        .unwrap_or(1);
    let mut moves = 0;
    for seed in first..=seeds {
        let mut rng = Rng(0x9E37_79B9_7F4A_7C15 ^ seed.wrapping_mul(0x1000_0001));
        let mut spec = random_spec(&mut rng);
        let mut l = live(&spec);
        check_random(&spec, &l, &format!("seed {seed}: initial"));
        for step in 0..10 {
            let op = match random_op(&mut rng, &spec) {
                Op::Move {
                    node,
                    parent,
                    index,
                } => {
                    moves += 1;
                    Op::MoveInPlace {
                        node,
                        parent,
                        index,
                    }
                }
                op => op,
            };
            apply(&mut spec, &mut l, &op);
            check_random(&spec, &l, &format!("seed {seed} step {step}: {op:?}"));
        }
    }
    assert!(moves > 0, "positive control: no move was generated");
}

/// Run `ops` from `spec` as **one batch** — every op lands before a single
/// restyle — and check the twin after it.
#[track_caller]
fn batched_scenario(name: &str, mut spec: Spec, ops: &[Op]) {
    let mut l = live(&spec);
    check(&spec, &l, &format!("{name}: initial"));
    BATCH.with(|b| b.set(true));
    for op in ops {
        apply(&mut spec, &mut l, op);
    }
    BATCH.with(|b| b.set(false));
    l.doc.resolve_layout(800.0, 600.0);
    check(&spec, &l, &format!("{name}: after {ops:?}"));
}

/// #956: a change, a detaching move, and a second change that undoes the
/// first, all before one restyle. The first change snapshots the element;
/// the re-insertion cascades it on the spot (`resolve_inserted_subtree`)
/// **with** the first change; the second change found the old snapshot (one
/// per element per frame) and kept it, so the invalidator compared the final
/// state with the state before the first change, saw nothing, and left the
/// insertion's style — `.d:empty`'s padding and `:is(.b, .c) .d` on an element
/// that no longer has `.d`. Batched seed 531 of the random differential,
/// reduced: the element moves out of a child of its new parent, which leaves
/// the new parent's ancestor chain clean, so the insertion takes the
/// on-the-spot cascade. Pinned on the moved element, on a descendant of it,
/// and with attributes in place of the class; plus one frame whose changes do
/// not cancel (it passed before the fix too, and pins that forgetting the
/// snapshot keeps a net change).
#[test]
fn a_change_undone_after_a_detaching_move_restyles() {
    // container > div.b.d > div > X
    fn spec(x_tag: &'static str, x_classes: &[&'static str]) -> (Spec, usize, usize) {
        let mut s = Spec::new();
        let target = s.add(0, 0, "div", &["b", "d"]);
        let old = s.add(target, 0, "div", &[]);
        let x = s.add(old, 0, x_tag, x_classes);
        (s, target, x)
    }
    let mv = |x, target| Op::Move {
        node: x,
        parent: target,
        index: 1,
    };

    for tag in ["input", "div", "span"] {
        let (s, target, x) = spec(tag, &["b"]);
        batched_scenario(
            &format!("the moved <{tag}>"),
            s,
            &[
                Op::ToggleClass(x, "d"),
                mv(x, target),
                Op::ToggleClass(x, "d"),
            ],
        );
    }

    // The class toggled on a descendant of the moved element.
    let (mut s, target, x) = spec("div", &[]);
    let y = s.add(x, 0, "span", &["b"]);
    batched_scenario(
        "a descendant of the moved element",
        s,
        &[
            Op::ToggleClass(y, "d"),
            mv(x, target),
            Op::ToggleClass(y, "d"),
        ],
    );

    // No cancellation: `.a` comes and goes around the move, then `.d`, which
    // was there before the frame, is removed.
    let (s, target, x) = spec("div", &["b", "d"]);
    batched_scenario(
        "a class there before the frame",
        s,
        &[
            Op::ToggleClass(x, "a"),
            mv(x, target),
            Op::ToggleClass(x, "a"),
            Op::ToggleClass(x, "d"),
        ],
    );

    // Attributes (`[data-x]`, `[data-x="2"] .a`, `#i2`) set, moved, removed.
    let (mut s, target, x) = spec("div", &[]);
    s.add(x, 0, "span", &["a"]);
    batched_scenario(
        "attributes",
        s,
        &[
            Op::SetAttr(x, "data-x", "2"),
            Op::SetAttr(x, "id", "i2"),
            mv(x, target),
            Op::RemoveAttr(x, "data-x"),
            Op::RemoveAttr(x, "id"),
        ],
    );
}

/// An absolutely positioned box whose containing block is the initial one has
/// the viewport baked into its Taffy style; an ancestor that starts or stops
/// being a containing block (`position: relative` by class) moves it to its
/// parent's box and back, though nothing about the absolute box's own style
/// changed.
#[test]
fn an_ancestor_becoming_a_containing_block_resizes_an_absolute() {
    let mut s = Spec::new();
    let w = s.add(0, 0, "div", &[]);
    s.add(w, 0, "div", &["g"]);
    scenario(
        "containing block",
        s,
        &[
            Op::ToggleClass(w, "f"),
            Op::ToggleClass(w, "f"),
            Op::ToggleClass(0, "f"),
        ],
    );
}

/// The random differential with **several changes before each restyle**.
/// The one-op-per-resolve differential never exercises "one snapshot per
/// element per frame, taken from the state before the frame's *first*
/// change" — overwriting the snapshot's attributes on every change survived
/// it and dies here (review of #894, M6).
#[test]
fn batched_random_mutations_match_a_fresh_document() {
    let seeds: u64 = std::env::var("RINCH_TWIN_SEEDS")
        .ok()
        .and_then(|s| s.parse().ok())
        .unwrap_or(20);
    let first: u64 = std::env::var("RINCH_TWIN_FIRST_SEED")
        .ok()
        .and_then(|s| s.parse().ok())
        .unwrap_or(1);
    for seed in first..=seeds {
        let mut rng = Rng(0x9E37_79B9_7F4A_7C15 ^ seed.wrapping_mul(0x1000_0001) ^ 0xABCD);
        let mut spec = random_spec(&mut rng);
        let mut l = live(&spec);
        for step in 0..6 {
            BATCH.with(|b| b.set(true));
            let mut ops = vec![];
            for _ in 0..4 {
                let op = random_op(&mut rng, &spec);
                apply(&mut spec, &mut l, &op);
                ops.push(op);
            }
            BATCH.with(|b| b.set(false));
            l.doc.resolve_layout(800.0, 600.0);
            check_random(&spec, &l, &format!("seed {seed} step {step}: {ops:?}"));
        }
    }
}

/// The random differential over **random subsets of the stylesheet** (about a
/// quarter of the rules each), batched on half the seeds. With the whole sheet
/// a catch-all rule masks a gap: `[data-x]` made Stylo restyle any element
/// whose `data-x` changed, which hid that `content: attr(data-x)` did not
/// appear when the attribute was added (review of #894, D3).
#[test]
fn random_stylesheet_subsets_match_a_fresh_document() {
    let seeds: u64 = std::env::var("RINCH_TWIN_SEEDS")
        .ok()
        .and_then(|s| s.parse().ok())
        .unwrap_or(20);
    let rules: Vec<String> = CSS
        .lines()
        .map(|l| l.trim().to_string())
        .filter(|l| !l.is_empty())
        .collect();
    for seed in 1..=seeds {
        let mut rng = Rng(0x1234_5678 ^ seed.wrapping_mul(0x9E37_79B9));
        let mut chosen = vec![rules[0].clone()];
        for r in &rules[1..] {
            if rng.below(4) == 0 {
                chosen.push(r.clone());
            }
        }
        let sheet = chosen.join("\n");
        CSS_CUR.with(|c| *c.borrow_mut() = sheet.clone());
        let mut spec = random_spec(&mut rng);
        let mut l = live(&spec);
        let batched = rng.below(2) == 0;
        for step in 0..10 {
            BATCH.with(|b| b.set(batched));
            let op = random_op(&mut rng, &spec);
            apply(&mut spec, &mut l, &op);
            BATCH.with(|b| b.set(false));
            if !batched || step % 3 == 2 {
                l.doc.resolve_layout(800.0, 600.0);
                check_random(
                    &spec,
                    &l,
                    &format!("seed {seed} step {step}: {op:?}\nstylesheet:\n{sheet}"),
                );
            }
        }
    }
    CSS_CUR.with(|c| *c.borrow_mut() = CSS.to_string());
}

/// #956 (review of #1624): the class toggled on a **grandchild** of the moved
/// element, so the whole re-cascaded subtree forgets its snapshots, not just
/// the root and its children.
#[test]
fn a_change_undone_on_a_grandchild_of_a_moved_element_restyles() {
    let mut s = Spec::new();
    let target = s.add(0, 0, "div", &["b", "d"]);
    let old = s.add(target, 0, "div", &[]);
    let x = s.add(old, 0, "div", &[]);
    let m = s.add(x, 0, "div", &[]);
    let y = s.add(m, 0, "span", &["b"]);
    batched_scenario(
        "grandchild",
        s,
        &[
            Op::ToggleClass(y, "d"),
            Op::Move {
                node: x,
                parent: target,
                index: 1,
            },
            Op::ToggleClass(y, "d"),
        ],
    );
}
