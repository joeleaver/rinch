//! Instruction counts for rinch's hot paths, under Callgrind (Gungraun).
//!
//! Each benchmark runs its `setup` (not counted) and then one operation
//! (counted); the scenarios and why each is shaped as it is live in
//! `src/lib.rs`. The operation returns the fixture so that dropping the
//! document happens outside the measured function.
//!
//! ```text
//! cargo install gungraun-runner --version <the gungraun version in Cargo.lock>
//! cargo bench -p rinch-bench
//! ```
//!
//! The `Perf` CI workflow runs this on a PR's merge commit and on that commit's
//! first parent, and compares the `Ir` (instructions executed) of every
//! benchmark;
//! `docs/src/guide/performance.md#ci-regression-job`.

use std::hint::black_box;

use gungraun::prelude::*;
use rinch::app::RinchApp;
use rinch_bench::alloc::BenchAlloc;
use rinch_bench::*;
use rinch_core::dom::NodeHandle;
use rinch_core::reactive::Signal;

/// Bump-allocates inside the measured region so glibc's heap history cannot
/// move the count (`rinch_bench::alloc`).
#[global_allocator]
static ALLOC: BenchAlloc = BenchAlloc;

/// One `#[library_benchmark]` per list operation, all over the same fixture.
macro_rules! list_bench {
    ($name:ident, $setup:ident, $op:ident) => {
        #[library_benchmark]
        #[bench::list_500(setup = $setup)]
        fn $name(f: ListFixture) -> ListFixture {
            black_box(measure(black_box(f), $op))
        }
    };
}

list_bench!(hover, setup_hover, op_hover);
list_bench!(class_toggle, setup_class_toggle, op_class_toggle);
list_bench!(append_row, setup_append_row, op_append_row);
list_bench!(remove_row, setup_remove_row, op_remove_row);
list_bench!(resize_1px, setup_resize, op_resize);
list_bench!(set_text_content, setup_set_text, op_set_text);
list_bench!(
    flex_label_hover,
    setup_flex_label_hover,
    op_flex_label_hover
);
list_bench!(
    animated_list_color,
    setup_animated_list_color,
    op_animated_list_color
);

// Ten frames in the middle of transitions (#3984): of the `color` 500 rows
// inherit, with and without transitions of their own, and of the rows' own
// `opacity`.
#[library_benchmark]
#[bench::parent(setup = setup_transition_parent)]
#[bench::parent_and_rows(setup = setup_transition_parent_and_rows)]
#[bench::parent_and_labels(setup = setup_transition_parent_and_labels)]
#[bench::rows(setup = setup_transition_rows)]
fn transition_frames(f: ListFixture) -> ListFixture {
    black_box(measure(black_box(f), op_transition_frames))
}

#[library_benchmark]
#[bench::list_500_closed(setup = setup_drawer_toggle)]
fn drawer_toggle(f: DrawerFixture) -> DrawerFixture {
    black_box(measure(black_box(f), op_drawer_toggle))
}

// A reflow that shifts every row after a removed one (#2222): the damage of
// 1987 moved rows, the partial repaint and the consume.
#[library_benchmark]
#[bench::rows_2000(setup = setup_row_shift_damage)]
fn row_shift_damage(f: ShiftFixture) -> ShiftFixture {
    black_box(measure(black_box(f), op_row_shift_damage))
}

#[library_benchmark]
#[bench::list_500(setup = setup_inset_move)]
fn inset_move(f: InsetFixture) -> InsetFixture {
    black_box(measure(black_box(f), op_inset_move))
}

// A `<ul>` of `<li><p>` items, whose outside markers the div-row lists
// above do not have (#1356): appending an item places one marker, and a
// relayout that only moves boxes outside the list places none (pinned as
// `list_markers_placed` in `rinch-dom/tests/it/perf_regression_scenarios.rs`).
#[library_benchmark]
#[bench::items_500(setup = setup_marker_list_append)]
fn marker_list_append(f: MarkerListFixture) -> MarkerListFixture {
    black_box(measure(black_box(f), op_marker_list_append))
}

#[library_benchmark]
#[bench::items_500(setup = setup_marker_list_unrelated)]
fn marker_list_unrelated(f: MarkerListFixture) -> MarkerListFixture {
    black_box(measure(black_box(f), op_marker_list_unrelated))
}

