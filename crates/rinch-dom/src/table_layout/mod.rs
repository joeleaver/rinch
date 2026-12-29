//! CSS table layout, on Taffy's grid.
//!
//! Taffy has no table formatting context, and the box a table needs is close
//! to the one a grid gives: tracks sized from their cells, spanning items,
//! rows as tall as their tallest cell. So a table box **is** a Taffy grid.
//! Row groups and rows compute [`DisplayValue::Contents`] and generate no box,
//! which puts every cell in the table's own Taffy child list, and
//! `RinchDocument::resolve_tables` does what is specifically a table's:
//!
//! - **Slots.** The HTML "forming a table" algorithm assigns each cell its
//!   row and column, honouring `rowspan`, `colspan`, and a `thead`/`tfoot` in
//!   any source position. A cell is placed on explicit grid lines.
//! - **Columns.** A cell's `width` is a statement about its column, not a
//!   size for the cell, so it is read here and never reaches Taffy. See
//!   *Column widths*.
//! - **Spacing.** `border-spacing` is the grid's gap, and the same amount of
//!   padding on the table, which is where the outer spacing lives. A caption
//!   is outside both (*Captions*).
//! - **Row backgrounds.** A row has no box to paint. css-tables-3 paints a
//!   row's background per cell anyway, which is why the spacing between two
//!   cells of a coloured row shows the table: [`TableCell::under`] carries the
//!   colours to the cell's paint. (An image on a row is not painted.)
//! - **Collapsed borders.** Each shared edge has one winner (CSS 2.1 §17.6.2.1)
//!   and it is drawn by the cell to its left or above it, which writes it into
//!   its `computed_style`: every painter, hit test and Taffy sync reads those.
//!   The base values are kept in [`TableCell::base`] and restored by a
//!   restyle. So a collapsed edge sits whole on one side of the grid line,
//!   where a browser centres it: up to half its width of difference.
//!
//! ## Column widths
//!
//! An automatic-layout table shares its width between its columns as CSS
//! 2.1 §17.5.2.2 and Blink's `DistributeInlineSizeToComputedInlineSizeAuto`
//! do, through the Taffy fork's `proportional_column_sizing` on its grid
//! (items 10 and 12 in `docs/internals/dependencies.md`). Blink sizes the
//! table between four "guesses": every column at its min-content (the *min
//! guess*), then the percentage columns at their percentage, then the
//! declared columns at their width (the *specified guess*), then every
//! column at its max-content (the *max guess*). A width between two guesses
//! is reached by growing the columns that differ between them, each by the
//! same fraction of its own difference; Taffy's Maximise Tracks step does it
//! in those stages, each track in proportion to its room to grow. So a
//! table narrower than its declared columns gives each its min-content plus
//! the same fraction of its declared width minus min-content (#2306; a
//! cell's declared width counts its padding and border), and one narrower
//! than its max-content does the same from min-content to max-content
//! (#2281); both used to share the width in proportion to the declared or
//! max-content widths. Past the max guess the excess goes to the `auto`
//! columns in proportion to their max-content (when they are all empty, in
//! equal shares: an email's filler cell beside its logo), or with none, to
//! the declared ones in proportion to their widths, then to the percentage
//! ones (the fork's stretch step). A percentage resolves against the
//! table's width less every spacing, as in Chrome (#2333: the fork scales a
//! table's percentage tracks, which a grid resolves against its content box,
//! gaps included, by `(width - gaps) / width`), and percentages past 100% are
//! capped in column order, each to what the earlier ones left (#2334,
//! `cap_percent_tracks`; a fixed table's are left as they are).
//!
//! The tracks: an `auto` column is `minmax(min-content, auto)` in a table
//! with a width of its own (its growth limit is its cells' max-content) and
//! `auto` in one without; a declared column is `minmax(min-content, Npx)`;
//! a percentage column `minmax(min-content, P%)` in a table with a width,
//! an `auto` track in one without (#2284). A declared column's limit is
//! its width, floored at its cells' min-content (Taffy floors a growth
//! limit at the base size): a `width=50` cell holding a 100px box asks 100
//! (#2288), and a picture that scales into its cell (min-content 0) only
//! the cell's width. Another cell's max-content does not raise it: Chrome
//! 156 shares a table's excess between declared columns by their widths
//! (`<td width=50>` over a cell of max-content 206, beside `<td width=60>`,
//! comes out 56:66). Nothing measures a table's cells apart from Taffy's
//! own track sizing: the per-cell max-content measure that weighed the
//! columns before #2306 (#2141; with a spanning cell or a caption, a
//! detached layout of the whole table) was deleted in #2327.
//!
//! A `colspan` cell's min-content past its columns' goes to them in
//! proportion to their room to grow up to their max-content, then in
//! proportion to their max-content (#2281; Blink's
//! `DistributeColspanCellToColumnsAuto`), and its max-content past theirs in
//! proportion to their max-content (#2280). A table with a width of its own
//! is never narrower than its columns' minimum (#2266), wherever it is (see
//! *Outer size*). A `table-layout: fixed` table keeps its width, as in
//! Chrome. A table with no width of its own shrinks to fit on these tracks
//! and needs no measure.
//!
//! ## Outer size
//!
//! A table sizes itself, whatever box it is in: an automatic-layout table is
//! never narrower than its columns' minimum (its columns' min-content, its
//! spacing, padding and border) nor shorter than its rows, and as an
//! absolutely positioned box its insets place it without sizing it. Its Taffy
//! style sets `item_is_table` (unless it is fixed, a block standing for an
//! anonymous table, or its width is a sizing keyword), so a block parent
//! hands it no width: with a `width` it takes that, widened to its columns
//! (#2266); with an `auto` one the fork's grid, handed no width, shrinks to
//! fit its room on its tracks (its `auto` width reaches Taffy as `auto`; it
//! was `fit-content` until #2395, which kept a flex or grid parent from
//! stretching it). A flex or grid parent stretches an auto-width table as any
//! item (#2395: Chrome 156 gives a column flex item or grid item the
//! container's width); `start`, `center` or an explicit `width: fit-content`
//! keep it at its content's width. The Taffy fork does the rest, keyed on
//! `resolves_own_width` (an automatic-layout table) and `resolves_own_height`
//! (any table) on each kind of child style (item 26 in
//! `docs/internals/dependencies.md`):
//!
//! - The table's grid widens to its columns' minimum also when it is handed
//!   a width, and grid placement and the absolute-children code keep the
//!   wider size, as they keep the taller one (#2358).
//! - A flex item's columns' minimum is a floor under its main size in a row
//!   that no `width`, `flex-basis`, `min-width` or shrinking lowers, and under
//!   its hypothetical cross size in a column (#2328: Chrome 156 lays a
//!   `width: 100px` table of a 300px column out 300 wide, `min-width: 0`
//!   or not).
//! - A block container's intrinsic width asks the table its width, so a
//!   shrink-to-fit parent (an inline-block, a float, an absolutely
//!   positioned box) is as wide as the table's columns (#2328); a grid
//!   track's contribution measures it already.
//! - An absolutely positioned table's insets neither stretch nor shrink it:
//!   between `top` and `bottom` it is as tall as its rows (or its `height`),
//!   between `left` and `right` it shrinks to fit the room they leave
//!   (#2403), where its content wraps; `auto`
//!   margins share what is left, as for any box. rinch's own out-of-flow
//!   pass, which bakes a size from the insets where the containing block is
//!   not the layout parent or the box is fixed
//!   (`out_of_flow::apply_out_of_flow_size_overrides`), skips a table the
//!   same way.
//!
//! A cell's `max-width` caps what it asks of its column (its min-content,
//! max-content and `width`), and the cell is still laid out at its column's
//! width (#2264): its Taffy `max_size` caps the contributions, and
//! `stretch_past_max_width` lets the grid stretch it past that.
//!
//! ## Row heights
//!
//! A row has no box, so its `height` is a statement about its track: a
//! length one (`0` included) is the track's minimum, `minmax(<height>,
//! auto)`. The Taffy fork's `table_rows` sizes the rows as Blink does
//! (item 15 in `docs/internals/dependencies.md`), not as a grid's tracks:
//! each row is as tall as its tallest cell of span 1 and at least its
//! `height`, and a row with a `height`, or holding a cell with one, is
//! constrained. A rowspan cell taller than its rows grows the rows where
//! another spanning cell starts, else its unconstrained rows that hold
//! something in proportion to their heights, else (all empty) the last, else
//! every row by its height. A taller table gives its extra height to its
//! body sections by their heights, and each section to its rows the same
//! way, empty rows growing when every other is constrained (a section's
//! share is by its rows' heights before any rowspan grew them); a caption
//! takes none (the table is its `height` plus its captions), and a table
//! shorter than its rows grows to them (#2312), also when its parent hands
//! it its height: a flex item, a grid item in a shorter track (which it
//! overflows) and an absolutely positioned table grow too (#2358; the fork's
//! `resolves_own_height` on each kind of child style), and insets do not
//! stretch one (#2403, *Outer size*). A height the parent hands a
//! table (stretched, flexed, or the one an absolutely positioned table
//! measured) is its wrapper's, captions included; its own `height` is its
//! table box's, the captions outside it, and so are its min and max heights
//! and flex basis (#2596; the parent tells the fork which, its
//! `LayoutInput::known_height_is_outer`). A `stretch` height, min or max is
//! the room its wrapper fills, so its captions come out of it (#3857);
//! `TableRows::wrapper_heights` says so where rinch hands Taffy a length for
//! it. A column flex container holds the wrapper by all of them, a length
//! too (#3869). `rebuild_table`
//! hands the fork each row's section (`TableBox::sections`) and which rows
//! are captions. A block standing for an anonymous table keeps its own
//! height. A percentage and a row group's `height` size nothing. A
//! collapsing table has no padding (CSS 2.1 §17.6.2).
//!
//! ## Captions
//!
//! A caption is a row of the grid that spans every column, above the rows or
//! below them. CSS puts it outside the table box (CSS 2.2 §17.4), so outside
//! the table's border and the padding that carries the outer spacing, and
//! with no spacing between it and the rows or another caption (#2350, #2394).
//! The fork leaves the gutters beside a caption row empty, and the caption's
//! Taffy margins take the table's border and padding back
//! (`TableCell::outside`, written by `rebuild_table`): a top caption gets
//! `-(border-top + padding-top)` above and as much below, so it sits at the
//! table's top edge and the border and padding (spacing included) lie between
//! it and the first row; a bottom caption the mirror; and the same across,
//! so it is as wide as the table's border box, and a wider caption widens the
//! table to its own width. The table box is then the grid less its captions'
//! bands, which is where paint draws the table's background, border and
//! shadows (`caption_bands`; they were drawn round the captions too); its
//! outline goes round the captions, as in Chrome. A
//! block standing for an anonymous table keeps its border round its
//! captions. Its own margins are added on top, and every one is
//! written as a length. A caption's containing block is the table wrapper, as
//! wide as the table, so a percentage or `calc()` margin resolves against the
//! table's border-box width, and `auto` side margins beside a `width` share
//! what the table's width leaves (`auto` is zero otherwise). These need the
//! width, so the calc pass resolves them after each compute
//! (`patch_caption_margins`, from `calc_layout.rs`). A percentage side margin
//! in a table as wide as its content is taken as zero, because it would feed
//! its own basis (Chrome resolves it against the final width). A top or bottom
//! one resolves, since it sizes no width.
//!
//! ## Vertical alignment
//!
//! Taffy's block layout has no `align-content`, and a table cell is a block
//! container, so `vertical-align` is applied after the compute: the cell's
//! leftover height becomes extra top padding on the computed style (what
//! positions its text, and the atomic inlines in its lines) and an offset on
//! the children Taffy places. Blink calls the same
//! thing intrinsic padding. It reaches no Taffy style, so it cannot feed back
//! into the row's height.
//!
//! `baseline` (and every value but `top`, `middle` and `bottom`) aligns a
//! row's cells on one baseline (#2359, `align_row_baselines`): each cell's
//! first in-flow line's, or with none the bottom of its content, the lowest
//! of them from the row's top the row's, and each cell's content moved down
//! to it. A block in a row (a `<td style="display: block">`) stands in an
//! anonymous cell whose `vertical-align` is `baseline`, so it takes part,
//! counting its top margin, and is moved itself. A spanning cell aligns in
//! its first row. An empty cell takes no part. The row grows for it (#2598):
//! `apply_table_style` sets the fork's `table_row_baseline` on such a box,
//! and `table_rows` makes the row at least the lowest baseline plus the
//! deepest extent below its own baseline of a cell of span 1 (Blink's
//! `RowBaselineTabulator`), measuring a cell from its content (its `height`
//! is a minimum on the row, not a deeper cell). A cell is still moved no
//! further than its leftover height, which a grown row gives it; where the
//! two measures disagree (a block cell with a `height` and no line, whose
//! baseline the fork takes at the bottom of that height) its content stays
//! in its row.
//!
//! A cell standing in an anonymous inline-table's place
//! (`wrap_cell_in_inline_table`) is no table's cell, and is aligned the
//! same way by its own `vertical-align` (#2514), its shift kept on
//! [`crate::node::Node::anon_cell`].
//!
//! It is applied before the layout's clamp of the scroll offsets, which
//! measures the content where it is painted (#3935). An out-of-flow box in the
//! cell moves with the content only where it keeps its static position, and
//! is no part of the content's height.

