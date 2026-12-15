//! Edits and the depth limit (#3484): no edit nests a document more than
//! `serialize::MAX_DEPTH` containers deep, the depth the readers keep and the
//! load and the collaboration read accept (#3475). Before the fix, repeated
//! *wrap in quote* or list *sink* built a model 193 deep that saved and then
//! did not load back.
//!
//! A command that would go past the limit cannot run; a step that would is
//! refused; a paste is flattened to fit, as the readers flatten. A document
//! already past the limit (built by hand) can still be typed in and made
//! shallower.

use rinch_editor_core::commands::{lift, sink_list_item, table_ops, wrap_in};
use rinch_editor_core::serialize::{MAX_DEPTH, slice_from_html};
use rinch_editor_core::transform::{ReplaceAroundStep, ReplaceStep};
use rinch_editor_core::*;
use std::rc::Rc;

/// How deep `node`'s content nests: the containers (nodes neither text, a
/// textblock nor a leaf) on its deepest path, `node` itself not counted.
fn depth(node: &Node) -> usize {
    let mut deepest = 0;
    let mut stack: Vec<(&Node, usize)> = node.content().iter().map(|c| (c, 1)).collect();
    while let Some((n, level)) = stack.pop() {
        if n.is_text() || n.is_textblock() || n.is_leaf() {
            continue;
        }
        deepest = deepest.max(level);
        stack.extend(n.content().iter().map(|c| (c, level + 1)));
    }
    deepest
}

fn all_text(node: &Node) -> String {
    let mut out = String::new();
    let mut stack = vec![node];
    while let Some(n) = stack.pop() {
        if let Some(t) = n.text() {
            out.push_str(t);
            continue;
        }
        if n.is_textblock() && !out.is_empty() {
            out.push('|');
        }
        stack.extend(n.content().iter().rev());
    }
    out
}

fn schema() -> Rc<Schema> {
    Rc::new(Schema::starter_kit())
}

fn para(s: &Schema, text: &str) -> Node {
    let content = if text.is_empty() {
        Fragment::empty()
    } else {
        Fragment::from_node(s.text(text).unwrap())
    };
    s.branch("paragraph", content).unwrap()
}

/// `inner` inside `levels` blockquotes.
fn quoted(s: &Schema, inner: Node, levels: usize) -> Node {
    (0..levels).fold(inner, |n, _| {
        s.branch("blockquote", Fragment::from_node(n)).unwrap()
    })
}

fn doc(s: &Schema, blocks: Vec<Node>) -> Node {
    s.branch("doc", Fragment::from_children(blocks)).unwrap()
}

/// The position just inside the first textblock whose text is `text`.
fn pos_in(doc: &Node, text: &str) -> usize {
    let mut found = None;
    doc.nodes_between(
        0,
        doc.content_size(),
        &mut |n: &Node, pos: usize, _: Option<&Node>| {
            if found.is_none() && n.is_textblock() && all_text(n) == text {
                found = Some(pos + 1);
            }
            found.is_none()
        },
    );
    found.unwrap_or_else(|| panic!("no textblock {text:?}"))
}

fn state_at(doc: Node, s: Rc<Schema>, text: &str) -> EditorState {
    let at = pos_in(&doc, text);
    let mut state = EditorState::create(s, doc, default_plugins());
    state.selection = Selection::cursor(Pos(at));
    state
}

/// Run `cmd`; the next state if it ran.
fn run(state: &EditorState, cmd: &Command) -> Option<EditorState> {
    let mut next = None;
    let ran = cmd(state, Some(&mut |tr| next = Some(state.apply(tr))));
    assert_eq!(ran, next.is_some(), "a command that ran dispatched");
    next
}

