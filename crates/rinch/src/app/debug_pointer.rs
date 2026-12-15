//! The debug channel's pointer commands — `click`, `mouse_down`, `mouse_up`,
//! `mouse_move`, `scroll` and `drop_files` — each routed through the real
//! input path (`handle_event`), so MCP exercises exactly what a real mouse,
//! wheel or OS file drop does.

use super::debug_commands::{DebugCx, unknown_modifier};
use super::*;

fn parse_button(s: &Option<String>) -> MouseButton {
    match s.as_deref() {
        Some("right") => MouseButton::Right,
        Some("middle") => MouseButton::Middle,
        _ => MouseButton::Left,
    }
}

/// A pointer command's `modifiers` array as the exact modifier state to hold:
/// `Ok(None)` when the field was absent, the named modifiers (and no others)
/// when present, an error naming the first unknown name.
fn pointer_modifiers(names: &Option<Vec<String>>) -> Result<Option<Modifiers>, DebugResult> {
    let Some(names) = names else {
        return Ok(None);
    };
    let mut m = Modifiers::default();
    rinch_debug::fold_modifier_names(names, &mut m.shift, &mut m.ctrl, &mut m.alt, &mut m.meta)
        .map_err(|name| unknown_modifier(&name))?;
    Ok(Some(m))
}

impl RinchApp {
    /// A `ModifiersChanged` a debug command synthesizes. A *real* one clears
    /// `debug_modifiers_to_restore` (it supersedes what a modified
    /// `mouse_down` remembered); a synthesized one is part of the debug
    /// sequence itself, so the remembered state is kept across it.
    fn debug_modifiers_changed(
        &mut self,
        m: Modifiers,
        window_size: (u32, u32),
        scale_factor: f64,
    ) -> Vec<AppAction> {
        let remembered = self.debug_modifiers_to_restore;
        let actions = self.handle_event(
            PlatformEvent::ModifiersChanged(m),
            window_size,
            scale_factor,
        );
        self.debug_modifiers_to_restore = remembered;
        actions
    }

    /// `click`: a press and a release at one point, with the requested
    /// modifiers held around them.
    pub(super) fn debug_click(
        &mut self,
        x: f32,
        y: f32,
        button: &Option<String>,
        modifiers: &Option<Vec<String>>,
        cx: DebugCx<'_>,
    ) -> DebugResult {
        let DebugCx {
            actions,
            scale_factor,
            window_size,
        } = cx;
        // Route through the REAL input path (press + release) so MCP
        // exercises exactly what a real mouse does — `handle_event` owns all
        // the click logic (contextmenu, focus, editor, drag). Injecting via a
        // parallel path here is what hid the dual-arm MouseDown bug.
        //
        // Requested modifiers arrive the way a keyboard delivers them:
        // a `ModifiersChanged` before the press, and another after the
        // release putting back what was held before.
        let requested = match pointer_modifiers(modifiers) {
            Ok(m) => m,
            Err(e) => return e,
        };
        let mouse_button = parse_button(button);
        self.cursor_pos = Some((x, y));
        let before = self.modifiers;
        if let Some(m) = requested {
            actions.extend(self.debug_modifiers_changed(m, window_size, scale_factor));
        }
        actions.extend(self.handle_event(
            PlatformEvent::MouseDown {
                x,
                y,
                button: mouse_button,
            },
            window_size,
            scale_factor,
        ));
        actions.extend(self.handle_event(
            PlatformEvent::MouseUp {
                x,
                y,
                button: mouse_button,
            },
            window_size,
            scale_factor,
        ));
        if requested.is_some() {
            actions.extend(self.debug_modifiers_changed(before, window_size, scale_factor));
        }
        actions.push(AppAction::RequestRedraw);
        DebugResult::Json { data: json!(null) }
    }

