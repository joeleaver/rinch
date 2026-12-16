//! An image's source, data attributes and width reach its host.

use super::*;

/// The `<img>` of an image asks for the source the app chose from the
/// node's attrs (`set_image_source`), and asks again when they change:
/// two images with one `src` can be two pictures.
#[test]
fn an_images_host_asks_for_the_source_the_app_chose_from_its_attrs() {
    use rinch_editor_core::{AttrValue, Attrs, SetNodeAttrStep};
    crate::images::set_image_source(|attrs| {
        let title = attrs.get_str("title").filter(|t| !t.is_empty())?;
        Some(format!("{}#{title}", attrs.get_str("src")?))
    });
    let h = harness();
    let s = schema();
    let img = |title: &str| {
        let mut attrs = Attrs::new().with("src", AttrValue::from("blob:1"));
        if !title.is_empty() {
            attrs = attrs.with("title", AttrValue::from(title));
        }
        s.create_node("image", attrs, Fragment::empty()).unwrap()
    };
    let p = s
        .branch(
            "paragraph",
            Fragment::from_children(vec![img("a"), img(""), img("b")]),
        )
        .unwrap();
    let st = state(s.clone(), doc_node(&s, vec![p]));
    let mut view = RinchDomEditorView::new(h.container.clone(), doc_ref(&h), &st);
    let srcs = |h: &Harness| -> Vec<String> {
        children(h, children(h, h.container_id)[0])
            .into_iter()
            .map(|id| h.doc.borrow().get_attribute(id, "src").unwrap_or_default())
            .collect()
    };
    assert_eq!(srcs(&h), ["blob:1#a", "blob:1", "blob:1#b"]);

    // An attribute edit asks for the new source, on the same `<img>`.
    let host = children(&h, children(&h, h.container_id)[0])[1];
    let mut tr = st.tr();
    tr.step(Box::new(SetNodeAttrStep::new(
        2,
        "title",
        AttrValue::from("c"),
    )))
    .unwrap();
    let next = st.apply(tr);
    view.update_dom(&st, &next);
    assert_eq!(srcs(&h), ["blob:1#a", "blob:1#c", "blob:1#b"]);
    assert_eq!(children(&h, children(&h, h.container_id)[0])[1], host);
    crate::images::clear_image_source();
}

