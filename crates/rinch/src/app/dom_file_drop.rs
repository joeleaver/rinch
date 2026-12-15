//! An OS file drag over the page: the `data-onfiledrag*` target, the drop,
//! and suspending or ending the drag.

use super::event_dispatch::EventCx;
use super::*;

impl RinchApp {
    /// Walk up from `hit_id` looking for a `data-onfiledrop` or
    /// `data-ondropfiles` attribute. Returns the node ID of the first
    /// file-drop target ancestor (or self).
    pub(crate) fn find_file_drop_target(tree: &rinch_dom::NodeTree, hit_id: u64) -> Option<u64> {
        let mut current = Some(hit_id);
        while let Some(nid) = current {
            if let Some(node) = tree.get(nid) {
                if node.attributes().contains_key("data-onfiledrop")
                    || node.attributes().contains_key("data-ondropfiles")
                {
                    return Some(nid);
                }
                current = node.parent;
            } else {
                break;
            }
        }
        None
    }

    /// Dispatch an OS file-drop event by walking up from `hit_id` to the first
    /// node carrying a live `data-onfiledrop` (paths) or `data-ondropfiles`
    /// ([`LocalFile`](rinch_core::file::LocalFile)s, issue #1771) handler, and
    /// invoking each of the two that node carries, paths first.
    ///
    /// `(x, y, viewport_width, viewport_height, modifiers)` is the click
    /// context the handler reads through `get_click_context()` (#1650): the
    /// drop point in logical window px and the handler element's painted box,
    /// the frame every other handler's context is in.
    pub(crate) fn dispatch_file_drop(
        doc: &Rc<RefCell<RinchDocument>>,
        hit_id: u64,
        paths: Vec<std::path::PathBuf>,
        (x, y, viewport_width, viewport_height, modifiers): (
            f32,
            f32,
            f32,
            f32,
            events::ModifierState,
        ),
    ) {
        // A stale attribute must not stop the walk: disposing a scope frees
        // its handlers (issue #141) while nothing strips the attribute from a
        // node that outlives them, and this walk commits to the first node
        // carrying a live one.
        let live =
            |node: &rinch_dom::node::Node, attr: &str, has: fn(events::EventHandlerId) -> bool| {
                node.attributes()
                    .get(attr)
                    .and_then(|v| v.parse::<usize>().ok())
                    .filter(|&id| has(events::EventHandlerId(id)))
            };
        let found = {
            let d = doc.borrow();
            let mut current = Some(hit_id);
            let mut found = None;
            while let Some(nid) = current {
                let Some(node) = d.tree.get(nid) else { break };
                let path_handler = live(node, "data-onfiledrop", events::has_file_drop_handler);
                let file_handler = live(node, "data-ondropfiles", events::has_files_drop_handler);
                if path_handler.is_some() || file_handler.is_some() {
                    found = Some((
                        path_handler,
                        file_handler,
                        painted_element_box(&d.tree, nid),
                    ));
                    break;
                }
                current = node.parent;
            }
            found
        };
        let Some((path_handler, file_handler, (elem_x, elem_y, elem_w, elem_h))) = found else {
            return;
        };
        let context = events::ClickContext {
            mouse_x: x,
            mouse_y: y,
            element_x: elem_x,
            element_y: elem_y,
            element_width: elem_w,
            element_height: elem_h,
            text_hit: events::TextHitInfo::default(),
            viewport_width,
            viewport_height,
            button: events::MouseButton::Left,
            modifiers,
        };
        // A path that cannot be `stat`ed now (gone since the drop) is left
        // out of the `LocalFile`s; the paths handler still gets every path.
        // On wasm32 (an embed build in a browser) there is no file system to
        // read a path from, so the handler gets no files.
        #[cfg(not(all(target_arch = "wasm32", target_os = "unknown")))]
        let files: Vec<rinch_core::file::LocalFile> = if file_handler.is_some() {
            paths
                .iter()
                .filter_map(|p| rinch_core::file::LocalFile::from_path(p).ok())
                .collect()
        } else {
            Vec::new()
        };
        #[cfg(all(target_arch = "wasm32", target_os = "unknown"))]
        let files: Vec<rinch_core::file::LocalFile> = Vec::new();
        if let Some(id) = path_handler {
            events::set_click_context(context);
            events::dispatch_file_drop_event(events::EventHandlerId(id), paths);
        }
        if let Some(id) = file_handler {
            events::set_click_context(context);
            events::dispatch_files_drop_event(events::EventHandlerId(id), files);
        }
    }