    /// `mouse_down`: the press alone; requested modifiers stay held until the
    /// next `mouse_up`.
    pub(super) fn debug_mouse_down(
        &mut self,
        x: f32,
        y: f32,
        button: &Option<String>,
        modifiers: &Option<Vec<String>>,
        cx: DebugCx<'_>,
    ) -> DebugResult {
        let DebugCx {
            actions,
            scale_factor,
            window_size,
        } = cx;
        // Route through the real input path so MCP matches a real press.
        //
        // Requested modifiers stay held after the press (a Shift- or
        // Alt-drag goes on through `mouse_move`s); the next `mouse_up`
        // restores the state remembered here. A second modified press
        // before that release keeps the first remembered state, so the
        // release still returns to what was held before either.
        let requested = match pointer_modifiers(modifiers) {
            Ok(m) => m,
            Err(e) => return e,
        };
        let mouse_button = parse_button(button);
        self.cursor_pos = Some((x, y));
        if let Some(m) = requested {
            // Read before the change, remembered after it: the change
            // itself clears the remembered state (a real modifier
            // change supersedes it — see `handle_event`), and the
            // helper keeps that clear from reaching a save made by an
            // earlier press.
            let prev = self.modifiers;
            actions.extend(self.debug_modifiers_changed(m, window_size, scale_factor));
            self.debug_modifiers_to_restore.get_or_insert(prev);
        }
        actions.extend(self.handle_event(
            PlatformEvent::MouseDown {
                x,
                y,
                button: mouse_button,
            },
            window_size,
            scale_factor,
        ));
        actions.push(AppAction::RequestRedraw);
        DebugResult::Json { data: json!(null) }
    }

    /// `mouse_up`: the release, then the modifier state from before it (or
    /// before a modified `mouse_down`).
    pub(super) fn debug_mouse_up(
        &mut self,
        x: f32,
        y: f32,
        button: &Option<String>,
        modifiers: &Option<Vec<String>>,
        cx: DebugCx<'_>,
    ) -> DebugResult {
        let DebugCx {
            actions,
            scale_factor,
            window_size,
        } = cx;
        // Route through the real input path so MCP matches a real release.
        //
        // Its own `modifiers` are held for the release; afterwards the
        // state from before this release (or, if a modified
        // `mouse_down` came first, from before that press) comes back.
        let requested = match pointer_modifiers(modifiers) {
            Ok(m) => m,
            Err(e) => return e,
        };
        let mouse_button = parse_button(button);
        self.cursor_pos = Some((x, y));
        let restore = self
            .debug_modifiers_to_restore
            .take()
            .or(requested.map(|_| self.modifiers));
        if let Some(m) = requested {
            actions.extend(self.debug_modifiers_changed(m, window_size, scale_factor));
        }
        actions.extend(self.handle_event(
            PlatformEvent::MouseUp {
                x,
                y,
                button: mouse_button,
            },
            window_size,
            scale_factor,
        ));
        if let Some(m) = restore {
            actions.extend(self.debug_modifiers_changed(m, window_size, scale_factor));
        }
        actions.push(AppAction::RequestRedraw);
        DebugResult::Json { data: json!(null) }
    }

    /// `drop_files`: an OS file drop at a point.
    pub(super) fn debug_drop_files(
        &mut self,
        x: f32,
        y: f32,
        paths: Vec<String>,
        cx: DebugCx<'_>,
    ) -> DebugResult {
        let DebugCx {
            actions,
            scale_factor,
            window_size,
        } = cx;
        // An OS file drop, as the shell translates winit's (#1806,
        // #1962): the drag's URI list is one `FileHoverEnter` per
        // path at the point once it is read, and `DragDropped` is one
        // `FileDropped`. Through
        // `handle_event`, so the drag-enter/leave attributes, the
        // editor's drop caret and picture claim, and the drop
        // handlers under the point all run as for a real drop. The
        // paths go over verbatim: a missing file is the app's to
        // find, as one deleted between a drop and its read is.
        if paths.is_empty() {
            return DebugResult::Error {
                message: "drop_files needs at least one path".into(),
            };
        }
        let position = (x as f64, y as f64);
        let paths: Vec<std::path::PathBuf> =
            paths.into_iter().map(std::path::PathBuf::from).collect();
        for path in &paths {
            actions.extend(self.handle_event(
                PlatformEvent::FileHoverEnter {
                    path: path.clone(),
                    position,
                },
                window_size,
                scale_factor,
            ));
        }
        actions.extend(self.handle_event(
            PlatformEvent::FileDropped { paths, position },
            window_size,
            scale_factor,
        ));
        actions.push(AppAction::RequestRedraw);
        DebugResult::Json { data: json!(null) }
    }

