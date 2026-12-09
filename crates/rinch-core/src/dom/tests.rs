use super::*;
use mock::MockDomDocument;

/// `NodeId` packs a 32-bit slot and a 32-bit generation into one `u64` on
/// every target (#723), sampled off the fixed point: a generation of 0
/// would let a packing that drops the high half pass.
#[test]
fn a_node_id_packs_slot_and_generation_into_64_bits() {
    let id = NodeId::new(0xABCD_1234, 0x0000_0007);
    assert_eq!(id.index(), 0xABCD_1234);
    assert_eq!(id.generation(), 7);
    assert_eq!(id.to_raw(), (7u64 << 32) | 0xABCD_1234);
    assert_eq!(NodeId::from_raw(id.to_raw()), id);
    assert_eq!(std::mem::size_of::<NodeId>(), 8);
    // A generation-0 id is just its slot: what every test literal means
    // and what the debug server's wire ids still print.
    assert_eq!(NodeId::from_index(4), NodeId(4));
    assert_eq!(NodeId::new(4, 0).to_raw(), 4);
    assert_ne!(NodeId::new(4, 1), NodeId(4), "the generation is identity");
    assert_eq!(format!("{:?}", NodeId(4)), "NodeId(4)");
    assert_eq!(format!("{:?}", NodeId::new(4, 3)), "NodeId(4@g3)");
}

/// `a.insert_after(b)` with `b` already `a`'s next sibling leaves `b` where
/// it is (issue #356) — the DOM's `insertBefore` rule. Handed to the mock as
/// `insert_before(parent, b, b)` it unlinked `b` and then could not find the
/// reference, dropping `b` from the child list while keeping its parent
/// pointer. `rinch-dom`'s twin is `insert_after_in_place_tests`.
#[test]
fn inserting_a_node_after_the_node_it_already_follows_leaves_it_there() {
    let doc: Rc<RefCell<dyn DomDocument>> = Rc::new(RefCell::new(MockDomDocument::new()));
    let weak = Rc::downgrade(&doc);
    let (a, b) = {
        let mut d = doc.borrow_mut();
        let body = d.body();
        let mut ids = Vec::new();
        for name in ["a", "b", "c"] {
            let id = d.create_element("div");
            d.set_attribute(id, "data-name", name);
            d.append_child(body, id);
            ids.push(id);
        }
        (ids[0], ids[1])
    };
    let a = NodeHandle::new(a, weak.clone());
    let b = NodeHandle::new(b, weak);

    a.insert_after(&b);

    let names: Vec<String> = a
        .parent_node()
        .expect("a is mounted")
        .children()
        .iter()
        .filter_map(|n| n.get_attribute("data-name"))
        .collect();
    assert_eq!(names, vec!["a", "b", "c"]);
}