    /// A pointer move during an OS file drag (#1649): hide the drop caret and
    /// stop the edge-band scroll, keeping the shown position and the hover
    /// target for a drop that may still come (X11 delivers the release's
    /// crossing Enter before the drop). Answers whether an overlay changed.
    pub(super) fn suspend_file_drag(&mut self) -> bool {
        #[cfg(feature = "windowing")]
        if let Some(drag) = self.file_drag.as_mut()
            && !drag.suspended
        {
            drag.suspended = true;
            if self.active_dnd.is_none() {
                self.drag_auto_scroll_at = None;
            }
            if let Some(caret) = &drag.caret
                && caret.handle.show_drop_caret(None)
            {
                self.scene_dirty = true;
                return true;
            }
        }
        false
    }

    /// Whether an OS file drag is in flight over the window (#1649).
    pub(super) fn file_drag_live(&self) -> bool {
        #[cfg(feature = "windowing")]
        return self.file_drag.is_some();
        #[cfg(not(feature = "windowing"))]
        false
    }

    /// End the OS file drag in flight, whatever ended it (a cancel, or the
    /// first event that proves it is over, #1649): hide its drop caret, stop
    /// its edge-band scroll and tell the `data-onfiledragenter` target it left.
    /// Answers whether anything changed.
    pub(crate) fn end_file_drag(&mut self) -> bool {
        let mut changed = false;
        #[cfg(feature = "windowing")]
        if let Some(drag) = self.file_drag.take() {
            if self.active_dnd.is_none() {
                self.drag_auto_scroll_at = None;
            }
            if let Some(caret) = drag.caret
                && caret.handle.show_drop_caret(None)
            {
                self.scene_dirty = true;
                changed = true;
            }
        }
        if let Some(target_id) = self.file_hover_target.take()
            && let Some(doc) = &self.doc
        {
            Self::dispatch_drag_attr(doc, target_id, "data-onfiledragleave");
            changed = true;
        }
        changed
    }

    /// An OS file drag entered the window or moved over it
    /// (`PlatformEvent::FileHoverEnter` / `FileDragMoved`): the editor's drop
    /// caret and the `data-onfiledrag*` target.
    pub(super) fn on_file_hover(&mut self, event: &PlatformEvent, actions: &mut Vec<AppAction>) {
        // OS file drag entered or is moving over the window.
        // Hit-test the drag position and fire data-onfiledragenter
        // on the first ancestor with that attribute (like ondragenter for
        // internal DnD).
        let (position, path) = match event {
            PlatformEvent::FileHoverEnter { path, position } => (*position, Some(path)),
            PlatformEvent::FileDragMoved { position } => (*position, None),
            _ => unreachable!(),
        };
        #[cfg(not(feature = "windowing"))]
        let _ = path;
        let (x, y) = (position.0 as f32, position.1 as f32);
        // Where a picture dropped here would land in an editor (#1649).
        #[cfg(feature = "windowing")]
        if self.note_file_drag((x, y), path.map(|p| p.as_path())) {
            actions.push(AppAction::RequestRedraw);
        }
        if let Some(doc) = &self.doc {
            // From the inline element under the point, as the
            // element-drag drop target is found (#2246).
            let hit_id = {
                let d = doc.borrow();
                self.shared_event_target(&d, x, y)
            };
            if let Some(hit_id) = hit_id {
                let target = Self::find_file_drop_target(&doc.borrow().tree, hit_id);
                let old_target = self.file_hover_target;
                if target != old_target {
                    // Fire leave on old target, enter on new target
                    if let Some(old_id) = old_target {
                        Self::dispatch_drag_attr(doc, old_id, "data-onfiledragleave");
                    }
                    if let Some(new_id) = target {
                        Self::dispatch_drag_attr(doc, new_id, "data-onfiledragenter");
                    }
                    self.file_hover_target = target;
                    actions.push(AppAction::RequestRedraw);
                }
            }
        }
    }

