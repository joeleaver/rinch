//! Shared fixtures: the row page, input helpers, the idle turn count and a wheel notch.

use crate::app::tests::perf_expect::*;
use crate::app::*;

pub(super) const ROW_CSS: &str = "
    body, input, button { font-family: sans-serif; }
    body { font-size: 14px; line-height: 20px; }
    .row { height: 20px; }
    .row:hover { background-color: rgb(200, 0, 0); }
    .field { position: absolute; left: 300px; top: 300px; width: 200px; height: 24px;
             box-sizing: border-box; }
    .scroller { width: 300px; height: 400px; overflow-y: auto; }
    .big { width: 800px; height: 600px; }
    .big.on { background-color: rgb(0, 0, 200); }
    .side { position: absolute; left: 600px; top: 400px; width: 180px; height: 180px; overflow-y: auto; }
    .side-row { height: 20px; }
";

/// Ten static rows, a text `<input>`, and a 200-row scroller off to the side.
///
/// `.field` is `box-sizing: border-box`, so its UA padding and border sit
/// inside its 200×24 box: the scenarios' areas were recorded when rinch sized
/// every box that way (#1278), and a text `<input>` is `content-box` by
/// default, in Chrome as here — 208×30 without the declaration, which grows
/// every repaint and clip that covers the field without costing more work.
pub(super) fn static_page() -> RinchApp {
    mount_settled(|scope: &mut RenderScope| {
        let root = scope.create_element("div");
        let style = scope.create_element("style");
        let css = scope.create_text(ROW_CSS);
        style.append_child(&css);
        root.append_child(&style);
        for i in 0..10 {
            let row = scope.create_element("div");
            row.set_attribute("class", "row");
            let t = scope.create_text(&format!("row {i}"));
            row.append_child(&t);
            root.append_child(&row);
        }
        let input = scope.create_element("input");
        input.set_attribute("class", "field");
        input.set_attribute("value", "typed");
        // A text field is one the text engine owns: it carries an `oninput`.
        let on_input = rinch_core::events::register_input_handler(
            rinch_core::events::InputCallback::new(|_| {}),
        );
        input.set_attribute("data-oninput", &on_input.0.to_string());
        root.append_child(&input);
        // A clipping scroller well away from anything the scenarios on this
        // page damage. A partial repaint must prune it on its box, not walk
        // into its 200 rows: that is what `paint_nodes_visited` pins in the
        // hover and "type one character" frames.
        let side = scope.create_element("div");
        side.set_attribute("class", "side");
        for i in 0..200 {
            let row = scope.create_element("div");
            row.set_attribute("class", "side-row");
            let t = scope.create_text(&format!("side {i}"));
            row.append_child(&t);
            side.append_child(&row);
        }
        root.append_child(&side);
        root
    })
}

pub(super) fn click(app: &mut RinchApp, x: f32, y: f32) {
    let button = MouseButton::Left;
    app.handle_event(PlatformEvent::MouseDown { x, y, button }, SIZE, 1.0);
    app.handle_event(PlatformEvent::MouseUp { x, y, button }, SIZE, 1.0);
}

pub(super) fn key(app: &mut RinchApp, key: KeyCode, text: Option<&str>) {
    app.handle_event(
        PlatformEvent::KeyDown {
            key,
            logical_key: None,
            text: text.map(str::to_string),
            modifiers: Modifiers::default(),
            repeat: KeyRepeat::Fresh,
        },
        SIZE,
        1.0,
    );
    app.handle_event(
        PlatformEvent::KeyUp {
            key,
            logical_key: None,
            modifiers: Modifiers::default(),
        },
        SIZE,
        1.0,
    );
}

pub(super) const IDLE_TURNS: usize = 20;

pub(super) fn wheel_notch(app: &mut RinchApp) {
    app.handle_event(
        PlatformEvent::MouseWheel {
            x: 50.0,
            y: 100.0,
            delta_x: 0.0,
            delta_y: -100.0,
        },
        SIZE,
        1.0,
    );
}
