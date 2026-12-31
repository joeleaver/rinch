//! Applying an external value to the picker: the guard that marks the
//! window, and the merge that keeps what a foreign value cannot carry.

use std::cell::Cell;

use rinch_core::leftovers;

use crate::color_utils::{Hsva, Notation, hsv_to_rgb};

/// One of the picker's window flags, raised by an [`ApplyGuard`]. On the web a panic
/// inside the window runs no guard's drop, so a flag raised before the reset that
/// follows it ([`rinch_core::leftovers`]) counts as down.
#[derive(Default)]
pub(super) struct Window(Cell<Option<u32>>);

impl Window {
    pub(super) fn is_open(&self) -> bool {
        self.0.get() == Some(leftovers::resets())
    }
}

/// Raises one of the picker's window flags for as long as it lives: "an
/// external value is being applied", or "the coordinating effect is inside
/// its `onchange` call" (GH #283).
///
/// RAII rather than a set/clear pair because the batched writes it spans
/// normally flush effects before the batch returns: arbitrary subscriber code
/// runs inside the guarded window, and a panic anywhere in there would leave
/// the flag up — muting the picker's `onchange` for the rest of the session,
/// which is a worse failure than the one being prevented.
///
/// The window is not always enough on its own: when the apply runs while an
/// ambient `batch()` is open (rinch-core batches nest), the flush is deferred
/// past this guard's drop, so the picker also records the applied colour in a
/// `last_external_apply` marker for the coordinating effect to recognise.
pub(super) struct ApplyGuard<'a>(&'a Window);

impl<'a> ApplyGuard<'a> {
    pub(super) fn raise(flag: &'a Window) -> Self {
        flag.0.set(Some(leftovers::resets()));
        ApplyGuard(flag)
    }
}

impl Drop for ApplyGuard<'_> {
    fn drop(&mut self) {
        self.0.0.set(None);
    }
}

/// Merge a genuinely-foreign parsed colour into the picker's current state,
/// keeping the degrees of freedom the value cannot carry (GH #227 part B):
/// a grey keeps the current hue, a black keeps hue and saturation, so
/// dragging back out of grey resumes the colour the author was working from.
///
/// Carryability is judged at 8-bit precision: a value whose *rendering* is
/// grey carries no usable hue — an `rgb()` written with fractional
/// near-equal channels parses to a microscopic saturation whose derived hue
/// is quantization noise, not intent — and a rendered black carries neither
/// hue nor saturation. One exception adopts instead of keeping: an `hsl()`
/// string *states* its hue outright, whatever its chroma, so a rendered grey
/// written in the hsl notation carries the hue it names — `hsl(240, 0%, 50%)`,
/// the sub-percent `hsl(205, 0.3%, 49%)` (GH #242), and `hsl(0, 0%, 50%)`
/// alike. The notation is the tell, not the parse: RGB-family greys parse to
/// hue exactly 0.0 by convention (`rgb_to_hsv`'s `delta == 0` arm) and never
/// reach this exception, so hue 0 needs no carve-out. One used to keep
/// `hsl(0, 0%, l)` reading as the convention; it only ever bit genuine hsl
/// emissions, putting a 1°-wide dead band at red on an hsl wire (a peer's
/// move to 0° at grey was kept out, then reverted by the next local act —
/// the #242 shape) and making the apply non-idempotent (the kept hue
/// re-formats as `hsl(267, 0%, l)`, which never echoes the store's
/// `hsl(0, 0%, l)`, so every effect run re-applied). The cost is disclosed:
/// a store that re-spells an RGB grey as hsl writes hue 0, and the picker
/// adopts it.
pub(super) fn merge_unrepresentable(parsed: Hsva, notation: Notation, current: Hsva) -> Hsva {
    let rendered = hsv_to_rgb(parsed);
    let level = |c: f64| (c * 255.0).round() as u8;
    let (r, g, b) = (level(rendered.r), level(rendered.g), level(rendered.b));
    let grey = r == g && g == b;
    let black = grey && r == 0;
    let hue_stated = notation == Notation::Hsl;
    Hsva {
        h: if grey && !hue_stated {
            current.h
        } else {
            parsed.h
        },
        s: if black { current.s } else { parsed.s },
        ..parsed
    }
}