// The scenarios that must cost what they cost on a tree with no out-of-flow
// correction at all: a box Taffy already resolves, a box whose containing
// block needs no size check, a scroller that is between no box and its
// containing block. The two that pay for the correction itself — a relayout
// of ancestor-resolved boxes, a scroll that carries boxes it is not the
// containing block of — are pinned as exact counters in
// `rinch-dom/tests/it/perf_regression_scenarios.rs` (`abs_boxes_visited`).
#[library_benchmark]
#[bench::direct_500(setup = setup_badges_direct)]
#[bench::icb_500(setup = setup_badges_icb)]
fn abs_badge_relayout(f: BadgeFixture) -> BadgeFixture {
    black_box(measure(black_box(f), op_badge_relayout))
}

#[library_benchmark]
#[bench::direct_500(setup = setup_badges_direct)]
#[bench::ancestor_500(setup = setup_badges_ancestor)]
fn abs_badge_scroll(f: BadgeFixture) -> BadgeFixture {
    black_box(measure(black_box(f), op_badge_scroll))
}

#[library_benchmark]
#[bench::direct_500(setup = setup_badges_direct)]
#[bench::ancestor_500(setup = setup_badges_ancestor)]
#[bench::icb_500(setup = setup_badges_icb)]
fn abs_badge_extents(f: BadgeFixture) -> BadgeFixture {
    black_box(measure(black_box(f), op_badge_extents))
}

// #2136: one card's text in a 430-card grid, and a change beside the grid.
// The exact counters are pinned in `rinch-dom/tests/it/perf_regression_scenarios.rs`
// (`one_changed_card_in_a_grid_*`, `percentage_pills_in_a_grid_*`).
#[library_benchmark]
#[bench::cards_430(setup = setup_card_grid)]
fn card_grid_count_edit(f: CardGridFixture) -> CardGridFixture {
    black_box(measure(black_box(f), op_card_count_edit))
}

#[library_benchmark]
#[bench::cards_430(setup = setup_card_grid)]
fn card_grid_unrelated_edit(f: CardGridFixture) -> CardGridFixture {
    black_box(measure(black_box(f), op_card_grid_unrelated_edit))
}

// One cell's text in a `width: 380px` table of 200 rows, plain and headed
// by a spanning cell (#2327: the spanning one used to lay the whole table
// out detached on every edit). The exact counters are pinned in
// `rinch-dom/tests/it/perf_regression_scenarios.rs` (`a_cell_edit_in_a_*`).
#[library_benchmark]
#[bench::rows_200(setup = setup_table_cell_edit)]
#[bench::spanning_rows_200(setup = setup_table_cell_edit_spanning)]
fn table_cell_edit(f: TableFixture) -> TableFixture {
    black_box(measure(black_box(f), op_table_cell_edit))
}

#[library_benchmark]
#[bench::text_page_warm(setup = setup_full_paint)]
#[bench::closed_drawer_500(setup = setup_closed_drawer_paint)]
#[bench::text_page_subpixel_warm(setup = setup_full_paint_subpixel)]
#[bench::dashed_borders_500(setup = setup_dashed_borders_paint)]
#[bench::dashed_translucent_500(setup = setup_dashed_translucent_paint)]
#[bench::rounded_one_side_200(setup = setup_rounded_one_side_paint)]
#[bench::rounded_four_colour_200(setup = setup_rounded_four_colour_paint)]
#[bench::tiled_url_background(setup = setup_tiled_background_paint)]
#[bench::tiled_url_background_fraction(setup = setup_tiled_background_fraction_paint)]
#[bench::minified_picture_first(setup = setup_minified_picture_first_paint)]
#[bench::minified_picture_odd_first(setup = setup_minified_picture_odd_first_paint)]
#[bench::minified_picture_cached(setup = setup_minified_picture_cached_paint)]
#[bench::long_paragraph_scrolled(setup = setup_long_paragraph_paint)]
#[bench::hud_numerals_24(setup = setup_hud_paint)]
#[bench::hud_filters(setup = setup_hud_filter_paint)]
#[bench::hud_backdrop(setup = setup_hud_backdrop_paint)]
fn full_paint(f: PaintFixture) -> PaintFixture {
    black_box(measure(black_box(f), op_full_paint))
}

