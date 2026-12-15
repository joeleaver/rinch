//! The open native-`<select>` list's keyboard (issue #121, PR2; #314, #757):
//! the keys it answers, the highlight and its type-ahead, and keeping the
//! highlighted row in view. The popup itself is built and torn down in
//! [`super::select_widget`].

use super::select_widget::TYPEAHEAD_RESET_MS;
use super::*;
use rinch_core::dom::NodeId;
use rinch_dom::select::resolve_select_model;

impl RinchApp {
    /// Route a key to the open popup. Returns `true` if the key was consumed
    /// (every key is consumed while the popup is open, so typing doesn't leak to
    /// the global handlers).
    pub(super) fn handle_select_key(
        &mut self,
        key: KeyCode,
        text: Option<&str>,
        vp_w: f32,
        vp_h: f32,
    ) -> bool {
        if self.open_select.is_none() {
            return false;
        }
        match key {
            KeyCode::Escape => {
                // Escape returns to the closed control, browser-style — and
                // gives Tab its anchor back (issue #437).
                self.close_select_popup_returning_focus();
                self.resolve_and_repaint(vp_w, vp_h);
            }
            KeyCode::Enter | KeyCode::Space => {
                if let Some(open) = self.open_select.as_ref() {
                    let idx = open.highlighted;
                    if !open.disabled.get(idx).copied().unwrap_or(true) {
                        self.commit_select(idx, vp_w, vp_h);
                    }
                }
            }
            KeyCode::ArrowDown => self.step_select_highlight(1, vp_w, vp_h),
            KeyCode::ArrowUp => self.step_select_highlight(-1, vp_w, vp_h),
            KeyCode::Home => self.jump_select_highlight(true, vp_w, vp_h),
            KeyCode::End => self.jump_select_highlight(false, vp_w, vp_h),
            _ => {
                if let Some(t) = text
                    && !t.is_empty()
                    && t.chars().all(|c| !c.is_control())
                {
                    self.select_typeahead(t, vp_w, vp_h);
                }
                // Consume all other keys while open.
            }
        }
        true
    }

    /// Move the highlight by `dir` (+1 down / -1 up) to the next enabled option.
    fn step_select_highlight(&mut self, dir: isize, vp_w: f32, vp_h: f32) {
        let Some(open) = self.open_select.as_ref() else {
            return;
        };
        let n = open.option_ids.len() as isize;
        let mut i = open.highlighted as isize;
        loop {
            let next = i + dir;
            if next < 0 || next >= n {
                return; // no wrap — stay put at the ends
            }
            i = next;
            if !open.disabled.get(i as usize).copied().unwrap_or(false) {
                break;
            }
        }
        self.set_select_highlight(i as usize, vp_w, vp_h);
    }

    /// Highlight the first (`home`) or last enabled option.
    fn jump_select_highlight(&mut self, home: bool, vp_w: f32, vp_h: f32) {
        let Some(open) = self.open_select.as_ref() else {
            return;
        };
        let n = open.option_ids.len();
        let target = if home {
            (0..n).find(|&i| !open.disabled[i])
        } else {
            (0..n).rev().find(|&i| !open.disabled[i])
        };
        if let Some(i) = target {
            self.set_select_highlight(i, vp_w, vp_h);
        }
    }

    /// Type-ahead: extend the buffer and jump to the first enabled option whose
    /// label starts with it (case-insensitive). A single repeated letter cycles
    /// through the options that start with that letter.
    fn select_typeahead(&mut self, ch: &str, vp_w: f32, vp_h: f32) {
        let now = rinch_core::timer::now();
        let Some(open) = self.open_select.as_mut() else {
            return;
        };
        let expired = open
            .typeahead_at
            .map(|t| now.duration_since(t).as_millis() > TYPEAHEAD_RESET_MS)
            .unwrap_or(true);
        if expired {
            open.typeahead.clear();
        }
        open.typeahead.push_str(&ch.to_lowercase());
        open.typeahead_at = Some(now);

        let query = open.typeahead.clone();
        let start = open.highlighted;
        let n = open.labels.len();

        // If the buffer is a single repeated char, advance to the next match;
        // otherwise match from the current position.
        let single_repeat =
            query.len() >= 2 && query.chars().all(|c| c == query.chars().next().unwrap());
        let (needle, from) = if single_repeat {
            (query[..1].to_string(), (start + 1) % n)
        } else {
            (query.clone(), start)
        };

        let mut found = None;
        for k in 0..n {
            let i = (from + k) % n;
            if open.disabled[i] {
                continue;
            }
            if open.labels[i].to_lowercase().starts_with(&needle) {
                found = Some(i);
                break;
            }
        }
        if let Some(i) = found {
            self.set_select_highlight(i, vp_w, vp_h);
        }
    }