/// An image's app data attributes and `width` reach its host element as
/// themselves and the `width` hint, and follow an attribute edit in place:
/// the same `<img>`, so a picture on screen is not torn down to change
/// them. A data attribute rinch reserves on the node is never written over
/// the view's own (`data-pm-type`).
#[test]
fn an_images_data_attrs_and_width_reach_its_host_and_follow_an_edit_in_place() {
    use rinch_editor_core::{AttrValue, Attrs, SetNodeAttrStep};
    let h = harness();
    let s = schema();
    let img = s
        .create_node(
            "image",
            Attrs::new().with("src", AttrValue::from("x.png")),
            Fragment::empty(),
        )
        .unwrap();
    let p = s
        .branch("paragraph", Fragment::from_children(vec![img]))
        .unwrap();
    let st = state(s.clone(), doc_node(&s, vec![p]));
    let mut view = RinchDomEditorView::new(h.container.clone(), doc_ref(&h), &st);
    let host = children(&h, children(&h, h.container_id)[0])[0];
    let attr = |name: &str| h.doc.borrow().get_attribute(host, name);
    assert_eq!(tag(&h, host).as_deref(), Some("img"));
    assert_eq!((attr("data-ref"), attr("width")), (None, None));

    let mut tr = st.tr();
    for (name, value) in [
        ("data-ref", "r1"),
        ("data-annotation-id", "a1"),
        ("data-pm-type", "paragraph"),
        ("data-rid", "7"),
    ] {
        tr.step(Box::new(SetNodeAttrStep::new(
            1,
            name,
            AttrValue::from(value),
        )))
        .unwrap();
    }
    tr.step(Box::new(SetNodeAttrStep::new(
        1,
        "width",
        AttrValue::Int(320),
    )))
    .unwrap();
    let next = st.apply(tr);
    view.update_dom(&st, &next);
    assert_eq!(
        children(&h, children(&h, h.container_id)[0])[0],
        host,
        "the same <img>"
    );
    assert_eq!(attr("data-ref").as_deref(), Some("r1"));
    assert_eq!(attr("data-annotation-id").as_deref(), Some("a1"));
    assert_eq!(attr("data-pm-type").as_deref(), Some("image"));
    assert_eq!(attr("data-rid"), None);
    assert_eq!(attr("width").as_deref(), Some("320"));
    assert_eq!(attr("src").as_deref(), Some("x.png"));

    // A width past the bound is shown at the bound.
    let mut tr = next.tr();
    tr.step(Box::new(SetNodeAttrStep::new(
        1,
        "width",
        AttrValue::Int(99_999_999_999_999),
    )))
    .unwrap();
    let huge = next.apply(tr);
    view.update_dom(&next, &huge);
    assert_eq!(attr("width").as_deref(), Some("65535"));
    view.update_dom(&huge, &next);
    assert_eq!(attr("width").as_deref(), Some("320"));

    // One changed, one taken away; and a width that is not positive is no
    // hint.
    let mut tr = next.tr();
    tr.step(Box::new(SetNodeAttrStep::new(
        1,
        "data-ref",
        AttrValue::from("r2"),
    )))
    .unwrap();
    tr.step(Box::new(SetNodeAttrStep {
        pos: 1,
        attr: "data-annotation-id".into(),
        value: None,
    }))
    .unwrap();
    tr.step(Box::new(SetNodeAttrStep::new(
        1,
        "width",
        AttrValue::Int(0),
    )))
    .unwrap();
    let last = next.apply(tr);
    view.update_dom(&next, &last);
    assert_eq!(attr("data-ref").as_deref(), Some("r2"));
    assert_eq!((attr("data-annotation-id"), attr("width")), (None, None));
    assert_eq!(attr("data-pm-type").as_deref(), Some("image"));
}

