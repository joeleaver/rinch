//! Collapsed borders: each shared edge's one winner (CSS 2.1 §17.6.2.1),
//! drawn by the cell to its left or above it. See the `table_layout` module docs.

use super::BorderSide;
use super::BorderSides;
use super::Row;
use super::Structure;
use super::TableCell;
use crate::RinchDocument;
use crate::computed_style::values::BorderStyleValue;
use crate::computed_style::values::LengthPercentageValue;
use crate::node::{OverrideSource, RawNodeId};
use taffy::style_helpers::length;

pub(super) fn sides_of(cs: &crate::computed_style::ComputedStyle) -> BorderSides {
    [
        BorderSide {
            width: cs.border_top_width,
            style: cs.border_top_style,
            color: cs.border_top_color,
        },
        BorderSide {
            width: cs.border_right_width,
            style: cs.border_right_style,
            color: cs.border_right_color,
        },
        BorderSide {
            width: cs.border_bottom_width,
            style: cs.border_bottom_style,
            color: cs.border_bottom_color,
        },
        BorderSide {
            width: cs.border_left_width,
            style: cs.border_left_style,
            color: cs.border_left_color,
        },
    ]
}

pub(super) fn write_sides(cs: &mut crate::computed_style::ComputedStyle, s: &BorderSides) {
    (
        cs.border_top_width,
        cs.border_top_style,
        cs.border_top_color,
    ) = (s[0].width, s[0].style, s[0].color);
    (
        cs.border_right_width,
        cs.border_right_style,
        cs.border_right_color,
    ) = (s[1].width, s[1].style, s[1].color);
    (
        cs.border_bottom_width,
        cs.border_bottom_style,
        cs.border_bottom_color,
    ) = (s[2].width, s[2].style, s[2].color);
    (
        cs.border_left_width,
        cs.border_left_style,
        cs.border_left_color,
    ) = (s[3].width, s[3].style, s[3].color);
}

const NO_SIDE: BorderSide = BorderSide {
    width: LengthPercentageValue::Zero,
    style: BorderStyleValue::None,
    color: None,
};

/// CSS 2.1 §17.6.2.1's order of styles: the higher wins a tie in width.
fn style_rank(s: BorderStyleValue) -> u8 {
    use BorderStyleValue as B;
    match s {
        B::Double => 8,
        B::Solid => 7,
        B::Dashed => 6,
        B::Dotted => 5,
        B::Ridge => 4,
        B::Outset => 3,
        B::Groove => 2,
        B::Inset => 1,
        _ => 0,
    }
}

/// The side that wins an edge. `b` is the later candidate, which comes from a
/// box lower in the cell > row > row group > table order, so it wins only by
/// beating `a` outright.
fn winner(a: BorderSide, b: BorderSide) -> BorderSide {
    use BorderStyleValue as B;
    if a.style == B::Hidden {
        return a;
    }
    if b.style == B::Hidden {
        return b;
    }
    let drawn = |s: BorderSide| {
        if s.style == B::None {
            0.0
        } else {
            s.width.to_px()
        }
    };
    let (wa, wb) = (drawn(a), drawn(b));
    if wb > wa || (wb == wa && style_rank(b.style) > style_rank(a.style)) {
        b
    } else {
        a
    }
}

