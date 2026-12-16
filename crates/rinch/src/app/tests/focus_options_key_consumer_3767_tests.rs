//! A `focusVisible` option (#3767) moves the ring only: `wants_keyboard()`
//! (`has_focused_key_consumer`) answers as for a plain focus. HTML's option is
//! about the focus indicator, so a `<select>` focused without its ring still
//! takes its arrow keys, and a button focused with it after a click is still
//! a clicked button.

use super::*;

const VP: (u32, u32) = (800, 600);

#[test]
fn a_forced_ring_does_not_move_where_keys_go() {
    for (selector, want) in [("#sel", true), ("#btn", false)] {
        let mut app = RinchApp::new(|s: &mut RenderScope| {
            let root = s.create_element("div");
            root.set_inner_html(
                r#"<select id="sel"><option>a</option></select><button id="btn">b</button>"#,
            );
            root
        });
        app.mount_component(VP.0 as f32, VP.1 as f32);
        let id = {
            let d = app.doc.as_ref().unwrap().borrow();
            rinch_dom::query::query_first(&d.tree, d.tree.root_id, selector).unwrap()
        };
        // The state a press leaves: the DOM focus and a node claim, no ring
        // flag. Then the option's answer, the opposite of the ring's.
        app.set_focus_target(FocusTarget::Node(id));
        let doc = app.doc.clone().unwrap();
        doc.borrow_mut().update_focus(Some(id));
        assert_eq!(app.has_focused_key_consumer(), want, "control: {selector}");
        doc.borrow_mut().force_focus_visible(id, Some(!want));
        let ringed = {
            let d = doc.borrow();
            rinch_dom::node::matches_focus_visible(&d.tree, id)
        };
        assert_eq!(ringed, !want, "the option moved the ring: {selector}");
        assert_eq!(
            app.has_focused_key_consumer(),
            want,
            "and not the keys: {selector}"
        );
    }
}