#[test]
fn wrapping_in_a_quote_stops_at_the_limit() {
    let s = schema();
    let d = doc(&s, vec![quoted(&s, para(&s, "deep"), MAX_DEPTH - 2)]);
    let mut state = state_at(d, s, "deep");
    let wrap = wrap_in("blockquote");
    // Two more fit: the paragraph reaches the limit.
    for _ in 0..2 {
        state = run(&state, &wrap).expect("a wrap below the limit runs");
    }
    assert_eq!(depth(&state.doc), MAX_DEPTH);
    // The next would go past it: the command cannot run.
    assert!(!wrap(&state, None), "can_run is false at the limit");
    assert!(run(&state, &wrap).is_none());
    assert_eq!(depth(&state.doc), MAX_DEPTH);
    // Lifting still works, and then wrapping again.
    let lifted = run(&state, &lift()).expect("lift at the limit runs");
    assert_eq!(depth(&lifted.doc), MAX_DEPTH - 1);
    assert!(wrap(&lifted, None));
}

/// A list nested `levels` deep (each level a list and an item, 2 containers),
/// under `quotes` blockquotes, whose innermost list holds the items "a" and
/// "b".
fn nested_list(s: &Schema, quotes: usize, levels: usize) -> Node {
    let item = |blocks: Vec<Node>| {
        s.branch("list_item", Fragment::from_children(blocks))
            .unwrap()
    };
    let list = |items: Vec<Node>| {
        s.branch("bullet_list", Fragment::from_children(items))
            .unwrap()
    };
    let mut inner = list(vec![item(vec![para(s, "a")]), item(vec![para(s, "b")])]);
    for _ in 1..levels {
        inner = list(vec![item(vec![para(s, "up"), inner])]);
    }
    doc(s, vec![quoted(s, inner, quotes)])
}

#[test]
fn sinking_a_list_item_stops_at_the_limit() {
    let s = schema();
    let sink = sink_list_item("list_item");
    // "b"'s item two levels below the limit: sinking it nests a list and an
    // item, reaching the limit exactly.
    for (quotes, fits) in [(0, true), (1, false)] {
        let levels = (MAX_DEPTH - 2) / 2;
        let d = nested_list(&s, quotes, levels);
        assert_eq!(depth(&d), quotes + 2 * levels);
        let state = state_at(d, s.clone(), "b");
        assert_eq!(sink(&state, None), fits, "quotes {quotes}");
        match run(&state, &sink) {
            Some(next) => {
                assert!(fits);
                assert_eq!(depth(&next.doc), MAX_DEPTH);
            }
            None => assert!(!fits),
        }
    }
}

#[test]
fn a_step_past_the_limit_is_refused() {
    let s = schema();
    let d = doc(
        &s,
        vec![quoted(&s, para(&s, "deep"), MAX_DEPTH), para(&s, "x")],
    );
    let at = pos_in(&d, "deep") - 1;
    let state = EditorState::create(s.clone(), d.clone(), default_plugins());

    // Insert a quote beside the deepest paragraph: one level too many.
    let extra = quoted(&s, para(&s, "more"), 1);
    let mut tr = state.tr();
    let err = tr
        .step(Box::new(ReplaceStep::new(
            at,
            at,
            Slice::from_fragment(Fragment::from_node(extra)),
        )))
        .err()
        .expect("refused");
    assert!(err.0.contains("containers deep"), "{err}");
    assert!(!tr.doc_changed());

    // A paragraph there fits.
    tr.step(Box::new(ReplaceStep::new(
        at,
        at,
        Slice::from_fragment(Fragment::from_node(para(&s, "beside"))),
    )))
    .expect("a textblock at the limit");

    // Wrapping the deepest paragraph by hand, with a ReplaceAroundStep: the
    // wrapped paragraph (the gap) moves past the limit.
    let size = para(&s, "deep").node_size();
    let wrapper = s.branch("blockquote", Fragment::empty()).unwrap();
    let mut tr = state.tr();
    let err = tr
        .step(Box::new(ReplaceAroundStep::new(
            at,
            at + size,
            at,
            at + size,
            Slice::new(Fragment::from_node(wrapper), 0, 0),
            1,
            true,
        )))
        .err()
        .expect("refused");
    assert!(err.0.contains("containers deep"), "{err}");
}

