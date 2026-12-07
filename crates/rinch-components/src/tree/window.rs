//! The arithmetic of a windowed tree ([`Tree::virtualize`]): the rows drawn,
//! flattened top to bottom, which of them are near the scrolled view, and
//! how far to scroll to bring one into it. Nothing here touches the DOM.

use super::*;

/// How many rows a windowed tree draws around the view on either side when
/// the app does not say ([`Tree::overscan`]).
pub(super) const DEFAULT_OVERSCAN: usize = 8;

/// The height of a stock row in pixels: `--rinch-spacing-xs` (10px) above
/// and below a line of `--rinch-font-size-sm` text (14px at the body's
/// line height, `--rinch-line-height-md`, 1.55: 21.7px, taller than the
/// 20px chevron). A unitless line height scales with the font size, not the
/// font, so this does not depend on the host's fonts. The default of
/// [`Tree::row_height`].
pub(super) const DEFAULT_ROW_HEIGHT: f32 = 41.7;

/// The smallest row height a windowed tree takes, in pixels.
pub(super) const MIN_ROW_HEIGHT: f32 = 1.0;

/// The row height a windowed tree uses for the app's `row_height`: that
/// height, unless it is below [`MIN_ROW_HEIGHT`] or not a finite number, when
/// it is [`DEFAULT_ROW_HEIGHT`]. Rows of no height (or a NaN one) would all
/// be placed at the top of the tree, and the window math would call every
/// row in view and draw them all.
pub(super) fn usable_row_height(row_height: f32) -> f32 {
    if row_height.is_finite() && row_height >= MIN_ROW_HEIGHT {
        row_height
    } else {
        DEFAULT_ROW_HEIGHT
    }
}

/// How many rows tall the view is taken to be before the tree has been laid
/// out (its height is not known yet): the first window drawn.
pub(super) const UNMEASURED_VIEW_ROWS: usize = 30;

/// One row drawn, in the order the tree draws them.
pub(super) struct FlatRow {
    /// Where the row's node is: its index among the top-level nodes, then
    /// among each level's children.
    pub(super) path: Rc<[u32]>,
    /// Nesting level (0 = top level).
    pub(super) depth: usize,
    /// Its position among its siblings, from 1 (`aria-posinset`).
    pub(super) posinset: usize,
    /// How many siblings it has, itself included (`aria-setsize`).
    pub(super) setsize: usize,
}

/// The rows drawn, top to bottom: every row whose ancestors are all
/// expanded. The order [`Shape::visible`] walks, kept with each row's node.
#[derive(Clone, Default)]
pub(super) struct Flat {
    pub(super) data: Rc<Vec<TreeNodeData>>,
    pub(super) rows: Rc<Vec<FlatRow>>,
    by_value: Rc<HashMap<String, usize>>,
}

/// Two reads of the rows are the same only when they are the same read: a
/// new one is what makes the rows that read it look again.
impl PartialEq for Flat {
    fn eq(&self, other: &Self) -> bool {
        Rc::ptr_eq(&self.rows, &other.rows) && Rc::ptr_eq(&self.data, &other.data)
    }
}

impl Flat {
    pub(super) fn of(data: Rc<Vec<TreeNodeData>>, expanded: &HashSet<String>) -> Self {
        fn walk(
            nodes: &[TreeNodeData],
            path: &mut Vec<u32>,
            expanded: &HashSet<String>,
            rows: &mut Vec<FlatRow>,
            by_value: &mut HashMap<String, usize>,
        ) {
            for (i, node) in nodes.iter().enumerate() {
                path.push(i as u32);
                // A value seen twice is drawn once, as a keyed list draws it.
                if !by_value.contains_key(&node.value) {
                    by_value.insert(node.value.clone(), rows.len());
                    rows.push(FlatRow {
                        path: Rc::from(path.as_slice()),
                        depth: path.len() - 1,
                        posinset: i + 1,
                        setsize: nodes.len(),
                    });
                    if node.has_children() && expanded.contains(&node.value) {
                        walk(&node.children, path, expanded, rows, by_value);
                    }
                }
                path.pop();
            }
        }
        let mut rows = Vec::new();
        let mut by_value = HashMap::new();
        walk(&data, &mut Vec::new(), expanded, &mut rows, &mut by_value);
        Self {
            data,
            rows: Rc::new(rows),
            by_value: Rc::new(by_value),
        }
    }

