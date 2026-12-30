//! Mark commands: toggling simple marks and links, and select-all.

use crate::command::Command;
use crate::model::{Attrs, Mark, MarkType, Node};
use crate::state::Transaction;

use super::queries::{is_mark_active, mark_applies, ranges_have_mark, sel_ranges};
use super::{command_tr, marks_at};

// ===================================================================
// Marks
// ===================================================================

/// Toggle a simple (attribute-less) mark: bold, italic, underline, strike, code,
/// subscript, superscript, highlight. For a collapsed cursor this flips the stored
/// marks (the "click bold then type" path); for a range it adds or removes the
/// mark across it (remove if the range already has it anywhere — PM's toggle).
///
/// Adding asks what the blocks allow: refused where none in the selection allows
/// the mark (a code block), and over a mix only those that allow it are marked.
/// Removing asks only what is there, so a mark that an older document has in a
/// code block can be cleared. It removes every mark of the type, whatever its
/// attributes (a coloured highlight).
pub fn toggle_mark(mark_type: &'static str) -> Command {
    command_tr(move |state| {
        let mt = state.schema().mark_type(mark_type)?.clone();
        let remove = is_mark_active(state, &mt);
        if !remove && !mark_applies(state, &mt) {
            return None;
        }
        let sel = &state.selection;
        let mut tr = state.tr();
        if sel.is_empty() {
            if remove {
                let mut marks = state
                    .stored_marks
                    .clone()
                    .unwrap_or_else(|| marks_at(state, sel.from().0));
                marks.retain(|m| m.typ != mt);
                tr.set_stored_marks(Some(marks));
            } else {
                tr.add_stored_mark(Mark::simple(mt));
            }
        } else {
            // Mark steps move no position, so every range stays valid.
            let mark = Mark::simple(mt.clone());
            for (from, to) in sel_ranges(state) {
                if remove {
                    remove_marks_of_type(&mut tr, &state.doc, from, to, &mt).ok()?;
                } else {
                    tr.add_mark(from, to, mark.clone()).ok()?;
                }
            }
        }
        Some(tr)
    })
}

/// Apply a `link` mark with `href` across the selection (no-op for a collapsed
/// cursor — a link needs a range). A builder (the href is supplied at call time).
pub fn toggle_link(href: String) -> Command {
    command_tr(move |state| {
        let mt = state.schema().mark_type("link")?.clone();
        let sel = &state.selection;
        // As in `toggle_mark`: adding asks the blocks, removing does not.
        let remove = ranges_have_mark(state, &mt);
        if sel.is_empty() || !(remove || mark_applies(state, &mt)) {
            return None;
        }
        let mut tr = state.tr();
        for (from, to) in sel_ranges(state) {
            if remove {
                // Remove every link in the range, regardless of href.
                remove_marks_of_type(&mut tr, &state.doc, from, to, &mt).ok()?;
            } else {
                let attrs = Attrs::from_iter([("href", crate::AttrValue::from(href.clone()))]);
                tr.add_mark(from, to, Mark::new(mt.clone(), attrs)).ok()?;
            }
        }
        Some(tr)
    })
}

/// Remove all `link` marks from the selection.
pub fn remove_link() -> Command {
    command_tr(|state| {
        let mt = state.schema().mark_type("link")?.clone();
        if state.selection.is_empty() || !ranges_have_mark(state, &mt) {
            return None;
        }
        let mut tr = state.tr();
        for (from, to) in sel_ranges(state) {
            remove_marks_of_type(&mut tr, &state.doc, from, to, &mt).ok()?;
        }
        Some(tr)
    })
}

/// Select the entire document — the `Ctrl/Cmd+A` command. Returns a selection-only
/// transaction **unconditionally** (never gated on a change), so the key binding is
/// always consumed even when the whole document is already selected.
pub fn select_all() -> Command {
    command_tr(|state| {
        let from = crate::selection::Selection::at_start(&state.doc).head();
        let to = crate::selection::Selection::at_end(&state.doc).head();
        let mut tr = state.tr();
        tr.set_selection(crate::selection::Selection::text(from, to));
        Some(tr)
    })
}

/// Remove every mark of `mark_type` (any attrs) from `from..to`.
pub(super) fn remove_marks_of_type(
    tr: &mut Transaction,
    doc: &Node,
    from: usize,
    to: usize,
    mark_type: &MarkType,
) -> Result<(), crate::transform::StepError> {
    let mut targets: Vec<Mark> = Vec::new();
    doc.nodes_between(from, to, &mut |node, _pos, _parent| {
        for m in node.marks() {
            if &m.typ == mark_type && !targets.contains(m) {
                targets.push(m.clone());
            }
        }
        true
    });
    for m in targets {
        tr.remove_mark(from, to, m)?;
    }
    Ok(())
}
