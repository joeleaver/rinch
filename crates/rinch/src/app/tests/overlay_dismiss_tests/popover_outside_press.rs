//! A `Popover`'s outside press, in both of its modes (#474, #2168).

use super::*;

struct Pop {
    app: RinchApp,
    closes: Rc<Cell<usize>>,
    inside_clicks: Rc<Cell<usize>>,
    /// A node inside the popover's own dropdown, to aim a click at.
    inside: u64,
}

/// Both modes: light dismiss (the default) and the backdrop.
const MODES: [bool; 2] = [true, false];

fn mount_popover(open: Signal<bool>, passthrough: bool) -> Pop {
    let (closes, onclose) = recorder();
    let inside_clicks: Rc<Cell<usize>> = Rc::new(Cell::new(0));
    let inside_in = inside_clicks.clone();
    let inside_id: Rc<Cell<Option<u64>>> = Rc::new(Cell::new(None));
    let inside_id_in = inside_id.clone();

    let app = mount(move |scope: &mut RenderScope| {
        let trigger = scope.create_element("div");
        trigger.set_attribute("style", "width: 120px; height: 32px");
        let target = PopoverTarget.render(scope, &[trigger]);

        let content = scope.create_element("div");
        content.set_attribute("style", "width: 160px; height: 60px");
        let clicks = inside_in.clone();
        let rid = scope.register_handler(move || clicks.set(clicks.get() + 1));
        content.set_attribute("data-rid", &rid.0.to_string());
        inside_id_in.set(Some(content.node_id().0));
        let dropdown = PopoverDropdown.render(scope, &[content]);

        Popover {
            opened_fn: Some(reactive(open)),
            onclose: Some(onclose),
            outside_press_passthrough: passthrough,
            ..Default::default()
        }
        .render(scope, &[target, dropdown])
    });

    Pop {
        app,
        closes,
        inside_clicks,
        inside: inside_id.get().expect("the popover's content node"),
    }
}

/// A click outside an open popover closes it; a click on its own content does
/// not. Both halves matter — a backdrop painted *above* the panel satisfies the
/// first and breaks the second, which is exactly what #317 found on
/// `DropdownMenu`.
#[test]
fn a_click_outside_an_open_popover_closes_it_and_a_click_inside_does_not() {
    for passthrough in MODES {
        outside_and_inside(passthrough);
    }
}

fn outside_and_inside(passthrough: bool) {
    let open = Signal::new(true);
    let mut pop = mount_popover(open, passthrough);

    let (ix, iy) = centre(&pop.app, pop.inside);
    tap(&mut pop.app, ix, iy);
    assert_eq!(
        pop.inside_clicks.get(),
        1,
        "the click reached the popover's own content"
    );
    assert_eq!(pop.closes.get(), 0, "and did not dismiss it");

    // Far from the popover, which sits at the top left of an 800x600 viewport.
    tap(&mut pop.app, 700.0, 520.0);
    assert_eq!(pop.closes.get(), 1, "a click outside dismisses");
}

/// A closed popover catches nothing: a click anywhere on its page must reach
/// the page (the backdrop is only there while it is open, and the outside-press
/// handler checks the open state at the press).
#[test]
fn a_closed_popovers_backdrop_catches_nothing() {
    for passthrough in MODES {
        closed_catches_nothing(passthrough);
    }
}

fn closed_catches_nothing(passthrough: bool) {
    let open = Signal::new(false);
    let mut pop = mount_popover(open, passthrough);

    tap(&mut pop.app, 700.0, 520.0);
    assert_eq!(
        pop.closes.get(),
        0,
        "a closed popover's backdrop must not swallow the page's clicks"
    );

    open.set(true);
    pop.app.resolve_and_repaint(VIEWPORT.0, VIEWPORT.1);
    tap(&mut pop.app, 700.0, 520.0);
    assert_eq!(pop.closes.get(), 1, "and catches them once it opens");
}

/// `outside_press_passthrough: false`'s backdrop is `position: fixed`, one
/// z-level under the dropdown, and hidden while closed — read off the
/// **shipped** stylesheet rather than asserted from the component's source.
#[test]
fn the_popover_backdrop_takes_its_geometry_from_the_stylesheet() {
    let open = Signal::new(true);
    let pop = mount_popover(open, false);
    let backdrop = find_by_class(&pop.app, "rinch-popover__backdrop");
    let dropdown = find_by_class(&pop.app, "rinch-popover__dropdown");

    let doc = pop.app.doc.as_ref().unwrap();
    let d = doc.borrow();
    let style = &d.tree.get(backdrop).expect("in the tree").computed_style;
    assert_eq!(
        style.position,
        rinch_dom::computed_style::values::PositionValue::Fixed,
        "`absolute` would be clipped by whatever clips the popover, so \
         \"outside\" would stop at the enclosing panel"
    );
    let panel = &d.tree.get(dropdown).expect("in the tree").computed_style;
    assert_eq!(
        style.z_index.map(|z| z + 1),
        panel.z_index,
        "the backdrop sits exactly one level under the panel, so a click on \
         the popover's own content still reaches the content"
    );
}
