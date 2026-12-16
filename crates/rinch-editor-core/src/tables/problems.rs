//! The ways a table's cells fail to tile its grid ([`TableProblem`]).

use super::*;

/// One way a table's cells fail to tile its grid: what ProseMirror's
/// `computeMap` reports as a table's `problems`, and what
/// [`Transaction`](crate::state::Transaction)'s selection gestures repair in a
/// table their edit left ragged (#1847). `pos` is the offending cell's offset
/// from the table's content start (the position before the table plus one).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TableProblem {
    /// The cell at `pos` spans into a slot another cell already covers, or
    /// past the grid's right edge: on its row `rows_fit` (`0` for its first
    /// row, where its colspan runs into a rowspan from above), after
    /// `cols_fit` of its columns.
    Collision {
        /// The cell's offset from the table's content start.
        pos: usize,
        /// How many of the cell's rows fit before the collision.
        rows_fit: usize,
        /// How many of its columns fit on the colliding row.
        cols_fit: usize,
    },
    /// The cell at `pos` spans past the table's last row: `rows_fit` of its
    /// rows are in the table.
    OverlongRowspan {
        /// The cell's offset from the table's content start.
        pos: usize,
        /// How many of its rows are in the table.
        rows_fit: usize,
    },
    /// Row `row` has grid slots no cell covers: a ragged row. They are past
    /// its last cell (a row's cells fill the slots left to right), in `runs`
    /// of adjacent slots, left to right — split where a rowspan from above
    /// covers a slot between them.
    Missing {
        /// The row's index.
        row: usize,
        /// The lengths of the uncovered runs, left to right.
        runs: Vec<usize>,
    },
}

/// What is wrong with how `table`'s cells tile its grid, by
/// prosemirror-tables' `computeMap`: a cell that collides with another, a
/// rowspan past the last row, a row with uncovered slots. Empty for a table
/// whose cells tile it, and for one whose grid the [`TableMap`] cuts (wider
/// than [`grid_slot_budget`] allows), which no edit can have made.
pub fn table_problems(table: &Node) -> Vec<TableProblem> {
    let height = table.child_count();
    let width = column_count(table);
    if height == 0 || find_width(table) != width as u64 {
        return Vec::new();
    }
    let mut problems = Vec::new();
    let mut covered = vec![false; width * height];
    let mut pos = 0usize;
    for row in 0..height {
        let row_node = table.child(row);
        pos += 1;
        let row_end = (row + 1) * width;
        let mut slot = row * width;
        for i in 0..row_node.child_count() {
            let cell = row_node.child(i);
            while slot < row_end && covered[slot] {
                slot += 1;
            }
            let col = slot - row * width;
            let (colspan, rowspan) = (span_attr(cell, "colspan"), span_attr(cell, "rowspan"));
            'rows: for h in 0..rowspan {
                if row + h >= height {
                    problems.push(TableProblem::OverlongRowspan { pos, rows_fit: h });
                    break;
                }
                for w in 0..colspan {
                    let at = (row + h) * width + col + w;
                    if col + w >= width || covered[at] {
                        problems.push(TableProblem::Collision {
                            pos,
                            rows_fit: h,
                            cols_fit: w,
                        });
                        break 'rows;
                    }
                    covered[at] = true;
                }
            }
            slot += colspan;
            pos += cell.node_size();
        }
        let mut runs = Vec::new();
        let mut run = 0;
        for &c in &covered[row * width..row_end] {
            if c {
                if run > 0 {
                    runs.push(run);
                }
                run = 0;
            } else {
                run += 1;
            }
        }
        if run > 0 {
            runs.push(run);
        }
        if !runs.is_empty() {
            problems.push(TableProblem::Missing { row, runs });
        }
        pos += 1;
    }
    problems
}
