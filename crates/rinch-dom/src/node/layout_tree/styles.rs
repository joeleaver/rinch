//! The writes of a box's Taffy style: every one says whether it is the box's
//! **base** or an **override** of some of its fields (see [`super::overrides`]),
//! so that the stored style is always the base with the box's overrides
//! applied. There is no plain `set_style`.

use super::LayoutTree;
use super::overrides::{FieldOverrides, OverrideSource, StyleOverrides};

/// Record in `fields` every change from `from` to `to`, and say if one of
/// them is a field no override may change (a programming error: the check
/// reports the stored style it leaves).
#[track_caller]
fn note_or_complain(fields: &mut FieldOverrides, from: &taffy::Style, to: &taffy::Style) {
    if let Err(e) = fields.note_changes(from, to) {
        debug_assert!(false, "{e}");
    }
}

impl LayoutTree {
    /// Store `style` for `node` and mark its box dirty, on both trees
    /// (`TaffyTree::set_style` marks the node dirty, whatever the style).
    #[inline]
    #[track_caller]
    fn write_style(&mut self, node: taffy::NodeId, style: taffy::Style) -> taffy::TaffyResult<()> {
        let id = self.expect_box(node);
        self.taffy.set_style(node, style)?;
        self.boxes.mark_dirty(id);
        Ok(())
    }

    /// The overrides box `node` holds, if it holds any.
    pub fn style_overrides(&self, node: taffy::NodeId) -> Option<&StyleOverrides> {
        let id = self.box_of(node)?;
        self.overrides.get(&id).map(|o| &**o)
    }

    /// Write `node`'s **base** style: what its computed style maps to, or
    /// what its builder gives a box no element stands for. Every override the
    /// box held is dropped, since a base write writes every field.
    #[track_caller]
    pub fn set_base_style(
        &mut self,
        node: taffy::NodeId,
        base: taffy::Style,
    ) -> taffy::TaffyResult<()> {
        let id = self.expect_box(node);
        self.overrides.remove(&id);
        self.write_style(node, base)
    }

    /// Write `style`, which is `base` with some fields rewritten by `source`
    /// (the cascade's out-of-flow sizing, composed in the same step): the
    /// overrides become exactly the fields where `style` differs from `base`.
    #[track_caller]
    pub fn set_style_over_base(
        &mut self,
        node: taffy::NodeId,
        base: &taffy::Style,
        style: taffy::Style,
        source: OverrideSource,
    ) -> taffy::TaffyResult<()> {
        let id = self.expect_box(node);
        let mut fields = FieldOverrides::default();
        note_or_complain(&mut fields, base, &style);
        if fields.is_empty() {
            self.overrides.remove(&id);
        } else {
            self.overrides.insert(
                id,
                Box::new(StyleOverrides {
                    fields,
                    sources: source as u8,
                }),
            );
        }
        self.write_style(node, style)
    }

    /// Keep `node`'s stored style, re-recording its overrides against a new
    /// `base`: the cascade's write found the stored style already what the
    /// new base and its out-of-flow sizing compose to (`calc()`s resolved),
    /// so it writes nothing, but the fields the stored style holds over the
    /// base may differ from those over the old one. The sources recorded so
    /// far are kept, with `source` added (the cascade's out-of-flow sizing,
    /// where it sized the box).
    #[track_caller]
    pub fn rebase_overrides(
        &mut self,
        node: taffy::NodeId,
        base: &taffy::Style,
        source: Option<OverrideSource>,
    ) -> taffy::TaffyResult<()> {
        let id = self.expect_box(node);
        let stored = self.taffy.style(node)?;
        let mut fields = FieldOverrides::default();
        note_or_complain(&mut fields, base, stored);
        if fields.is_empty() {
            self.overrides.remove(&id);
        } else {
            let sources =
                self.overrides.get(&id).map_or(0, |o| o.sources) | source.map_or(0, |s| s as u8);
            self.overrides
                .insert(id, Box::new(StyleOverrides { fields, sources }));
        }
        Ok(())
    }

    /// Write `style` over a new `base`, keeping the sources the box's
    /// overrides came from: a table's rebuild rewrites what its parts' styles
    /// carry from their table records (tracks, placements, a cell's
    /// `vertical-align` padding), which is base, since the base reads those
    /// records too; it writes them over the stored style, so the fields
    /// another pass overrode (a resolved `calc()`, a collapsed border) stand
    /// unless the rebuild wrote them. The overrides become exactly the fields
    /// where `style` differs from `base`.
    #[track_caller]
    pub fn restyle_over_base(
        &mut self,
        node: taffy::NodeId,
        base: &taffy::Style,
        style: taffy::Style,
    ) -> taffy::TaffyResult<()> {
        self.write_style(node, style)?;
        self.rebase_overrides(node, base, None)
    }

    /// Rewrite some of `node`'s fields after the cascade: `style` is its
    /// stored style with those fields changed by `source`. Each changed field
    /// is recorded as an override. `Ok(false)`, writing nothing, when `style`
    /// is the stored style.
    #[track_caller]
    pub fn override_style(
        &mut self,
        node: taffy::NodeId,
        source: OverrideSource,
        style: taffy::Style,
    ) -> taffy::TaffyResult<bool> {
        let id = self.expect_box(node);
        let stored = self.taffy.style(node)?;
        if *stored == style {
            return Ok(false);
        }
        let entry = self.overrides.entry(id).or_default();
        note_or_complain(&mut entry.fields, stored, &style);
        entry.sources |= source as u8;
        self.write_style(node, style)?;
        Ok(true)
    }

    /// Pin an atomic inline's style for one measure (`ifc`'s
    /// `measure_inline_blocks_with` and its callers): a temporary write, not
    /// an override, that the caller puts back with
    /// [`Self::restore_pinned_style`] before the measure returns. One left in
    /// place is reported by the style check, since the stored style is then
    /// not the box's base with its overrides.
    #[inline]
    pub fn set_pinned_style(
        &mut self,
        node: taffy::NodeId,
        style: taffy::Style,
    ) -> taffy::TaffyResult<()> {
        self.write_style(node, style)
    }

    /// Put back the style an atomic inline held before
    /// [`Self::set_pinned_style`].
    #[inline]
    pub fn restore_pinned_style(
        &mut self,
        node: taffy::NodeId,
        style: taffy::Style,
    ) -> taffy::TaffyResult<()> {
        self.write_style(node, style)
    }
}
