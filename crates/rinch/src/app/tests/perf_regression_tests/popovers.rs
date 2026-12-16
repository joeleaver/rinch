//! A press outside a page's popovers while all of them are closed costs no
//! frame (#3663): light dismiss (`RinchApp::dispatch_outside_press`, #2168)
//! asks every mounted popover whether the press closes it, and only one that
//! closed drains the parked focus work and asks for a redraw.

use crate::app::tests::perf_expect::*;
use crate::app::*;
use rinch_components::{Popover, PopoverDropdown, PopoverTarget};
use rinch_core::{Component, Signal};
use rinch_dom::perf::{Counter::*, FrameStats};

/// How many popovers the page mounts.
const POPOVERS: usize = 5;

/// What the page's popovers are.
#[derive(Clone, Copy, PartialEq)]
enum Popovers {
    /// Closed, with light dismiss on (an `onclose`).
    Closed,
    /// The same, the first one open.
    FirstOpen,
    /// Closed, with `close_on_click_outside: false`: none is registered for
    /// an outside press.
    Unregistered,
}

/// Ten plain rows, then [`POPOVERS`] popovers as `kind` says; their signals.
fn popover_page(kind: Popovers) -> (RinchApp, Vec<Signal<bool>>) {
    let opens: Vec<Signal<bool>> = (0..POPOVERS)
        .map(|i| Signal::new(kind == Popovers::FirstOpen && i == 0))
        .collect();
    let signals = opens.clone();
    let mut app = new_app(move |s: &mut RenderScope| {
        let root = s.create_element("div");
        root.set_attribute(
            "style",
            "font-family: sans-serif; font-size: 14px; line-height: 20px",
        );
        // Plain rows: no `:hover` rule, so the press's move onto one
        // restyles nothing.
        for i in 0..10 {
            let row = s.create_element("div");
            row.set_attribute("style", "height: 20px");
            let t = s.create_text(&format!("row {i}"));
            row.append_child(&t);
            root.append_child(&row);
        }
        for open in &opens {
            let open = *open;
            let trigger = s.create_element("button");
            let label = s.create_text("settings");
            trigger.append_child(&label);
            let target = PopoverTarget.render(s, &[trigger]);
            let text = s.create_text("a setting");
            let dropdown = PopoverDropdown.render(s, &[text]);
            let popover = Popover {
                opened_fn: Some(Rc::new(move || open.get())),
                onclose: Some(rinch_core::Callback::new(move || open.set(false))),
                position: "bottom-start".into(),
                close_on_click_outside: kind != Popovers::Unregistered,
                ..Default::default()
            }
            .render(s, &[target, dropdown]);
            root.append_child(&popover);
        }
        root
    });
    app.mount_component(SIZE.0 as f32, SIZE.1 as f32);
    {
        let doc = app.doc.as_ref().unwrap();
        let mut d = doc.borrow_mut();
        d.load_css(&rinch_theme::generate_theme_css(
            &rinch_theme::Theme::default(),
        ));
        d.load_css(&rinch_components::generate_component_css());
        d.recompute_all_styles_full();
    }
    settle(&mut app);
    (app, signals)
}

/// A left press and release on the first row, nothing focusable under it:
/// whether the press or the release itself asked for a redraw, and the
/// frame of the loop's turn after them.
fn press_on_a_row(app: &mut RinchApp) -> (bool, FrameStats) {
    let (x, y) = (50.0, 10.0);
    let button = MouseButton::Left;
    let mut asked = false;
    let stats = interaction(app, |app| {
        asked = app
            .handle_event(PlatformEvent::MouseDown { x, y, button }, SIZE, 1.0)
            .contains(&AppAction::RequestRedraw);
        asked |= app
            .handle_event(PlatformEvent::MouseUp { x, y, button }, SIZE, 1.0)
            .contains(&AppAction::RequestRedraw);
    });
    (asked, stats)
}

/// **#3663.** With only closed popovers mounted, the press asks the light
/// dismiss registry, which answers that nothing closed: neither the press
/// nor the release asks for a redraw, and the parked focus work is not
/// drained early. The frame the loop's turn paints after a press on a plain
/// row (its `:active` restyle) is pinned whole, and is the frame of the same
/// press on the same page with no popover registered for the press: the
/// closed popovers add nothing to it.
///
/// A mutant that asks for the redraw whenever a popover is registered, open
/// or not, fails the first assertion; one that drains the focus work
/// regardless lays out inside the press, which the frame shows.
#[test]
fn a_press_with_only_closed_popovers_asks_for_no_frame() {
    let (mut control, _) = popover_page(Popovers::Unregistered);
    assert_eq!(rinch_core::events::outside_press_handler_count(), 0);
    let (_, unregistered) = press_on_a_row(&mut control);
    drop(control);

    let (mut app, opens) = popover_page(Popovers::Closed);
    assert_eq!(rinch_core::events::outside_press_handler_count(), POPOVERS);
    let (asked, stats) = press_on_a_row(&mut app);
    assert!(!asked, "a press that closed nothing asks for no frame");
    assert!(opens.iter().all(|o| !o.get()));
    expect_frame(
        "press_with_only_closed_popovers",
        &stats,
        &[
            (StyleResolves, 1),
            (ElementsCascaded, 1),
            (StyleNodesVisited, 1),
            (PseudoElementPasses, 2),
            (StyleInvalidations, 1),
            (TaffyStyleSyncs, 1),
            (LayoutResolves, 1),
            (LayoutSkippedPaintOnly, 1),
            (PaintFrames, 1),
            (RepaintPartial, 1),
            (DamageRects, 1),
            (RepaintedPx, 19200),
            (SurfacePx, 480000),
            (PaintNodesVisited, 4),
            (StackingOrderBuilds, 3),
            (GlyphAtlasHits, 10),
            (ClipMasks, 1),
            (ClipMaskPx, 20800),
            (PaintSurfaceAllocs, 1),
            (HitTests, 2),
            (HitTestNodesVisited, 6),
            (HitExtentsComputed, 27),
            (ScrollProbeNodesVisited, 3),
        ],
    );
    expect_frame(
        "press_with_only_closed_popovers (against none registered)",
        &stats,
        &unregistered
            .iter()
            .filter(|&(c, v)| v != 0 && !c.name().starts_with("time_"))
            .collect::<Vec<_>>(),
    );
}

/// The positive control: with the first popover open, the same press closes
/// it and asks for the frame that shows it closed.
#[test]
fn a_press_outside_an_open_popover_asks_for_the_frame_that_closes_it() {
    let (mut app, opens) = popover_page(Popovers::FirstOpen);
    assert!(opens[0].get(), "precondition: open");
    let (asked, stats) = press_on_a_row(&mut app);
    assert!(asked, "the press asked for a frame");
    assert!(!opens[0].get(), "the press closed it");
    assert!(
        stats.get(RepaintedPx) > 0,
        "and that frame painted the close"
    );
}
