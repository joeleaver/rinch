//! [`TableMap`]'s construction and its grid queries: the slot a position is
//! in, the rectangle a cell covers, the cell beside another.

use super::*;

impl TableMap {
    /// Resolve `table` (a `table` node) whose content begins at document position
    /// `table_start` (i.e. `table_pos + 1`, the open-token position of its first
    /// row). Total: a structurally-odd table yields a best-effort grid with
    /// `UNSET` holes rather than panicking.
    ///
    /// The grid is **bounded** (#1176): its width is [`column_count`], which
    /// caps `width × height` at [`grid_slot_budget`]. A cell is cut at the
    /// grid's right edge (and at its bottom, for a rowspan past the last row),
    /// and a cell that starts past the right edge is in no slot, so
    /// [`Self::find_cell`] answers `None` for it and a command there does
    /// nothing. A rectangular table with no spans is never cut: see
    /// [`grid_slot_budget`].
    pub fn compute(table: &Node, table_start: usize) -> TableMap {
        let height = table.child_count();
        let width = column_count(table);
        let mut map = vec![UNSET; width * height];
        let mut row_starts = Vec::with_capacity(height + 1);

        // `pos` walks the document position; `map_pos` walks the flat grid,
        // skipping slots already claimed by a rowspan from an earlier row.
        let mut pos = table_start;
        let mut map_pos = 0usize;

        for row in 0..height {
            let row_node = table.child(row);
            row_starts.push(pos);
            pos += 1; // step past the row's open token → first cell's position
            // The grid cursor never leaves this row: a cell that would start
            // past the row's end (a row wider than the capped grid) is in no
            // slot, and a colspan is cut at the row's end rather than running
            // on into the next row's slots.
            let row_end = (row + 1) * width;
            let mut i = 0usize;
            loop {
                while map_pos < row_end && map[map_pos] != UNSET {
                    map_pos += 1;
                }
                if i == row_node.child_count() {
                    break;
                }
                let cell = row_node.child(i);
                if map_pos < row_end {
                    let colspan = span_attr(cell, "colspan").min(row_end - map_pos);
                    // An overlong rowspan is cut at the last row.
                    let rowspan = span_attr(cell, "rowspan").min(height - row);
                    for h in 0..rowspan {
                        let start = map_pos + h * width;
                        for slot in &mut map[start..start + colspan] {
                            if *slot == UNSET {
                                *slot = pos;
                            }
                        }
                    }
                    map_pos += colspan;
                }
                pos += cell.node_size();
                i += 1;
            }
            // Advance the grid cursor to the end of this row (skips any trailing
            // holes a ragged row leaves) and step past the row's close token.
            map_pos = (row + 1) * width;
            pos += 1;
        }
        row_starts.push(table_start + table.content_size());

        TableMap {
            width,
            height,
            map,
            row_starts,
        }
    }

    /// The number of columns in the grid.
    pub fn width(&self) -> usize {
        self.width
    }

    /// The number of rows in the grid.
    pub fn height(&self) -> usize {
        self.height
    }

    /// The raw grid (row-major, `width × height`); each entry is the document
    /// position before the covering cell, or [`usize::MAX`] for a hole.
    pub fn map(&self) -> &[usize] {
        &self.map
    }

    /// The grid rectangle covered by the cell at document position `pos`, honoring
    /// its colspan/rowspan. `None` if no cell in the grid starts at `pos`.
    pub fn find_cell(&self, pos: usize) -> Option<Rect> {
        for i in 0..self.map.len() {
            if self.map[i] != pos {
                continue;
            }
            let left = i % self.width;
            let top = i / self.width;
            let mut right = left + 1;
            let mut bottom = top + 1;
            while right < self.width && self.map[i + (right - left)] == pos {
                right += 1;
            }
            while bottom < self.height && self.map[i + self.width * (bottom - top)] == pos {
                bottom += 1;
            }
            return Some(Rect {
                left,
                top,
                right,
                bottom,
            });
        }
        None
    }

    /// The grid rectangle of the cell covering slot `index`: its spans as the
    /// map resolved them, which is what every span a table command writes is
    /// computed from (#1184) and what the view places a cell by (#1182). The
    /// attributes are the document's word and may say `i64::MAX`; the map cuts
    /// a span at the grid's edge, so a rectangle is at most the grid and `± 1`
    /// on its sides cannot overflow. `None` for a hole or an index past the
    /// grid, neither of which is a cell.
    ///
    /// The walk goes up and then left to the cell's origin, then right and down
    /// from it. On a malformed table whose cells overlap, a cell's slots need
    /// not be a rectangle and the answer is an approximation; callers therefore
    /// step past a cell by at least one slot.
    pub fn cell_rect(&self, index: usize) -> Option<Rect> {
        let m = &self.map;
        let width = self.width;
        let pos = *m.get(index)?;
        if pos == UNSET {
            return None;
        }
        let (mut top, mut left) = (index / width, index % width);
        while top > 0 && m[(top - 1) * width + left] == pos {
            top -= 1;
        }
        while left > 0 && m[top * width + left - 1] == pos {
            left -= 1;
        }
        let mut right = left + 1;
        while right < width && m[top * width + right] == pos {
            right += 1;
        }
        let mut bottom = top + 1;
        while bottom < self.height && m[bottom * width + left] == pos {
            bottom += 1;
        }
        Some(Rect {
            left,
            top,
            right,
            bottom,
        })
    }

    /// The column index of the cell at document position `pos` (its leftmost
    /// column). `None` if no cell starts at `pos`.
    pub fn col_count(&self, pos: usize) -> Option<usize> {
        self.map
            .iter()
            .position(|&p| p == pos)
            .map(|i| i % self.width)
    }