    /// Move the highlight to option `index`, swapping the `data-highlighted`
    /// attribute and scrolling it into view.
    fn set_select_highlight(&mut self, index: usize, vp_w: f32, vp_h: f32) {
        let Some(open) = self.open_select.as_mut() else {
            return;
        };
        if index == open.highlighted || index >= open.option_ids.len() {
            return;
        }
        let prev = open.option_ids[open.highlighted];
        let next = open.option_ids[index];
        open.highlighted = index;

        if let Some(doc) = self.doc.clone() {
            let mut d = doc.borrow_mut();
            d.remove_attribute(NodeId(prev), "data-highlighted");
            d.set_attribute(NodeId(next), "data-highlighted", "");
        }
        self.scene_dirty = true;
        self.resolve_and_repaint(vp_w, vp_h);
        self.scroll_highlight_into_view(vp_w, vp_h);
    }

    /// Scroll the panel so the highlighted option is visible.
    pub(super) fn scroll_highlight_into_view(&mut self, vp_w: f32, vp_h: f32) {
        let Some(open) = self.open_select.as_ref() else {
            return;
        };
        let (panel_id, opt_id) = (open.panel_id, open.option_ids[open.highlighted]);
        let Some(doc) = self.doc.clone() else {
            return;
        };

        let new_scroll = {
            let d = doc.borrow();
            let (Some(panel), Some(opt)) = (d.tree.get(panel_id), d.tree.get(opt_id)) else {
                return;
            };
            // Option y is relative to the panel's content box; the panel clips to
            // its own height minus padding.
            let pad_top = panel.computed_style.padding_top.to_px();
            let pad_bottom = panel.computed_style.padding_bottom.to_px();
            let visible = panel.layout.height - pad_top - pad_bottom;
            let scroll = panel.scroll_offset.1 as f32;
            let opt_top = opt.layout.y;
            let opt_bottom = opt_top + opt.layout.height;
            if opt_top < scroll {
                Some(opt_top)
            } else if opt_bottom > scroll + visible {
                Some(opt_bottom - visible)
            } else {
                None
            }
        };

        if let Some(s) = new_scroll {
            doc.borrow_mut()
                .set_scroll_top(NodeId(panel_id), s.max(0.0) as f64);
            self.scene_dirty = true;
            self.resolve_and_repaint(vp_w, vp_h);
        }
    }

    /// Re-sync the open popup's highlight with the model's resolved selection
    /// (issue #757's "vice versa"). A script that writes an option's
    /// `selected` attribute, or the select's own `value`, while the popup is
    /// still open moves `resolve_select_model`'s answer; this is what makes
    /// the popup follow it rather than freezing at whatever was selected when
    /// it opened. Compares against [`OpenSelect::last_known_selected_index`](super::select_widget::OpenSelect::last_known_selected_index),
    /// not `highlighted` — see that field's doc for why.
    ///
    /// Called from the top of [`RinchApp::resolve_and_repaint`], ahead of its
    /// short-circuit, so it runs on the next repaint after any such write —
    /// including the one *within* `resolve_and_repaint` that a changed
    /// `data-highlighted`/`data-selected` attribute itself triggers here,
    /// which is why this function never calls `resolve_and_repaint` (or
    /// anything that does): it just writes the attributes and marks the
    /// scene dirty, the way `set_select_highlight`'s own writes would be
    /// picked up by the *caller's* next repaint.
    pub(super) fn sync_open_select_highlight_from_dom(&mut self) {
        let Some((select_id, baseline)) = self
            .open_select
            .as_ref()
            .map(|o| (o.select_id, o.last_known_selected_index))
        else {
            return;
        };
        let Some(doc) = self.doc.clone() else {
            return;
        };
        let resolved = {
            let d = doc.borrow();
            resolve_select_model(&d.tree, select_id).selected_index
        };
        let Some(new_idx) = resolved else {
            return;
        };
        if new_idx == baseline {
            return;
        }
        let Some(open) = self.open_select.as_mut() else {
            return;
        };
        open.last_known_selected_index = new_idx;
        if new_idx >= open.option_ids.len() {
            return;
        }
        let old_highlighted_id = open.option_ids[open.highlighted];
        let old_selected_id = open.option_ids.get(baseline).copied();
        let new_id = open.option_ids[new_idx];
        open.highlighted = new_idx;

        let mut d = doc.borrow_mut();
        if old_highlighted_id != new_id {
            d.remove_attribute(NodeId(old_highlighted_id), "data-highlighted");
        }
        if let Some(old_sel) = old_selected_id
            && old_sel != new_id
        {
            d.remove_attribute(NodeId(old_sel), "data-selected");
        }
        d.set_attribute(NodeId(new_id), "data-highlighted", "");
        d.set_attribute(NodeId(new_id), "data-selected", "");
        drop(d);
        self.scene_dirty = true;
    }
}