    /// `mouse_move`: a pointer move to a point.
    pub(super) fn debug_mouse_move(&mut self, x: f32, y: f32, cx: DebugCx<'_>) -> DebugResult {
        let DebugCx {
            actions,
            scale_factor,
            window_size,
        } = cx;
        // Route through the real input path so MCP matches a real move
        // (drag-select, hover, surface dispatch all live in `handle_event`).
        self.cursor_pos = Some((x, y));
        actions.extend(self.handle_event(
            PlatformEvent::MouseMove { x, y },
            window_size,
            scale_factor,
        ));
        actions.push(AppAction::RequestRedraw);
        DebugResult::Json { data: json!(null) }
    }

    /// `scroll`: a wheel notch (`line`) or a trackpad delta (`pixel`) at a point.
    pub(super) fn debug_scroll(
        &mut self,
        x: f32,
        y: f32,
        delta_x: f64,
        delta_y: f64,
        unit: rinch_debug::ScrollUnit,
        cx: DebugCx<'_>,
    ) -> DebugResult {
        let DebugCx {
            actions,
            scale_factor,
            window_size,
        } = cx;
        // Route through the real input path so MCP matches a real
        // wheel, exactly as `click`/`mouse_down`/`mouse_up`/`mouse_move`
        // here and `type_text` (`debug_keyboard.rs`) already do.
        //
        // What used to be here was a hand-written parallel of the
        // `MouseWheel` arm, and it had drifted in three ways (#401):
        //
        //  * it never called `tree.push_dirty`, which is what fills
        //    `paint_dirty_nodes` — `compute_dirty_region`'s only input —
        //    so the software renderer narrowed the repaint to whatever
        //    else happened to be dirty and left most of the scrolled
        //    container showing its pre-scroll pixels, *persistently*;
        //  * it ignored `delta_x` for document scrolling, so a
        //    horizontal scroller could not be driven at all;
        //  * its sign was the opposite of `PlatformEvent::MouseWheel`'s
        //    for the document, but *not* for a render surface, so MCP
        //    handed a surface the reverse of what a real wheel does.
        //
        // The sign converts once, here at the boundary: the MCP tool
        // documents positive as "scroll down"/"scroll right", while a
        // wheel delta is negative in that direction (winit's
        // `LineDelta`, and `MouseWheel`'s arm subtracts it from the
        // scroll offset). Negating makes both the document and any
        // render surface see what the physical gesture would produce.
        self.cursor_pos = Some((x, y));
        // A `line` scroll is a mouse wheel's notches (#2303): the
        // `MouseWheelLines` event `shell::rinch_runtime::
        // wheel_platform_event` makes of a winit `LineDelta`, so it
        // glides (#2290) exactly like a notch from a real wheel. It is
        // built here rather than through that function because `debug`
        // does not imply `windowing` (no winit on Android). A pixel one
        // is a trackpad's delta and scrolls directly.
        let event = match unit {
            rinch_debug::ScrollUnit::Line => PlatformEvent::MouseWheelLines {
                x,
                y,
                lines_x: -delta_x,
                lines_y: -delta_y,
            },
            rinch_debug::ScrollUnit::Pixel => PlatformEvent::MouseWheel {
                x,
                y,
                delta_x: -delta_x,
                delta_y: -delta_y,
            },
        };
        actions.extend(self.handle_event(event, window_size, scale_factor));
        actions.push(AppAction::RequestRedraw);
        DebugResult::Json { data: json!(null) }
    }
}