#[library_benchmark]
#[bench::text_page(setup = setup_vello_paint)]
#[bench::split_surface_140_boxes(setup = setup_vello_paint_split)]
#[bench::text_page_unsliced(setup = setup_vello_paint_unsliced)]
#[bench::split_140_unsliced(setup = setup_vello_paint_split_unsliced)]
#[bench::text_page_subpixel(setup = setup_vello_paint_subpixel)]
#[bench::dashed_borders_500(setup = setup_vello_dashed_borders)]
#[bench::rounded_border_140(setup = setup_vello_paint_rounded_border)]
#[bench::soft_shadow_140(setup = setup_vello_paint_soft_shadow)]
#[bench::hard_shadow_140(setup = setup_vello_paint_hard_shadow)]
#[bench::cards_140(setup = setup_vello_paint_cards)]
#[bench::long_paragraph_scrolled(setup = setup_vello_long_paragraph)]
#[bench::hud_numerals_24(setup = setup_vello_hud)]
#[bench::hud_filters(setup = setup_vello_hud_filter_paint)]
#[bench::hud_backdrop(setup = setup_vello_hud_backdrop_paint)]
fn vello_paint(f: VelloPaintFixture) -> VelloPaintFixture {
    black_box(measure(black_box(f), op_vello_paint))
}

// A HUD whose readout ticks under its filter, as the embed overlay paints
// it: a whole-scene Vello paint a frame (#2719).
#[library_benchmark]
#[bench::x1(setup = setup_hud_tick_1x)]
#[bench::x2(setup = setup_hud_tick_2x)]
#[bench::glass_x1(setup = setup_hud_backdrop_tick_1x)]
#[bench::glass_x2(setup = setup_hud_backdrop_tick_2x)]
#[bench::glass_bars_x1(setup = setup_hud_backdrop_bars_tick_1x)]
#[bench::glass_bars_x2(setup = setup_hud_backdrop_bars_tick_2x)]
fn vello_hud_tick(f: HudTickFixture) -> HudTickFixture {
    black_box(measure(black_box(f), op_hud_tick))
}

#[library_benchmark]
#[bench::none(setup = setup_fixed_under_clips_none)]
#[bench::open(setup = setup_fixed_under_clips_open)]
#[bench::open_far(setup = setup_fixed_under_clips_open_far)]
#[bench::closed(setup = setup_fixed_under_clips_closed)]
fn fixed_under_clips(f: PaintFixture) -> PaintFixture {
    black_box(measure(black_box(f), op_full_paint))
}

#[library_benchmark]
#[bench::fields_40(setup = setup_shadow_paint)]
fn shadow_paint(f: PaintFixture) -> PaintFixture {
    black_box(measure(black_box(f), op_shadow_paint))
}

#[library_benchmark]
#[bench::paragraphs_40(setup = setup_text_shadow_paint)]
#[bench::paragraphs_40_cold(setup = setup_text_shadow_paint_cold)]
#[bench::spans_30x12(setup = setup_text_shadow_spans)]
#[bench::coloured_30x12(setup = setup_text_shadow_coloured)]
#[bench::count_30(setup = setup_text_shadow_count)]
#[bench::distinct_lists_200(setup = setup_text_shadow_distinct)]
fn text_shadow_paint(f: PaintFixture) -> PaintFixture {
    black_box(measure(black_box(f), op_text_shadow_paint))
}

#[library_benchmark]
#[bench::warm_x50(setup = setup_pointer_move_warm)]
fn pointer_move_warm(app: RinchApp) -> RinchApp {
    black_box(measure(black_box(app), op_pointer_move_warm))
}

#[library_benchmark]
#[bench::cold(setup = setup_pointer_move_cold)]
fn pointer_move_cold(app: RinchApp) -> RinchApp {
    black_box(measure(black_box(app), op_pointer_move_cold))
}

#[library_benchmark]
#[bench::bare_x50(setup = setup_pointer_move_inline_bare)]
#[bench::padded_x50(setup = setup_pointer_move_inline_padded)]
fn pointer_move_inline(app: RinchApp) -> RinchApp {
    black_box(measure(black_box(app), op_pointer_move_inline))
}

#[library_benchmark]
#[bench::partial_repaint(setup = setup_hover_frame)]
fn hover_frame(app: RinchApp) -> RinchApp {
    black_box(measure(black_box(app), op_hover_frame))
}

#[library_benchmark]
#[bench::paragraphs_200(setup = setup_relayout_beside_text)]
fn relayout_beside_text(f: ShellFixture<NodeHandle>) -> ShellFixture<NodeHandle> {
    black_box(measure(black_box(f), op_relayout_beside_text))
}

#[library_benchmark]
#[bench::reverse_200(setup = setup_keyed_reorder)]
fn keyed_for(f: ShellFixture<Signal<Vec<u32>>>) -> ShellFixture<Signal<Vec<u32>>> {
    black_box(measure(black_box(f), op_keyed_reorder))
}

#[library_benchmark]
#[bench::selection_40(setup = setup_memo_selection)]
fn memo_flush(f: ShellFixture<Signal<usize>>) -> ShellFixture<Signal<usize>> {
    black_box(measure(black_box(f), op_memo_selection))
}

