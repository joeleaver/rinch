//! The style writes keep every box's stored style equal to its base with its
//! overrides applied, and record exactly the fields an override changed.

use super::{LayoutBoxId, LayoutTree, OverrideSource};
use crate::node::{NodeContext, RawNodeId};

fn new_box(tree: &mut LayoutTree, id: RawNodeId, style: taffy::Style) -> taffy::NodeId {
    tree.new_box(LayoutBoxId::node(id), style, Some(NodeContext::Element(id)))
        .unwrap()
}

fn base() -> taffy::Style {
    taffy::Style {
        display: taffy::Display::Block,
        size: taffy::Size {
            width: taffy::Dimension::length(100.0),
            height: taffy::Dimension::auto(),
        },
        flex_grow: 2.0,
        ..Default::default()
    }
}

/// The stored style is the base with the box's overrides applied.
#[track_caller]
fn assert_composes(tree: &LayoutTree, node: taffy::NodeId, base: &taffy::Style) {
    let expected = match tree.style_overrides(node) {
        Some(o) => o.applied_to(base),
        None => base.clone(),
    };
    assert_eq!(*tree.style(node).unwrap(), expected);
}

#[test]
fn an_override_records_exactly_the_fields_it_changed() {
    let mut tree = LayoutTree::new();
    let n = new_box(&mut tree, 1, base());
    assert!(tree.style_overrides(n).is_none());

    let mut next = base();
    next.size.height = taffy::Dimension::length(40.0);
    next.margin.left = taffy::LengthPercentageAuto::length(5.0);
    assert!(tree.override_style(n, OverrideSource::Calc, next).unwrap());

    let o = tree.style_overrides(n).unwrap();
    assert_eq!(o.fields.size.height, Some(taffy::Dimension::length(40.0)));
    assert_eq!(
        o.fields.size.width, None,
        "an unchanged field is not recorded"
    );
    assert_eq!(
        o.fields.margin.left,
        Some(taffy::LengthPercentageAuto::length(5.0))
    );
    assert_eq!(o.fields.margin.right, None);
    assert_eq!(o.source_names(), vec!["calc"]);
    assert_composes(&tree, n, &base());
}

#[test]
fn a_later_override_of_the_same_field_wins_and_the_sources_add_up() {
    let mut tree = LayoutTree::new();
    let n = new_box(&mut tree, 1, base());
    let mut first = base();
    first.size.height = taffy::Dimension::length(40.0);
    tree.override_style(n, OverrideSource::Calc, first.clone())
        .unwrap();
    let mut second = first;
    second.size.height = taffy::Dimension::length(70.0);
    second.display = taffy::Display::None;
    tree.override_style(n, OverrideSource::OutOfFlow, second)
        .unwrap();

    let o = tree.style_overrides(n).unwrap();
    assert_eq!(o.fields.size.height, Some(taffy::Dimension::length(70.0)));
    assert_eq!(o.fields.display, Some(taffy::Display::None));
    assert_eq!(o.source_names(), vec!["out-of-flow", "calc"]);
    assert_composes(&tree, n, &base());
}

#[test]
fn an_override_that_changes_nothing_writes_nothing() {
    let mut tree = LayoutTree::new();
    let n = new_box(&mut tree, 1, base());
    assert!(
        !tree
            .override_style(n, OverrideSource::Display, base())
            .unwrap()
    );
    assert!(tree.style_overrides(n).is_none());
}

#[test]
fn a_base_write_drops_every_override() {
    let mut tree = LayoutTree::new();
    let n = new_box(&mut tree, 1, base());
    let mut next = base();
    next.contain = taffy::Contain::LAYOUT;
    tree.override_style(n, OverrideSource::Contain, next)
        .unwrap();
    assert!(tree.style_overrides(n).is_some());

    let mut new_base = base();
    new_base.flex_grow = 3.0;
    tree.set_base_style(n, new_base.clone()).unwrap();
    assert!(tree.style_overrides(n).is_none());
    assert_eq!(*tree.style(n).unwrap(), new_base);
}

