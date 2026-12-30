//! #3950: `add_mark` takes out what the new mark excludes, for every mark
//! type, as ProseMirror's `Transform.addMark` does. A `link` over a `link`
//! left both, since the type does not name itself in `excludes`.
use rinch_editor_core::schema::{AttrSpec, MarkSpec};
use rinch_editor_core::serialize::{node_to_html, slice_from_html};
use rinch_editor_core::{
    AttrValue, Attrs, EditorState, Mark, Node, Pos, Schema, Selection, default_plugins,
};
use std::rc::Rc;

fn schema() -> Rc<Schema> {
    let id = |name: &str| MarkSpec::builder(name).attr("id", AttrSpec::required());
    Rc::new(
        Schema::starter_kit_builder()
            .mark("comment", id("comment").build())
            .mark("size", id("size").excludes("size comment").build())
            .mark("alone", MarkSpec::builder("alone").excludes("").build())
            .build(),
    )
}

fn mark(s: &Schema, name: &str, value: &str) -> Mark {
    let attr = match name {
        "link" => "href",
        "highlight" | "text_color" => "color",
        "comment" | "size" => "id",
        _ => return Mark::simple(s.mark_type(name).unwrap().clone()),
    };
    let mt = s.mark_type(name).unwrap().clone();
    let attrs = mt
        .compute_attrs(&Attrs::from_iter([(attr, AttrValue::from(value))]))
        .unwrap();
    Mark::new(mt, attrs)
}

fn state(s: &Rc<Schema>, html: &str) -> EditorState {
    let doc = s
        .branch("doc", slice_from_html(s, html).unwrap().content)
        .unwrap();
    EditorState::create(s.clone(), doc, default_plugins())
}

fn add(st: &EditorState, from: usize, to: usize, mark: Mark) -> EditorState {
    let mut tr = st.tr();
    tr.add_mark(from, to, mark).unwrap();
    st.apply(tr)
}

/// Each run of the document's text, with its marks: `ab[link=1]`.
fn runs(doc: &Node) -> String {
    let mut out = Vec::new();
    for block in doc.content().children() {
        for run in block.content().children() {
            let marks: Vec<String> = run
                .marks()
                .iter()
                .map(|m| {
                    let value = ["href", "color", "id"]
                        .iter()
                        .find_map(|a| m.attrs.get_str(a));
                    match value {
                        Some(v) => format!("{}={v}", m.type_name()),
                        None => m.type_name().to_string(),
                    }
                })
                .collect();
            out.push(format!(
                "{}[{}]",
                run.text().unwrap_or("?"),
                marks.join(" ")
            ));
        }
    }
    out.join("")
}

/// Undone, the document is what it was; redone, what `add_mark` made.
fn undoes(before: &EditorState, after: &EditorState) {
    let undone = after.run("undo").expect("undo");
    assert_eq!(undone.doc, before.doc);
    assert_eq!(undone.run("redo").expect("redo").doc, after.doc);
}

#[test]
fn a_mark_that_is_on_a_text_once_replaces_the_one_there() {
    let s = schema();
    for name in ["link", "highlight", "text_color", "size"] {
        let one = add(&state(&s, "<p>abcdef</p>"), 2, 5, mark(&s, name, "1"));
        for (from, to, want) in [
            (2, 5, "a[]bcd[N=2]ef[]"),
            (3, 4, "a[]b[N=1]c[N=2]d[N=1]ef[]"),
            (1, 3, "ab[N=2]cd[N=1]ef[]"),
            (4, 7, "a[]bc[N=1]def[N=2]"),
            (1, 7, "abcdef[N=2]"),
            // Beside it, and nothing at all.
            (5, 7, "a[]bcd[N=1]ef[N=2]"),
            (3, 3, "a[]bcd[N=1]ef[]"),
        ] {
            let two = add(&one, from, to, mark(&s, name, "2"));
            assert_eq!(runs(&two.doc), want.replace('N', name), "{from}..{to}");
            if from < to {
                undoes(&one, &two);
            }
        }
        // The one that is there, again: no step.
        let mut tr = one.tr();
        tr.add_mark(2, 5, mark(&s, name, "1")).unwrap();
        assert!(!tr.doc_changed(), "{name}");
    }
}

/// Over two links and plain text, in two blocks.
#[test]
fn one_link_replaces_several() {
    let s = schema();
    let st = state(&s, "<p>abcd</p><p>ef</p>");
    let st = add(&st, 1, 3, mark(&s, "link", "1"));
    let st = add(&st, 3, 4, mark(&s, "link", "2"));
    let st = add(&st, 7, 8, mark(&s, "link", "3"));
    let st = add(&st, 2, 4, mark(&s, "bold", ""));
    let all = add(&st, 1, 9, mark(&s, "link", "9"));
    assert_eq!(
        runs(&all.doc),
        "a[link=9]bc[bold link=9]d[link=9]ef[link=9]"
    );
    undoes(&st, &all);
}

#[test]
fn marks_that_may_repeat_are_kept() {
    let s = schema();
    let one = add(&state(&s, "<p>abcd</p>"), 1, 4, mark(&s, "comment", "1"));
    let two = add(&one, 2, 5, mark(&s, "comment", "2"));
    assert_eq!(
        runs(&two.doc),
        "a[comment=1]bc[comment=1 comment=2]d[comment=2]"
    );
    undoes(&one, &two);
    // `size` names `comment`: it takes out both.
    let sized = add(&two, 1, 5, mark(&s, "size", "9"));
    assert_eq!(runs(&sized.doc), "abcd[size=9]");
    undoes(&two, &sized);
}

#[test]
fn every_excluded_type_goes_and_an_excluding_one_stays() {
    let s = schema();
    let all = ["bold", "italic", "strike", "underline", "link", "highlight"];
    let marked = all.iter().fold(state(&s, "<p>ab</p>"), |st, name| {
        add(&st, 1, 3, mark(&s, name, "1"))
    });
    // `code` names all but the highlight, and stays under a new bold.
    let code = add(&marked, 1, 3, mark(&s, "code", ""));
    assert_eq!(runs(&code.doc), "ab[code highlight=1]");
    undoes(&marked, &code);
    let refused = add(&code, 1, 3, mark(&s, "bold", ""));
    assert_eq!(runs(&refused.doc), "ab[code highlight=1]");
    let alone = add(&marked, 2, 3, mark(&s, "alone", ""));
    assert!(
        runs(&alone.doc).ends_with("b[alone]"),
        "{}",
        runs(&alone.doc)
    );
    undoes(&marked, &alone);
    let sup = add(&state(&s, "<p>ab</p>"), 1, 3, mark(&s, "subscript", ""));
    let sup = add(&sup, 1, 3, mark(&s, "superscript", ""));
    assert_eq!(runs(&sup.doc), "ab[superscript]");
}

/// A pending mark is held to the same rule as one on a text.
#[test]
fn a_stored_link_replaces_the_link_at_the_caret() {
    let s = schema();
    let st = add(&state(&s, "<p>abcd</p>"), 1, 5, mark(&s, "link", "1"));
    let mut tr = st.tr();
    tr.set_selection(Selection::cursor(Pos(3)));
    tr.add_stored_mark(mark(&s, "link", "2"));
    tr.insert_text("X").unwrap();
    let done = st.apply(tr);
    assert_eq!(runs(&done.doc), "ab[link=1]X[link=2]cd[link=1]");
    assert_eq!(
        node_to_html(&done.doc).matches("<a ").count(),
        3,
        "{}",
        node_to_html(&done.doc)
    );
}