/// A falsey write of `checked` / `selected` / `muted` reaches the backend
/// even when the content attribute is already absent (issues #687, #754).
///
/// `write_attribute`'s removal is otherwise guarded on the attribute being
/// present, which reads as "already off" — true for every attribute whose
/// whole state is the attribute, and false for these three on the web,
/// where a user toggle (or, for `muted`, a `<video controls>`'s own mute
/// button) moves the live IDL property and leaves the attribute behind.
/// Only the backend can see that property, so the writer must call it;
/// whether the call is worth making is not the writer's question.
///
/// The mock records every mutation as a dirty node, so "did the call reach
/// the backend" is observable here without a browser. Four mutants die:
/// restoring the guard for the trio (rows 1-3), listing only `checked` in
/// it (row 2 or row 3), and dropping the guard for *everything* (row 4,
/// which would restyle a node on every falsey write of any boolean
/// attribute).
#[test]
fn a_falsey_write_of_the_presence_trio_always_reaches_the_backend() {
    let doc = Rc::new(RefCell::new(MockDomDocument::new()));
    let body = doc.borrow().body();
    let mut scope = RenderScope::new(doc.clone(), body);

    let input = scope.create_element("input");
    let option = scope.create_element("option");
    let video = scope.create_element("video");
    let dirtied = |doc: &Rc<RefCell<MockDomDocument>>, n: &NodeHandle| {
        doc.borrow_mut().take_dirty_nodes().contains(&n.node_id())
    };
    doc.borrow_mut().take_dirty_nodes(); // drop the creation noise

    // None of the three attributes is present, so the guard would skip
    // every write.
    input.write_attribute("checked", "false");
    assert!(
        dirtied(&doc, &input),
        "a falsey `checked` must reach the backend even with no attribute              to remove — on the web that call is the only thing that can clear              a user-toggled control (#687)"
    );

    option.write_attribute("selected", "false");
    assert!(
        dirtied(&doc, &option),
        "`selected` is another member of the trio — an option's selectedness              goes dirty the same way"
    );

    video.write_attribute("muted", "false");
    assert!(
        dirtied(&doc, &video),
        "`muted` joined the trio in #754 — a media element's live `.muted`              can move with no attribute write at all, same as checked/selected"
    );

    // The name is ASCII case-insensitive, like every HTML attribute name
    // (#688). `is_boolean_attribute` folds, so an uppercase spelling reaches
    // the falsey branch; the trio check has to fold with it or `CHECKED:
    // {|| false}` keeps the bug. Sampled off the fixed point on purpose —
    // with the attribute *present* the guard finds it either way, because
    // `get_attribute` folds too.
    doc.borrow_mut().take_dirty_nodes();
    input.write_attribute("CHECKED", "false");
    assert!(
        dirtied(&doc, &input),
        "`CHECKED` is the same attribute as `checked`, and must reach the \
         backend the same way"
    );

    // The counter-case: every other boolean attribute keeps the guard, so a
    // falsey write with nothing to remove costs no invalidation.
    input.write_attribute("disabled", "false");
    assert!(
        !dirtied(&doc, &input),
        "an ordinary boolean attribute must keep its guard: its state is the              attribute, so an absent one is already off"
    );

    // Positive control for that instrument — the same call, with something
    // to remove, does reach the backend.
    input.write_attribute("disabled", "true");
    doc.borrow_mut().take_dirty_nodes();
    input.write_attribute("disabled", "false");
    assert!(
        dirtied(&doc, &input),
        "a falsey write that does erase an attribute must invalidate"
    );
    assert_eq!(input.get_attribute("disabled"), None);
}

/// A component's own resources are attributed to the component's child
/// scope, not to the effect that re-renders it (issue #141).
///
/// This is the deepest reach of the ambient owner: `render_fn` runs
/// arbitrary user `Component::render` code, and it is always inside
/// `run_effect`, so the item guard has to nest under the effect's push.
#[test]
fn a_component_body_is_attributed_to_its_own_child_scope() {
    use crate::reactive::{Owner, Signal, current_owner};

    let doc = Rc::new(RefCell::new(MockDomDocument::new()));
    let body = doc.borrow().body();
    let mut scope = RenderScope::new(doc.clone(), body);
    let parent = scope.parent();

    let version = Signal::new(0);
    let seen: Rc<RefCell<Vec<Option<Owner>>>> = Rc::new(RefCell::new(Vec::new()));

    let log = seen.clone();
    let marker = reactive_component_dom(&mut scope, &parent, move |s: &mut RenderScope| {
        version.get();
        log.borrow_mut().push(current_owner());
        Signal::new(0);
        s.create_element("div")
    });
    let _ = marker;

    version.set(1); // re-render: disposes the old child scope, builds a new one

    let seen = seen.borrow();
    assert_eq!(seen.len(), 2, "initial render plus one re-render");

    let first = seen[0].clone().expect("the component runs under an owner");
    let second = seen[1].clone().expect("the component runs under an owner");
    assert_ne!(first, second, "each re-render gets a fresh child scope");
    assert_ne!(
        second,
        scope.owner(),
        "the component is not attributed to the scope that hosts it"
    );
    assert!(!first.is_alive(), "the previous child scope was disposed");
    assert_eq!(
        second.owned_counts().map(|c| c.signals),
        Some(1),
        "the component owns the signal its body created"
    );
    assert_eq!(scope.owned_counts().signals, 0);
}