    pub(super) fn len(&self) -> usize {
        self.rows.len()
    }

    /// The row of `value`, if it is drawn.
    pub(super) fn position(&self, value: &str) -> Option<usize> {
        self.by_value.get(value).copied()
    }

    /// Row `row` as the window's keyed list holds it.
    pub(super) fn window_row(&self, row: usize) -> WindowRow {
        let flat = &self.rows[row];
        WindowRow {
            data: self.data.clone(),
            path: flat.path.clone(),
            depth: flat.depth,
        }
    }
}

fn node_at<'a>(data: &'a [TreeNodeData], path: &[u32]) -> &'a TreeNodeData {
    let (first, rest) = path.split_first().expect("a row has a path");
    rest.iter().fold(&data[*first as usize], |node, &i| {
        &node.children[i as usize]
    })
}

/// A row of the window's keyed list: the node it draws (found by its path
/// in the data it was read from, so taking one copies no subtree) and its
/// depth. Two are the same row when they show the same thing ([`same_row`])
/// at the same depth: a row that moved to another depth (dropped into
/// another parent) is drawn again, with its new indent and level; one that
/// only moved up or down keeps its box, and its position follows the rows
/// (`virtual_render.rs`).
#[derive(Clone)]
pub(super) struct WindowRow {
    data: Rc<Vec<TreeNodeData>>,
    path: Rc<[u32]>,
    pub(super) depth: usize,
}

impl WindowRow {
    pub(super) fn node(&self) -> &TreeNodeData {
        node_at(&self.data, &self.path)
    }
}

impl PartialEq for WindowRow {
    fn eq(&self, other: &Self) -> bool {
        self.depth == other.depth && same_row(self.node(), other.node())
    }
}

/// The rows of a window, `start..end`, in row indices.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Span {
    pub(super) start: usize,
    pub(super) end: usize,
}

/// The rows within `overscan` rows of the view, of `rows` rows each
/// `row_height` tall, scrolled `scroll` pixels down a view `view` pixels
/// tall (both measured from the top of the first row). A view of no height
/// (not laid out yet) is taken to be [`UNMEASURED_VIEW_ROWS`] rows tall.
pub(super) fn span(rows: usize, row_height: f32, scroll: f32, view: f32, overscan: usize) -> Span {
    if rows == 0 || row_height <= 0.0 || !row_height.is_finite() {
        return Span {
            start: 0,
            end: rows,
        };
    }
    let view = if view > 0.0 && view.is_finite() {
        view
    } else {
        UNMEASURED_VIEW_ROWS as f32 * row_height
    };
    let scroll = if scroll.is_finite() {
        scroll.max(0.0)
    } else {
        0.0
    };
    let first = ((scroll / row_height).floor() as usize).min(rows);
    let last = (((scroll + view) / row_height).ceil() as usize).min(rows);
    Span {
        start: first.saturating_sub(overscan),
        end: (last + overscan).min(rows),
    }
}

/// The scroll offset that brings row `row` into a view `view` pixels tall
/// scrolled `scroll` down, moving it as little as possible (the "nearest"
/// scroll): unchanged when the row is in view already, its top at the view's
/// top when it is above, its bottom at the view's bottom when it is below.
/// A row taller than the view goes to the top.
pub(super) fn reveal_scroll(row: usize, row_height: f32, scroll: f32, view: f32) -> f32 {
    let top = row as f32 * row_height;
    let bottom = top + row_height;
    if top < scroll || view <= 0.0 || row_height >= view {
        top
    } else if bottom > scroll + view {
        bottom - view
    } else {
        scroll
    }
}

/// The rows a windowed tree draws: those of `span`, and the rows `pinned`
/// names wherever they are (the tree's Tab stop, a dragged row), in order.
pub(super) fn drawn_rows(span: Span, pinned: &[usize]) -> Vec<usize> {
    let mut rows: Vec<usize> = (span.start..span.end).collect();
    for &row in pinned {
        if row < span.start || row >= span.end {
            rows.push(row);
        }
    }
    rows.sort_unstable();
    rows.dedup();
    rows
}
