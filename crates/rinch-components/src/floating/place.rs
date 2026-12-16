//! Placing an open dropdown, and placing it again as its anchor, its window
//! and its content change (#1764, #3662): what one open of [`super::arm`]
//! knows, the measurement, the written placement and the follow-up decision.

use std::cell::{Cell, RefCell};

use rinch_core::dom::NodeHandle;
use rinch_core::reactive::{ElementBounds, Signal};

use super::Floating;
use super::geometry::{Rect, Side, decide};
use super::style_record::{Record, px, restore, write};

/// The height a placement expects the dropdown to be laid out at, and the
/// cap it wrote.
#[derive(Clone, Copy, Default)]
pub(super) struct Expect {
    /// The height, `None` while a new width it wrote has not been laid out
    /// yet (the content re-wraps to a height nothing can predict).
    h: Option<f32>,
    /// The `max-height` written.
    cap: Option<f32>,
    /// The width it is laid out at: its size's, or the cap written below it.
    w: f32,
    /// The `max-width` written: the width measured, or the cap below it. A
    /// dropdown narrower than that (content that narrowed, or a caller's
    /// shrink-to-fit width with less room where it is placed) can widen
    /// back up to it (#3743).
    max_w: f32,
}

/// What one open of a dropdown knows.
#[derive(Default)]
pub(super) struct Open {
    /// The dropdown, waiting for a layout to be measured in.
    pub waiting: Option<NodeHandle>,
    /// Its size: the width measured before anything was written (or the one
    /// its content narrowed to since), and the height it has at the width
    /// written (its height when measured, or the one it re-wrapped to under a
    /// width cap).
    size: Option<(f32, f32)>,
    /// The width measured, which nothing since has made wider: what the
    /// `max-width` written allows, so a dropdown that narrowed can widen
    /// again (#3743).
    measured_w: Option<f32>,
    /// The anchor it was last placed against.
    anchor: Option<Rect>,
    /// The viewport size last published (the root's `viewport_signal`) as
    /// of its last measurement or wake. The published size, not the one
    /// asked of the host: in a browser a measurement lays the dropdown out
    /// unplaced, which can show a page scrollbar that its placement takes
    /// away again, and only a settled layout is published.
    pub(super) viewport: Option<(f32, f32)>,
    /// What the last placement expects.
    expect: Expect,
    /// What the last layout was expected to show: `expect` as of the last
    /// placement made with no layout pending. A wake while a layout is
    /// pending sees the bounds of that layout, not of writes made since.
    laid: Expect,
    /// How far its content ran past its width when last seen, and under
    /// which written width and cap (#3675).
    overflow: Option<Overflow>,
}

/// How far a dropdown's content runs past its padding box across
/// (`scrollWidth - clientWidth`, `0` when it fits), and the `(cap, width)`
/// written when that was seen. Content that only wants to be wider, at the
/// same height, changes nothing else: the `max-width` written holds it.
#[derive(Clone, Copy)]
struct Overflow {
    past: f32,
    key: (Option<f32>, f32),
}

/// The custom property a dropdown's component rule falls back to for its
/// width (`width: var(--rinch-popover-width, var(--rinch-floating-auto-width,
/// auto))`): what the width is while placed, where nothing else sets it.
/// The rule resets it, so a dropdown nested inside does not inherit it.
pub(super) const AUTO_WIDTH: &str = "--rinch-floating-auto-width";

fn overflow_past(dd: &NodeHandle) -> f32 {
    (dd.scroll_width() - dd.client_width()).max(0.0) as f32
}

/// The per-open handles every step needs.
pub(super) struct Ctx<'a> {
    pub f: &'a Floating,
    pub dd: &'a NodeHandle,
    pub current: &'a Cell<Side>,
    pub state: &'a RefCell<Open>,
    pub written: &'a Record,
}

pub(super) fn root_rect(root: &NodeHandle) -> Option<Rect> {
    let a = root.bounding_rect()?;
    Some(Rect {
        x: a.x,
        y: a.y,
        w: a.width,
        h: a.height,
    })
}

fn near(a: f32, b: f32) -> bool {
    (a - b).abs() < 0.5
}