//!
//! [`DisplayValue::Contents`]: crate::computed_style::values::DisplayValue::Contents

mod blank_runs;
mod borders;
mod captions;
mod columns;
mod inline_table;
mod rebuild;
mod structure;
mod taffy_style;
mod vertical_align;

pub(crate) use captions::caption_bands;
pub(crate) use inline_table::{
    follows_inline_cell_in, inline_table_cells_under, inline_table_spacing,
    wrap_cell_in_inline_table,
};
pub(crate) use structure::is_sized_table;

use crate::computed_style::values::BorderStyleValue;
use crate::computed_style::values::LengthPercentageValue;
use crate::node::RawNodeId;
use peniko::Color;

/// HTML's limits on the span attributes.
const MAX_COLSPAN: usize = 1000;
const MAX_ROWSPAN: usize = 65534;

/// One side of a box's border, as the cascade computed it.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct BorderSide {
    pub width: LengthPercentageValue,
    pub style: BorderStyleValue,
    pub color: Option<Color>,
}

/// A box's four border sides: top, right, bottom, left.
pub type BorderSides = [BorderSide; 4];

/// A cell's place in its table, on [`crate::node::Node::table_cell`].
#[derive(Debug, Clone, Default, PartialEq)]
pub struct TableCell {
    /// Grid lines, 1-based.
    pub row: i16,
    pub col: i16,
    pub rowspan: u16,
    pub colspan: u16,
    /// Solid backgrounds painted under this cell: its row group's, then its
    /// row's.
    pub under: [Option<Color>; 2],
    /// The borders the cascade gave it, while a collapsing table has
    /// overwritten them.
    pub base: Option<BorderSides>,
    /// Extra top padding `vertical-align` wrote on the computed style.
    pub shift: f32,
    /// The offset `vertical-align` added to the `y` of the children Taffy
    /// places (block boxes, anonymous boxes, floats, out-of-flow boxes), which
    /// they still carry. A read-back resets them, so it is zeroed there; a
    /// restyle replaces the computed style but not the children's boxes, so
    /// there it is kept apart from [`Self::shift`] (#2144).
    pub kids_shift: f32,
    /// The shift the cell was last aligned with, which a read-back and a
    /// restyle leave: what its content moved from, for damage.
    pub(crate) settled: f32,
    /// A caption's: what its Taffy margins (top, right, bottom, left) add to
    /// its own, to take it out of the table's padding and outer spacing
    /// (#2350; see *Captions* in the module docs). Zero for a cell.
    pub outside: [f32; 4],
}