// The first layout of twenty mail stacks naming missing families (#2336).
#[library_benchmark]
#[bench::mail_stacks_20(setup = setup_font_stack_resolve)]
fn font_stack_resolve(cx: parley::FontContext) -> parley::FontContext {
    black_box(measure(black_box(cx), op_font_stack_resolve))
}

// Every paragraph of a page set in a face with an `opsz` axis re-shaped, at
// 24 sizes (#3450); `none` is the same page at the face's default location.
#[library_benchmark]
#[bench::auto(setup = setup_text_opsz_auto)]
#[bench::none(setup = setup_text_opsz_none)]
fn text_opsz(f: OpszFixture) -> OpszFixture {
    black_box(measure(black_box(f), op_text_opsz))
}

// Two hundred paragraphs under `font-size-adjust: ch-width` in an `opsz`
// face, sized in `ch`, restyled and re-shaped (#3781).
#[library_benchmark]
#[bench::restyle(setup = setup_size_adjust_restyle)]
fn size_adjust_restyle(f: SizeAdjustFixture) -> SizeAdjustFixture {
    black_box(measure(black_box(f), op_size_adjust_restyle))
}

#[library_benchmark]
#[bench::text(setup = setup_size_adjust_text)]
fn size_adjust_text(f: SizeAdjustFixture) -> SizeAdjustFixture {
    black_box(measure(black_box(f), op_size_adjust_text))
}

library_benchmark_group!(
    name = dom,
    benchmarks = [
        hover,
        class_toggle,
        append_row,
        remove_row,
        resize_1px,
        set_text_content,
        flex_label_hover,
        animated_list_color,
        transition_frames,
        drawer_toggle,
        abs_badge_extents,
        inset_move,
        row_shift_damage,
        marker_list_append,
        marker_list_unrelated,
        abs_badge_relayout,
        abs_badge_scroll,
        card_grid_count_edit,
        card_grid_unrelated_edit,
        table_cell_edit,
        full_paint,
        vello_hud_tick,
        vello_paint,
        shadow_paint,
        fixed_under_clips,
        text_shadow_paint,
        font_stack_resolve,
        text_opsz,
        size_adjust_restyle,
        size_adjust_text
    ]
);

#[library_benchmark]
#[bench::paragraphs_2000(setup = setup_collab_keystroke)]
fn collab_keystroke(f: CollabFixture) -> CollabFixture {
    black_box(measure(black_box(f), op_collab_keystroke))
}

// The same keystroke in a table of 100 rows and of 1000: equal counts mean a
// keystroke's cost does not grow with the table (#1241).
#[library_benchmark]
#[bench::rows_100(args = (100), setup = setup_collab_table_keystroke)]
#[bench::rows_1000(args = (1000), setup = setup_collab_table_keystroke)]
fn collab_table_keystroke(f: CollabFixture) -> CollabFixture {
    black_box(measure(black_box(f), op_collab_keystroke))
}

// Typing over a two-character selection inside one cell of a table of 100
// rows and of 1000, and at a caret there: the check for a table the edit left
// ragged (#1847) reads the range's start, resolved once with the inherited
// marks, and nothing of the table (its first round walked it: 1.0 ms at 1,024
// rows).
#[library_benchmark]
#[bench::rows_100(args = ((100, 2)), setup = setup_range_type_in_table)]
#[bench::rows_1000(args = ((1000, 2)), setup = setup_range_type_in_table)]
#[bench::caret_rows_100(args = ((100, 0)), setup = setup_range_type_in_table)]
#[bench::caret_rows_1000(args = ((1000, 0)), setup = setup_range_type_in_table)]
fn range_type_in_table(f: EditorFixture) -> EditorFixture {
    black_box(measure(black_box(f), op_range_type_in_table))
}

// Undoing a keystroke in a cell of a table of 100 and of 1000 rows, alone and
// after a peer's keystroke in another cell: the check for a table the undo
// left ragged (#1937) reads no table.
#[library_benchmark]
#[bench::rows_100(args = ((100, false)), setup = setup_undo_in_table)]
#[bench::rows_1000(args = ((1000, false)), setup = setup_undo_in_table)]
#[bench::after_peer_rows_100(args = ((100, true)), setup = setup_undo_in_table)]
#[bench::after_peer_rows_1000(args = ((1000, true)), setup = setup_undo_in_table)]
fn undo_in_table(f: EditorFixture) -> EditorFixture {
    black_box(measure(black_box(f), op_undo))
}