#[test]
fn a_document_already_past_the_limit_can_be_edited_and_made_shallower() {
    let s = schema();
    let d = doc(&s, vec![quoted(&s, para(&s, "deep"), MAX_DEPTH + 8)]);
    let mut state = state_at(d, s, "deep");
    state.selection = Selection::cursor(Pos(state.selection.from().0 + 4));
    // Typing, and Enter, change nothing's depth.
    let mut tr = state.tr();
    tr.insert_text("er").unwrap();
    let state = state.apply(tr);
    assert_eq!(all_text(&state.doc), "deeper");
    let mut tr = state.tr();
    tr.split(state.selection.from().0, 1, None).unwrap();
    let state = state.apply(tr);
    assert_eq!(depth(&state.doc), MAX_DEPTH + 8);
    // Wrapping deepens it: refused.
    assert!(!wrap_in("blockquote")(&state, None));
    // Lifting makes it shallower.
    let lifted = run(&state, &lift()).expect("lift");
    assert!(depth(&lifted.doc) <= MAX_DEPTH + 8);
    assert!(all_text(&lifted.doc).contains("deeper"));
}

#[test]
fn table_commands_work_at_the_limit() {
    let s = schema();
    let cell = |t: &str| {
        s.branch("table_cell", Fragment::from_node(para(&s, t)))
            .unwrap()
    };
    let row = s
        .branch(
            "table_row",
            Fragment::from_children(vec![cell("c1"), cell("c2")]),
        )
        .unwrap();
    let table = s.branch("table", Fragment::from_node(row)).unwrap();
    let d = doc(&s, vec![quoted(&s, table, MAX_DEPTH - 3)]);
    assert_eq!(depth(&d), MAX_DEPTH);
    let state = state_at(d, s, "c1");
    for cmd in [table_ops::add_column_after(), table_ops::add_row_after()] {
        let next = run(&state, &cmd).expect("a table command at the limit runs");
        assert_eq!(depth(&next.doc), MAX_DEPTH);
    }
}

#[test]
fn a_quote_input_rule_does_not_fire_at_the_limit() {
    let s = schema();
    let d = doc(&s, vec![quoted(&s, para(&s, ">"), MAX_DEPTH)]);
    let state = state_at(d, s, ">");
    let at = state.selection.from().0 + 1;
    let rules = state.input_rules();
    assert!(
        apply_input_rules(&state, rules, at, " ").is_none(),
        "the rule does not wrap past the limit"
    );
}

#[test]
fn a_deep_paste_is_flattened_to_fit() {
    let s = schema();
    // 150 quotes around the caret, and a paste of a paragraph, 120 quotes
    // holding two paragraphs and a list, and a paragraph. The quotes are
    // inside the slice, not on its open sides, so the fit keeps them.
    let html = format!(
        "<p>first</p>{}<p>one</p><p>two</p><ul><li><p>item</p></li></ul>{}<p>last</p>",
        "<blockquote>".repeat(120),
        "</blockquote>".repeat(120),
    );
    let slice = slice_from_html(&s, &html).unwrap();
    let d = doc(&s, vec![quoted(&s, para(&s, "caret"), 150)]);
    let mut state = state_at(d, s, "caret");
    state.selection = Selection::cursor(Pos(state.selection.from().0 + 5));
    let mut tr = state.tr();
    tr.replace_selection(slice).expect("the paste goes in");
    let next = state.apply(tr);
    assert_eq!(depth(&next.doc), MAX_DEPTH);
    // No text lost, and each block is still its own.
    assert_eq!(all_text(&next.doc), "caretfirst|one|two|item|last");
}