/// What `vertical-align` moved in a cell standing in an anonymous
/// inline-table's place, on [`crate::node::Node::anon_cell`]: the same two
/// halves as [`TableCell::shift`] and [`TableCell::kids_shift`] (#2514), and
/// `TableCell::settled`.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct CellShift {
    pub shift: f32,
    pub kids_shift: f32,
    pub(crate) settled: f32,
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum Track {
    Auto,
    Px(f32),
    Percent(f32),
}

/// What a table's Taffy style carries, on [`crate::node::Node::table_box`].
#[derive(Debug, Clone, Default, PartialEq)]
pub struct TableBox {
    tracks: Vec<Track>,
    /// Whether the table has a width of its own.
    definite: bool,
    /// `table-layout: fixed` in force.
    fixed: bool,
    spacing: (f32, f32),
    /// `border-collapse: collapse`: the table has no padding (CSS 2.1
    /// §17.6.2, Chrome), whatever it declares.
    collapse: bool,
    /// The grid line of the first row, after the top captions.
    first_row: usize,
    /// Each row's declared `height` in px, when it has a length one: the
    /// least its track is (see *Row heights*).
    row_heights: Vec<Option<f32>>,
    /// Each row's section (a run of rows of one row group, or of bare rows)
    /// and whether it is body-like (not a `thead` or `tfoot`), which takes a
    /// taller table's extra height first.
    sections: Vec<(u16, bool)>,
    /// How many captions follow the rows.
    bottom_captions: usize,
    /// The borders the cascade gave it, while it collapses them onto cells.
    base: Option<BorderSides>,
    /// The boxes the last rebuild placed.
    placed: Vec<RawNodeId>,
}