    /// Files were dropped from the OS (`PlatformEvent::FileDropped`): the
    /// editor takes pictures it accepts, the rest go to `data-onfiledrop`.
    pub(super) fn on_file_dropped(
        &mut self,
        paths: Vec<std::path::PathBuf>,
        position: (f64, f64),
        cx: EventCx,
        actions: &mut Vec<AppAction>,
    ) {
        let EventCx { vp_w, vp_h, .. } = cx;
        // Files were dropped from the OS. Hit-test and dispatch to the
        // nearest ancestor with data-onfiledrop.
        let (x, y) = (position.0 as f32, position.1 as f32);
        if let Some(doc) = self.doc.clone() {
            let doc = &doc;
            // From the inline element under the point (#2246).
            let hit_id = {
                let d = doc.borrow();
                self.shared_event_target(&d, x, y)
            };
            // An editor that takes pictures itself gets a drop of image
            // files first; anything else is the app's file-drop handler's.
            // What it does not take (the PDF dropped with a
            // photo, a file only named like a picture) is the app's
            // handler's still.
            // The drop lands where its drop caret showed it would.
            #[cfg(feature = "windowing")]
            let indicated = self.file_drag.take().and_then(|drag| drag.caret);
            #[cfg(feature = "windowing")]
            if let Some(caret) = &indicated {
                caret.handle.show_drop_caret(None);
            }
            #[cfg(feature = "windowing")]
            let paths = self.editor_file_drop(x, y, paths, indicated);
            if let Some(hit_id) = hit_id.filter(|_| !paths.is_empty()) {
                let context = (x, y, vp_w, vp_h, self.modifier_state());
                Self::dispatch_file_drop(doc, hit_id, paths, context);
            }
            // Clean up hover state
            if let Some(target_id) = self.file_hover_target.take() {
                Self::dispatch_drag_attr(doc, target_id, "data-onfiledragleave");
            }
            actions.push(AppAction::RequestRedraw);
        }
    }
}

/// The order an app hears `data-onfiledragenter` / `-leave` / `-drop` on X11,
/// where the release's crossing Enter (a pointer move) comes before the drop
/// (review of #1655): the drop before the leave, as before #1649.
#[cfg(all(test, feature = "windowing"))]
mod file_drop_order_1649_tests {
    use super::*;
    use std::cell::RefCell;
    use std::path::PathBuf;
    use std::rc::Rc;

    #[test]
    fn a_pointer_move_before_the_drop_keeps_drop_before_leave() {
        let log: Rc<RefCell<Vec<&'static str>>> = Rc::default();
        let l = log.clone();
        let mut app = RinchApp::new(move |scope: &mut RenderScope| {
            let root = scope.create_element("div");
            root.set_attribute("style", "width: 800px; height: 600px");
            let (a, b, c) = (l.clone(), l.clone(), l.clone());
            let enter = scope.register_handler(move || a.borrow_mut().push("enter"));
            let leave = scope.register_handler(move || b.borrow_mut().push("leave"));
            let drop = scope.register_file_drop_handler(move |_| c.borrow_mut().push("drop"));
            root.set_attribute("data-onfiledragenter", &enter.0.to_string());
            root.set_attribute("data-onfiledragleave", &leave.0.to_string());
            root.set_attribute("data-onfiledrop", &drop.0.to_string());
            root
        });
        app.mount_component(800.0, 600.0);
        app.resolve_and_repaint(800.0, 600.0);
        let vp = (800, 600);
        let path = PathBuf::from("/x/a.txt");
        app.handle_event(
            PlatformEvent::FileHoverEnter {
                path: path.clone(),
                position: (100.0, 100.0),
            },
            vp,
            1.0,
        );
        app.handle_event(
            PlatformEvent::FileDragMoved {
                position: (120.0, 100.0),
            },
            vp,
            1.0,
        );
        app.handle_event(PlatformEvent::MouseMove { x: 120.0, y: 100.0 }, vp, 1.0);
        app.handle_event(
            PlatformEvent::FileDropped {
                paths: vec![path],
                position: (120.0, 100.0),
            },
            vp,
            1.0,
        );
        assert_eq!(*log.borrow(), vec!["enter", "drop", "leave"]);
    }
}
