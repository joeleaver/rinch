//! What a table part's Taffy style carries beyond its computed values.

use super::Track;
use super::captions::caption_margins;
use super::structure::is_host;
use crate::RinchDocument;
use crate::computed_style::values::DimensionValue;
use crate::computed_style::values::TablePart;
use crate::node::RawNodeId;
use taffy::style_helpers::fr;
use taffy::style_helpers::length;
use taffy::style_helpers::line;
use taffy::style_helpers::min_content;
use taffy::style_helpers::minmax;
use taffy::style_helpers::percent;
use taffy::style_helpers::span;

impl RinchDocument {
    /// Write what a table part's Taffy style carries beyond its computed
    /// values, from the node's last rebuild. Every site that rebuilds a Taffy
    /// style from `computed_style` goes through this.
    pub(crate) fn apply_table_style(&self, id: RawNodeId, style: &mut taffy::Style) {
        let node = &self.tree.nodes[id];
        // A cell in an anonymous inline-table's place: its `vertical-align`
        // padding is the computed style's, never its box's (#2514).
        if let Some(a) = &node.anon_cell
            && a.shift != 0.0
        {
            style.padding.top =
                length((node.computed_style.padding_top.to_px() - a.shift).max(0.0));
        }
        if let Some(b) = &node.table_box {
            // A block that hosts table parts ([`Self::note_table_host`]):
            // a grid of its own width, its tracks packed at its start as the
            // anonymous table's columns and rows would be.
            let host = is_host(node);
            if host {
                style.display = taffy::Display::Grid;
                style.justify_content = Some(taffy::JustifyContent::START);
                style.align_content = Some(taffy::AlignContent::START);
            }
            // An automatic-layout table shares its room between its tracks
            // as a table shares it between columns, not in a grid's equal
            // shares (#2280, #2306, *Column widths*), and one with a width
            // of its own widens to its columns' minimum (#2266), which needs
            // it to resolve its own width rather than be handed one by its
            // block parent (Taffy's `item_is_table`). So does one with an
            // `auto` width, which a block parent does not stretch: handed no
            // width, the fork's grid shrinks it to fit its room (*Outer
            // size*). A flex or grid parent stretches it (#2395).
            style.proportional_column_sizing = !b.fixed;
            let auto_with_width = b.definite && !b.fixed;
            style.item_is_table = !b.fixed
                && !host
                && !matches!(node.computed_style.width, DimensionValue::Intrinsic(_));
            // A fixed table whose width is a percentage asks for all the
            // room it is offered: its max-content width is Blink's cap on a
            // table's width (the Taffy fork's `fill_max_content`), so the
            // auto table, float or shrink-to-fit box around it fills its
            // room, and the percentage then resolves against that (#2322).
            // (A mixed `calc()` reaches Taffy as a resolved length, so it
            // does not fill: Chrome fills for one too.)
            style.fill_max_content =
                b.fixed && matches!(node.computed_style.width, DimensionValue::Percent(_));
            // A table is laid out as a grid, but its grid is its columns and
            // rows, never its author's: Chrome ignores `grid-template-areas`
            // and line names on a table (#2704), and an area template would
            // add tracks to the explicit grid and widen it. Its implicit
            // tracks are `auto` whatever `grid-auto-columns`/`-rows` say
            // (#2716): the rows past the declared heights are implicit.
            style.grid_template_areas = None;
            style.grid_auto_columns = Vec::new();
            style.grid_auto_rows = Vec::new();
            style.grid_template_column_names = Vec::new();
            style.grid_template_row_names = Vec::new();
            style.grid_template_columns = b
                .tracks
                .iter()
                .map(|t| {
                    taffy::GridTemplateComponent::Single(match *t {
                        Track::Auto if b.fixed => fr(1.0),
                        // Its cells' minimum, and their max-content as the
                        // limit it grows to.
                        Track::Auto if auto_with_width => {
                            minmax(min_content(), taffy::style_helpers::auto())
                        }
                        Track::Auto => taffy::style_helpers::auto(),
                        Track::Px(p) if b.fixed => length(p),
                        // From its minimum up to its width, or past it to
                        // a cell's min-content (Taffy floors the limit at the
                        // base), never by another cell's max-content: Chrome
                        // 156 shares a table's excess by declared widths.
                        Track::Px(p) => minmax(min_content(), length(p)),
                        Track::Percent(p) if b.definite => minmax(min_content(), percent(p)),
                        Track::Percent(_) => taffy::style_helpers::auto(),
                    })
                })
                .collect();
            // The fork sizes the rows as Blink sizes a table's (*Row
            // heights*, Taffy's `table_rows`): it reads a row's declared
            // height as its track's minimum, `minmax(<height>, auto)`, and
            // which rows are captions and which section each row is in.
            style.grid_template_rows = match b.row_heights.iter().rposition(Option::is_some) {
                None => Vec::new(),
                Some(last) => (1..b.first_row)
                    .map(|_| None)
                    .chain(b.row_heights[..=last].iter().copied())
                    .map(|h| {
                        taffy::GridTemplateComponent::Single(match h {
                            Some(h) => minmax(length(h), taffy::style_helpers::auto()),
                            None => taffy::style_helpers::auto(),
                        })
                    })
                    .collect(),
            };
            let caption = taffy::TableRow {
                caption: true,
                section: 0,
                body: false,
            };
            style.table_rows = Some(taffy::TableRows {
                rows: (1..b.first_row)
                    .map(|_| caption)
                    .chain(b.sections.iter().map(|&(section, body)| taffy::TableRow {
                        caption: false,
                        section,
                        body,
                    }))
                    .chain((0..b.bottom_captions).map(|_| caption))
                    .collect(),
                // A block standing for an anonymous table keeps its own
                // height: the table in it is as tall as its rows.
                sized: !host,
                // A `stretch` height fills the room as the table's wrapper,
                // its captions included, where a length or percentage is its
                // table box's (#3857). It is often a length by the time Taffy
                // reads it (an out-of-flow box's, `out_of_flow::size`; an
                // `inline-table`'s, `ifc::percentages`), so it is said here.
                wrapper_heights: {
                    use crate::computed_style::IntrinsicSize::Stretch;
                    let cs = &node.computed_style;
                    let stretch = |v| v == DimensionValue::Intrinsic(Stretch);
                    taffy::WrapperHeights {
                        size: stretch(cs.height),
                        min: stretch(cs.min_height),
                        max: stretch(cs.max_height),
                    }
                },
            });
            style.gap = taffy::Size {
                width: length(b.spacing.0),
                height: length(b.spacing.1),
            };
            // A collapsing table has no padding, and no spacing either. (A
            // block standing for one keeps its own: the table is inside it.)
            let cs = &node.computed_style;
            let pad = |p: crate::computed_style::LengthPercentageValue, spacing: f32| {
                if b.collapse && !host {
                    0.0
                } else {
                    p.to_px() + spacing
                }
            };
            style.padding = taffy::Rect {
                top: length(pad(cs.padding_top, b.spacing.1)),
                bottom: length(pad(cs.padding_bottom, b.spacing.1)),
                left: length(pad(cs.padding_left, b.spacing.0)),
                right: length(pad(cs.padding_right, b.spacing.0)),
            };
        }
        if let Some(c) = &node.table_cell {
            style.grid_row = taffy::Line {
                start: line(c.row),
                end: span(c.rowspan.max(1)),
            };
            style.grid_column = if c.col == 0 {
                taffy::Line {
                    start: line(1),
                    end: line(c.colspan as i16),
                }
            } else {
                taffy::Line {
                    start: line(c.col),
                    end: span(c.colspan.max(1)),
                }
            };
            // A cell's `max-width` caps what it asks of its column (its
            // min-content, max-content and `width`, [`declared_track`]), and
            // the cell is laid out at its column's width, past it (#2264;
            // Blink: `CreateCellInlineConstraint`,
            // `SetupTableCellConstraintSpaceBuilder`). Taffy keeps `max_size`
            // for the contributions and lets the stretch pass it. Only a
            // `display: table-cell` box: a `<td style="display: block">` (or
            // `flex`, …) is a block in an anonymous cell, which its
            // `max-width` clamps as any block's (Chrome 156: 90 in a 400px
            // table; email stacks its columns this way). Written on every
            // sync from the part alone, so no restyle strands it.
            let cell = node.computed_style.table_part != TablePart::Caption;
            let real = node.computed_style.table_part == TablePart::Cell;
            style.stretch_past_max_width = real;
            // A box aligned by its row's baseline grows its row to the lowest
            // baseline plus the deepest extent below it (#2598, the fork's
            // `table_row_baseline`); `align_row_baselines` moves it there.
            style.table_row_baseline = cell && Self::aligns_by_row_baseline(node);
            if cell {
                // A cell's `height` is a minimum, and its `width` is its
                // column's. It fills its slot and has no margins. A block
                // standing in an anonymous cell keeps its own size and
                // margins, inside the cell (#2288): its `width` is what it
                // asks of the column, which is `auto` ([`declared_track`] is
                // not read for it).
                if real {
                    if let DimensionValue::Length(h) = node.computed_style.height {
                        style.min_size.height = length(h);
                    }
                    style.size = taffy::Size::auto();
                    style.margin = taffy::Rect::length(0.0);
                }
                // A cell is as tall as its row. A block in an anonymous
                // cell is as tall as its content (Chrome: a 10px block in a
                // `height: 40px` row is 10 tall, #2312), at the row's top;
                // the anonymous cell's `vertical-align` is `baseline`, which
                // moves it down to the row's baseline after the compute
                // (`align_row_baselines`, #2359).
                style.align_self = Some(if real {
                    taffy::AlignSelf::STRETCH
                } else {
                    taffy::AlignSelf::START
                });
                style.justify_self = Some(taffy::JustifySelf::STRETCH);
                if c.shift != 0.0 {
                    style.padding.top =
                        length((node.computed_style.padding_top.to_px() - c.shift).max(0.0));
                }
            } else if c.outside == [0.0; 4] {
                // Its own margins, written also where nothing is added to
                // them: a table that loses its padding, border or spacing
                // rebuilds over the style that still has them (#3857).
                let cs = &node.computed_style;
                style.margin = taffy::Rect {
                    top: cs.margin_top.to_taffy(),
                    right: cs.margin_right.to_taffy(),
                    bottom: cs.margin_bottom.to_taffy(),
                    left: cs.margin_left.to_taffy(),
                };
            } else {
                // A caption, out of the table's padding (#2350). A margin
                // that needs the table's width (a percentage, a `calc()`, an
                // `auto` beside a `width`) is seeded here and resolved after
                // each compute (`patch_caption_margins`).
                let [top, right, bottom, left] =
                    caption_margins(&node.computed_style, c.outside, None);
                style.margin = taffy::Rect {
                    top: taffy::LengthPercentageAuto::length(top),
                    right: taffy::LengthPercentageAuto::length(right),
                    bottom: taffy::LengthPercentageAuto::length(bottom),
                    left: taffy::LengthPercentageAuto::length(left),
                };
            }
        }
    }
}
