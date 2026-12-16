//! #3743: an open dropdown that took a narrower width than it was measured
//! at widens back when it has the room again, as Floating UI's unpinned
//! element does. The browser twin is
//! `rinch-web/tests/it/components/popover_follow_3742.rs`.

use super::perf_expect::*;
use super::*;
use rinch_components::{Popover, PopoverDropdown, PopoverTarget};
use rinch_core::{Component, Signal};

/// An open `bottom-start` popover under a 300px trigger whose wrapper sits
/// `shift` px left of the window's edge, a long line of words in its
/// dropdown, and the caller's shrink-to-fit `width: auto`.
fn page(shift: Signal<i32>) -> RinchApp {
    let mut app = new_app(move |s: &mut RenderScope| {
        let trigger = s.create_element("button");
        trigger.set_attribute("style", "display: block; width: 300px; height: 24px");
        let target = PopoverTarget.render(s, &[trigger]);
        let words = s.create_element("p");
        words.append_child(&s.create_text(&"word ".repeat(80)));
        let dropdown = PopoverDropdown.render(s, &[words]);
        let popover = Popover {
            opened: true,
            position: "bottom-start".into(),
            width: "auto".into(),
            ..Default::default()
        }
        .render(s, &[target, dropdown]);
        let w = s.create_element("div");
        let wc = w.clone();
        rinch_core::Effect::new(move || {
            wc.set_attribute(
                "style",
                &format!("padding: 40px 0; margin-left: {}px", -shift.get()),
            );
        });
        w.append_child(&popover);
        w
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
    settle(&mut app);
    app
}

/// The dropdown's painted `(x, w)`.
fn dropdown(app: &RinchApp) -> (f32, f32) {
    let d = app.doc.as_ref().unwrap().borrow();
    let id = rinch_dom::testing::query_selector(&d.tree, ".rinch-popover__dropdown")[0];
    let (x, _, w, _) = crate::app::hit_testing::painted_element_box(&d.tree, id as u64);
    (x, w)
}

/// A signal write's frame, as the loop runs it.
fn frame(app: &mut RinchApp) {
    about_to_wait(app);
    if app.has_pending_layout() {
        app.resolve_and_repaint(SIZE.0 as f32, SIZE.1 as f32);
    }
}

/// **Fails before #3743:** shifted into the window from a trigger 120px
/// past its left edge, the caller's shrink-to-fit dropdown has less room in
/// its containing block (the trigger) and narrows; that width became the
/// `max-width` written, so with its trigger back at the edge it kept the
/// narrow width until something measured it again. It widens back to the
/// width it was measured at, and is placed again from it.
#[test]
fn a_shrink_to_fit_dropdown_widens_again_when_it_has_the_room() {
    let shift = Signal::new(120);
    let mut app = page(shift);
    let (x, narrow) = dropdown(&app);
    assert!(x >= 0.0, "premise: shifted into the window ({x})");
    assert!(
        narrow < 299.5,
        "premise: narrower where it is placed ({narrow})"
    );
    shift.set(0);
    for _ in 0..3 {
        frame(&mut app);
    }
    let (x, w) = dropdown(&app);
    assert!(x.abs() < 0.5, "premise: at its trigger's start again ({x})");
    assert!(
        (w - 300.0).abs() < 0.5,
        "widened back to its measured width: {narrow} -> {w}"
    );
    // And it settles there: a wake writes nothing.
    about_to_wait(&mut app);
    assert!(!app.has_pending_layout(), "settled");
    // Back into less room, it narrows again.
    shift.set(120);
    for _ in 0..3 {
        frame(&mut app);
    }
    let (_, w) = dropdown(&app);
    assert!(
        (w - narrow).abs() < 0.5,
        "narrowed again: {w} against {narrow}"
    );
}