#[test]
fn a_style_over_its_base_records_the_difference_and_rebasing_re_records_it() {
    let mut tree = LayoutTree::new();
    let n = new_box(&mut tree, 1, taffy::Style::default());
    let mut baked = base();
    baked.size.height = taffy::Dimension::length(300.0);
    tree.set_style_over_base(n, &base(), baked.clone(), OverrideSource::OutOfFlow)
        .unwrap();
    let o = tree.style_overrides(n).unwrap();
    assert_eq!(o.fields.size.height, Some(taffy::Dimension::length(300.0)));
    assert_eq!(o.fields.size.width, None);
    assert_composes(&tree, n, &base());

    // A new base whose width is now the stored one: the stored style holds
    // its width over this base no more, and still holds its height.
    let mut new_base = base();
    new_base.size.width = taffy::Dimension::length(100.0);
    new_base.size.height = taffy::Dimension::length(10.0);
    tree.rebase_overrides(n, &new_base, None).unwrap();
    let o = tree.style_overrides(n).unwrap();
    assert_eq!(o.fields.size.height, Some(taffy::Dimension::length(300.0)));
    assert_eq!(
        o.source_names(),
        vec!["out-of-flow"],
        "the sources are kept"
    );
    assert_composes(&tree, n, &new_base);

    // Rebased onto a base equal to the stored style, it holds nothing.
    tree.rebase_overrides(n, &baked, None).unwrap();
    assert!(tree.style_overrides(n).is_none());
}

#[test]
fn a_restyle_over_a_new_base_keeps_the_fields_it_did_not_write() {
    let mut tree = LayoutTree::new();
    let n = new_box(&mut tree, 1, base());
    let mut next = base();
    next.border.top = taffy::LengthPercentage::length(3.0);
    next.size.width = taffy::Dimension::length(40.0);
    tree.override_style(n, OverrideSource::TableBorder, next)
        .unwrap();

    // The table's records change: its tracks are base, and it writes them
    // and the width over the stored style, so the border it did not write
    // stands and the width it did write is base again.
    let mut new_base = base();
    new_base.grid_template_columns = vec![taffy::GridTemplateComponent::Single(taffy::MinMax {
        min: taffy::MinTrackSizingFunction::auto(),
        max: taffy::MaxTrackSizingFunction::auto(),
    })];
    new_base.size.width = taffy::Dimension::length(60.0);
    let mut restyled = tree.style(n).unwrap().clone();
    restyled.grid_template_columns = new_base.grid_template_columns.clone();
    restyled.size.width = new_base.size.width;
    tree.restyle_over_base(n, &new_base, restyled).unwrap();

    let o = tree.style_overrides(n).unwrap();
    assert_eq!(
        o.fields.border.top,
        Some(taffy::LengthPercentage::length(3.0))
    );
    assert_eq!(o.fields.size.width, None, "the width is base again");
    assert_eq!(
        o.source_names(),
        vec!["table border"],
        "the sources are kept"
    );
    assert_composes(&tree, n, &new_base);
}

#[test]
fn a_removed_box_leaves_no_overrides() {
    let mut tree = LayoutTree::new();
    let n = new_box(&mut tree, 1, base());
    let mut next = base();
    next.display = taffy::Display::None;
    tree.override_style(n, OverrideSource::Display, next)
        .unwrap();
    tree.remove(n).unwrap();
    assert!(tree.overrides.is_empty());
}

#[test]
#[cfg(debug_assertions)]
#[should_panic(expected = "outside the overridable set")]
fn an_override_of_a_base_only_field_is_refused() {
    let mut tree = LayoutTree::new();
    let n = new_box(&mut tree, 1, base());
    let mut next = base();
    next.flex_grow = 9.0;
    let _ = tree.override_style(n, OverrideSource::Calc, next);
}