/// Review of PR #1518 (mutant M17): a reserved name the model carried
/// (a step can store any attr) and then drops is never removed from the
/// host: `data-pm-type` stays the view's own.
#[test]
fn review_1518_dropping_a_reserved_model_attr_keeps_the_hosts_own() {
    use rinch_editor_core::{AttrValue, Attrs, SetNodeAttrStep};
    let h = harness();
    let s = schema();
    let img = s
        .create_node(
            "image",
            Attrs::new().with("src", AttrValue::from("x.png")),
            Fragment::empty(),
        )
        .unwrap();
    let p = s
        .branch("paragraph", Fragment::from_children(vec![img]))
        .unwrap();
    let st = state(s.clone(), doc_node(&s, vec![p]));
    let mut view = RinchDomEditorView::new(h.container.clone(), doc_ref(&h), &st);
    let host = children(&h, children(&h, h.container_id)[0])[0];
    let mut tr = st.tr();
    tr.step(Box::new(SetNodeAttrStep::new(
        1,
        "data-pm-type",
        AttrValue::from("paragraph"),
    )))
    .unwrap();
    let next = st.apply(tr);
    view.update_dom(&st, &next);
    let mut tr = next.tr();
    tr.step(Box::new(SetNodeAttrStep {
        pos: 1,
        attr: "data-pm-type".into(),
        value: None,
    }))
    .unwrap();
    let last = next.apply(tr);
    view.update_dom(&next, &last);
    assert_eq!(
        h.doc
            .borrow()
            .get_attribute(host, "data-pm-type")
            .as_deref(),
        Some("image")
    );
}
/// The host shows only the data attributes the node keeps (the first
/// `MAX_DATA_ATTRS` by name): one pushed past the bound by an edit is taken
/// off the host, not left stale, and a value past `MAX_DATA_ATTR_VALUE` is
/// never stamped.
#[test]
fn the_host_shows_only_the_data_attrs_the_node_keeps() {
    use rinch_editor_core::schema::{MAX_DATA_ATTR_VALUE, MAX_DATA_ATTRS};
    use rinch_editor_core::{AttrValue, Attrs, SetNodeAttrStep};
    let h = harness();
    let s = schema();
    let mut attrs: Vec<(String, AttrValue)> = vec![("src".into(), AttrValue::from("x.png"))];
    attrs.extend((0..MAX_DATA_ATTRS).map(|i| (format!("data-k{i:02}"), AttrValue::from("v"))));
    attrs.push((
        "data-big".into(),
        AttrValue::from("x".repeat(MAX_DATA_ATTR_VALUE + 1)),
    ));
    let img = s
        .create_node("image", Attrs::from_iter(attrs), Fragment::empty())
        .unwrap();
    let p = s
        .branch("paragraph", Fragment::from_children(vec![img]))
        .unwrap();
    let st = state(s.clone(), doc_node(&s, vec![p]));
    let mut view = RinchDomEditorView::new(h.container.clone(), doc_ref(&h), &st);
    let host = children(&h, children(&h, h.container_id)[0])[0];
    let attr = |name: &str| h.doc.borrow().get_attribute(host, name);
    let last = format!("data-k{:02}", MAX_DATA_ATTRS - 1);
    assert_eq!(attr(&last).as_deref(), Some("v"));
    assert_eq!(attr("data-big"), None);
    // `data-a` sorts first and pushes the last one past the bound.
    let mut tr = st.tr();
    tr.step(Box::new(SetNodeAttrStep::new(
        1,
        "data-a",
        AttrValue::from("new"),
    )))
    .unwrap();
    let next = st.apply(tr);
    view.update_dom(&st, &next);
    assert_eq!(attr("data-a").as_deref(), Some("new"));
    assert_eq!(
        attr(&last),
        None,
        "pushed past the bound, taken off the host"
    );
}

/// Review of PR #1518: names rinch's desktop runtime reads on any element
/// (`data-tcm-item` by the text menu's hit walk, `data-block-index` by the
/// click text-hit walk, the input caret/selection state paint reads) must
/// not reach an editor `<img>` from a paste.
#[test]
fn review_1518_a_pasted_runtime_name_never_reaches_the_host() {
    let h = harness();
    let s = schema();
    let slice = rinch_editor_core::serialize::slice_from_html(
        &s,
        r#"<p><img src="x.png" data-tcm-item="3" data-block-index="0" data-cursor-pos="1" data-selection-start="0" data-cursor-visible="true" data-text-sel-start="0" data-text-sel-end="1" data-video-player="v" data-user-rid="1" data-ref="ok"></p>"#,
    )
    .unwrap();
    let p = slice.content.child(0).clone();
    let st = state(s.clone(), doc_node(&s, vec![p]));
    let _view = RinchDomEditorView::new(h.container.clone(), doc_ref(&h), &st);
    let host = children(&h, children(&h, h.container_id)[0])[0];
    let attr = |name: &str| h.doc.borrow().get_attribute(host, name);
    assert_eq!(tag(&h, host).as_deref(), Some("img"));
    assert_eq!(attr("data-ref").as_deref(), Some("ok"), "positive control");
    let leaked: Vec<&str> = [
        "data-tcm-item",
        "data-block-index",
        "data-cursor-pos",
        "data-selection-start",
        "data-cursor-visible",
        "data-text-sel-start",
        "data-text-sel-end",
        "data-video-player",
        "data-user-rid",
    ]
    .into_iter()
    .filter(|n| attr(n).is_some())
    .collect();
    assert!(leaked.is_empty(), "stamped on the editor <img>: {leaked:?}");
}
