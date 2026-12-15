//! The debug channel's command dispatch (`execute_debug_command`) and its
//! document queries. The pointer commands are in `debug_pointer`, the keyboard
//! ones in `debug_keyboard`, the caret and glyph queries in
//! `debug_text_geometry`.

use super::*;

/// The error a `modifiers` array with a name `fold_modifier_names` does not
/// know answers with — the same sentence for `key_press` and the pointer
/// commands.
pub(super) fn unknown_modifier(name: &str) -> DebugResult {
    DebugResult::Error {
        message: format!(
            "Unknown modifier name: {name:?} (expected ctrl/control, shift, alt/option, meta/cmd/super)"
        ),
    }
}

/// What a debug command that synthesizes input needs besides its own
/// fields: the actions to append to, and the window it is delivered to.
pub(super) struct DebugCx<'a> {
    pub(super) actions: &'a mut Vec<AppAction>,
    pub(super) scale_factor: f64,
    pub(super) window_size: (u32, u32),
}

#[cfg(feature = "debug")]
impl RinchApp {
    // ── Debug commands ───────────────────────────────────────────────────

    pub(crate) fn handle_debug_commands(
        &mut self,
        actions: &mut Vec<AppAction>,
        scale_factor: f64,
        window_size: (u32, u32),
    ) {
        let Some(rx) = self.debug_cmd_rx.take() else {
            return;
        };

        while let Ok(cmd) = rx.0.try_recv() {
            let response = self.execute_debug_command(cmd.kind, actions, scale_factor, window_size);
            let _ = cmd.response_tx.send(response);
        }

        self.debug_cmd_rx = Some(rx);
    }