#[test]
fn test_node_handle_text() {
    let doc = Rc::new(RefCell::new(MockDomDocument::new()));
    let mut scope = RenderScope::new(doc.clone(), doc.borrow().body());

    let text = scope.create_text("Hello");
    text.set_text("World");

    // Verify the text was updated
    assert!(!doc.borrow_mut().take_dirty_nodes().is_empty());
}

#[test]
fn test_node_handle_attributes() {
    let doc = Rc::new(RefCell::new(MockDomDocument::new()));
    let mut scope = RenderScope::new(doc.clone(), doc.borrow().body());

    let div = scope.create_element("div");
    div.set_attribute("id", "test");
    div.set_class("foo bar");

    assert_eq!(
        doc.borrow().get_attribute(div.node_id(), "id"),
        Some("test".to_string())
    );
    assert_eq!(
        doc.borrow().get_attribute(div.node_id(), "class"),
        Some("foo bar".to_string())
    );
}

#[test]
fn test_node_handle_class_manipulation() {
    let doc = Rc::new(RefCell::new(MockDomDocument::new()));
    let mut scope = RenderScope::new(doc.clone(), doc.borrow().body());

    let div = scope.create_element("div");
    div.set_class("foo");
    div.add_class("bar");

    assert_eq!(
        doc.borrow().get_attribute(div.node_id(), "class"),
        Some("foo bar".to_string())
    );

    // Idempotent, as `DOMTokenList.add` is (issue #717): a reactive effect
    // that owns one modifier class calls this on every run, and `Signal::set`
    // notifies on every write, not only on a change.
    div.add_class("bar");
    div.add_class("bar");
    assert_eq!(
        doc.borrow().get_attribute(div.node_id(), "class"),
        Some("foo bar".to_string()),
        "a class already present must not be added again"
    );

    div.remove_class("foo");
    assert_eq!(
        doc.borrow().get_attribute(div.node_id(), "class"),
        Some("bar".to_string())
    );

    // A prefix of an existing class is a different class, so the
    // whitespace-word comparison above is not a `contains`.
    div.add_class("ba");
    assert_eq!(
        doc.borrow().get_attribute(div.node_id(), "class"),
        Some("bar ba".to_string())
    );
}

/// `remove_class` of a class that is **not** there must not write the
/// attribute at all (issue #730).
///
/// The assertion is about the *write*, not about the resulting string: a
/// string-only check cannot tell an elided write from a rewritten-identical
/// one, which is the fixed point this class of test hides in. `set_attribute`
/// on [`MockDomDocument`] marks the node dirty, so a drained dirty set that
/// stays empty is the evidence — and the positive control below proves the
/// instrument fires.
#[test]
fn remove_class_of_an_absent_class_writes_nothing() {
    let doc = Rc::new(RefCell::new(MockDomDocument::new()));
    let mut scope = RenderScope::new(doc.clone(), doc.borrow().body());

    let div = scope.create_element("div");
    div.set_class("foo bar");

    // Positive control: removing a class that IS present writes, so the
    // dirty set is a live instrument and not a constant `empty`.
    doc.borrow_mut().take_dirty_nodes();
    div.remove_class("bar");
    assert_eq!(
        doc.borrow_mut().take_dirty_nodes(),
        vec![div.node_id()],
        "removing a class that is present must write the attribute"
    );
    assert_eq!(
        doc.borrow().get_attribute(div.node_id(), "class"),
        Some("foo".to_string())
    );

    // The case #730 is about. #717 made this the common path: ten
    // components' effects call `remove_class` on every run whose answer is
    // `false`, and an effect re-runs whenever anything it read changes, not
    // only when its own answer flips.
    div.remove_class("bar");
    assert!(
        doc.borrow_mut().take_dirty_nodes().is_empty(),
        "removing a class that is absent must not write the attribute"
    );

    // A prefix of a present class is a different class, so the elision is a
    // whitespace-word comparison and not a `contains` — `fo` is absent even
    // though `foo` is there.
    div.remove_class("fo");
    assert!(
        doc.borrow_mut().take_dirty_nodes().is_empty(),
        "a prefix of a present class is absent, so its removal writes nothing"
    );
    assert_eq!(
        doc.borrow().get_attribute(div.node_id(), "class"),
        Some("foo".to_string())
    );

    // A node with no `class` attribute at all was already write-free, and
    // stays that way.
    let bare = scope.create_element("div");
    doc.borrow_mut().take_dirty_nodes();
    bare.remove_class("anything");
    assert!(
        doc.borrow_mut().take_dirty_nodes().is_empty(),
        "a node with no class attribute must not gain one"
    );
    assert_eq!(doc.borrow().get_attribute(bare.node_id(), "class"), None);
}