    /// The row index of the cell at document position `pos` (its topmost row).
    /// `None` if no cell starts at `pos`.
    pub fn row_count(&self, pos: usize) -> Option<usize> {
        self.map
            .iter()
            .position(|&p| p == pos)
            .map(|i| i / self.width)
    }

    /// The document position before the cell covering grid slot (`row`, `col`).
    /// `None` if the coordinates are out of range or the slot is a hole.
    pub fn cell_at(&self, row: usize, col: usize) -> Option<usize> {
        if row >= self.height || col >= self.width {
            return None;
        }
        let p = self.map[row * self.width + col];
        (p != UNSET).then_some(p)
    }

    /// The cell adjacent to the one at `pos` along `axis` in direction `dir`
    /// (`-1`/`+1`). `None` at the table edge (or if `pos` isn't a cell). Port of
    /// `TableMap.nextCell`.
    pub fn next_cell(&self, pos: usize, axis: Axis, dir: i32) -> Option<usize> {
        let Rect {
            left,
            top,
            right,
            bottom,
        } = self.find_cell(pos)?;
        let next = match axis {
            Axis::Horiz => {
                if dir < 0 {
                    if left == 0 {
                        return None;
                    }
                    self.map[top * self.width + (left - 1)]
                } else {
                    if right == self.width {
                        return None;
                    }
                    self.map[top * self.width + right]
                }
            }
            Axis::Vert => {
                if dir < 0 {
                    if top == 0 {
                        return None;
                    }
                    self.map[(top - 1) * self.width + left]
                } else {
                    if bottom == self.height {
                        return None;
                    }
                    self.map[bottom * self.width + left]
                }
            }
        };
        (next != UNSET).then_some(next)
    }

    /// The smallest grid rectangle covering both the cell at `a` and the cell at
    /// `b`. `None` if either is not a cell. Port of `TableMap.rectBetween`.
    pub fn rect_between(&self, a: usize, b: usize) -> Option<Rect> {
        let ra = self.find_cell(a)?;
        let rb = self.find_cell(b)?;
        Some(Rect {
            left: ra.left.min(rb.left),
            top: ra.top.min(rb.top),
            right: ra.right.max(rb.right),
            bottom: ra.bottom.max(rb.bottom),
        })
    }

    /// The document positions of every cell whose **origin** lies inside `rect`,
    /// deduplicated. A merged cell whose top-left pokes out of the rectangle's left
    /// or top edge is excluded (its origin is elsewhere). Port of
    /// `TableMap.cellsInRect`.
    pub fn cells_in_rect(&self, rect: Rect) -> Vec<usize> {
        let mut result = Vec::new();
        // A set, not a list (#1874): a rectangle of n cells looked each slot
        // up in every cell seen before it, n² over a selected table.
        let mut seen = std::collections::HashSet::new();
        for row in rect.top..rect.bottom.min(self.height) {
            for col in rect.left..rect.right.min(self.width) {
                let index = row * self.width + col;
                let pos = self.map[index];
                // The slot left of this one is the same cell: seen already.
                let same_as_left = col > rect.left && self.map[index - 1] == pos;
                if pos == UNSET || same_as_left || !seen.insert(pos) {
                    continue;
                }
                // Skip a cell that bleeds in from the left or top edge (it belongs
                // to a column/row outside the rectangle).
                let bleeds_left = col == rect.left && col > 0 && self.map[index - 1] == pos;
                let bleeds_top = row == rect.top && row > 0 && self.map[index - self.width] == pos;
                if bleeds_left || bleeds_top {
                    continue;
                }
                result.push(pos);
            }
        }
        result
    }

    /// The document position at which to place a cell occupying grid column `col`
    /// in row `row` — the position before the existing cell there, or, if that
    /// column (and everything to its right) is covered by rowspans from above, the
    /// row's inner end (before its close token). Port of `TableMap.positionAt`;
    /// used by column insertion.
    pub fn position_at(&self, row: usize, col: usize) -> usize {
        let row = row.min(self.height.saturating_sub(1));
        let row_start = self.row_starts[row];
        let mut index = col + row * self.width;
        let row_end_index = (row + 1) * self.width;
        // Skip slots claimed by a cell that started in an earlier row.
        while index < row_end_index && self.map[index] < row_start {
            index += 1;
        }
        if index >= self.map.len() || index == row_end_index || self.map[index] == UNSET {
            // Inner end of the row = position before its close token.
            self.row_starts[row + 1].saturating_sub(1)
        } else {
            self.map[index]
        }
    }

    /// The document position immediately before row `row` (its open token). `None`
    /// if `row >= height`.
    pub fn row_start(&self, row: usize) -> Option<usize> {
        (row <= self.height).then(|| self.row_starts[row])
    }

    /// The row whose span of positions holds `pos`: a binary search of the
    /// row starts. A cell's position is in the row it starts in.
    pub(super) fn row_of(&self, pos: usize) -> Option<usize> {
        let r = self.row_starts[..self.height].partition_point(|&s| s <= pos);
        (r > 0 && pos < self.row_starts[self.height]).then(|| r - 1)
    }

    /// [`Self::find_cell`] without scanning the whole grid: the cell's row
    /// by binary search, then that row's slots. `O(log rows + width)`.
    pub fn find_cell_in_row(&self, pos: usize) -> Option<Rect> {
        let row = self.row_of(pos)?;
        let first = row * self.width;
        let index = (first..first + self.width).find(|&i| self.map[i] == pos)?;
        self.cell_rect(index)
    }
}
