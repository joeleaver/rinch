//! [`StyleOverrides`]: what rinch writes into a box's Taffy style after the
//! cascade, kept beside the style as data.
//!
//! A box's Taffy style starts as its **base**: for an element, what its
//! computed style maps to (`RinchDocument::base_taffy_style`); for a box no
//! element stands for (a text leaf, an anonymous block box, a measure leaf),
//! what its builder gives it. Layout then rewrites some fields from what the
//! cascade cannot know: a `calc()` resolved against the last compute's sizes,
//! an out-of-flow box sized from a containing block that is not its layout
//! parent, a collapsed table border, a blank run hidden, a float's
//! containment. Until stage 2
//! of `docs/design/taffy-own-storage.md` those rewrites lived only in the
//! stored style, so nothing but Taffy's copy said what a box's style was.
//!
//! Now every rewrite goes through [`super::LayoutTree::override_style`] (or,
//! where the cascade composes a box's style from its base and an out-of-flow
//! size in one step, [`super::LayoutTree::set_style_over_base`]), which records
//! each field it changes here, with the [`OverrideSource`] that changed it, and
//! the stored style is always the base with these applied:
//! `RinchDocument::taffy_style_violations` checks exactly that after every
//! layout under `RINCH_TREE_CHECK`. Stage 3 drops the stored copy and reads a
//! box's style as a view over its computed style and these.
//!
//! An atomic inline's style pinned for one measure (`ifc`'s
//! `measure_inline_blocks_with` and its callers) is not an override: it is put
//! back before the measure returns
//! ([`super::LayoutTree::set_pinned_style`]), and a pin left in place is a
//! stored style that is not its base with its overrides, which the check
//! reports.
//!
//! **Per field, the last write wins**, as it does in the stored style: a bake
//! may size a box whose `min-width` `calc_layout` resolved, and a later pass
//! may write either again. So an override is one value a field, not one
//! record a pass. A base write (the cascade's, or a box's builder) clears them
//! all, since it writes every field; a table's rewrite over a new base
//! ([`super::LayoutTree::restyle_over_base`]) keeps the fields it did not
//! write.

/// Which pass wrote an override. Recorded per box (not per field) as a set,
/// for the check's report and for reading a box's state while debugging.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum OverrideSource {
    /// An out-of-flow box sized from its containing block
    /// (`out_of_flow::size`): at the style sites, by the passes after a
    /// compute, and by the inset fast path's rebake.
    OutOfFlow = 1 << 0,
    /// A mixed `calc()` resolved against the last compute's sizes, or a
    /// caption's margins against its table (`calc_layout`).
    Calc = 1 << 1,
    /// The insets the inset fast path writes (#280), ahead of the cascade.
    Inset = 1 << 2,
    /// A collapsing table's resolved borders (`table_layout`).
    TableBorder = 1 << 3,
    /// A display decided after the cascade: a blank run hidden or shown, a
    /// text leaf shown or hidden in an item container, a float's
    /// block-level replaced sibling, a box that should never lay out.
    Display = 1 << 4,
    /// A float's containment (`floats`).
    Contain = 1 << 5,
}

/// One optional value per Taffy field rinch rewrites after the cascade.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct FieldOverrides {
    /// `display`.
    pub display: Option<taffy::Display>,
    /// `contain`.
    pub contain: Option<taffy::Contain>,
    /// `size`.
    pub size: taffy::Size<Option<taffy::Dimension>>,
    /// `min_size`.
    pub min_size: taffy::Size<Option<taffy::LengthPercentageAuto>>,
    /// `max_size`.
    pub max_size: taffy::Size<Option<taffy::LengthPercentageAuto>>,
    /// `flex_basis`.
    pub flex_basis: Option<taffy::Dimension>,
    /// `padding`.
    pub padding: taffy::Rect<Option<taffy::LengthPercentage>>,
    /// `margin`.
    pub margin: taffy::Rect<Option<taffy::LengthPercentageAuto>>,
    /// `inset`.
    pub inset: taffy::Rect<Option<taffy::LengthPercentageAuto>>,
    /// `gap`.
    pub gap: taffy::Size<Option<taffy::LengthPercentage>>,
    /// `border`.
    pub border: taffy::Rect<Option<taffy::LengthPercentage>>,
}

/// Record `to` in `slot` if it differs from `from`.
fn note<T: Copy + PartialEq>(slot: &mut Option<T>, from: T, to: T) {
    if from != to {
        *slot = Some(to);
    }
}

fn note_size<T: Copy + PartialEq>(
    slot: &mut taffy::Size<Option<T>>,
    from: taffy::Size<T>,
    to: taffy::Size<T>,
) {
    note(&mut slot.width, from.width, to.width);
    note(&mut slot.height, from.height, to.height);
}

