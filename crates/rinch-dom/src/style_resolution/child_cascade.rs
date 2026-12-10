//! What a cascaded element's new style asks of its children, and whether
//! a style makes its children flex or grid items.

use style::properties::ComputedValues;

/// Whether `style`'s **inside** is a flex or grid formatting context, by
/// either outside — `flex`/`inline-flex`/`grid`/`inline-grid` all answer
/// `true` (#542). `none` and `contents` generate no box and so no formatting
/// context for anything to be an item of.
pub(super) fn style_is_flex_or_grid_container(style: &ComputedValues) -> bool {
    use style::values::specified::box_::DisplayInside;

    let display = style.get_box().clone_display();
    if display.is_none() || display.is_contents() {
        return false;
    }
    matches!(display.inside(), DisplayInside::Flex | DisplayInside::Grid)
}

/// What an element's new style requires of its children's styles.
///
/// Ordered: each variant asks for at least what the one before it does.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum ChildCascade {
    /// Nothing a child inherits changed.
    Skip,
    /// Only reset properties changed; a child that explicitly `inherit`s one
    /// (`ComputedValueFlags::INHERITS_RESET_STYLE`) is re-cascaded.
    IfInheritReset,
    /// Something inherited changed: every child is re-cascaded (and each
    /// decides for its own children).
    Cascade,
    /// Every descendant is re-matched and re-cascaded — a restyle hint for the
    /// whole subtree (`RESTYLE_DESCENDANTS`).
    Subtree,
}

/// Compare an element's style before and after a cascade, and answer what its
/// children need — Stylo's `accumulate_damage_for` / `ChildRestyleRequirement`,
/// which lives in Stylo's own traversal and so never runs for rinch's.
///
/// Children must follow when anything they can read from the parent changed:
/// an inherited style struct (font, inherited text / box / table / UI / SVG,
/// list),
/// a custom property, the inherited computed-value flags (text-decoration
/// propagation among them), the effective zoom, the writing mode, or the
/// `display` (blockification of children and `display: contents` read it).
/// Otherwise only a child that explicitly inherits a reset property can
/// differ. Servo's own `compute_style_difference` never says "reset only"
/// (a FIXME there), so it would re-cascade every child on any change — this
/// is what lets a `:hover { background }` cascade one element instead of its
/// subtree.
pub(crate) fn child_cascade(old: Option<&ComputedValues>, new: &ComputedValues) -> ChildCascade {
    let Some(old) = old else {
        return ChildCascade::Cascade;
    };
    if std::ptr::eq(old, new) {
        return ChildCascade::Skip;
    }
    fn same<T: PartialEq>(a: &T, b: &T) -> bool {
        std::ptr::eq(a, b) || a == b
    }
    let inherited_same = old.flags.maybe_inherited() == new.flags.maybe_inherited()
        && old.effective_zoom == new.effective_zoom
        && old.writing_mode == new.writing_mode
        && same(old.get_font(), new.get_font())
        && same(old.get_inherited_text(), new.get_inherited_text())
        && same(old.get_inherited_box(), new.get_inherited_box())
        && same(old.get_inherited_table(), new.get_inherited_table())
        && same(old.get_inherited_ui(), new.get_inherited_ui())
        && same(old.get_inherited_svg(), new.get_inherited_svg())
        && same(old.get_list(), new.get_list())
        && old.custom_properties() == new.custom_properties()
        && old.clone_display() == new.clone_display();
    if !inherited_same {
        return ChildCascade::Cascade;
    }
    let reset_same = same(old.get_background(), new.get_background())
        && same(old.get_border(), new.get_border())
        && same(old.get_box(), new.get_box())
        && same(old.get_column(), new.get_column())
        && same(old.get_counters(), new.get_counters())
        && same(old.get_effects(), new.get_effects())
        && same(old.get_margin(), new.get_margin())
        && same(old.get_outline(), new.get_outline())
        && same(old.get_padding(), new.get_padding())
        && same(old.get_position(), new.get_position())
        && same(old.get_svg(), new.get_svg())
        && same(old.get_table(), new.get_table())
        && same(old.get_text(), new.get_text())
        && same(old.get_ui(), new.get_ui());
    if reset_same {
        ChildCascade::Skip
    } else {
        ChildCascade::IfInheritReset
    }
}
