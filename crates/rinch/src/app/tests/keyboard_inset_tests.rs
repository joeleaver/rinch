//! The on-screen keyboard over the focused field (`app/keyboard_inset.rs`): the
//! field comes clear of it, by the least, and the page goes back with it.

use super::*;
use rinch_editor_core::{Pos, Selection};
use std::cell::Cell;

const VP: (f32, f32) = (400.0, 800.0);
/// Leaves the top 500 of 800.
const KEYBOARD: f64 = 300.0;

const FIELD: &str = "display: block; box-sizing: border-box; width: 200px; height: 40px; \
     margin: 0; padding: 4px; border: 1px solid #000; font-size: 16px; line-height: 20px";

struct Rig {
    app: RinchApp,
    fields: Vec<NodeHandle>,
    list: u64,
}

/// A list `list_height` high, scrolling if its content is taller, with an
/// `<input>` whose top is at each of `tops`, and `content` of height in all.
fn rig(list_height: u32, content: u32, tops: &'static [u32]) -> Rig {
    rig_of("input", FIELD.into(), list_height, content, tops)
}

fn rig_of(
    tag: &'static str,
    style: String,
    list_height: u32,
    content: u32,
    tops: &'static [u32],
) -> Rig {
    let made: Rc<RefCell<(Vec<NodeHandle>, u64)>> = Default::default();
    let out = made.clone();
    let mut app = RinchApp::new(move |scope: &mut RenderScope| {
        let list = scope.create_element("div");
        list.set_attribute(
            "style",
            &format!("height: {list_height}px; overflow-y: auto; position: relative; margin: 0"),
        );
        let filler = scope.create_element("div");
        filler.set_attribute("style", &format!("height: {content}px"));
        list.append_child(&filler);
        for top in tops {
            let field = scope.create_element(tag);
            field.set_attribute(
                "style",
                &format!("{style}; position: absolute; left: 0; top: {top}px"),
            );
            list.append_child(&field);
            out.borrow_mut().0.push(field);
        }
        out.borrow_mut().1 = list.node_id().0;
        list
    });
    app.mount_component(VP.0, VP.1);
    app.resolve_and_repaint(VP.0, VP.1);
    let (fields, list) = made.take();
    Rig { app, fields, list }
}

impl Rig {
    fn frame(&mut self) {
        // As the shell's loop: a layout only when one is owed.
        for _ in 0..4 {
            if !self.app.has_dirty_nodes() {
                return;
            }
            self.app.resolve_and_repaint(VP.0, VP.1);
        }
        panic!("the layout never settles");
    }

    fn focus(&mut self, i: usize) {
        self.app.focus_from_press(self.fields[i].node_id().0);
        self.frame();
    }

    fn keyboard(&mut self, inset: f64) {
        self.app.set_keyboard_inset(inset);
        self.frame();
    }

    fn body(&self) -> u64 {
        self.app.doc.as_ref().unwrap().borrow().tree.body_id
    }

    fn scroll(&self, id: u64) -> f64 {
        self.app.doc.as_ref().unwrap().borrow().tree.nodes[id]
            .scroll_offset
            .1
    }

    /// The list's offset and the page's.
    fn at(&self) -> (f64, f64) {
        (self.scroll(self.list), self.scroll(self.body()))
    }

    fn user_scrolls_list(&mut self, y: f64) {
        {
            let mut d = self.app.doc.as_ref().unwrap().borrow_mut();
            d.tree.nodes[self.list].scroll_offset.1 = y;
            d.tree.mark_scrolled(self.list);
            d.tree.invalidation.dirty_nodes.insert(self.list);
        }
        self.frame();
    }

    /// The caret's top and bottom in the window.
    fn caret(&self) -> (f32, f32) {
        let a = self.app.ime_state().cursor_area.expect("a caret");
        (a.y, a.y + a.height)
    }
}

#[test]
fn a_covered_field_scrolls_clear_and_back() {
    let mut r = rig(800, 2000, &[600]);
    r.focus(0);
    assert_eq!(r.at(), (0.0, 0.0), "no keyboard, nothing to clear");
    r.keyboard(KEYBOARD);
    // 640 (its bottom) and the gap, to 500.
    assert_eq!(r.at(), (148.0, 0.0));
    r.keyboard(0.0);
    assert_eq!(r.at(), (0.0, 0.0), "back where it was");
}

#[test]
fn a_field_in_sight_moves_nothing() {
    // The second's bottom is 2px above the keyboard: clear, if barely.
    for top in [&[100][..], &[458]] {
        let mut r = rig(800, 2000, top);
        r.focus(0);
        r.keyboard(KEYBOARD);
        assert_eq!(r.at(), (0.0, 0.0), "{top:?}");
    }
}

