//! #2149: a `Select` inside an open `PopoverDropdown` opens, and its list is
//! painted.
//!
//! Driven through the real event path, the real theme and component
//! stylesheets, and the software painter.

use super::perf_expect::*;
use super::*;
use rinch_components::{Popover, PopoverDropdown, PopoverTarget, Select, SelectOption};
use rinch_core::{Component, Signal};

fn press(app: &mut RinchApp, (x, y): (f32, f32)) {
    let button = MouseButton::Left;
    app.handle_event(PlatformEvent::MouseDown { x, y, button }, SIZE, 1.0);
    app.handle_event(PlatformEvent::MouseUp { x, y, button }, SIZE, 1.0);
}

fn mount(open: Signal<bool>) -> RinchApp {
    let mut app = new_app(move |s: &mut RenderScope| {
        let wrap = s.create_element("div");
        wrap.set_attribute("style", "padding: 40px 0 0 400px");
        let button = s.create_element("button");
        button.set_attribute("style", "width: 80px; height: 24px");
        let target = PopoverTarget.render(s, &[button]);
        let value = Signal::new("a".to_string());
        let select = Select {
            data: vec![
                SelectOption::new("a", "Any time"),
                SelectOption::new("7d", "Past week"),
            ],
            value_fn: Some(Rc::new(move || value.get())),
            ..Default::default()
        }
        .render(s, &[]);
        let dropdown = PopoverDropdown.render(s, &[select]);
        let popover = Popover {
            opened_fn: Some(Rc::new(move || open.get())),
            onclose: Some(rinch_core::Callback::new(move || open.set(false))),
            position: "bottom-end".into(),
            width: "320px".into(),
            ..Default::default()
        }
        .render(s, &[target, dropdown]);
        wrap.append_child(&popover);
        wrap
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
    app
}

/// Turn the loop until it asks for nothing more (the transitions are over),
/// painting each frame it asks for the way the desktop loop does (partial
/// frames included). Returns what is on screen at the end.
fn run_out(app: &mut RinchApp) -> Vec<u8> {
    let start = std::time::Instant::now();
    let mut shown = app.build_pixels(1.0, SIZE, false).0.to_vec();
    let _ = app.end_perf_frame();
    loop {
        std::thread::sleep(std::time::Duration::from_millis(15));
        let asked = about_to_wait(app);
        if asked || app.scene_dirty || app.has_pending_layout() {
            if app.has_pending_layout() {
                app.resolve_and_repaint(SIZE.0 as f32, SIZE.1 as f32);
            }
            shown = app.build_pixels(1.0, SIZE, false).0.to_vec();
            let _ = app.end_perf_frame();
        } else if start.elapsed().as_millis() >= 400 {
            break;
        }
    }
    shown
}

fn border_box(app: &RinchApp, selector: &str) -> (f64, f64, f64, f64) {
    let doc = app.doc.as_ref().unwrap().borrow();
    let id = rinch_dom::testing::query_selector(&doc.tree, selector)[0];
    let r = rinch_dom::paint::painted_border_box(&doc.tree, id, 1.0);
    (r.x0, r.y0, r.x1, r.y1)
}

fn frame(app: &mut RinchApp) -> Vec<u8> {
    app.scene_dirty = true;
    app.has_previous_frame = false;
    let px = app.build_pixels(1.0, SIZE, false).0.to_vec();
    let _ = app.end_perf_frame();
    px
}

/// How many pixels inside `r` differ between `a` and `b`.
fn differing_in(a: &[u8], b: &[u8], r: &(f64, f64, f64, f64)) -> usize {
    let w = SIZE.0 as usize;
    let mut n = 0;
    for y in (r.1 as usize)..(r.3 as usize).min(SIZE.1 as usize) {
        for x in (r.0 as usize)..(r.2 as usize).min(w) {
            let i = (y * w + x) * 4;
            if a[i..i + 4] != b[i..i + 4] {
                n += 1;
            }
        }
    }
    n
}

#[test]
fn a_select_list_inside_an_open_popover_is_painted() {
    let open = Signal::new(false);
    let mut app = mount(open);
    // Open the popover with its own trigger, the way an app does.
    let t = border_box(&app, ".rinch-popover__target button");
    press(
        &mut app,
        (((t.0 + t.2) / 2.0) as f32, ((t.1 + t.3) / 2.0) as f32),
    );
    open.set(true);
    run_out(&mut app);
    let panel = border_box(&app, ".rinch-popover__dropdown");
    assert!(
        panel.2 - panel.0 > 300.0,
        "positive control: open, {panel:?}"
    );
    let before = frame(&mut app);

    let trig = border_box(&app, ".rinch-select__input");
    press(
        &mut app,
        (
            ((trig.0 + trig.2) / 2.0) as f32,
            ((trig.1 + trig.3) / 2.0) as f32,
        ),
    );
    let shown = run_out(&mut app);
    let list = border_box(&app, ".rinch-select__dropdown");
    assert!(
        list.2 - list.0 > 50.0 && list.3 - list.1 > 30.0,
        "the list is laid out on the first click: {list:?}"
    );
    let after = frame(&mut app);
    assert_eq!(
        differing_in(&shown, &after, &(0.0, 0.0, SIZE.0 as f64, SIZE.1 as f64)),
        0,
        "what the loop left on screen is a frame from scratch"
    );
    let changed = differing_in(&before, &after, &list);
    let area = ((list.2 - list.0) * (list.3 - list.1)) as usize;
    assert!(
        changed * 10 > area,
        "the open list is painted: {changed} of {area} pixels in {list:?} changed"
    );
}