/// Measure the dropdown (with nothing of a placement on it) and place it;
/// `false` when there is nothing to measure yet.
pub(super) fn measure_and_place(cx: &Ctx) -> bool {
    let Some(anchor) = root_rect(&cx.f.root) else {
        return false;
    };
    let Some(d) = cx.dd.bounding_rect() else {
        return false;
    };
    if d.width <= 0.0 && d.height <= 0.0 {
        return false;
    }
    {
        let mut s = cx.state.borrow_mut();
        s.size = Some((d.width, d.height));
        s.measured_w = Some(d.width);
        // Laid out as measured: nothing of a placement on it.
        let natural = Expect {
            h: Some(d.height),
            cap: None,
            w: d.width,
            max_w: d.width,
        };
        s.expect = natural;
        s.laid = natural;
        s.overflow = Some(Overflow {
            past: overflow_past(cx.dd),
            key: (None, d.width),
        });
    }
    place(cx, (d.width, d.height), anchor)
}

/// Take the placement back and measure the dropdown again (its content or
/// its anchor's size changed): now when the geometry is current (the
/// browser), else after the next layout, which `dd_bounds` wakes on.
pub(super) fn remeasure(cx: &Ctx, dd_bounds: Signal<ElementBounds>) {
    *cx.state.borrow_mut() = Open::default();
    restore(cx.dd, cx.written, None);
    if !cx.dd.layout_pending() && measure_and_place(cx) {
        return;
    }
    cx.state.borrow_mut().waiting = Some(cx.dd.clone());
    // The next layout may lay the dropdown out in the box it already had
    // (a placement that moved nothing): from zero, its publish is a change
    // all the same, and wakes the measurement. This effect's own write does
    // not re-run it.
    dd_bounds.set(ElementBounds::default());
}

/// What a wake of a placed dropdown asks for.
pub(super) enum Follow {
    /// Nothing moved.
    Stay,
    /// Place it again from the size it has.
    Place,
    /// Measure it again.
    Remeasure,
}