fn note_rect<T: Copy + PartialEq>(
    slot: &mut taffy::Rect<Option<T>>,
    from: taffy::Rect<T>,
    to: taffy::Rect<T>,
) {
    note(&mut slot.left, from.left, to.left);
    note(&mut slot.right, from.right, to.right);
    note(&mut slot.top, from.top, to.top);
    note(&mut slot.bottom, from.bottom, to.bottom);
}

fn put<T: Copy>(slot: &mut T, value: Option<T>) {
    if let Some(v) = value {
        *slot = v;
    }
}

fn put_size<T: Copy>(slot: &mut taffy::Size<T>, value: taffy::Size<Option<T>>) {
    put(&mut slot.width, value.width);
    put(&mut slot.height, value.height);
}

fn put_rect<T: Copy>(slot: &mut taffy::Rect<T>, value: taffy::Rect<Option<T>>) {
    put(&mut slot.left, value.left);
    put(&mut slot.right, value.right);
    put(&mut slot.top, value.top);
    put(&mut slot.bottom, value.bottom);
}

impl FieldOverrides {
    /// Whether no field is overridden.
    pub fn is_empty(&self) -> bool {
        *self == Self::default()
    }

    /// Record every field that differs between `from` and `to` as `to`'s
    /// value. `Err` names a field that changed but is not one rinch may
    /// rewrite after the cascade — a base field some site rewrote by hand.
    pub fn note_changes(&mut self, from: &taffy::Style, to: &taffy::Style) -> Result<(), String> {
        note(&mut self.display, from.display, to.display);
        note(&mut self.contain, from.contain, to.contain);
        note_size(&mut self.size, from.size, to.size);
        note_size(&mut self.min_size, from.min_size, to.min_size);
        note_size(&mut self.max_size, from.max_size, to.max_size);
        note(&mut self.flex_basis, from.flex_basis, to.flex_basis);
        note_rect(&mut self.padding, from.padding, to.padding);
        note_rect(&mut self.margin, from.margin, to.margin);
        note_rect(&mut self.inset, from.inset, to.inset);
        note_size(&mut self.gap, from.gap, to.gap);
        note_rect(&mut self.border, from.border, to.border);
        // Everything else must be untouched: put the overridable fields of
        // `to` into a copy of `from` and compare the rest. A debug check (the
        // copy is a whole style, grid tracks included): the style check
        // catches the same mistake after the layout, without saying where.
        #[cfg(debug_assertions)]
        {
            let mut rest = from.clone();
            Self::copy_overridable_fields(to, &mut rest);
            if rest != *to {
                return Err(format!(
                    "a field outside the overridable set changed: {from:?} -> {to:?}"
                ));
            }
        }
        Ok(())
    }

    /// Copy the overridable fields of `to` into `rest`.
    #[cfg(debug_assertions)]
    fn copy_overridable_fields(to: &taffy::Style, rest: &mut taffy::Style) {
        rest.display = to.display;
        rest.contain = to.contain;
        rest.size = to.size;
        rest.min_size = to.min_size;
        rest.max_size = to.max_size;
        rest.flex_basis = to.flex_basis;
        rest.padding = to.padding;
        rest.margin = to.margin;
        rest.inset = to.inset;
        rest.gap = to.gap;
        rest.border = to.border;
    }

    /// Write every overridden field into `style`.
    pub fn apply(&self, style: &mut taffy::Style) {
        put(&mut style.display, self.display);
        put(&mut style.contain, self.contain);
        put_size(&mut style.size, self.size);
        put_size(&mut style.min_size, self.min_size);
        put_size(&mut style.max_size, self.max_size);
        put(&mut style.flex_basis, self.flex_basis);
        put_rect(&mut style.padding, self.padding);
        put_rect(&mut style.margin, self.margin);
        put_rect(&mut style.inset, self.inset);
        put_size(&mut style.gap, self.gap);
        put_rect(&mut style.border, self.border);
    }
}

/// Every rewrite of one box's Taffy style since its last base write. See the
/// module docs.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct StyleOverrides {
    /// The fields rewritten, each with its latest value.
    pub fields: FieldOverrides,
    /// The [`OverrideSource`]s that wrote them, as a bit set.
    pub sources: u8,
}

impl StyleOverrides {
    /// Whether nothing is overridden.
    pub fn is_empty(&self) -> bool {
        self.fields.is_empty()
    }

    /// The sources that wrote these overrides, by name.
    pub fn source_names(&self) -> Vec<&'static str> {
        use OverrideSource as S;
        [
            (S::OutOfFlow, "out-of-flow"),
            (S::Calc, "calc"),
            (S::Inset, "inset"),
            (S::TableBorder, "table border"),
            (S::Display, "display"),
            (S::Contain, "contain"),
        ]
        .into_iter()
        .filter(|(s, _)| self.sources & *s as u8 != 0)
        .map(|(_, name)| name)
        .collect()
    }

    /// The style a box with base `base` and these overrides has.
    pub fn applied_to(&self, base: &taffy::Style) -> taffy::Style {
        let mut style = base.clone();
        self.fields.apply(&mut style);
        style
    }
}