#[test]
fn a_page_with_no_range_makes_way_by_what_is_missing() {
    // All of it fits, so nothing can scroll; the field is at the bottom.
    let mut r = rig(800, 800, &[760]);
    r.focus(0);
    r.keyboard(KEYBOARD);
    assert_eq!(r.at(), (0.0, 308.0 - 8.0), "the keyboard's height at most");
    {
        let d = r.app.doc.as_ref().unwrap().borrow();
        assert_eq!(d.tree.scroll.keyboard_pan, 300.0);
    }
    r.keyboard(0.0);
    assert_eq!(r.at(), (0.0, 0.0));
    let d = r.app.doc.as_ref().unwrap().borrow();
    assert_eq!(d.tree.scroll.keyboard_pan, 0.0, "and its range goes");
}

#[test]
fn a_list_goes_as_far_as_it_can_and_the_page_does_the_rest() {
    // 100 of range in the list.
    let mut r = rig(800, 900, &[800]);
    r.focus(0);
    r.keyboard(KEYBOARD);
    // 840 + 8 - 500 in all.
    assert_eq!(r.at(), (100.0, 248.0));
    r.keyboard(0.0);
    assert_eq!(r.at(), (0.0, 0.0));
}

/// The home indicator's padding goes while the keyboard is up, and with it a
/// list's range: at its end, the list is clamped before anything is revealed.
#[test]
fn a_list_clamped_by_the_keyboards_layout_goes_back_too() {
    let mut r = rig(800, 1000, &[940]);
    r.user_scrolls_list(200.0);
    r.focus(0);
    r.app.set_keyboard_inset(KEYBOARD);
    let filler = {
        let d = r.app.doc.as_ref().unwrap().borrow();
        d.tree.nodes[r.list].children[0]
    };
    let set_height = |r: &Rig, h: u32| {
        let doc = r.app.doc.as_ref().unwrap();
        let style = format!("height: {h}px");
        doc.borrow_mut()
            .set_attribute(rinch_core::dom::NodeId(filler), "style", &style);
    };
    set_height(&r, 980);
    r.frame();
    // 980 + 8 - 500, of which the list has 180.
    assert_eq!(r.at(), (180.0, 308.0 - 8.0));
    r.app.set_keyboard_inset(0.0);
    set_height(&r, 1000);
    r.frame();
    assert_eq!(r.at(), (200.0, 0.0));
}

#[test]
fn a_keyboard_that_grows_pushes_further() {
    let mut r = rig(800, 2000, &[600]);
    r.focus(0);
    r.keyboard(KEYBOARD);
    r.keyboard(KEYBOARD + 50.0);
    assert_eq!(r.at(), (198.0, 0.0));
    r.keyboard(KEYBOARD);
    assert_eq!(r.at(), (198.0, 0.0), "in sight still, so it stays");
    r.keyboard(0.0);
    assert_eq!(r.at(), (0.0, 0.0), "to before the first of them");
}

#[test]
fn another_field_comes_clear_too() {
    let mut r = rig(800, 2000, &[100, 700]);
    r.focus(0);
    r.keyboard(KEYBOARD);
    assert_eq!(r.at(), (0.0, 0.0));
    r.focus(1);
    assert_eq!(r.at(), (248.0, 0.0));
    r.keyboard(0.0);
    assert_eq!(r.at(), (248.0, 0.0), "the user went there");
}

#[test]
fn the_users_own_scroll_is_left_alone() {
    let mut r = rig(800, 2000, &[600]);
    r.focus(0);
    r.keyboard(KEYBOARD);
    r.user_scrolls_list(20.0);
    assert_eq!(r.at(), (20.0, 0.0), "not pulled back to the field");
    r.keyboard(0.0);
    assert_eq!(r.at(), (20.0, 0.0), "nor put back");
}

#[test]
fn typing_brings_back_a_field_scrolled_away() {
    let mut r = rig(800, 2000, &[600]);
    r.focus(0);
    r.keyboard(KEYBOARD);
    r.user_scrolls_list(0.0);
    let typed = PlatformEvent::KeyDown {
        key: KeyCode::Other,
        logical_key: None,
        text: Some("m".into()),
        modifiers: Modifiers::default(),
        repeat: KeyRepeat::Fresh,
    };
    r.app.handle_event(typed, (VP.0 as u32, VP.1 as u32), 1.0);
    r.frame();
    assert_eq!(r.at(), (148.0, 0.0));
}

#[test]
fn a_field_taller_than_the_room_shows_its_caret() {
    let style = FIELD.replace("height: 40px", "height: 1200px");
    let mut r = rig_of("textarea", style, 800, 2000, &[0]);
    let lines = vec!["line"; 50].join("\n");
    r.fields[0].set_attribute("value", &lines);
    r.fields[0].set_selection_range(
        lines.len(),
        lines.len(),
        rinch_core::dom::SelectionDirection::None,
    );
    r.app.resolve_and_repaint(VP.0, VP.1);
    r.app.focus_from_press(r.fields[0].node_id().0);
    r.frame();
    let (_, before) = r.caret();
    assert!(before > 900.0, "the caret is on the last line: {before}");
    r.keyboard(KEYBOARD);
    let (top, bottom) = r.caret();
    assert!(
        top > 400.0 && bottom <= 500.0,
        "just above the keyboard: {top}..{bottom}"
    );
}

