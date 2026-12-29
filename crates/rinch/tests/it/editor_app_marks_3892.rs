//! A mark of an app's own, declared, set, copied and loaded with nothing but `rinch`
//! (PR #3892): this file names no other crate, so it stops compiling when `rinch` no
//! longer exports what an app needs. The code is the guide's example
//! (`docs/src/guide/contenteditable.md`, "Marks of your own").

use rinch::editor::{AttrSpec, AttrValue, Attrs, Mark, MarkSpan, MarkSpec, Schema};
use rinch::prelude::*;
use std::rc::Rc;

const SIZES: [(&str, &str); 2] = [("small", "0.8em"), ("large", "1.5em")];

fn schema_with_size() -> Schema {
    let size = MarkSpec::builder("size")
        .attr("step", AttrSpec::required())
        .excludes("size")
        .span(MarkSpan {
            write: |attrs| {
                let step = attrs.get_str("step")?;
                let (_, css) = SIZES.iter().find(|(name, _)| *name == step)?;
                Some(vec![
                    ("data-size", step.to_string()),
                    ("style", format!("font-size: {css}")),
                ])
            },
            read: |attributes| {
                let (_, step) = attributes.iter().find(|(name, _)| name == "data-size")?;
                SIZES.iter().find(|(name, _)| name == step)?;
                Some(Attrs::from_iter([("step", AttrValue::from(step.as_str()))]))
            },
        })
        .build();
    Schema::starter_kit_builder().mark("size", size).build()
}

fn set_size(editor: &EditorHandle, step: &str) -> bool {
    editor.update(|state| {
        let (from, to) = (state.selection.from().0, state.selection.to().0);
        if from == to {
            return None;
        }
        let size = state.schema().mark_type("size")?.clone();
        let attrs = Attrs::from_iter([("step", AttrValue::from(step))]);
        let mut tr = state.tr();
        tr.add_mark(from, to, Mark::new(size, attrs)).ok()?;
        Some(tr)
    })
}

#[test]
fn an_app_declares_sets_and_copies_its_own_mark_through_rinch_alone() {
    let editor = create_editor_with_schema(Rc::new(schema_with_size()));
    assert!(editor.load_html("<p>text</p>"));
    assert!(!set_size(&editor, "large"), "nothing is selected");
    editor.command("selectAll");
    assert!(set_size(&editor, "small"));
    assert!(set_size(&editor, "large"));
    let (html, plain) = editor.selection_clipboard().unwrap();
    let span = r#"<span data-size="large" style="font-size: 1.5em">text</span>"#;
    assert!(html.contains(span), "{html}");
    assert_eq!(plain, "text");

    // Another editor over such a schema reads it; one without the mark keeps the text.
    let other = create_editor_with_schema(Rc::new(schema_with_size()));
    assert!(other.load_html(&html));
    other.command("selectAll");
    assert!(other.selection_clipboard().unwrap().0.contains(span));
    let without = create_editor();
    assert!(without.load_html(&html));
    without.command("selectAll");
    let (html, plain) = without.selection_clipboard().unwrap();
    assert!(!html.contains("data-size"), "{html}");
    assert_eq!(plain, "text");

    // A document that holds it is refused by an editor without it, which keeps its own.
    without.load_html("<p>mine</p>");
    without.load_doc(editor.doc());
    without.command("selectAll");
    assert_eq!(without.selection_clipboard().unwrap().1, "mine");
}