/// Eliding the write of an absent class must not weaken the removal of a
/// present one: a doubled class loses **every** copy.
///
/// Measured by #726's reviewer on the pre-#730 code and kept deliberately —
/// the early return is a guard on `any`, so it must not become a guard that
/// stops after the first match.
#[test]
fn remove_class_removes_every_copy_of_a_doubled_class() {
    let doc = Rc::new(RefCell::new(MockDomDocument::new()));
    let mut scope = RenderScope::new(doc.clone(), doc.borrow().body());

    let div = scope.create_element("div");
    div.set_class("a  a");
    div.remove_class("a");
    assert_eq!(
        doc.borrow().get_attribute(div.node_id(), "class"),
        Some(String::new()),
        "every whitespace-delimited copy of the class comes off"
    );

    let other = scope.create_element("div");
    other.set_class("keep dup keep2 dup");
    other.remove_class("dup");
    assert_eq!(
        doc.borrow().get_attribute(other.node_id(), "class"),
        Some("keep keep2".to_string())
    );
}

/// The elided write keeps the attribute's **spelling**, which the rewriting
/// one did not (issue #730's own note).
///
/// `remove_class` normalises whitespace as a side effect of its split/join,
/// so a node whose `class` carries padding or double spaces used to be tidied
/// by a removal that took nothing off. It is no longer. Nothing that
/// *matches* a class reads it byte-wise — both backends split on
/// whitespace — so this pins the new spelling rather than defending a
/// consumer. `html_serializer` does write it through verbatim, so a padded
/// `class` serialises padded; the workspace suite is green with that.
#[test]
fn an_elided_removal_leaves_the_attributes_spelling_alone() {
    let doc = Rc::new(RefCell::new(MockDomDocument::new()));
    let mut scope = RenderScope::new(doc.clone(), doc.borrow().body());

    let div = scope.create_element("div");
    div.set_class("  foo   bar ");
    div.remove_class("baz");
    assert_eq!(
        doc.borrow().get_attribute(div.node_id(), "class"),
        Some("  foo   bar ".to_string()),
        "an elided removal writes nothing, so it tidies nothing either"
    );

    // A removal that does take a word off still normalises, as it always has.
    div.remove_class("foo");
    assert_eq!(
        doc.borrow().get_attribute(div.node_id(), "class"),
        Some("bar".to_string())
    );
}

#[test]
fn test_render_scope_hierarchy() {
    let doc = Rc::new(RefCell::new(MockDomDocument::new()));
    let mut scope = RenderScope::new(doc.clone(), doc.borrow().body());

    let container = scope.create_element("div");
    let child_scope = scope.child_scope(&container);

    let inner = child_scope.create_element("span");
    container.append_child(&inner);

    // Verify the hierarchy was created
    assert!(!doc.borrow_mut().take_dirty_nodes().is_empty());
}

