//! Incremental restyling against a fresh document, for every kind of change a
//! selector can see.
//!
//! An attribute, class, id or interaction-state change is now invalidated by
//! Stylo's own invalidator (snapshot against the invalidation maps), and a
//! child-list change by the selector flags matching leaves on the parent
//! (`style_resolution/invalidation.rs`); the cascade then re-cascades a node's
//! children only when something they inherit moved (`resolve::child_cascade`).
//! Each of those is a way to restyle **less** than before, so each is a way to
//! leave a style stale. The oracle here is the twin one (`style_twin`): after
//! every change the incrementally restyled document must compute, node for
//! node and longhand for longhand, what a fresh document built directly in the
//! final state computes.
//!
//! The document is described by a [`Spec`] — a tree of elements with classes,
//! attributes, text and interaction state — which the fresh document is built
//! from in one pass (every element styled from scratch on insertion), while the
//! incremental one is mutated through the ordinary `DomDocument` verbs and
//! `update_hover` / `update_focus` / `update_active`.
//!
//! Two layers:
//! - named scenarios, one per selector shape × mutation that the previous
//!   invalidation got wrong or that the new one could plausibly get wrong;
//! - a seeded random differential over a stylesheet that covers descendant,
//!   child, `+`, `~`, `:nth-child(an+b)`, `:nth-child(… of S)`,
//!   `:nth-last-child`, `:first-/:last-/:only-child`, `:nth-of-type`,
//!   `:empty`, `:not()`, `:is()`, attribute operators and the `i` flag, ids,
//!   `:has()` and `@scope` (#3551),
//!   `:hover` / `:focus` / `:active`, `:checked` / `:disabled`, generated
//!   content through `attr()`, and inherited properties, under random class,
//!   attribute, id, text, insert, remove, move and state mutations.
//!
//! Every rule sets a custom property of its own (`--rN`), which the
//! fingerprint compares, so a rule that stopped (or started) matching shows up
//! even where it would change nothing visible.
//!
//! This file holds the stylesheet, the [`Spec`] model and the machinery that
//! applies an [`Op`] to both documents; the named scenarios are in `named.rs`,
//! the random differential in `random.rs`, and the documents built and
//! mutated before their first layout (#1247) in `pre_layout.rs`.

use crate::support::style_twin;

use std::cell::{Cell, RefCell};
use std::collections::BTreeMap;

use rinch_core::dom::{DomContent, DomTree, NodeId};
use rinch_dom::RinchDocument;
use style_twin::{assert_twin, assert_twin_opts};

mod named;
mod pre_layout;
mod random;

thread_local! {
    /// While set, [`apply`] does not resolve after its op: several changes
    /// land before one restyle, the way a frame's event handlers batch them.
    static BATCH: Cell<bool> = const { Cell::new(false) };
    /// The stylesheet documents are built with: [`CSS`], or a subset of it.
    static CSS_CUR: RefCell<String> = RefCell::new(CSS.to_string());
}

fn css() -> String {
    CSS_CUR.with(|c| c.borrow().clone())
}