/// Decide what a placed dropdown laid out at `d` needs.
///
/// - The **viewport** changed size: measured again, as a caller's
///   `max-width` (or `width`) in viewport units may have moved, which the
///   `max-width` written hides from its box.
/// - Its anchor **resized**: measured again, as its own width may follow
///   the anchor's.
/// - Its height is not the one expected, which only a change of its content
///   (or of a style on it) makes: measured again. Where the last placement
///   wrote a new width, the height it re-wrapped to is taken as its own and
///   it is placed again from it.
/// - It is **narrower** than the width it was placed at: a dropdown sized by its
///   content is laid out at `max-content` under that width as its
///   `max-width` (see [`place`]), so it narrows with its content as
///   Floating UI's unpinned element does (#3690, #3696); and a caller's own
///   shrink-to-fit width (`auto`, `fit-content`) has less room where it was
///   placed than where it was measured. That width, and the height it wraps
///   to there, are its own: placed again from them (a centred or shifted
///   one moves), never measured again, which would give back the width of
///   the measuring position and loop. It is **wider** than that, up to the
///   `max-width` written (the width measured): a dropdown that narrowed so
///   widens back, its content wider again or a caller's shrink-to-fit width
///   given more room where it is now (#3743), and is placed again from it,
///   as Floating UI's unpinned element would be.
/// - Its content runs further past its width than it did under the same
///   written width and cap (#3675): it wants more width at the same height,
///   which the width written hides from its box. Measured again, unless the
///   width written is a cap below its size (content past a cap scrolls).
///   What it is compared with is the last sight under the same width and
///   cap: for the first sight after a placement that wrote the measured
///   width and no cap, the measurement's own, which was seen at another
///   position. Scroll sizes do not depend on the position (rinch-dom's are
///   not rounded; Chrome's and Firefox's whole-pixel `scrollWidth` and
///   `clientWidth` were measured not to move with a fractional `left`, at
///   device pixel ratios 1 to 2, #3690). Under a new width or cap the first
///   sight is only recorded: a cap can make content run past (a classic
///   scrollbar takes room).
/// - Its anchor **moved**: placed again.
pub(super) fn follow(cx: &Ctx, d: ElementBounds, viewport: (f32, f32)) -> Follow {
    let Some(now) = root_rect(&cx.f.root) else {
        return Follow::Stay;
    };
    let pending = cx.dd.layout_pending();
    let mut s = cx.state.borrow_mut();
    let resized = s
        .viewport
        .replace(viewport)
        .is_some_and(|was| !near(viewport.0, was.0) || !near(viewport.1, was.1));
    let (Some(mut size), Some(anchor)) = (s.size, s.anchor) else {
        return Follow::Stay;
    };
    if !near(now.w, anchor.w) || !near(now.h, anchor.h) {
        return Follow::Remeasure;
    }
    if !pending {
        s.laid = s.expect;
    }
    let e = if pending { s.laid } else { s.expect };
    let mut grew = false;
    if d.width > 0.0 || d.height > 0.0 {
        // Narrower than the width written: its content got narrower (a
        // content-sized dropdown is laid out at `max-content` under it), or
        // a caller's own shrink-to-fit width (`auto`, `fit-content`) gave
        // it less room where it was placed. Either way that is its width
        // now, and the height it wraps to there is its own: measuring it
        // again would only give back the width it had at the measuring
        // position, and a caller's shrink-to-fit width would then measure
        // on every layout.
        let narrower = d.width < e.w - 0.5;
        // Wider than the width it last took as its own, under the
        // `max-width` written (the width measured): a dropdown that
        // narrowed widens back, its content wider again or a caller's
        // shrink-to-fit width given more room where it is now, as Floating
        // UI's unpinned element does (#3743). The same: its width now, and
        // placed again from it.
        // This cannot oscillate: a wider box placed from its start edge
        // keeps its `left`, and a shift or centring for a wider box only
        // lowers it, which gives a shrink-to-fit width more room, never
        // less. So successive widths move one way, and stop at the width
        // measured (the `max-width`) or the content's.
        let wider = d.width > size.0 + 0.5;
        let new_w = narrower || wider;
        // At its cap, with content that was already taller than it: what a
        // content change behind the cap does is scroll.
        let at_cap = e
            .cap
            .is_some_and(|c| d.height >= c - 0.5 && size.1 >= c - 0.5);
        match e.h {
            Some(h) if !new_w && !near(d.height, h) && !at_cap => return Follow::Remeasure,
            Some(_) if !new_w => {}
            None if pending && !new_w => {}
            _ => {
                // The new width is laid out: the height it wraps to is its own.
                let natural = if e.cap.is_some_and(|c| d.height >= c - 0.5) {
                    size.1.max(d.height)
                } else {
                    d.height
                };
                grew = !near(natural, size.1);
                size.1 = natural;
                s.size = Some(size);
                let h = Some(e.cap.map_or(natural, |c| c.min(natural)));
                s.expect.h = h;
                s.laid.h = h;
            }
        }
        if new_w {
            grew = true;
            size.0 = d.width;
            s.size = Some(size);
            // Laid out at that width already: a placement from it re-wraps
            // nothing, and knows the height it has there.
            s.expect.w = d.width;
            s.laid.w = d.width;
        }
    }
    if !pending {
        let key = (s.expect.cap, s.expect.max_w);
        let past = overflow_past(cx.dd);
        let was = s.overflow.replace(Overflow { past, key });
        let capped = s.expect.w < size.0 - 0.5;
        if let Some(was) = was
            && was.key.0.is_some() == key.0.is_some()
            && near(was.key.0.unwrap_or(0.0), key.0.unwrap_or(0.0))
            && near(was.key.1, key.1)
            && past > was.past + 0.5
            && !capped
        {
            return Follow::Remeasure;
        }
    }
    let moved = !near(now.x, anchor.x) || !near(now.y, anchor.y);
    if resized {
        // A caller's `max-width` (or `width`) in viewport units moved with
        // it, and the `max-width` written hides it: what the caller's own
        // rules make of the dropdown now is a measurement's to say.
        Follow::Remeasure
    } else if grew || moved {
        Follow::Place
    } else {
        Follow::Stay
    }
}

/// Place the dropdown again from what it knows, against where its anchor
/// is now.
pub(super) fn replace(cx: &Ctx) {
    let size = cx.state.borrow().size;
    if let (Some(size), Some(now)) = (size, root_rect(&cx.f.root)) {
        place(cx, size, now);
    }
}