/// One row, and the row group it closes over for `rowspan`.
struct Row {
    /// The row element, when there is one (a run of bare cells has none).
    id: Option<RawNodeId>,
    group: Option<RawNodeId>,
    cells: Vec<RawNodeId>,
}

#[derive(Default)]
struct Structure {
    head: Vec<Row>,
    body: Vec<Row>,
    foot: Vec<Row>,
    top_captions: Vec<RawNodeId>,
    bottom_captions: Vec<RawNodeId>,
    columns: Vec<RawNodeId>,
}

/// A `border-spacing` as Chrome keeps it: a `short` of device pixels,
/// converted by Blink's `RoundForImpreciseConversion` (0.01 added, the
/// fraction cut off, 0 past 32767). So `10.9px` is 10px at 1x and 10.5px at
/// 2x, `9.99px` is 10px at 1x, and `40000px` is no spacing.
pub(crate) fn whole_device_spacing(css_px: f32, scale: f64) -> f32 {
    let scale = if scale > 0.0 { scale } else { 1.0 };
    // Blink holds the length as a double parsed from the text; ours went
    // through an `f32`, which can sit just under it (9.99 is 9.98999977).
    // Two steps of the `f32` lift it back to the text's value and no
    // further, so a value really below `k - 0.01` (9.98999) stays below.
    let lifted = css_px.next_up().next_up();
    let device = f64::from(lifted) * scale + 0.01;
    if device > f64::from(i16::MAX) {
        0.0
    } else {
        (device.trunc() / scale) as f32
    }
}