// Typing over a range from one paragraph of a cell into the next, in a table
// of 100 and of 1000 rows: the range is inside one cell, so the check for a
// table the edit left ragged (#1847) reads no table.
#[library_benchmark]
#[bench::rows_100(args = ((100, 0)), setup = setup_cells_in_table)]
#[bench::rows_1000(args = ((1000, 0)), setup = setup_cells_in_table)]
fn range_across_paragraphs_in_cell(f: EditorFixture) -> EditorFixture {
    black_box(measure(black_box(f), op_range_type_in_table))
}

// Whether bold is active over a two-cell selection, in a table of 100 and of
// 1000 rows: equal counts mean asking costs in the selected cells, not the
// table (`tables::selected_cells`: the table's map is kept per table node, and
// in the same document the cells are found without a resolve). The fixture's
// setup asks once, as the toolbar's first mark does.
#[library_benchmark]
#[bench::rows_100(args = ((100, 1)), setup = setup_cells_in_table)]
#[bench::rows_1000(args = ((1000, 1)), setup = setup_cells_in_table)]
fn cell_selection_mark_active(f: EditorFixture) -> EditorFixture {
    black_box(measure(black_box(f), op_bold_active))
}

// `toggleBold` over a two-cell selection, in a table of 100 and of 1000 rows.
#[library_benchmark]
#[bench::rows_100(args = ((100, 1)), setup = setup_cells_in_table)]
#[bench::rows_1000(args = ((1000, 1)), setup = setup_cells_in_table)]
fn cell_selection_toggle_bold(f: EditorFixture) -> EditorFixture {
    black_box(measure(black_box(f), op_toggle_bold))
}

// A peer's keystroke in one cell, integrated, at 100 and 1000 rows (#1241).
#[library_benchmark]
#[bench::rows_100(args = (100), setup = setup_collab_table_integrate)]
#[bench::rows_1000(args = (1000), setup = setup_collab_table_integrate)]
fn collab_table_integrate(f: CollabIntegrateFixture) -> CollabIntegrateFixture {
    black_box(measure(black_box(f), op_collab_integrate))
}

// A local keystroke in a table cell right after integrating a peer's (#1241).
#[library_benchmark]
#[bench::rows_100(args = (100), setup = setup_collab_table_keystroke_after_remote)]
#[bench::rows_1000(args = (1000), setup = setup_collab_table_keystroke_after_remote)]
fn collab_table_keystroke_after_remote(f: CollabFixture) -> CollabFixture {
    black_box(measure(black_box(f), op_collab_keystroke))
}

// One transaction recorded place by place (`record_local_mapped`, #1885): two
// places of one paragraph of 2,000 (an undo of non-adjacent typing), and a
// replace-all at two places of every paragraph of 250 and of 1,000 (#2526).
// The replace-all's count per paragraph should not grow with the document; it
// grew about fourfold from 250 to 1,000 when each block searched the document
// and mapped its places through every step.
#[library_benchmark]
#[bench::two_places_paragraphs_2000(args = ((2000, 1)), setup = setup_collab_mapped)]
#[bench::replace_all_250(args = ((250, 250)), setup = setup_collab_mapped)]
#[bench::replace_all_1000(args = ((1000, 1000)), setup = setup_collab_mapped)]
fn collab_mapped(f: CollabMappedFixture) -> CollabMappedFixture {
    black_box(measure(black_box(f), op_collab_mapped))
}

// A popup's document opened beside a bar's, up to its first painted frame
// (#2552): the part of a menu's opening that is rinch's own work.
#[library_benchmark]
#[bench::menu_10(setup = setup_popup_open)]
fn popup_open(f: PopupFixture) -> PopupFixture {
    black_box(measure(black_box(f), op_popup_open))
}

#[library_benchmark]
#[bench::rows_1000(setup = setup_branch_hide)]
fn branch_hide(f: ShellFixture<Signal<bool>>) -> ShellFixture<Signal<bool>> {
    black_box(measure(black_box(f), op_branch_hide))
}

library_benchmark_group!(
    name = shell,
    benchmarks = [
        pointer_move_warm,
        pointer_move_cold,
        pointer_move_inline,
        hover_frame,
        relayout_beside_text,
        keyed_for,
        memo_flush,
        branch_hide,
        popup_open
    ]
);

library_benchmark_group!(
    name = editor,
    benchmarks = [
        collab_keystroke,
        collab_table_keystroke,
        range_type_in_table,
        undo_in_table,
        range_across_paragraphs_in_cell,
        cell_selection_mark_active,
        cell_selection_toggle_bold,
        collab_table_integrate,
        collab_table_keystroke_after_remote,
        collab_mapped
    ]
);

main!(library_benchmark_groups = dom, shell, editor);