const CSS: &str = r#"
    body { font-size: 16px; }
    .a { --r1: 1; }
    .a .b { --r2: 1; }
    .a > .b { --r3: 1; }
    .a + .b { --r4: 1; }
    .a ~ .c { --r5: 1; }
    :nth-child(2) { --r6: 1; }
    :nth-child(2n+1 of .b) { --r7: 1; }
    :nth-last-child(1) { --r8: 1; }
    :first-child { --r9: 1; }
    :last-child { --r10: 1; }
    :only-child { --r11: 1; }
    :empty { --r12: 1; }
    :not(.a) > .d { --r13: 1; }
    :is(.b, .c) .d { --r14: 1; }
    [data-x] { --r15: 1; }
    [data-x="2"] .a { --r16: 1; }
    [data-x^="1"] + * { --r17: 1; }
    [data-x="y" i] { --r18: 1; }
    #i1 .b { --r19: 1; }
    #i2 { --r20: 1; }
    .b:hover { --r21: 1; }
    .a:hover .c { --r22: 1; }
    :hover + .d { --r23: 1; }
    .c:focus { --r24: 1; }
    input:checked + .b { --r25: 1; }
    input:disabled ~ .c { --r26: 1; }
    :disabled { --r27: 1; }
    .a:active .b { --r28: 1; }
    span:nth-of-type(2) { --r29: 1; }
    li:last-of-type { --r30: 1; }
    :not(:first-child).b { --r31: 1; }
    .a:focus-within { --r32: 1; }
    .d { color: rgb(1, 2, 3); }
    .a.b { background-color: rgb(200, 0, 0); }
    .c .a { font-size: 20px; }
    .b { width: 2em; }
    .e { display: none; }
    .a::before { content: attr(data-x); }
    .c:hover { color: rgb(0, 90, 0); }
    .d:empty { padding-left: 3px; }
    .f { position: relative; width: 50px; }
    .g { position: absolute; left: 0; right: 0; top: 0; height: 5px; }
    .i { padding-top: 9px; }
    .j { padding-top: inherit; }
    .k .b { --r40: 1; }
    .a:has(> .b) { --r41: 1; }
    .c:has(+ .d) { --r42: 1; }
    .e:has(.d:hover) { --r43: 1; }
    .b:has(:empty) { --r44: 1; }
    .c:has(> .b:first-child) { --r45: 1; }
    .a:has(~ [data-x]) { --r46: 1; }
    .d:has(.a .c) span { --r47: 1; }
    @scope (.a) to (.c) { .b { --r48: 1; } }
    @scope (.e) { :scope > .d { --r49: 1; } }
    :nth-last-child(2 of .c) { --r50: 1; }
    .a:has(> .c:last-child) { --r51: 1; }
    .b:has(> :nth-child(2)) { --r52: 1; }
    .d:has(> .a:nth-last-child(2)) { --r53: 1; }
    .c:has(> span:only-of-type) { --r54: 1; }
"#;

/// One element of a [`Spec`].
#[derive(Clone, Debug)]
struct El {
    tag: &'static str,
    classes: Vec<&'static str>,
    attrs: BTreeMap<&'static str, String>,
    /// `Some(text)`: a text child first (possibly empty).
    text: Option<String>,
    children: Vec<usize>,
    parent: Option<usize>,
}

/// A document description: elements by spec id, `0` the container under
/// `<body>`, plus the interaction state.
#[derive(Clone, Debug, Default)]
struct Spec {
    els: BTreeMap<usize, El>,
    next: usize,
    hover: Option<usize>,
    focus: Option<usize>,
    active: Option<usize>,
}

impl Spec {
    fn new() -> Self {
        let mut s = Spec::default();
        s.els.insert(
            0,
            El {
                tag: "div",
                classes: vec![],
                attrs: BTreeMap::new(),
                text: None,
                children: vec![],
                parent: None,
            },
        );
        s.next = 1;
        s
    }