#[test]
fn test_update_batch() {
    let mut doc = MockDomDocument::new();
    let node_id = doc.create_element("div");

    let mut batch = UpdateBatch::new();
    batch.push(DomUpdate::SetText {
        node: node_id,
        text: "Hello".to_string(),
    });
    batch.push(DomUpdate::SetAttribute {
        node: node_id,
        name: "class".to_string(),
        value: "test".to_string(),
    });

    assert_eq!(batch.len(), 2);
    batch.apply(&mut doc);

    assert_eq!(
        doc.get_attribute(node_id, "class"),
        Some("test".to_string())
    );
}

/// A batch carries **property writes only** (issue #756). The match has no
/// wildcard on purpose: a variant added to `DomUpdate` stops this compiling,
/// and a structural one (append, insert, remove, replace) must not come
/// back — `apply` is handed a `&mut dyn DomDocument` and cannot reach the
/// late-child registry the `NodeHandle` verbs notify.
#[test]
fn a_dom_update_is_a_property_write_and_nothing_else() {
    fn kind(update: &DomUpdate) -> &'static str {
        match update {
            DomUpdate::SetText { .. } => "text",
            DomUpdate::SetAttribute { .. } => "attribute",
            DomUpdate::RemoveAttribute { .. } => "attribute",
            DomUpdate::SetStyle { .. } => "style",
        }
    }
    let node = NodeId(1);
    let all = [
        DomUpdate::SetText {
            node,
            text: String::new(),
        },
        DomUpdate::SetAttribute {
            node,
            name: String::new(),
            value: String::new(),
        },
        DomUpdate::RemoveAttribute {
            node,
            name: String::new(),
        },
        DomUpdate::SetStyle {
            node,
            property: String::new(),
            value: String::new(),
        },
    ];
    assert_eq!(
        all.iter().map(kind).collect::<Vec<_>>(),
        ["text", "attribute", "attribute", "style"]
    );
}

/// Every arm of `UpdateBatch::apply` lands, in push order (the last write
/// of one attribute wins, and a removal after a write removes).
#[test]
fn an_update_batch_applies_each_property_write_in_order() {
    let mut doc = MockDomDocument::new();
    let text = doc.create_text("old");
    let el = doc.create_element("div");

    let mut batch = UpdateBatch::new();
    batch.push(DomUpdate::SetText {
        node: text,
        text: "new".to_string(),
    });
    batch.push(DomUpdate::SetAttribute {
        node: el,
        name: "title".to_string(),
        value: "first".to_string(),
    });
    batch.push(DomUpdate::SetAttribute {
        node: el,
        name: "title".to_string(),
        value: "second".to_string(),
    });
    batch.push(DomUpdate::SetAttribute {
        node: el,
        name: "lang".to_string(),
        value: "en".to_string(),
    });
    batch.push(DomUpdate::RemoveAttribute {
        node: el,
        name: "lang".to_string(),
    });
    batch.push(DomUpdate::SetStyle {
        node: el,
        property: "color".to_string(),
        value: "red".to_string(),
    });
    assert_eq!(batch.len(), 6);
    batch.apply(&mut doc);

    assert_eq!(doc.text_content(text), Some("new".to_string()));
    assert_eq!(doc.get_attribute(el, "title"), Some("second".to_string()));
    assert_eq!(doc.get_attribute(el, "lang"), None);
    let style = doc.get_attribute(el, "style").unwrap_or_default();
    assert!(
        style.contains("color") && style.contains("red"),
        "{style:?}"
    );
}

/// `on_cleanup` must fire when a `RenderScope` is merely dropped, not only
/// when the by-value `dispose()` is called (issue #141).
///
/// This is the shape every real teardown path takes: `Drop for RenderScope`
/// does nothing, so while cleanups lived in a second list on `RenderScope`
/// they were silently discarded — which is why `unregister_editor` and
/// `unregister_render_surface` never ran on a dropped context or a closed
/// DevTools window.
#[test]
fn on_cleanup_runs_when_the_render_scope_is_dropped() {
    use std::cell::Cell;
    use std::rc::Rc;

    let fired = Rc::new(Cell::new(false));

    {
        let doc = Rc::new(RefCell::new(MockDomDocument::new()));
        let mut scope = RenderScope::new(doc.clone(), doc.borrow().body());
        let flag = fired.clone();
        scope.on_cleanup(move || flag.set(true));
        assert!(!fired.get(), "cleanup must not run before teardown");
        // Dropped here — NOT `dispose()`d.
    }

    assert!(
        fired.get(),
        "on_cleanup must run on drop, not only on the by-value dispose()"
    );
}