#[test]
fn a_list_with_no_room_for_its_item_is_flattened_into_paragraphs() {
    let s = schema();
    let html = "<ul><li><p>a</p></li><li><p>b</p></li></ul>";
    let slice = slice_from_html(&s, html).unwrap();
    // One level left: the list would take two. The innermost quote holds
    // another paragraph, so the paste goes inside it (an empty quote would be
    // replaced whole, leaving the list room).
    let inner = s
        .branch(
            "blockquote",
            Fragment::from_children(vec![para(&s, "keep"), para(&s, "")]),
        )
        .unwrap();
    let d = doc(&s, vec![quoted(&s, inner, MAX_DEPTH - 2)]);
    let at = pos_in(&d, "keep") + "keep".len() + 2;
    let mut state = EditorState::create(s.clone(), d, default_plugins());
    state.selection = Selection::cursor(Pos(at));
    let mut tr = state.tr();
    tr.replace_selection(slice).expect("the paste goes in");
    let next = state.apply(tr);
    assert_eq!(depth(&next.doc), MAX_DEPTH - 1);
    let mut lists = 0;
    next.doc
        .nodes_between(0, next.doc.content_size(), &mut |n: &Node, _, _| {
            lists += usize::from(n.type_name() == "bullet_list");
            true
        });
    assert_eq!(lists, 0, "no list without room for its items");
    assert_eq!(all_text(&next.doc), "keep|a|b");
}

#[test]
fn a_flattened_paste_still_joins_the_caret_paragraph() {
    let s = schema();
    // An open slice: the tail of a paragraph, then 300 quotes.
    let content =
        Fragment::from_children(vec![para(&s, "tail"), quoted(&s, para(&s, "deep"), 300)]);
    let slice = Slice::new(content, 1, 0);
    let d = doc(&s, vec![quoted(&s, para(&s, "head"), 10)]);
    let mut state = state_at(d, s, "head");
    state.selection = Selection::cursor(Pos(state.selection.from().0 + 4));
    let mut tr = state.tr();
    tr.replace_selection(slice).expect("the paste goes in");
    let next = state.apply(tr);
    assert!(depth(&next.doc) <= MAX_DEPTH);
    let text = all_text(&next.doc);
    assert!(
        text.contains("headtail"),
        "the open paragraph joined: {text}"
    );
    assert!(text.contains("deep"), "{text}");
}

#[cfg(feature = "serde")]
#[test]
fn what_edits_build_at_the_limit_loads_back() {
    let s = schema();
    let d = doc(&s, vec![quoted(&s, para(&s, "deep"), MAX_DEPTH - 1)]);
    let mut state = state_at(d, s.clone(), "deep");
    let wrap = wrap_in("blockquote");
    while let Some(next) = run(&state, &wrap) {
        state = next;
    }
    let saved = state.doc.to_doc().expect("saves");
    let loaded = s.node_from_doc(&saved).expect("loads back");
    assert_eq!(depth(&loaded), MAX_DEPTH);
}

#[test]
fn an_open_paste_that_fits_is_not_flattened() {
    let s = schema();
    let item = |t: &str| {
        s.branch("list_item", Fragment::from_node(para(&s, t)))
            .unwrap()
    };
    let list = |items: Vec<Node>| {
        s.branch("bullet_list", Fragment::from_children(items))
            .unwrap()
    };
    // The caret in an item 191 levels deep, and two items copied from inside
    // a list (open through the list, the items and their paragraphs). Their
    // list and items merge with the caret's: the paste adds no level.
    let d = doc(
        &s,
        vec![quoted(&s, list(vec![item("caret")]), MAX_DEPTH - 3)],
    );
    let mut state = state_at(d, s.clone(), "caret");
    state.selection = Selection::cursor(Pos(state.selection.from().0 + 5));
    let slice = Slice::new(Fragment::from_node(list(vec![item("a"), item("b")])), 3, 3);
    let mut tr = state.tr();
    tr.replace_selection(slice).expect("the paste goes in");
    let next = state.apply(tr);
    assert_eq!(depth(&next.doc), MAX_DEPTH - 1);
    let mut items = Vec::new();
    next.doc
        .nodes_between(0, next.doc.content_size(), &mut |n: &Node, _, _| {
            if n.type_name() == "list_item" {
                items.push(all_text(n));
            }
            true
        });
    assert_eq!(items, ["careta", "b"]);
}