#[test]
fn a_page_that_pads_itself_is_not_moved_twice() {
    let bar: Rc<RefCell<Option<NodeHandle>>> = Default::default();
    let out = bar.clone();
    let mut app = RinchApp::new(move |scope: &mut RenderScope| {
        let page = scope.create_element("div");
        let style = || {
            format!(
                "height: 800px; box-sizing: border-box; display: flex; flex-direction: column; \
                 padding-bottom: {}px",
                crate::window::keyboard_inset()
            )
        };
        let styled = page.clone();
        scope.create_effect(move || styled.set_attribute("style", &style()));
        let space = scope.create_element("div");
        space.set_attribute("style", "flex: 1; min-height: 0");
        page.append_child(&space);
        let field = scope.create_element("input");
        field.set_attribute("style", &format!("{FIELD}; flex-shrink: 0"));
        page.append_child(&field);
        *out.borrow_mut() = Some(field);
        page
    });
    app.set_publishes_window_state(true);
    app.mount_component(VP.0, VP.1);
    app.resolve_and_repaint(VP.0, VP.1);
    let field = bar.take().unwrap();
    app.focus_from_press(field.node_id().0);
    app.resolve_and_repaint(VP.0, VP.1);
    app.set_keyboard_inset(KEYBOARD);
    assert_eq!(crate::window::keyboard_inset(), KEYBOARD);
    app.resolve_and_repaint(VP.0, VP.1);
    {
        let d = app.doc.as_ref().unwrap().borrow();
        let b = rinch_dom::paint::painted_border_box(&d.tree, field.node_id().0, 1.0);
        assert_eq!((b.y0, b.y1), (460.0, 500.0), "on the keyboard");
        assert_eq!(d.tree.nodes[d.tree.body_id].scroll_offset.1, 0.0);
    }
    app.set_keyboard_inset(0.0);
    app.resolve_and_repaint(VP.0, VP.1);
    assert!(!app.has_dirty_nodes());
}

#[test]
fn a_scroll_into_view_ends_above_the_keyboard() {
    let mut r = rig(800, 2000, &[0, 700]);
    r.focus(0);
    r.keyboard(KEYBOARD);
    r.fields[1].scroll_into_view();
    r.frame();
    assert_eq!(r.at(), (240.0, 0.0), "740 to 500");
}

#[test]
fn an_editors_caret_comes_clear() {
    let ids: Rc<Cell<(u64, u64)>> = Default::default();
    let out = ids.clone();
    let handle = crate::editor::create_editor();
    assert!(handle.load_html(&"<p>some words</p>".repeat(60)));
    let inner = handle.clone();
    let mut app = RinchApp::new(move |scope: &mut RenderScope| {
        let scroller = scope.create_element("div");
        scroller.set_attribute("style", "height: 800px; overflow-y: auto");
        let editor = inner.mount(scope);
        scroller.append_child(&editor);
        out.set((scroller.node_id().0, editor.node_id().0));
        scroller
    });
    app.mount_component(VP.0, VP.1);
    app.resolve_and_repaint(VP.0, VP.1);
    let (scroller, editor) = ids.get();
    app.focus_target = FocusTarget::Editor(editor);
    // A caret near the bottom of the window, behind where the keyboard comes.
    let below = (1..handle.doc().content_size())
        .map(Pos)
        .find(|&p| {
            app.editor_caret_point(&handle, p)
                .is_some_and(|(_, y, _)| y > 650.0)
        })
        .expect("a line that low");
    handle.set_selection(Selection::cursor(below));
    app.refresh_editor_overlays();
    for _ in 0..3 {
        app.resolve_and_repaint(VP.0, VP.1);
    }
    let offset = |app: &RinchApp| {
        app.doc.as_ref().unwrap().borrow().tree.nodes[scroller]
            .scroll_offset
            .1
    };
    assert_eq!(offset(&app), 0.0);
    app.set_keyboard_inset(KEYBOARD);
    app.resolve_and_repaint(VP.0, VP.1);
    let area = app.ime_state().cursor_area.unwrap();
    assert!(area.y > 400.0 && area.y + area.height <= 500.0, "{area:?}");
    app.set_keyboard_inset(0.0);
    app.resolve_and_repaint(VP.0, VP.1);
    assert_eq!(offset(&app), 0.0);
}

#[test]
fn a_field_that_leaves_the_document_is_gone() {
    let mut r = rig(800, 2000, &[600]);
    assert!(!r.app.typing_field_is_gone(), "nothing has the focus");
    r.focus(0);
    r.keyboard(KEYBOARD);
    assert!(!r.app.typing_field_is_gone());
    r.fields[0].remove();
    r.frame();
    assert!(r.app.typing_field_is_gone());
    // And the page goes back when the keyboard does.
    r.keyboard(0.0);
    assert_eq!(r.at(), (0.0, 0.0));
}