/// The explicit `dispose()` path keeps working after the delegation.
#[test]
fn on_cleanup_runs_on_explicit_dispose() {
    use std::cell::Cell;
    use std::rc::Rc;

    let fired = Rc::new(Cell::new(false));
    let doc = Rc::new(RefCell::new(MockDomDocument::new()));
    let mut scope = RenderScope::new(doc.clone(), doc.borrow().body());
    let flag = fired.clone();
    scope.on_cleanup(move || flag.set(true));

    scope.dispose();

    assert!(fired.get(), "on_cleanup must still run on dispose()");
}

/// A component cleanup that reads a signal must not subscribe the re-render
/// effect (issue #494).
///
/// A re-render disposes the previous component scope from inside
/// `reactive_component_dom`'s effect, so an `on_cleanup` registered by the
/// component body runs with that effect as the current observer. A tracked
/// read there would re-render the whole component — resetting its
/// component-local state — on every later write to that signal. Counts
/// renders, since the DOM is identical either way.
#[test]
fn a_component_cleanup_that_reads_a_signal_does_not_subscribe_the_rerender_effect() {
    use crate::reactive::{Signal, on_cleanup};
    use std::cell::Cell;

    let doc = Rc::new(RefCell::new(MockDomDocument::new()));
    let body = doc.borrow().body();
    let mut scope = RenderScope::new(doc.clone(), body);
    let parent = scope.parent();

    let rev = Signal::new(0u32);
    let probe = Signal::new(0u32);
    let renders = Rc::new(Cell::new(0usize));

    let count = renders.clone();
    let _marker = reactive_component_dom(&mut scope, &parent, move |s| {
        count.set(count.get() + 1);
        let _ = rev.get(); // the tracked "prop" read driving re-renders
        on_cleanup(move || {
            let _ = probe.get();
        });
        s.create_element("div")
    });

    rev.set(1); // re-render: disposes the previous scope, runs its cleanup
    let renders_before = renders.get();

    probe.set(1);
    assert_eq!(
        renders.get(),
        renders_before,
        "a write to a signal only the cleanup read must not re-render the component"
    );

    // Positive control: a write the re-render effect legitimately tracks.
    rev.set(2);
    assert_eq!(renders.get(), renders_before + 1);
}

/// `NodeHandle::select()`/`set_selection_range()` route to the backend's
/// `DomFocus::select_text`/`set_selection_range` with this handle's own
/// node id (issue #552) — the same shape `focus()` already has. A mutant
/// passing the *parent* node's id instead of `self.node_id` would still
/// pass a test that only checks "a selection was recorded", so this one
/// asserts the node too.
#[test]
fn select_and_set_selection_range_reach_the_backend_for_this_node() {
    let doc = Rc::new(RefCell::new(MockDomDocument::new()));
    let weak: std::rc::Weak<RefCell<dyn DomDocument>> = Rc::downgrade(&doc) as _;
    let (input, other) = {
        let mut d = doc.borrow_mut();
        let body = d.body();
        let input = d.create_element("input");
        d.set_attribute(input, "value", "hello");
        d.append_child(body, input);
        let other = d.create_element("input");
        d.append_child(body, other);
        (input, other)
    };
    let handle = NodeHandle::new(input, weak.clone());
    let other_handle = NodeHandle::new(other, weak);

    handle.set_selection_range(1, 3, SelectionDirection::Backward);
    assert_eq!(
        doc.borrow().__selection_range(),
        Some((input, 1, 3, SelectionDirection::Backward))
    );

    // A different handle's select() must not be attributed to `input`.
    other_handle.select();
    assert_eq!(
        doc.borrow().__selection_range().map(|(n, ..)| n),
        Some(other)
    );
}