/// Place a `size` dropdown against `anchor`.
///
/// Where the geometry is current (the browser, which lays out on demand) the
/// viewport is read again once it is placed, and it is placed once more in
/// the viewport it now has when that differs (#3742): a measurement lays it
/// out unplaced, and a page scrollbar it shows there (running past the
/// page's edge) narrows the viewport until the placement takes it away. Its
/// place is decided in the page its placement leaves, as Floating UI's
/// `computePosition` reads the clipping rect with the element where it was
/// put. Once only: the second placement is inside that viewport, and a
/// change it still makes is published, and wakes [`follow`]. The read is
/// one synchronous reflow per placement in the browser, while a dropdown is
/// open; desktop's writes leave a layout pending, so it reads nothing.
pub(super) fn place(cx: &Ctx, size: (f32, f32), anchor: Rect) -> bool {
    let Some(viewport) = cx.f.root.viewport_size() else {
        return false;
    };
    let was = cx.current.get();
    place_in(cx, size, anchor, viewport);
    if !cx.dd.layout_pending()
        && let Some(now) = cx.f.root.viewport_size()
        && (!near(now.0, viewport.0) || !near(now.1, viewport.1))
    {
        place_in(cx, size, anchor, now);
    }
    let side = cx.current.get();
    if side != was
        && let Some(cb) = &cx.f.on_side
    {
        cb(side);
    }
    true
}

/// Write the placement of a `size` dropdown against `anchor` in `viewport`.
fn place_in(cx: &Ctx, size: (f32, f32), anchor: Rect, viewport: (f32, f32)) {
    let Ctx {
        f,
        dd,
        current,
        state,
        written,
    } = *cx;
    // Asked before this placement's own writes make a layout pending.
    let pending = dd.layout_pending();
    let dec = decide(
        anchor,
        size,
        viewport,
        f.side,
        f.align,
        f.offset,
        f.collision,
    );
    let was = current.get();
    if dec.side != was {
        f.root.remove_class((f.class_for)(was));
        f.root.add_class((f.class_for)(dec.side));
        current.set(dec.side);
    }
    // The measured width, or the room when sized automatically and the
    // dropdown is wider, written as its `max-width`. A dropdown sized by its
    // content (the component rule's `auto`) is laid out at `max-content`
    // under it, not at `auto`: an absolute box's shrink-to-fit width depends
    // on its `left`, and `max-content` does not, so it keeps the measured
    // width and still narrows with its content (#3690, #3696; a width the
    // caller set wins over the custom property, as it does over `auto`).
    // Written as the width measured, not a narrower one it took since: it
    // can widen back up to that (#3743).
    let w = dec.width_cap.map_or(size.0, |c| c.min(size.0));
    let measured = state.borrow().measured_w.unwrap_or(size.0).max(size.0);
    let max_w = dec.width_cap.map_or(measured, |c| c.min(measured));
    let width = px(max_w);
    if dec.side.vertical() {
        // The start edge, centred or not: no dropdown is centred by a
        // `translate` (#1372, `styles/popover.rs`).
        let left = px(dec.cross - anchor.x);
        let (top, bottom) = if dec.side == Side::Bottom {
            ("100%", "auto")
        } else {
            ("auto", "100%")
        };
        write(
            dd,
            written,
            &[
                ("top", top),
                ("bottom", bottom),
                ("left", &left),
                ("right", "auto"),
                (AUTO_WIDTH, "max-content"),
                ("max-width", &width),
                ("box-sizing", "border-box"),
            ],
        );
    } else {
        let top = px(dec.cross - anchor.y);
        let (left, right) = if dec.side == Side::Right {
            ("100%", "auto")
        } else {
            ("auto", "100%")
        };
        write(
            dd,
            written,
            &[
                ("left", left),
                ("right", right),
                ("top", &top),
                ("bottom", "auto"),
                (AUTO_WIDTH, "max-content"),
                ("max-width", &width),
                ("box-sizing", "border-box"),
            ],
        );
    }
    // The size was measured under the caller's own `max-height`, so a cap
    // is only written below it: min(the caller's, the room).
    match dec.cap {
        Some(cap) => write(
            dd,
            written,
            &[("max-height", &px(cap)), ("overflow-y", "auto")],
        ),
        None => restore(dd, written, Some(&["max-height", "overflow-y"])),
    }
    // Content wider than a capped width scrolls, as content taller than a
    // capped height does.
    match dec.width_cap {
        Some(_) => write(dd, written, &[("overflow-x", "auto")]),
        None => restore(dd, written, Some(&["overflow-x"])),
    }
    {
        let mut s = state.borrow_mut();
        if !pending {
            s.laid = s.expect;
        }
        // A new width re-wraps the content to a height known only after it
        // is laid out.
        let rewraps = !near(w, s.laid.w);
        s.expect = Expect {
            h: (!rewraps).then(|| dec.cap.map_or(size.1, |c| c.min(size.1))),
            cap: dec.cap,
            w,
            max_w,
        };
        s.size = Some(size);
        s.anchor = Some(anchor);
    }
}
