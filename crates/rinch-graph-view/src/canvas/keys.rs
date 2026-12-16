//! The canvas's keys: delete, undo and redo, select all, escape, zoom, fit and
//! arrow-key nudges.

use rinch_core::{Drag, KeyEventData, untracked};

use rinch_graph_core::Selection;

use crate::view::GraphView;

pub(super) fn canvas_key<N: Clone, P: Clone, E: Clone>(
    view: &GraphView<N, P, E>,
    k: &KeyEventData,
) -> bool {
    let cmd = k.ctrl || k.meta;
    match k.key.as_str() {
        "Delete" | "Backspace" => {
            view.delete_selected();
            true
        }
        "z" | "Z" if cmd && k.shift => view.redo() || true,
        "z" if cmd => view.undo() || true,
        "y" if cmd => view.redo() || true,
        "a" if cmd => {
            view.select_all();
            true
        }
        "Escape" => {
            if Drag::is_active() {
                Drag::cancel();
            } else {
                view.set_selection(Selection::default());
            }
            true
        }
        "+" | "=" => {
            view.zoom_by(1.2);
            true
        }
        "-" => {
            view.zoom_by(1.0 / 1.2);
            true
        }
        "0" if !cmd => {
            view.fit_view();
            true
        }
        "ArrowLeft" | "ArrowRight" | "ArrowUp" | "ArrowDown" => {
            let step = if k.shift { 10.0 } else { 1.0 };
            let (dx, dy) = match k.key.as_str() {
                "ArrowLeft" => (-step, 0.0),
                "ArrowRight" => (step, 0.0),
                "ArrowUp" => (0.0, -step),
                _ => (0.0, step),
            };
            let nodes = untracked(|| view.selection()).nodes;
            if nodes.is_empty() {
                return false;
            }
            let _ = view.edit(|tx| tx.move_by(nodes, dx, dy));
            true
        }
        _ => false,
    }
}
