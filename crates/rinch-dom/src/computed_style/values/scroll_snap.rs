//! `scroll-snap-type`, `scroll-snap-align` and `scroll-snap-stop`
//! (css-scroll-snap-1 §6): which scroll containers snap, and where their
//! boxes ask to be snapped to.
//!
//! Stylo 0.22 parses them for Gecko only; rinch's Stylo fork parses them
//! behind `layout.unimplemented` and exposes the computed fields
//! (`docs/internals/dependencies.md`, "Stylo Fork"). The snapping itself is
//! `crate::scroll_snap` (design: `docs/design/scroll-snap.md`).

use serde::Serialize;

/// How strictly a snap container snaps (`mandatory` / `proximity`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub enum SnapStrictness {
    /// It always rests at a snap position, when it has one.
    Mandatory,
    /// It snaps only to a position near where a scroll would have ended.
    Proximity,
}

/// A scroll container's `scroll-snap-type` other than `none`. `block` and
/// `inline` are resolved to `y` and `x` (rinch's only writing mode is
/// horizontal, top to bottom).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct ScrollSnapTypeValue {
    /// It snaps on the horizontal axis.
    pub x: bool,
    /// It snaps on the vertical axis.
    pub y: bool,
    pub strictness: SnapStrictness,
}

impl ScrollSnapTypeValue {
    /// Whether it snaps on the vertical axis (`vertical`) or the horizontal.
    pub fn snaps(&self, vertical: bool) -> bool {
        if vertical { self.y } else { self.x }
    }
}

/// One axis of `scroll-snap-align`.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize)]
pub enum SnapAlign {
    #[default]
    None,
    Start,
    End,
    Center,
}

/// A box's `scroll-snap-align`: `block` is the first value (`y`), `inline`
/// the second, or the first again when only one is given (`x`).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize)]
pub struct ScrollSnapAlignValue {
    pub block: SnapAlign,
    pub inline: SnapAlign,
}

impl ScrollSnapAlignValue {
    /// The alignment on the vertical axis (`vertical`) or the horizontal.
    pub fn on(&self, vertical: bool) -> SnapAlign {
        if vertical { self.block } else { self.inline }
    }

    /// Whether the box is a snap area on neither axis.
    pub fn is_none(&self) -> bool {
        self.block == SnapAlign::None && self.inline == SnapAlign::None
    }
}