    pub(crate) fn execute_debug_command(
        &mut self,
        kind: DebugCommandKind,
        actions: &mut Vec<AppAction>,
        scale_factor: f64,
        window_size: (u32, u32),
    ) -> DebugResult {
        let cx = DebugCx {
            actions,
            scale_factor,
            window_size,
        };
        match kind {
            DebugCommandKind::Screenshot => {
                // Screenshot is handled by the shell -- we signal that we need
                // a screenshot capture. The shell will paint + capture.
                // For now, return an error indicating the shell must handle this.
                DebugResult::Error {
                    message: "__SCREENSHOT_DELEGATE__".into(),
                }
            }
            DebugCommandKind::DomTree {
                max_depth,
                root_id,
                verbose,
            } => {
                let Some(doc) = &self.doc else {
                    return DebugResult::Error {
                        message: "No document".into(),
                    };
                };
                let d = doc.borrow();
                DebugResult::Json {
                    data: rinch_dom::testing::serialize_tree_full(
                        &d.tree,
                        max_depth.or(Some(3)),
                        root_id,
                        verbose,
                    ),
                }
            }
            DebugCommandKind::QuerySelector { selector } => {
                let Some(doc) = &self.doc else {
                    return DebugResult::Error {
                        message: "No document".into(),
                    };
                };
                let d = doc.borrow();
                let ids = rinch_dom::testing::query_selector(&d.tree, &selector);
                let nodes: Vec<_> = ids
                    .iter()
                    .filter_map(|&id| rinch_dom::testing::get_node_summary(&d.tree, id))
                    .collect();
                DebugResult::Json { data: json!(nodes) }
            }
            DebugCommandKind::GetNode { id } => {
                let Some(doc) = &self.doc else {
                    return DebugResult::Error {
                        message: "No document".into(),
                    };
                };
                let d = doc.borrow();
                match rinch_dom::testing::get_node_detail(&d.tree, id) {
                    Some(detail) => DebugResult::Json { data: detail },
                    None => DebugResult::Error {
                        message: format!("Node {} not found", id),
                    },
                }
            }
            DebugCommandKind::GetTextContent { id } => {
                let Some(doc) = &self.doc else {
                    return DebugResult::Error {
                        message: "No document".into(),
                    };
                };
                let d = doc.borrow();
                DebugResult::Json {
                    data: json!(rinch_dom::testing::get_text_content(&d.tree, id)),
                }
            }
            DebugCommandKind::Click {
                x,
                y,
                button,
                modifiers,
            } => self.debug_click(x, y, &button, &modifiers, cx),
            DebugCommandKind::MouseDown {
                x,
                y,
                button,
                modifiers,
            } => self.debug_mouse_down(x, y, &button, &modifiers, cx),
            DebugCommandKind::MouseUp {
                x,
                y,
                button,
                modifiers,
            } => self.debug_mouse_up(x, y, &button, &modifiers, cx),
            DebugCommandKind::DropFiles { x, y, paths } => self.debug_drop_files(x, y, paths, cx),
            DebugCommandKind::MouseMove { x, y } => self.debug_mouse_move(x, y, cx),
            DebugCommandKind::Scroll {
                x,
                y,
                delta_x,
                delta_y,
                unit,
            } => self.debug_scroll(x, y, delta_x, delta_y, unit, cx),
            DebugCommandKind::TypeText { text } => self.debug_type_text(text, cx),
            DebugCommandKind::PerfStats { reset } => {
                // Every window's counters (#2657), beside this document's at
                // the top level as before. A windowless app's root has no
                // document of its own to report, only its windows.
                #[cfg(feature = "windowing")]
                let windows = crate::window_perf::windows_json();
                #[cfg(not(feature = "windowing"))]
                let windows = json!([]);
                let mut data = match &self.doc {
                    Some(doc) => {
                        let d = doc.borrow();
                        let perf = &d.tree.perf;
                        json!({
                            "frames": perf.frames(),
                            "prepared_frames": perf.prepared(),
                            "last_frame": perf.last_frame().to_json(),
                            "current_frame": perf.frame().to_json(),
                            "total": perf.total().to_json(),
                        })
                    }
                    None if windows.as_array().is_some_and(|w| !w.is_empty()) => json!({}),
                    None => {
                        return DebugResult::Error {
                            message: "No document".into(),
                        };
                    }
                };
                data["windows"] = windows;
                // The work of no window, when there are several (#2798).
                #[cfg(feature = "windowing")]
                {
                    data["pass"] = crate::window_perf::pass_json();
                }
                if reset {
                    self.reset_perf();
                    #[cfg(feature = "windowing")]
                    crate::perf::reset_windows();
                }
                DebugResult::Json { data }
            }
            DebugCommandKind::WaitFrame => {
                // Layout is resolved at the logical viewport, not the physical
                // surface size (see `RinchApp::layout_viewport`).
                let (w, h) = Self::layout_viewport(cx.window_size, cx.scale_factor);
                self.resolve_and_repaint(w, h);
                DebugResult::Json { data: json!(null) }
            }
            DebugCommandKind::GetComputedStyles { id } => {
                let Some(doc) = &self.doc else {
                    return DebugResult::Error {
                        message: "No document".into(),
                    };
                };
                let d = doc.borrow();
                match d.tree.get(id) {
                    Some(node) => DebugResult::Json {
                        data: json!(&node.computed_style),
                    },
                    None => DebugResult::Error {
                        message: format!("Node {} not found", id),
                    },
                }
            }
            DebugCommandKind::CloseApp => {
                cx.actions.push(AppAction::Exit);
                DebugResult::Json {
                    data: json!({"status": "closing"}),
                }
            }
            DebugCommandKind::KeyPress {
                key,
                shift,
                ctrl,
                alt,
                modifiers,
            } => self.debug_key_press(key, shift, ctrl, alt, modifiers, cx),
            DebugCommandKind::KeyDown {
                key,
                shift,
                ctrl,
                alt,
                modifiers,
            } => self.debug_key_down(key, shift, ctrl, alt, modifiers, cx),
            DebugCommandKind::KeyUp {
                key,
                shift,
                ctrl,
                alt,
                modifiers,
            } => self.debug_key_up(key, shift, ctrl, alt, modifiers, cx),
            DebugCommandKind::Ime {
                action,
                text,
                cursor,
            } => self.debug_ime(action, text, cursor, cx),
            DebugCommandKind::GetCaretPosition {
                node_id,
                byte_offset,
            } => self.debug_caret_position(node_id, byte_offset),
            DebugCommandKind::GetGlyphBounds {
                node_id,
                byte_offset,
            } => self.debug_glyph_bounds(node_id, byte_offset),
        }
    }
}