    fn add(
        &mut self,
        parent: usize,
        index: usize,
        tag: &'static str,
        classes: &[&'static str],
    ) -> usize {
        let id = self.next;
        self.next += 1;
        self.els.insert(
            id,
            El {
                tag,
                classes: classes.to_vec(),
                attrs: BTreeMap::new(),
                text: None,
                children: vec![],
                parent: Some(parent),
            },
        );
        let kids = &mut self.els.get_mut(&parent).unwrap().children;
        let index = index.min(kids.len());
        kids.insert(index, id);
        id
    }

    fn subtree(&self, id: usize, out: &mut Vec<usize>) {
        out.push(id);
        for &c in &self.els[&id].children {
            self.subtree(c, out);
        }
    }

    fn class_string(&self, id: usize) -> String {
        self.els[&id].classes.join(" ")
    }
}

/// A live document mirroring a spec, with the spec-id → node map.
struct Live {
    doc: RinchDocument,
    map: BTreeMap<usize, NodeId>,
    texts: BTreeMap<usize, NodeId>,
}

fn create(
    doc: &mut RinchDocument,
    spec: &Spec,
    id: usize,
    map: &mut BTreeMap<usize, NodeId>,
    texts: &mut BTreeMap<usize, NodeId>,
) -> NodeId {
    let el = &spec.els[&id];
    let n = doc.create_element(el.tag);
    if !el.classes.is_empty() {
        doc.set_attribute(n, "class", &spec.class_string(id));
    }
    for (k, v) in &el.attrs {
        doc.set_attribute(n, k, v);
    }
    map.insert(id, n);
    if let Some(t) = &el.text {
        let tn = doc.create_text(t);
        doc.append_child(n, tn);
        texts.insert(id, tn);
    }
    n
}

/// A fresh document built directly in `spec`'s final state: every element
/// created with its attributes and state, then inserted, so each is styled
/// from scratch.
fn fresh(spec: &Spec) -> RinchDocument {
    let mut doc = RinchDocument::new();
    doc.load_css(&css());
    let mut map = BTreeMap::new();
    let mut texts = BTreeMap::new();
    // Create every element first, then set state, then attach top-down, so
    // the state is in place before any element is first styled.
    let mut order = vec![];
    spec.subtree(0, &mut order);
    for &id in &order {
        create(&mut doc, spec, id, &mut map, &mut texts);
    }
    // Interaction state, along the would-be ancestor chains (the spec's).
    let spec_chain = |mut id: usize| {
        let mut out = vec![id];
        while let Some(p) = spec.els[&id].parent {
            out.push(p);
            id = p;
        }
        out
    };
    let html = doc.tree.html_id;
    let body = doc.tree.body_id;
    if let Some(h) = spec.hover {
        for id in spec_chain(h) {
            doc.tree.nodes[map[&id].0].is_hovered = true;
        }
        doc.tree.nodes[html].is_hovered = true;
        doc.tree.nodes[body].is_hovered = true;
        doc.tree.interaction.hovered_node = Some(map[&h].0);
    }
    if let Some(a) = spec.active {
        for id in spec_chain(a) {
            doc.tree.nodes[map[&id].0].is_active = true;
        }
        doc.tree.nodes[html].is_active = true;
        doc.tree.nodes[body].is_active = true;
        doc.tree.interaction.active_node = Some(map[&a].0);
    }
    if let Some(f) = spec.focus {
        doc.tree.nodes[map[&f].0].is_focused = true;
        doc.tree.interaction.focused_node = Some(map[&f].0);
    }
    fn attach(doc: &mut RinchDocument, spec: &Spec, id: usize, map: &BTreeMap<usize, NodeId>) {
        for &c in &spec.els[&id].children {
            doc.append_child(map[&id], map[&c]);
            attach(doc, spec, c, map);
        }
    }
    let body_n = doc.body();
    doc.append_child(body_n, map[&0]);
    attach(&mut doc, spec, 0, &map);
    doc.resolve_layout(800.0, 600.0);
    doc.resolve_layout(800.0, 600.0);
    doc
}

fn live(spec: &Spec) -> Live {
    let mut doc = RinchDocument::new();
    doc.load_css(&css());
    let mut map = BTreeMap::new();
    let mut texts = BTreeMap::new();
    let mut order = vec![];
    spec.subtree(0, &mut order);
    for &id in &order {
        create(&mut doc, spec, id, &mut map, &mut texts);
    }
    fn attach(doc: &mut RinchDocument, spec: &Spec, id: usize, map: &BTreeMap<usize, NodeId>) {
        for &c in &spec.els[&id].children {
            doc.append_child(map[&id], map[&c]);
            attach(doc, spec, c, map);
        }
    }
    let body_n = doc.body();
    doc.append_child(body_n, map[&0]);
    attach(&mut doc, spec, 0, &map);
    doc.resolve_layout(800.0, 600.0);
    doc.resolve_layout(800.0, 600.0);
    let mut l = Live { doc, map, texts };
    // Interaction state through the real entry points.
    if let Some(h) = spec.hover {
        let mut c = false;
        let n = l.map[&h].0;
        l.doc.update_hover(Some(n), &mut c);
    }
    if let Some(f) = spec.focus {
        let n = l.map[&f].0;
        l.doc.update_focus(Some(n));
    }
    if let Some(a) = spec.active {
        let n = l.map[&a].0;
        l.doc.update_active(Some(n));
    }
    l.doc.resolve_layout(800.0, 600.0);
    l
}

/// A change to apply to both the spec and the live document.
#[derive(Clone, Debug)]
enum Op {
    ToggleClass(usize, &'static str),
    SetAttr(usize, &'static str, &'static str),
    RemoveAttr(usize, &'static str),
    SetText(usize, &'static str),
    Insert {
        parent: usize,
        index: usize,
        tag: &'static str,
        classes: Vec<&'static str>,
    },
    Remove(usize),
    Move {
        node: usize,
        parent: usize,
        index: usize,
    },
    /// [`Op::Move`] without the detach: the node goes straight from one
    /// connected position to another through `insert_before` /
    /// `append_child`, the way a keyed `for` reorder moves a live row (#914).
    MoveInPlace {
        node: usize,
        parent: usize,
        index: usize,
    },
    Hover(Option<usize>),
    Focus(Option<usize>),
    Active(Option<usize>),
}

fn apply(spec: &mut Spec, l: &mut Live, op: &Op) {
    match op {
        Op::ToggleClass(id, c) => {
            let el = spec.els.get_mut(id).unwrap();
            if let Some(i) = el.classes.iter().position(|x| x == c) {
                el.classes.remove(i);
            } else {
                el.classes.push(c);
            }
            let s = spec.class_string(*id);
            if s.is_empty() {
                l.doc.remove_attribute(l.map[id], "class");
            } else {
                l.doc.set_attribute(l.map[id], "class", &s);
            }
        }
        Op::SetAttr(id, k, v) => {
            spec.els.get_mut(id).unwrap().attrs.insert(k, v.to_string());
            l.doc.set_attribute(l.map[id], k, v);
        }
        Op::RemoveAttr(id, k) => {
            spec.els.get_mut(id).unwrap().attrs.remove(k);
            l.doc.remove_attribute(l.map[id], k);
        }
        Op::SetText(id, t) => {
            let el = spec.els.get_mut(id).unwrap();
            let had = el.text.is_some();
            el.text = Some(t.to_string());
            if had {
                let tn = l.texts[id];
                l.doc.set_text_content(tn, t);
            } else {
                // A text child goes first, before any element child.
                let tn = l.doc.create_text(t);
                let n = l.map[id];
                match l.doc.tree.nodes[n.0]
                    .children
                    .iter()
                    .copied()
                    .find(|&c| !l.doc.tree.nodes[c].is_pseudo_element)
                {
                    Some(first) => l.doc.insert_before(n, tn, NodeId(first)),
                    None => l.doc.append_child(n, tn),
                }
                l.texts.insert(*id, tn);
            }
        }
        Op::Insert {
            parent,
            index,
            tag,
            classes,
        } => {
            let id = spec.add(*parent, *index, tag, classes);
            let n = create(&mut l.doc, spec, id, &mut l.map, &mut l.texts);
            insert_at(l, *parent, *index, n);
        }
        Op::Remove(id) => {
            let mut sub = vec![];
            spec.subtree(*id, &mut sub);
            for s in [&mut spec.hover, &mut spec.focus, &mut spec.active] {
                if s.is_some_and(|h| sub.contains(&h)) {
                    *s = None;
                }
            }
            // The live document keeps its (detached) hover/focus/active node;
            // clear them through the real entry points first, so both agree.
            clear_state_in(l, &sub);
            let p = spec.els[id].parent.unwrap();
            spec.els.get_mut(&p).unwrap().children.retain(|c| c != id);
            for s in &sub {
                spec.els.remove(s);
            }
            let n = l.map[id];
            l.doc.remove_node(n);
            for s in &sub {
                l.map.remove(s);
                l.texts.remove(s);
            }
        }
        Op::Move {
            node,
            parent,
            index,
        } => {
            let old = spec.els[node].parent.unwrap();
            spec.els
                .get_mut(&old)
                .unwrap()
                .children
                .retain(|c| c != node);
            spec.els.get_mut(node).unwrap().parent = Some(*parent);
            let kids = &mut spec.els.get_mut(parent).unwrap().children;
            let index = (*index).min(kids.len());
            kids.insert(index, *node);
            // The hovered / active chain moves with the node in both.
            let n = l.map[node];
            let sub = {
                let mut v = vec![];
                spec.subtree(*node, &mut v);
                v
            };
            clear_state_in(l, &sub);
            for s in [&mut spec.hover, &mut spec.focus, &mut spec.active] {
                if s.is_some_and(|h| sub.contains(&h)) {
                    *s = None;
                }
            }
            // Detach first so the index is the spec's.
            l.doc.remove_node(n);
            insert_at(l, *parent, index, n);
        }
        Op::MoveInPlace {
            node,
            parent,
            index,
        } => {
            let old = spec.els[node].parent.unwrap();
            spec.els
                .get_mut(&old)
                .unwrap()
                .children
                .retain(|c| c != node);
            spec.els.get_mut(node).unwrap().parent = Some(*parent);
            let kids = &mut spec.els.get_mut(parent).unwrap().children;
            let index = (*index).min(kids.len());
            kids.insert(index, *node);
            let n = l.map[node];
            let sub = {
                let mut v = vec![];
                spec.subtree(*node, &mut v);
                v
            };
            clear_state_in(l, &sub);
            for s in [&mut spec.hover, &mut spec.focus, &mut spec.active] {
                if s.is_some_and(|h| sub.contains(&h)) {
                    *s = None;
                }
            }
            // No detach: the reference is counted without the node itself,
            // which is the spec's index once the node has left its old slot.
            let p = l.map[parent];
            let element_kids: Vec<u64> = l.doc.tree.nodes[p.0]
                .children
                .iter()
                .copied()
                .filter(|&c| {
                    c != n.0
                        && l.doc.tree.nodes[c].is_element()
                        && !l.doc.tree.nodes[c].is_pseudo_element
                })
                .collect();
            match element_kids.get(index) {
                Some(&before) => l.doc.insert_before(p, n, NodeId(before)),
                None => l.doc.append_child(p, n),
            }
        }
        Op::Hover(h) => {
            spec.hover = *h;
            let mut c = false;
            let n = h.map(|h| l.map[&h].0);
            l.doc.update_hover(n, &mut c);
        }
        Op::Focus(f) => {
            spec.focus = *f;
            let n = f.map(|f| l.map[&f].0);
            l.doc.update_focus(n);
        }
        Op::Active(a) => {
            spec.active = *a;
            let n = a.map(|a| l.map[&a].0);
            l.doc.update_active(n);
        }
    }
    if !BATCH.with(|b| b.get()) {
        l.doc.resolve_layout(800.0, 600.0);
    }
}

/// Clear, through the real entry points, any interaction state held by a node
/// in `sub` (about to be removed or moved).
fn clear_state_in(l: &mut Live, sub: &[usize]) {
    let raw: Vec<u64> = sub
        .iter()
        .filter_map(|s| l.map.get(s))
        .map(|n| n.0)
        .collect();
    if l.doc
        .tree
        .interaction
        .hovered_node
        .is_some_and(|h| raw.contains(&h))
    {
        let mut c = false;
        l.doc.update_hover(None, &mut c);
    }
    if l.doc
        .tree
        .interaction
        .focused_node
        .is_some_and(|h| raw.contains(&h))
    {
        l.doc.update_focus(None);
    }
    if l.doc
        .tree
        .interaction
        .active_node
        .is_some_and(|h| raw.contains(&h))
    {
        l.doc.update_active(None);
    }
}

/// Insert live node `n` as element child number `index` of spec `parent`
/// (text children and generated boxes are skipped when counting).
fn insert_at(l: &mut Live, parent: usize, index: usize, n: NodeId) {
    let p = l.map[&parent];
    let element_kids: Vec<u64> = l.doc.tree.nodes[p.0]
        .children
        .iter()
        .copied()
        .filter(|&c| l.doc.tree.nodes[c].is_element() && !l.doc.tree.nodes[c].is_pseudo_element)
        .collect();
    // Generated content in this stylesheet is `::before` only, which sits
    // first, so an append after the last element child is an append.
    match element_kids.get(index) {
        Some(&before) => l.doc.insert_before(p, n, NodeId(before)),
        None => l.doc.append_child(p, n),
    }
}

#[track_caller]
fn check(spec: &Spec, l: &Live, label: &str) {
    let f = fresh(spec);
    assert_twin(&l.doc, &f, label);
}

/// The random differential compares **styles** — every longhand, custom
/// property, rinch `ComputedStyle` and generated box — and leaves the layout
/// boxes out. Random documents reach layout-invalidation defects that have
/// nothing to do with how styles are invalidated (reproduced with every
/// descendant re-cascaded, and filed separately: a font change beside an
/// anonymous block or inside a split inline, and an IFC whose last inline goes
/// `display: none`). The named scenarios above compare the boxes too.
#[track_caller]
fn check_random(spec: &Spec, l: &Live, label: &str) {
    let f = fresh(spec);
    assert_twin_opts(&l.doc, &f, label, false);
}

/// Run `ops` from `spec`, checking the twin after every one.
#[track_caller]
fn scenario(name: &str, mut spec: Spec, ops: &[Op]) {
    let mut l = live(&spec);
    check(&spec, &l, &format!("{name}: initial"));
    for (i, op) in ops.iter().enumerate() {
        apply(&mut spec, &mut l, op);
        check(&spec, &l, &format!("{name}: after op {i} {op:?}"));
    }
}

/// `container > a, b, c, d` with the given classes.
fn row(classes: &[&[&'static str]]) -> Spec {
    let mut s = Spec::new();
    for (i, c) in classes.iter().enumerate() {
        s.add(0, i, "div", c);
    }
    s
}