impl RinchDocument {
    /// Resolve every shared edge of a collapsing table and write the winners
    /// to its cells.
    #[allow(clippy::needless_range_loop)] // two rows of `h` at one `x`
    pub(super) fn collapse_borders(
        &mut self,
        table: RawNodeId,
        s: &Structure,
        rows: &[&Row],
        placed: &mut [(RawNodeId, TableCell, usize)],
        cols: usize,
        first_line: usize,
    ) {
        let (nr, nc) = (rows.len(), cols);
        if nr == 0 || nc == 0 {
            return;
        }
        // The table's own border is an outer candidate and paints nothing.
        let tb = {
            let n = &mut self.tree.nodes[table];
            let cur = sides_of(&n.computed_style);
            let bx = n.table_box.get_or_insert_with(Default::default);
            *bx.base.get_or_insert(cur)
        };
        if sides_of(&self.tree.nodes[table].computed_style) != [NO_SIDE; 4] {
            write_sides(
                self.tree.nodes[table].computed_style.make_mut(),
                &[NO_SIDE; 4],
            );
        }

        // `h[y][x]`: the edge above row y of column x. `v[y][x]`: left of it.
        let mut h = vec![vec![NO_SIDE; nc]; nr + 1];
        let mut v = vec![vec![NO_SIDE; nc + 1]; nr];
        let mut cell_base = Vec::with_capacity(placed.len());
        for (id, slot, _) in placed.iter_mut() {
            let n = &self.tree.nodes[*id];
            let base = n
                .table_cell
                .as_ref()
                .and_then(|c| c.base)
                .unwrap_or_else(|| sides_of(&n.computed_style));
            slot.base = Some(base);
            let (y0, x0) = (slot.row as usize - first_line, slot.col as usize - 1);
            let (y1, x1) = (y0 + slot.rowspan as usize, x0 + slot.colspan as usize);
            for x in x0..x1 {
                h[y0][x] = winner(h[y0][x], base[0]);
                h[y1][x] = winner(h[y1][x], base[2]);
            }
            for row in v.iter_mut().take(y1).skip(y0) {
                row[x0] = winner(row[x0], base[3]);
                row[x1] = winner(row[x1], base[1]);
            }
            cell_base.push((y0, x0, y1, x1));
        }
        // Rows, then row groups, then the table: each loses a tie to the last.
        for (y, row) in rows.iter().enumerate() {
            if let Some(id) = row.id {
                let b = sides_of(&self.tree.nodes[id].computed_style);
                for x in 0..nc {
                    h[y][x] = winner(h[y][x], b[0]);
                    h[y + 1][x] = winner(h[y + 1][x], b[2]);
                }
                v[y][0] = winner(v[y][0], b[3]);
                v[y][nc] = winner(v[y][nc], b[1]);
            }
        }
        let mut y = 0;
        for list in [&s.head, &s.body, &s.foot] {
            for r in list.iter() {
                let group = r.group;
                if let Some(id) = group {
                    let b = sides_of(&self.tree.nodes[id].computed_style);
                    let first = y == 0 || rows[y - 1].group != group;
                    let lastr = y + 1 == nr || rows[y + 1].group != group;
                    for x in 0..nc {
                        if first {
                            h[y][x] = winner(h[y][x], b[0]);
                        }
                        if lastr {
                            h[y + 1][x] = winner(h[y + 1][x], b[2]);
                        }
                    }
                    v[y][0] = winner(v[y][0], b[3]);
                    v[y][nc] = winner(v[y][nc], b[1]);
                }
                y += 1;
            }
        }
        for x in 0..nc {
            h[0][x] = winner(h[0][x], tb[0]);
            h[nr][x] = winner(h[nr][x], tb[2]);
        }
        for row in v.iter_mut() {
            row[0] = winner(row[0], tb[3]);
            row[nc] = winner(row[nc], tb[1]);
        }

        let hidden = |s: BorderSide| {
            if s.style == BorderStyleValue::Hidden {
                NO_SIDE
            } else {
                s
            }
        };
        for ((id, _, _), (y0, x0, y1, x1)) in placed.iter().zip(cell_base) {
            let right = hidden(v[y0][x1]);
            let bottom = hidden(h[y1][x0]);
            let top = if y0 == 0 { hidden(h[0][x0]) } else { NO_SIDE };
            let left = if x0 == 0 { hidden(v[y0][0]) } else { NO_SIDE };
            let sides = [top, right, bottom, left];
            // Compared before the write, which copies a shared style.
            if sides_of(&self.tree.nodes[*id].computed_style) != sides {
                write_sides(self.tree.nodes[*id].computed_style.make_mut(), &sides);
                let px = |s: BorderSide| length(s.width.to_px());
                if let Some(t) = self.tree.taffy.taffy_of_node(*id)
                    && let Ok(old) = self.tree.taffy.style(t).cloned()
                {
                    let mut st = old;
                    st.border = taffy::Rect {
                        top: px(top),
                        right: px(right),
                        bottom: px(bottom),
                        left: px(left),
                    };
                    let _ = self
                        .tree
                        .taffy
                        .override_style(t, OverrideSource::TableBorder, st);
                    self.tree.invalidation.layout_dirty = true;
                }
                self.tree.damage.paint_dirty_nodes.push(*id);
            }
        }
        if let Some(t) = self.tree.taffy.taffy_of_node(table)
            && let Ok(old) = self.tree.taffy.style(t).cloned()
            && old.border != taffy::Rect::length(0.0)
        {
            let mut st = old;
            st.border = taffy::Rect::length(0.0);
            let _ = self
                .tree
                .taffy
                .override_style(t, OverrideSource::TableBorder, st);
            self.tree.invalidation.layout_dirty = true;
        }
    }
}
