# Dependencies: Taffy, Parley, skrifa, Stylo, webrtc-rs, yrs, AccessKit (pins and their traps)

Read this page when your task touches: a Taffy, Parley, skrifa, Stylo, wgpu, Vello, yrs or AccessKit bump, text shaping/line breaking, white space, tabs, NBSP, justify.

Moved verbatim from `CLAUDE.md` on 2026-10-22 (the index there points here). New mechanism notes for this area go on this page, not in `CLAUDE.md`. A code comment that cites a `CLAUDE.md` section by name means a section now on one of these pages: `grep -rn '<name>' docs/internals/`.

## The pins at a glance

Moved from `CLAUDE.md` on 2026-12-17, when that file was cut to the 8 KB limit (`~/.claude/rules/context-files.md`); a code comment or test that cites one of these CLAUDE.md section names means the section here.

Load-bearing dependency facts (detail and history in `docs/internals/dependencies.md`):
- **Taffy 0.14 from `joeleaver/taffy-fork` at a pinned rev** (#2080: a leaf's measure gets the float context, `compute_layout_with_block_measure`; a dependency, not a patch), declared in one place, `crates/rinch-dom/Cargo.toml`; its `[dependencies]` and `[dev-dependencies]` lines must agree, features included (four default features stay off, `float_layout` is on), except the dev-dependency's `taffy_tree`, for the test oracle only: rinch-dom keeps no `TaffyTree`. See `docs/internals/dependencies.md` "Taffy Fork".
- **parley 0.12.0 from `joeleaver/parley-fork` at a pinned rev** (a dependency, not a patch; `rinch`'s `parlance` pins the same rev; see `docs/internals/dependencies.md` "Parley Fork") with `features = ["complex-scripts", "bytemuck"]`; `complex-scripts` must stay on (without it Thai/Lao/Khmer/Burmese text has no line breaks). `parley::Glyph::y` is Y-down.
- **skrifa 0.44**, the version parley uses; move it with any parley bump.
- **wgpu 30** (crates.io) and **Vello 0.11 from `joeleaver/vello-fork` at a pinned rev** (#1955, image-atlas fixes; a dependency, not a patch). Apps use `rinch::wgpu` and `rinch::vello`. See `docs/internals/app-and-windows.md` "Vello Fork".
- **Stylo 0.22.0 (with `selectors` 0.41.0 and `servo_arc` 0.5.0) from `joeleaver/stylo-fork` at a pinned rev**, every Stylo-family crate from that one checkout (root `Cargo.toml`; `[patch.crates-io]` names only `selectors`, for css-inline). See `docs/internals/dependencies.md` "Stylo Fork".
- **winit 0.31.0-beta.4 from `joeleaver/winit-fork` at a pinned rev** (#1962, the layer-shell role; a dependency, not a `[patch]`). See `docs/internals/app-and-windows.md` "winit Fork".
- **yrs 0.28.2 from `joeleaver/yrs-fork` at a pinned rev** (#3485: deleting and garbage-collecting nested shared types iterate, so a peer's deep nesting cannot overflow the stack; a dependency, not a patch), one `[workspace.dependencies]` line. See `docs/internals/dependencies.md` "yrs Fork".
- **tiny-skia 0.12.0 from `joeleaver/tiny-skia-fork` at a pinned rev** in `rinch-dom` (#3314, masks with an origin, so clip masks are clip-sized; a dependency, not a patch). resvg and sctk-adwaita keep crates.io's copy; no type crosses between the two. See `docs/internals/dependencies.md` "tiny-skia Fork".
- **webrtc-rs 0.21.1 (`webrtc` and `rtc`) from `joeleaver/webrtc-fork` at a pinned rev**, whose `rtc` submodule is `joeleaver/rtc-fork` (#3267, a stopped transceiver on port 0; a dependency, not a patch). Both lines name the same repository and rev, so there is one `rtc`. See `docs/internals/dependencies.md` "webrtc-rs Forks".

- **`ureq` 3.2 to 3.6 and `tungstenite` 0.24 on `rustls` 0.23 with `ring` as the one crypto provider** (#3940). No crate may turn on `rustls`' `aws-lc-rs`, which `ureq`'s default features do from 3.6 on. See "TLS and its crypto provider".

## Project Overview

Rinch is a lightweight cross-platform GUI library for Rust, built on rinch-dom, Taffy, Parley, and dual rendering backends (Vello for GPU, tiny-skia for software). The goal is to provide a reactive GUI framework using HTML/CSS for layout.

**Key dependencies:**
- **rinch-dom** - HTML/CSS DOM implementation (Taffy for layout, Parley for text, Painter trait for rendering). Taffy is pinned at **0.14** in one place, `crates/rinch-dom/Cargo.toml`, and comes from rinch's fork (see **Taffy Fork** below) (its `[dependencies]` and `[dev-dependencies]` lines must agree, **features included**, except that the dev-dependency adds `taffy_tree`, which gates only the `TaffyTree` type the layout tree's test oracle lays trees out with since stage 4 of `docs/design/taffy-own-storage.md` removed it from rinch-dom: rinch builds Taffy without the four default features it never reads — `content_size`, `calc`, `flexbox_balance`, `detailed_layout_info`; `float_layout` was the fifth until floats came in — which cost about 4% of a structural edit's instructions whether read or not (#1260), and a dev-dependency left on the defaults would unify them back into every test build; the vendored `crates/stylo-taffy` that used to pin it too was unused and was deleted with the 0.14 bump, #1236). 0.9 could not resolve a percentage `min-height`/`max-height` against a block containing block (its block algorithm hard-coded that basis as indefinite), so `min-height: 100%` silently collapsed to the content height. 0.12 numbered grid lines as `i16` and **panicked** on a grid past 32,767 lines (40,000 auto-placed rows, stacked `span`s, #1210) and on `repeat(auto-fill, 0px)` or `minmax(0px, 1fr)` at any width (#1231); 0.14 clamps each grid axis at **10,000 tracks** instead (css-grid-1 §7.2.4), which is not Chrome's geometry: every item past the 10,000th track lands in the last one and they overlap, so a grid of 10,001–32,767 lines that 0.12 laid out correctly now overlaps too (`crates/rinch-dom/tests/it/grid_line_overflow_tests.rs`). Both measure closures (`layout_engine/taffy_compute.rs`, `ifc/atomic_root.rs`) return a `LayoutOutput` through `taffy::compute_leaf_layout` with the same `0.0` calc resolver 0.12 used, and set its first baseline (`ifc::with_first_baseline`, #1013): an IFC root's or text leaf's first Parley line's baseline plus the box's top padding and border, since Taffy measures from the border-box top. `ifc_measure_cache` keeps the baseline beside each size (`IfcMeasure`), and Taffy's block algorithm hands a block item its first in-flow child's, so flex/grid `align-items: baseline` lines items up by their first lines (`tests/it/block_flex_and_grid/flex_baseline_tests.rs`). It used to synthesize every item's from its bottom border edge. A **form control** still reports none and is aligned by its bottom edge (an `<input>` beside a 32px line sits 6px higher than Chrome's, #1273), and so is an image, which is right. An item whose first line holds an atomic inline (an `inline-block`, a `Button`) is aligned by that box's baseline since parley 0.12 (#663): beside a 32px line Chrome 156 puts the `A` at 0 and the item at 1, as rinch does (it put the `A` at 18 before, 9 before #1013), pinned by `an_items_first_line_holding_an_inline_block_is_aligned_by_its_baseline_issue_663`. `size`/`flex_basis` carry the intrinsic keywords, which rinch hands over since #691, and `min_size`/`max_size` (`LengthPercentageAuto` in 0.14) are `Dimension`s in the fork and carry them since #1275 (item 43 below; see **Common Issues**). The bump itself moved layout in a few shapes, every one to Chrome 153's answer (`crates/rinch-dom/tests/it/block_flex_and_grid/taffy_014_layout_changes_tests.rs`): flex auto margins absorb free space **before** `justify-content` (0.12 justified first and pushed an auto-margin item off the end), a `min-height` parent keeps its last child's bottom margin inside it, and an empty scroll container's margins collapse through it — so a horizontal `Tabs` nested in a vertical `Tabs` now gets an inner panel 44px wide where 0.12 gave 85 (Chrome: 42.9). An editor table of more than 10,000 rows (which #1209 places by auto-placement past 9,999 tracks) now overlaps its rows from the 10,000th on, on desktop.
- **parley** - Text shaping and line breaking, at **`0.12.0` from rinch's fork** (see **Parley Fork** below; from 0.11.1 by
  the parley 0.12 upgrade, Refs #624; Joe's decision of 2026-10-29). It was a git `rev` on an
  unmerged 22-commit "Floats WIP" branch off `v0.7.0` until #659; upstream landed that work in
  0.9.0, so nothing was lost by moving to the release line. The workspace line is
  `features = ["complex-scripts", "bytemuck"]` (`bytemuck` casts `Run::normalized_coords`, a
  `&[NormalizedCoord]` since 0.12, to the painters' `&[i16]` for free). Two things about the
  dependency line are load-bearing and neither is enforced by the compiler:
  - **`features = ["complex-scripts"]` is on, and must stay on.** It is not in parley's `default`.
    Without it icu4x has no Thai/Lao/Khmer/Burmese segmentation dictionary and a Thai paragraph
    finds **no** line-break opportunity at all — measured, 4 lines become 1 and the text runs off
    the container — plus an `ICU4X data error: No segmentation model for language: th` on stderr
    **twice per layout**. CJK is *not* affected (its breaking comes from Unicode line-break
    classes), so a CJK fixture cannot stand in for a Thai one.
    `crates/rinch-dom/tests/it/complex_scripts_tests.rs` is the pin.
    It is not free: the dictionaries cost about **+3.80 MB of stripped release binary**
    (measured on this host by #659's review, on a one-crate probe differing only in the parley
    dependency line — no `icu_*` crate is *added*, they were already in stylo's graph). It stays
    on by default because CJK and Thai line breaking should be correct out of the box; **#660**
    is where exposing it as a rinch cargo feature for size-sensitive embed/wasm builds is being
    considered.
  - **`parley::Glyph::y` is Y-down** since parley #528 (0.8.0). The struct did not change, only the
    sign of what parley puts in it, so a consumer that subtracts it still compiles and still looks
    right in English: `y` is 0 for ordinary Latin shaping and non-zero only for mark positioning.
    `crates/rinch-dom/src/paint/text/draw.rs` (the main pass) and `paint/text_shadow/mod.rs` (the shadow pass) **add** it alike;
    `crates/rinch-dom/tests/it/text_and_fonts/glyph_y_ydown_tests.rs` is the pin, one fixture per site.
  - **Break opportunities between printable ASCII characters are Chrome's, not UAX #14's**
    (#2369, #1910). parley's segmenter (ICU4X) follows UAX #14, which breaks after `/` (SY),
    `!` (EX), `|` (BA) and `}` (CL) before a letter: no rule keeps those pairs together, so
    LB31 breaks, and `https://example.com/a/long/url` broke as `https://` / `example.com/` /
    `a/long/url` in a 120px box — in mail, a URL in a signature or footer wrapped at every
    slash. Chrome keeps it whole (one 234px line, overflowing): Blink's `NextBreakablePosition`
    reads its own ASCII pair table (`kAsciiLineBreakTable`, from
    `character_property_data_generator.cc`) instead of ICU for every pair of printable ASCII
    characters, and decides a hyphen before a digit itself (a break only after a letter or
    digit: `cccc-|1234`, but `x -5` and `(-5)` keep the minus sign, where LB25 has no break at
    all). So the URL breaks only after `?` and `-` (`…/search?` / `q=rinch&lang=en_US`). rinch
    hands parley that table as its line-break override (`ifc::CHROME_LINE_BREAKS`, with the
    opportunity after a space run that was already there; `ifc::chrome_break`), built with
    parley's public `AsciiLineBreakTableBuilder` (`ifc::CHROME_ASCII_PAIRS`, the same table as
    parley's private one behind `CHROMIUM_LINE_BREAK_OVERRIDE`), and the seams pass's
    `ifc::TextBreaks` asks the same function, so both agree. Pairs with a space, a tab or a
    non-ASCII character are still UAX #14's, so CJK and Thai break as before.
    `crates/rinch-dom/tests/it/line_breaking/url_line_break_2369_tests.rs` pins all 8,836 printable pairs
    against Chrome 156, between letters and between digits
    (`tests/url_line_break_2369/chrome156_ascii_pairs.tsv`), and URLs beside CJK, Thai, a float
    and in table cells (a cell's min-content width is now the whole URL's, so a 150px table
    holding one is 234px wide, as in Chrome). `->`, which the bundled Inter shapes as one
    arrow ligature, breaks inside the ligature as in Chrome since #2381 (Parley Fork item 16).
    A `<wbr>` is laid out as a ZERO WIDTH SPACE (`ifc::WBR_TEXT`, #2386): before
    this, it made no opportunity of its own (`aaaa<wbr>bbbb` was one line), which a URL hid
    while UAX #14 broke after every `/` anyway; with `/` glued, a mail template's
    `https://example.com/<wbr>a/<wbr>long` needs it. The ZWSP is not content to white-space
    collapsing (`a <wbr> b` is `a b`) and owns no DOM text: its three flat bytes lie between
    the text ranges around it. It is an opportunity whatever the `white-space` (#2261): the
    ZWSP is pushed in a span of its own with `TextWrapMode::Wrap` (`IfcText::push_wbr`), since
    parley decides an opportunity after a character by that character's wrap mode (its line
    breaker and its min-content pass both lag the mode by one atom), and an IFC holding a
    `<wbr>` is broken at its width even when none of its text wraps (`IfcText::has_wbr`).
    Chrome 156: `aaaa<wbr>bbbb cc` in a `nowrap` or `pre` box 1px wide is `aaaa` / `bbbb cc`,
    and its `min-content` is `bbbb cc`'s width (`tests/it/line_breaking/url_line_break_2369_tests.rs`). A
    `<wbr>` that starts a line, where what follows does not fit, gives an empty line, as in
    Chrome 158: `<wbr>aaaa` in a 1px box is an empty line, then `aaaa`, under every
    `white-space`; two `<wbr>`s in a row give one between `aaaa` and `bbbb` under `nowrap` and
    `pre`, not under `normal`. Where `aaaa` alone does not wrap, the `<wbr>`s' own
    `white-space` decides: a `<wbr>` that does not wrap starts the line after `aaaa` (#2944:
    Parley Fork item 21, each `<wbr>` pushed with its own mode as `StyleProperty::Wbr`, and
    `ifc::chrome_break` has an opportunity between two ZWSPs, where UAX #14's LB7 has none;
    `tests/it/line_breaking/wbr_empty_line_2944_tests.rs`, `tests/it/line_breaking/wbr_white_space_2944_differential.rs`). The builders that set the override are the IFC, a flex or grid item's text leaf,
    the paint fallback and `ComputedStyle::build_parley_layout`, so a `<textarea>`'s and an
    `<input>`'s text (`form_control::field_text_layout`, through it since #320) breaks as
    ordinary text does (#2387: a URL in a textarea broke after every `/`;
    `tests/it/forms_and_tables/textarea_line_break_2387_tests.rs`).
  - **`word-break` and `line-break`** (#2388) are read from Stylo
    (`ComputedStyle::word_break`, `line_break`) and handed to parley by every builder above: the
    IFC's root style and each span (`inline_style_props`; a `display: contents` element pushes a
    span when they differ from its parent's), a text leaf (`TextMeasure`), the paint fallback and
    `build_parley_layout`. `line-break: auto` is parley's `Strict`, what rinch laid every text out
    with before. The override steps aside where Blink does not read its pair table
    (`ifc::chrome_override`): under `line-break: anywhere` not at all, and under `word-break:
    break-all` only to add an opportunity (Blink's `ShouldBreakFast` returns early only on the
    table's "break", so its "no break" leaves the break-all rule to decide); `keep-all` reads it as
    `normal` does. For that the override is told the pair's configuration (Parley Fork item 9).
    Not done: the seams pass's own breaks (`ifc::TextBreaks`, which a paragraph with seams, edge
    boxes or floats re-breaks lines by) are still `normal`'s, so a line it re-breaks inside
    `break-all` or `anywhere` text keeps the pair table's answer.
    `tests/it/line_breaking/word_break_line_break_2388_tests.rs` (Chrome 156).
    **`overflow-wrap` is per span too** (#2625): `inline_style_props` pushes it beside
    `word-break`, where the IFC pushed only the root's, so `<span style="overflow-wrap:
    break-word">` broke nothing. A span's `anywhere` counts in a float's min-content width (parley's
    content widths read each cluster's style). Known difference: Chrome also breaks a word at the
    end of its `break-word` part, before plain text after it (`<span bw>Supercali</span>fragilistic`
    in 100px is `Supercali` / `fragilistic`); parley offers an emergency break only before a
    character whose own style allows one.
    **`word-break: break-word`** (#2628), the legacy value Chrome reads as `overflow-wrap:
    anywhere` with `word-break: normal`, is Gecko-only in Stylo's servo build, so it was dropped
    at parse. `webkit_box::rewrite` mirrors every `word-break` declaration into
    `--rinch-word-break` (Stylo is given `normal` for `break-word`), and `from_stylo` makes the
    element's `overflow-wrap` `anywhere` where that says `break-word`, over its own
    `overflow-wrap`; a descendant's own `word-break` replaces it. A float holding a long word in
    100px is 100 x 40, as in Chrome 157.
    **`text-indent`** (#2628) is parley's (`Layout::set_text_indent`, with `each-line` and
    `hanging` as `IndentOptions`): parley takes a line's indent off the room it breaks it in,
    offsets it in alignment (from the right in a right-to-left block) and counts a positive indent
    in the layout's width. Set on the IFC's layout (`ifc::text_indent_of`), a flex or grid
    container's own text (`shape_text_leaf`: an anonymous item's first line is indented) and the
    paint fallback. Stylo's servo build parses the length alone and drops a declaration with
    `hanging` or `each-line`, so `webkit_box::rewrite` hands it the length and mirrors the keywords
    into `--rinch-text-indent`. A percentage is of the root's content width (the paint layout's
    `align_width`, a measure's known width or room); in a measure sizing its box to fit (a float,
    an inline-block, an absolutely positioned box) it is cyclic and counts 0
    (`AtomicContributions::percent_cyclic`), and the lines that box reports are broken again at the
    width it took, the percentage resolved against it (Chrome 157: a `13%` float holding `alpha
    beta` is 79.03 x 40); that measure is cached apart (`fitted`). A negative indent is taken off
    the max-content width (`node::indented_width`; parley counts it as 0). An anonymous block box
    holds its container's first formatted line only when no in-flow box is before it
    (`ifc::holds_first_formatted_line`; text after a block child, even an empty one, is not
    indented), and that is in the IFC signature, which a sibling leaving the flow changes. The hang
    pass judges every line against its room less its indent (`BreakLines::line_indent`, Parley Fork
    item 13): the seams' CSS line, the overflow checks, a float placed beside the line's content,
    the NBSP and `break-spaces` re-breaks (which hand parley the room plus the indent). Not done: a
    form control's own text (the UA sheet resets it), and a known difference: Chrome's min-content
    width leaves out a `hanging` indent on a line after a soft wrap (`alpha beta` under `17px
    hanging` at min-content is 41.11 there, 50.42 here). `::first-line` takes no `text-indent`
    (rinch has no `::first-line` at all). `tests/it/text_indent_overflow_wrap_2628_2625_tests.rs`
    (Chrome 157).
    A box with no room breaks at every opportunity (#2382): an IFC root's paint layout is
    broken at its content width even when that is 0 (`width: 0`, `max-width: 0`, a zero-width
    float or inline-block, a flex item shrunk to 0, a `0px` grid track; padding wider than the
    box clamps it to 0), as in Chrome 156, the same lines as `width: 1px`. Before, a content
    width that was not positive was handed to parley as no limit: the measure sized the box for
    five lines and the glyphs were one max-content line. With `overflow-wrap: anywhere` or
    `break-word` that is one grapheme a line. A box floored by an automatic minimum (a flex
    item's `min-width: auto`, a table cell) is its min-content width, as before.
    That min-content width counts `anywhere` and `break-all` breaks but not `break-word`'s
    (#2363, CSS Text 3 §5.2): a measure whose lines took an emergency break is floored at
    parley's `calculate_content_widths().min` (`node::unbroken_min_content`), so a float,
    inline-block, flex or grid item or table cell holding a `break-word` word wider than its
    room is the word's width on one line, as in Chrome 157; a box of given width still breaks
    the word. `tests/it/line_breaking/break_word_min_content_2363_tests.rs`.
    `crates/rinch-dom/tests/it/line_breaking/zero_width_line_break_2382_tests.rs`.

  What 0.12 changed, and what rinch does about it:
  - **Line boxes are CSS line boxes** (linebender/parley#697, #863, #864). A line holds the root
    style's box — the **strut**, the block's own font and `line-height` — and every span's box
    with its own line height, and an inline box sits by its baseline (`InlineBox::baseline`,
    `None` = its bottom edge) and `vertical_align`. So #577 (a span's larger line height or font
    raises the line it shares) and #624 (a line holding only an atomic inline keeps the block's
    line height) are parley's now: `tests/it/line_box_metrics_tests.rs`, ignored until 0.12, is live.
    With the strut, a box lined up by its bottom grows its line by the strut's descent, so rinch
    hands parley each atomic inline's **baseline** (#663): `ifc::atomic_inline_baseline`, read
    when its detached compute is read back (`Node::atomic_baseline`) by walking the box's Taffy
    subtree to its last (an `inline-flex`/`inline-grid`: first) line, whose baseline the compute's
    IFC and text-leaf measures record by content size (`AtomicInlineCaches::atomic_line_baselines`); none
    for a replaced element, a box with no line or `overflow` other than `visible`/`clip`. As
    Chrome 157 does, the last-line walk passes over an IFC with no content (the white space after
    a last block child, `EMPTY_IFC_BOX`: no line box, CSS 2.1 §9.4.2) and over a block
    container's table children at any depth through blocks (not a flex or grid item), so
    `<p>` then `<table>` lines the box up by the `<p>`'s line and a table alone by the box's
    bottom (#2475, `tests/it/inline_formatting/inline_block_baseline_2475_tests.rs`). A flex container's first line
    is its first in-flow item's, and an item with none (empty, or only collapsible white space,
    which `first_line_baseline` skips as the last-line walk does) gives the item's border-box
    bottom (css-flexbox-1 §8.5): the walk does not go on to the next item (#2580,
    only when no item is baseline-aligned, none has a non-zero `order` and the direction is not
    reversed, where the first item in DOM order is the one Chrome picks; otherwise it still takes
    the first item with a line, which matches Chrome 157 in the shapes pinned there,
    `tests/it/inline_formatting/inline_flex_first_baseline_2580_tests.rs`); an
    `<input>` by its centred text (`form_control::input_baseline`, from the primary font's
    ascent and descent in `CharMetrics`). The baseline is in the IFC content signature, a box that
    became an atomic inline by a restyle is measured before the IFC around it
    (`Node::atomic_baseline_known`), and an atomic inline's `vertical-align` is parley's
    (`ifc::atomic_vertical_align`; a text span's is parley's too since #1357, as a length,
`ifc::span_vertical_align`).
    `tests/it/inline_formatting/atomic_inline_baseline_663_tests.rs` pins Chrome 156. Not done: a zero-height atomic
    inline alone on a line still makes a 0px line (Chrome: the strut's; parley counts a box with
    no extent as no content), and the **horizontal** margins of an atomic inline take no room on
    its line (#1405). Its top and bottom margins do: the `InlineBox` parley lines up is the box's
    margin box on the block axis (`ifc::atomic_vertical_margins`, its length margins; a
    percentage counts 0), its baseline moved down by the top margin, and
    `write_inline_positions` puts the border box back inside it, so a box with no baseline (an
    `<img>`) sits its bottom margin edge on the baseline, as CSS 2.1 §10.8 says. Before, an
    `<img style="margin: 20px 0 35px">` in a line of its own took 55px less than in Chrome. No
    other reader of a positioned inline box reads its `y` or `height` (they read `x`/`width`,
    or the node's own layout). A change of those margins is a change of the line: the text-layout staleness predicate compares them for an inline-level box (`ComputedStyle::same_atomic_line_margins`), the IFC content signature hashes them beside the box's size, and a `margin-top`/`margin-bottom` transition frame on an atomic inline re-measures its line (`tick_transitions`), since the box's own size does not move and the re-measure of a dirty atomic inline compares only that. An inline-block whose `height` or `min-height` is declared is never measured at its own width (Taffy needs no measure for a leaf of known size), so its last-line baseline is read from the top of its content box, not counted up from its bottom (`taffy_baseline`): counted from the bottom, a 40px box's one line sat 20px low, which a zero top margin hid. `tests/it/inline_formatting/atomic_inline_vertical_margin_tests.rs` pins Chrome 156, and the restyle and transition cases against fresh layouts.
  - **A layout with no item keeps one line, the strut's**, for a caret. CSS makes such a line box
    zero-height, so an IFC with no text and no inline box is handed one zero-size out-of-flow box
    (`ifc::EMPTY_IFC_BOX`, an edge-box id no node owns): parley then makes the line invisible.
    That box must stay **out of flow**: since Parley Fork item 4 an in-flow box is content
    whatever its size, so a line holding only a 0x0 `<img>`, an empty `inline-block` or an empty
    `<span>` with inline padding (its edge box, #1426) gets the strut (#624, #1258).
  - **An anonymous block box now matters to its text's line height** (its style is the strut), so
    a container's restyle refreshes its boxes' inherited style
    (`invalidate_text_layout_for_node`); they kept the style they were minted with until the
    next structural pass.
  - **`LineMetrics` lost `ascent`, `descent`, `leading`**; `block_min/max_coord` are the line box
    and `content_block_min/max_coord` the content (strut included). `ifc::line_ascent` /
    `line_descent` read the content extent; caret tops, selection rects and line hit tests use
    `ifc::line_top` / `line_bottom` — the line box or the line's **runs'** glyph extent, rounded,
    whichever reaches further (0.11.1's `block_min_coord`; not the content box, whose strut put a
    16px run's caret 8px above its line in a 32px block). `LineBreakData::advance` is
    `metrics.advance`; `trailing_whitespace` is `hanging_advance` and holds what actually hangs.
  - **Clusters are grapheme clusters** (#715): `ง่` is one cluster of two characters, and
    `BreakLines::break_next_with_length` counts characters, so the hang pass's `LineUnit::counted`
    is a cluster's character count. A glyph's style is its cluster's (`Cluster::style_index`).
  - **White space hangs as CSS Text 4 says** (#762, #784, #785, #790): preserved spaces hang at a
    soft wrap and, before a forced break or at the end, only as far as they overflow; an NBSP
    never hangs; a justified line's opportunities are CSS's. rinch hands parley every element's
    `white-space-collapse` (`ifc::white_space_hanging`): `Preserve` — rinch has already collapsed
    the text — or `BreakSpaces`, whose spaces never hang. The 0.11.1 fix-ups for all of that are
    gone (below).
  - **A block's paragraph runs in the block's `direction`** (`TreeBuilder::set_base_direction`,
    `ifc::block_bidi`): `Rtl` or `Ltr`, so an `ltr` paragraph that starts with Hebrew is still left
    to right (#2594); only `unicode-bidi: plaintext` leaves it on parley's first-strong `Auto`,
    which gives each paragraph its own (Parley Fork item 19, #2940), and aligns such a block within
    its content width as it does an `rtl` one (`aligned_away`).
    `unicode-bidi` on an inline element is the bidi controls CSS injects around its content
    (`ifc::inline_bidi_controls`, #2588: LRE/RLE, LRI/RLI/FSI, LRO/RLO … PDF/PDI), pushed into the
    flat text as `IfcOp::Control`s that own no DOM text, as a `<wbr>`'s character does; a
    `bidi-override` block gets LRO/RLO … PDF around all its content. They are not content: an IFC
    holding only them drops them in `IfcText::finish` and makes no line. `text-align: left`/`right` are
    `TextAlignValue::Left`/`Right`, no longer folded onto `Start`/`End`.
  - **Known differences from Chrome that 0.12 brought** (each pinned where it is measured): a
    `nowrap` root's spaces after a wrapping span's text no longer offer a break (`g2_55`,
    `g2_80` of `tests/soft_wrap_1238/chrome155.tsv`), parley misses the opportunity before an
    image after `pre` text and stops at an earlier one (`p704`), a glued word followed by
    ` \u200b ` takes the zero-width space onto its overflowing line
    (`nbsp_glue_line_break_tests`), and a collapsible space then `break-spaces` spaces break
    after the first `break-spaces` space (`pre_space_seams_1243_tests`). Six cases of the same
    corpus moved to Chrome's.
  - **An inline box too wide for any line left an empty line after it** when it was the
    paragraph's last item (its emergency break returned without marking the breaker done), and
    with text before the box that line was counted at the box's height. rinch broke the
    paragraph again without it (#1050, counted as `ifc_phantom_rebreaks`) until Parley Fork item
    19 ended such a box's line only at the next item, one that starts the next line (#2944):
    nothing follows the last box, and `ifc::phantom_last_line` now finds only the line after a
    final forced break (below). `crates/rinch-dom/tests/it/inline_formatting/atomic_inline_line_box_tests.rs` is the
    pin. The box's line still ends before anything after it but a `<wbr>` that stays, so a
    `<br>`, a preserved newline or spaces right after the box make a line of their own
    (`x <ib><br>` was three lines where Chrome 155 makes two):
    `ifc::fold_after_overflowing_box`, in the hang pass, commits the box's line again by length
    with the run of hangable spaces after it, or a newline right after it (spaces a newline
    follows keep a line of their own, as in Chrome 155) (#1081);
    `crates/rinch-dom/tests/it/line_breaking/overflowing_box_line_end_1081_tests.rs` is the pin. A line holding
    only inline boxes still has an inverted text range (`usize::MAX..0`), which breaks parley's
    byte-to-line binary search for the text after it (#1082).
  - **A text-final newline gets an empty line after it**, and it is counted: a `<br>` is pushed
    as `"\n"`, so `<div>a<br></div>` and `<pre>a\n</pre>` were two lines where CSS makes one (a
    line after the last forced break exists only when something follows it). `phantom_last_line`
    drops that line too — last line, empty text range, no inline box, after an `Explicit`
    break — for an IFC and for a text leaf (`ifc::shape_text_leaf`, both leaf measure sites)
    (#1172); `crates/rinch-dom/tests/it/line_breaking/trailing_forced_break_tests.rs` is the pin. **Not** a
    `<textarea>`, which is laid out by the form-control path and keeps its empty last line, as
    Chrome does (that is where its caret goes). The rich-text editor needs the line after a
    textblock's trailing hard break **or** a code block's text ending in `"\n"`, so its view renders
    an unmodelled `<br data-pm-trailing-break>` there (`ViewDesc::sync_trailing_break`,
    ProseMirror's rule for `ProseMirror-trailingBreak`) on both backends. The web draws the caret
    after a `<br>` followed by text or another `<br>` from what follows it
    (`WebDocument::br_caret_viewport_rect`, its `query_inline_box_caret*`, which answer an
    `<img>` from its box; a `<br>` before an image is still answered by byte), which also put the caret after the first of two breaks on
    the empty line between them, not the line after. A caret Chrome gives no collapsed-range
    rect — measured in Chrome 153: right before a preserved segment break (`"\n"` or `"\r"`: an
    empty line inside a code block, the start of one that begins with a newline), after a
    text-final `"\n"`, and in an empty text node, though not at every such position — is drawn
    where what follows it starts: the next character's own box (a newline's is zero-width), else
    the same "what follows" walk (`caret_where_next_starts_at`, #1202; it used to fall back to the block's whole box).
  - **An overflowing NBSP was hung like a space** until 0.12 and the line committed right after
    it, where UAX #14 class GL allows no break (`x yyx&nbsp;Wkxxpq` at 40px broke as
    `x yyx&nbsp;` / `Wkxxpq`). `ifc::unglue` breaks a line parley ends after an overflowing NBSP
    again where Chrome 153 does (#1218), by a galloping search over the line's units. Since 0.12
    no shape in the suite reaches it (an instrumented run over the NBSP, line-separator and #1238
    suites never did); it stays for a line parley could still end there.
    `crates/rinch-dom/tests/it/line_breaking/nbsp_glue_line_break_tests.rs` (Chrome 153) and
    `nbsp_glue_oracle_tests.rs` (a greedy token oracle) are the pins.
  - **Preserved spaces did not hang in 0.11.1**: parley hung the first overflowing one and
    committed the line, so the rest made one more line, and rinch's hang pass put them back
    (#1018). 0.12 hangs them itself. A `break-spaces` space or tab never hangs (#1043; parley's
    `BreakSpaces`); the hang pass still breaks a line parley ended past the box in such spaces
    (`ifc::break_overflowing_spaces`) after the last one that fits, else before the word they
    follow, else after their first space (Chrome 155, `tests/it/line_breaking/white_space_break_spaces_1043_tests.rs`).
    The hang pass (`ifc::hang_pass`) is **one** extra break of the paragraph, line by line,
    however many lines it fixes, and runs only for a paragraph with edge boxes at a soft wrap,
    seams, or a box parley placed by its emergency branch; `ifc_hang_passes` counts it.
Likewise an IFC's measure is `InlineLayout::measured_width`, not
    `Layout::width`: the latter drops a preserved trailing space that Chrome counts, and a box
    sized without it wraps the space onto a line of its own (the editor's list bullet dropping a
    line after "text "). Only when the IFC holds preserved text (`pre`, `pre-wrap`, `break-spaces`, a
    contenteditable root): collapsible spaces, `pre-line`'s included, are gone at a line's end
    before parley sees them.
    `crates/rinch-dom/tests/it/block_flex_and_grid/list_item_trailing_space_tests.rs` is the pin.
  - **Trailing white space and justification** were rinch's until 0.12: parley 0.11.1's `align`
    hung every line's trailing white space, NBSP included, so a right-aligned or centred line
    ending in spaces that fit was narrowed by the hang pass (#1042, `align_unhung_trailing`),
    and its justification counted every space that fit, so a justified line was committed again
    by length (#1056, `justify_line`) — one extra break of most justified paragraphs. 0.12 does
    both as CSS does; the code is gone, and `perf_regression_scenarios::*_pays_no_pass` pin that
    such paragraphs no longer pay the pass. `text_align_trailing_spaces_1042_tests.rs` and
    `justify_hanging_spaces_1056_tests.rs` (Chrome 155) are the pins, now with the carets in
    hanging spaces, a text leaf's trailing spaces and a right-to-left line at Chrome's numbers too.
  - **rinch collapses an IFC's white space itself; the IFC's tree builder always hands parley
    `Preserve`.** (The ranged builders — form controls, text leaves — are separate and unchanged.)
    `WhiteSpaceCollapse::Collapse` collapses and trims per *style span*, and rinch pushes one span
    per inline element: it trimmed every inline element's edges, so `a<span> b</span>` laid out
    `ab` and `rsx! { p { "Hello" b { " world" } } }` `Helloworld` (#1180); and its trims take every
    Unicode `White_Space` char, so `<div>&nbsp;</div>` had no line box (#1154). CSS collapses
    across the whole inline formatting context and removes spaces only at a *line's* start and
    end. `ifc::IfcText` does that: `walk_inline_children` records its builder ops into it, it
    collapses each run of spaces, tabs and segment breaks (not U+000C FORM FEED, which Chrome
    draws — #1181) to one space across element boundaries, removes a
    space at the IFC's start or after a forced break, holds the last kept space until content (a
    character, an atomic inline) confirms it or a forced break / the IFC's end removes it, and replays
    the ops under `Preserve`. **Each text node is collapsed by its own element's `white-space`**
    (its DOM parent's, `ifc::SpaceCollapse`; #1192), not the root's: `normal`/`nowrap` collapse,
    `pre`/`pre-wrap` keep everything, `pre-line` collapses spaces and tabs and keeps a newline as a
    forced break. A preserved space is content, so a collapsible space after one is kept and one
    before it is not at a line's end; a preserved newline is a forced break like a `<br>`. A
    `contenteditable` root keeps every node's text verbatim. (Chrome 153 counts a collapsible
    space before a preserved newline in the max-content width while laying it out removed; rinch
    removes it from both.) A space at a soft wrap is still parley's to hang. U+2028/U+2029,
    which parley reads as forced newlines, are handed to parley as NBSP + ZERO WIDTH SPACE under
    every `white-space` (Chrome 153 draws a space-wide character that never collapses, trims or
    hangs, with a break opportunity after it), U+0085 as a ZERO WIDTH SPACE, and a preserved
    U+000C as nothing (`ifc::laid_out_as`, #1181; the offset map records the length
    change; `letter-spacing`/`word-spacing` on the substitutes still differ from Chrome's).
    The rich-text editor's caret map counts the same bytes for each through
    `DomLayout::substituted_char_flat_bytes`, answered from the table `laid_out_as` reads
    (`ifc::PRESERVED_SUBSTITUTES`) — as it counts a tab through `tab_flat_bytes` (#1109; 1 since #1122).
    **A flex or grid item's own text (a text leaf) goes through the same functions** (#1279,
    #1672): `ifc::LeafText` collapses it with `IfcText` by its element's `white-space`
    (substitutes included, a preserved tab kept as a tab — #1585), `ifc::shape_text_leaf` breaks
    it with `break_lines_hanging_spaces` (hung preserved spaces, `break-spaces`, the final
    forced break) and measures it with `node::measured_width_of`, `InlineLayout::measured_width`'s
    rule; it used to hand parley its text raw, so `<div style="display:flex">Use </div>` was two
    lines tall. A leaf that is all spaces, tabs and newlines measures 0x0 and reports
    no first baseline (`LeafShape::blank`), under every `white-space`; Chrome makes no item of it at
    all (css-flexbox-1 §4), rinch's is still an item and takes a `gap` (#1760). Offsets into a leaf's layout are offsets into its collapsed text,
    as an IFC root's are into its flat text; the leaf keeps no DOM↔flat map.
    `crates/rinch-dom/tests/it/line_breaking/text_leaf_white_space_1279_tests.rs` is the pin.
    **The flat offsets index that collapsed text** — the caret maps,
    inline backgrounds and decorations, the visibility mask; they used to count the pushed text,
    one byte late per collapsed byte — and `IfcTextRange::offset_map` is each text node's
    DOM↔flat correspondence. `measured_width` keeps a trailing NBSP (`width_keeping_nbsp`),
    which parley 0.11.1 counted as trailing white space; since 0.12 it never hangs.
    `crates/rinch-dom/tests/it/inline_formatting/inline_edge_space_tests.rs` and `nbsp_line_box_tests.rs` are the pins.
  - **Parley has no tab stops; rinch sets them** (#1122). A preserved tab
    (`pre`, `pre-wrap`, `break-spaces`, a contenteditable root) is pushed as
    one space, one flat byte, recorded in `IfcText::tabs`; `IfcText::replay`
    gives each its own span of `word-spacing: 0` and a `letter-spacing` that
    widens it to its stop, and `build_inline_layout` builds and breaks again
    while a tab is off its stop (`ifc::TabStops::deltas`), at most
    `MAX_TAB_BUILDS` = 4 builds; `ifc_tab_rebuilds` counts the extra ones: 1 for
    lines that do not wrap. Each build settles one more moved soft wrap, so a
    long soft-wrapped `pre-wrap` paragraph can stop at the cap with some tabs
    off their stops, 3.8–5px from Chrome's, from about its fifth line on (Refs
    #1593; `review_1587_tests.rs` pins a paragraph that needs all four). The rule is Chrome 155's: stops every `tab-size`
    — a number of spaces of the **block's** font, its letter- and word-spacing
    and its OpenType features and variation axes included (a
    `font-variation-settings` that widens the space moves the stops, #3381:
    `tab_stop_font_settings_3381_tests.rs`), or a length as it is — taking the `tab-size` of the element the
    tab's text is in (#1584: `IfcText::set_tab_size` records it per tab, and
    `TabStops::width_at` takes it), from the line's start edge in logical
    order before `text-align`; the first stop strictly past the tab's start,
    or the next when that is under half a space away (once, even when the
    interval is shorter); `0` makes a tab zero wide; an overflowing tab hangs.
    Stylo 0.11 parsed `tab-size` for Gecko only; since stylo 0.21 the servo
    build cascades it (`-moz-tab-size` stays Gecko's). Since the tab is one byte, `tab_flat_bytes` is 1 on
    rinch-dom as in a browser. Not done: a text leaf's and a form control's tab
    (#1585). A `text-overflow: ellipsis` cut keeps every tab at its stop:
    the cut is made at paint over the lines as laid out (#1100; until then a
    flat rebuild drew a tab one space wide, #1586).
    `tests/it/line_breaking/tab_stop_1122_tests.rs` is the pin.
  - **parley has no per-span padding; rinch pushes edge boxes** (#1426). A
    `display: inline` element's inline-start margin + border + padding is a
    zero-height in-flow `InlineBox` before its content and its inline-end ones
    one after (`IfcText::push_edge_box`, ids `ifc::EDGE_BOX` | owner, inside 32
    bits so a 32-bit target cannot read one as a node id), so what follows
    moves by them, the start ones stay on the first line and the end ones on
    the last (`box-decoration-break: slice`), and right to left takes the
    right side first. They hold no text bytes: flat offsets, the DOM↔flat maps
    and the editor's caret maps are unchanged, and a byte's caret is drawn
    before the box at it, except at a line's start (`|x` inside a span
    mid-line outside its start padding,
    `|tail` after it inside its end padding; the editor draws its caret on
    the side its marks say, `docs/internals/editor.md`). **Every walker of a layout's inline boxes that maps a box to a
    node asks `ifc::is_edge_box` first** (positions, paint, layer bounds,
    span fragments, text queries). parley allows a break after every
    in-flow box and before one that does not fit, which is wrong for an edge
    box, so a paragraph with a soft wrap next to one takes the hang pass
    (`any_line_split_at_edge`), and a line parley ended where CSS does not
    break (`edge_break_allowed`: after the run's end boxes and before its
    start boxes, at a UAX #14 opportunity of the text around them, where
    `white-space` allows one: `ifc::wrap_allowed_after`) is committed again by
    length at the last allowed break that fits, else the first (`css_line`,
    `commit_css_line`; generalised to atomic inlines by #1238) — one extra
    break of such a paragraph per layout. A percentage margin or padding counts 0. A
    side gets its box when any of its margin, border or padding is non-zero,
    at their signed sum (#2406): a negative margin is a negative-width box, so
    what follows is pulled back and the line gets the room back, as in Chrome
    (`tests/it/inline_formatting/negative_inline_margin_tests.rs`), and a side summing to 0
    (`margin-left: -5px; padding-left: 5px`) still makes an empty element's
    line non-empty. A split inline (#513) gets no edge boxes.
    **An empty element after a break opportunity stays before it** (#3983), hanging past the
    line's end if it does not fit: the padded `<i></i>` of `two <i></i>next` ends the line of
    `two`. One in an element that started after that content goes with it to the next line
    (`two <a><i></i>next</a>`), and one straight after a word is measured with the word, but at
    the paragraph's end (`keep_staying`). `IfcText::trailing_edges` finds the boxes, `LineUnit::stays`
    marks them for the line breaker (`ifc/css_lines.rs`).
    **In mixed text an edge box stands at its element's physical side, not where a neutral
    would** (#3870): the builder is told which boxes are an element's left and right edge
    (`ifc/inline_edges.rs`, `TreeBuilder::set_inline_edges`, "Parley Fork" item 35). A box pushed
    with `push_edge_box` outside `IfcText::note_edge` (an anonymous inline table's cell spacing)
    is not an element's edge and stays a neutral.
    `tests/it/inline_edge_room_1426_tests.rs` is the pin.
- **skrifa** - read directly by rinch-dom only to size a text control from its font's OS/2 and `head` tables (#1177). Pinned at **0.44**, the version parley 0.12.0 (and 0.11.1 before it) depends on — and Vello 0.11 too (`vello`/`vello_encoding` ^0.44; the Vello 0.7 rinch had before #1955 built a second skrifa, 0.40). parley does not re-export it, so a parley (or Vello) bump that moves skrifa silently builds a second copy unless this pin moves with it. (swash 0.2, the software painter's glyph rasteriser, still brings its own skrifa 0.37.)
- **stylo** - the CSS engine, at **0.22.0 from rinch's fork** (see **Stylo Fork** below; servo
  feature), with the family from the same checkout: `stylo_traits`, `stylo_dom`, `stylo_atoms`,
  `stylo_static_prefs` 0.22.0, `servo_arc` 0.5.0 and `selectors` 0.41.0, and from crates.io, in
  `crates/rinch-dom/Cargo.toml`, `cssparser` 0.38 and `web_atoms` 0.3. Move them together: a second `cssparser` or `selectors` is a second copy of every
  type that crosses the boundary. Upgraded from 0.11 (with selectors 0.35, cssparser 0.36) for
  `:has()` (#680), as a dependency-only change. What a bump has to know:
  - **Preferences are process-global atomics** (`stylo_static_prefs::set_pref!`, defaults in that
    crate's `preferences.toml`); 0.11 split them between a compile-time macro and the `stylo_config`
    store, which 0.21 dropped. `dom_impl::set_stylo_prefs`, run by every `RinchDocument::new` before
    any parsing, turns on `layout.grid.enabled` and `layout.unimplemented`, and holds the rest at
    0.11's answers: `layout.threads` 0 (0.22 defaults to −1, a style thread pool of up to six), and
    off `@property` (`properties-and-values`, off in 0.11) and five gates of syntax 0.11 did not
    parse that upstream turns on (`alpha()`, typed `calc()` arithmetic, multi-colour `color-mix()`,
    `revert-rule`, `@supports at-rule()`). Turning any on is its own change. **`:has()`,
    `:nth-child(… of S)` and `@scope`** are on since #3551 (`layout.css.has-selector.enabled`,
    `layout.css.nth-child-of.enabled`, `layout.css.at-scope.enabled`, all off by default): 0.22
    parses and matches them (the fork's one change, #3604, is to the `:has()` invalidation
    dependencies, **Stylo Fork** below); the restyles need the host's half of Gecko's
    invalidation (`docs/internals/layout-and-style-invalidation.md`, "Style invalidation").
  - **Upstream rounds every computed `font-size` to 10 or 11 significant bits**
    (`specified::FontSize::quantize_font_size`, Gecko's rule, no pref): 13.3333px was 13.328125.
    Chrome does not, and since #3861 neither does the fork's servo build (Stylo Fork item 13).
  - **`attr()` is a substitution function** (css-values-5), in any property, resolved in the
    cascade through `TElement::get_attr`; `ContentItem::Attr` is gone, and the value reaches
    `content` as a string. `get_attr` sets `Node::content_reads_attrs`, which
    `note_attribute_change` reads.
  - `vertical-align` is a shorthand of `alignment-baseline`, `baseline-shift` and
    `baseline-source` (`from_stylo::box_model::vertical_align_from_stylo` reads the first two);
    `list-style-type` is a `<counter-style>` (a name, not a keyword enum); `flex-wrap` is a bitflag
    set (with `balance`, behind `layout.flexbox.balance`, off); a specified `Number`, `Angle` or
    `Length` can hold an unresolved `calc()` (`resolve()`/`degrees()` answer `None` for one);
    `NoCalcLength` is a unit and a value, not an enum of enums.
  - `TElement::borrow_data`/`mutate_data` return `ElementDataRef`/`ElementDataMut`, which only an
    `ElementDataWrapper` hands out, so `Node::stylo_element_data` is a `node::StyloData` (the
    wrapper plus a present flag) where it was `AtomicRefCell<Option<ElementData>>`. The wrapper's
    borrow checks run in debug builds only.
  - Newly parsed: `text-underline-offset` and `scrollbar-color` (servo-enabled behind
    `layout.unimplemented`). Rinch does not read `text-underline-offset` (#580); it reads
    `scrollbar-color` and `scrollbar-width` since #3512. Newly
    evaluated media features: `height`, `aspect-ratio`, `orientation`, `device-width`/`-height`
    (the window's size, `build_device`), `hover`/`any-hover`, `pointer`/`any-pointer` (stylo's
    default: fine with hover on desktop, coarse on Android); with 0.11 a query on any of them never
    matched. The `jump-*` step positions parse (#1581).
  - The `cssparser` API lost its lifetimes: `Parser::new(&str)` replaces `ParserInput`, and
    `ParseError<E>` carries no location (`ParseError::custom(e)`).
- **vello** - 2D GPU rendering via wgpu (GPU mode, enabled with `features = ["gpu"]`). **Vello 0.11 on wgpu 30** (#1955; workspace `[workspace.dependencies]`, every crate takes `workspace = true`), no wgpu patch (`app-and-windows.md` "wgpu Fork"). Vello pins wgpu's major (0.8 → 28, 0.9/0.10 → 29, 0.11 → 30), so the two move together; peniko stays 0.6 (kurbo 0.13). Check `cargo tree -d` for a second wgpu/vello/skrifa after a bump. wgpu 30 needs wasm-bindgen ≥ 0.2.127 (CI's `wasm-bindgen-test-runner` follows `Cargo.lock`). Rendering changes met in 0.7 → 0.11: images are sampled at the pixel centre since Vello 0.9 (rinch dropped its own half-pixel shift for images; `platform.md` item 6); `ImageQuality::High` became bicubic (rinch uses Low/Medium only); gradients are still evaluated at the pixel corner and the ramp is unchanged for the default `InterpolationAlphaSpace::Premultiplied`. `anyrender`/`anyrender_vello` were removed in #1955: no rinch code used them, and they pulled a second (crates.io) Vello. **Vello comes from `joeleaver/vello-fork` at a pinned rev** (workspace `vello = { git, rev }`; its `vello` takes the patched `vello_encoding` by path): Vello 0.9+ keeps its image atlas across renders, and the fork fixes the atlas being wiped by a render with no images, gradients or glyphs and images staying resident two renders after their last use (`app-and-windows.md` "Vello Fork"). Its `vello_shaders` build script must put no absolute path into the source it generates, or the compiler cache misses for Vello and everything above it (#3946, same section). A dependency, not a `[patch]`, so apps get it with nothing to copy; they use `rinch::vello`. Nothing else may pull crates.io `vello` (check `cargo tree -d`), or the graph has two Vellos. Images reach Vello as one blob per image (`DecodedImage::blob`, `frame_blob`), so a repainted image stays resident.
- **tiny-skia** - 2D software rendering (default mode, no GPU required). **0.12** since #2111 (was 0.11): resvg 0.49 needs 0.12, and winit's `sctk-adwaita` already built 0.12 on Linux, so the bump removed a duplicate rather than adding one. The one API change met: `RadialGradient::new` takes a start radius (`skia_painter`, `0.0`, the 0.11 behaviour). rinch-dom's tests passed unchanged on 0.12.
- **resvg / usvg 0.49** - SVG files as images (#2111, `svg_image.rs`), a plain dependency of rinch-dom (no feature gate: the cost below is small, and a build without it would quietly draw nothing for an `.svg`). **Default features off**: no `text` (fontdb + harfrust + skrifa shaping; SVG `<text>` is not drawn — usvg can take a `fontdb::Database`, not rinch's fontique collection, so supporting text means a second font database), no `system-fonts`/`memmap-fonts` (a fontconfig scan at startup), no `raster-images` (an `<image>` inside a file is refused anyway), no `svgz`. 0.49 is the version whose graph lines up: tiny-skia 0.12, kurbo 0.13 (peniko's), roxmltree 0.21 (already built), base64 0.23 only behind `writer`, which is off. **New crates**: resvg, usvg, svgtypes, simplecss, data-url, imagesize, pico-args, float-cmp (eight), no second copy of anything: `cargo tree -d -e normal --target all` lists the same set as main minus tiny-skia/tiny-skia-path. 0.45 (tiny-skia 0.11) would have added kurbo 0.11, roxmltree 0.20 and svgtypes 0.15 as second copies. `roxmltree` is locked at **0.21.2**: 0.21.1 recursed once per nesting level and a 28 KB SVG overflowed a load thread's stack in release (review of #2125; rinch's own `svg_image::prescan` also caps nesting before it parses). rinch-dom also names `svgtypes = "0.16"` (usvg's own) for the root's `viewBox`/`preserveAspectRatio`. An `embed` build (no software painter) gets tiny-skia through resvg; that is its rasteriser for SVG files. Measured on #2111 (release `hello-rinch-dom`, desktop features, against the same main): the binary grows 37,006,952 → 37,630,680 bytes (+624 KB, +1.7%), stripped 26,218,680 → 26,707,112 (+488 KB, +1.9%). Build: the eight new crates take 20 s of compile time between them (usvg 10.6 s, the rest under 2.5 s each; `--timings`, `-j 4`, a loaded host), and dropping tiny-skia 0.11 saves 16 s, so a clean build is about even (wall clock 408 s on the branch, 466 s on main, inside the noise).
- **softbuffer** - Software window presentation (default mode)
- **winit** - Cross-platform windowing and input. **0.31.0-beta.4 from `joeleaver/winit-fork` (branch `rinch-patch-beta4`) at a pinned rev**, a workspace dependency, not a `[patch]` (#1962): upstream's tag plus the `wlr-layer-shell` window role. Apps copy no patch lines. Wayland drag and drop is upstream's data transfer API (`shell::os_file_drag`). The fork takes crates.io `dpi`, so there is one `dpi` in the graph (muda's too). Detail: `app-and-windows.md` "winit Fork".
- **muda** - Native menus: the window menu bar on Windows and macOS and the menus a tray shows. `muda = "0.22"` with its default features, behind rinch's `native-menus` feature, which `desktop` (and `system-tray`) turn on. **On Linux and the BSDs muda links GTK 3** (`gtk 0.19`, its default `gtk3` feature; `gtk4` is the other choice), though a window there never shows a native menu: that is where every desktop build's `libgtk-3-dev` need and its GTK-stack `NEEDED` entries come from. Nothing else under `desktop` brings them (`rfd` is `file-dialogs`'). muda had no BSD backend before 0.17.2, so until #3716 (0.15 → 0.22) the default features did not build on the BSDs; it linked libxdo until 0.21. **tray-icon** (`0.28`, `default-features = false`) moves with muda, since its menus are muda's types. It is built everywhere but Linux and the BSDs (a target table; of those, rinch's tray code runs on Windows and macOS) in `crates/rinch/Cargo.toml`): Linux and the BSDs show the tray through ksni, so its one default feature, the `libappindicator` backend for those systems, is off and in no build. With GTK come the rest of the gtk-rs stack and the C libraries under it: `glib`, `gio`, `gobject-sys`, `atk`, `cairo-rs`, `pango`, `gdk`, `gdk-pixbuf` and their `-sys` crates (GLib, GIO, GObject, ATK, Cairo, Pango, gdk-pixbuf). `windowing` is `desktop` without `native-menus` (#2435), and `a11y`, `collaboration` and `global-hotkeys` imply `windowing`, not `desktop`: none of their trees has muda or any crate of that stack. CI's clippy job fails if `cargo tree -e normal` for `windowing`, `windowing,gpu-renderer` or any of the three lists one of the 20 crates its step names, and also fails unless the `desktop` tree lists every one of them, so the check cannot pass on an empty tree or a stale name.

**Design philosophy:** Declarative UI with fine-grained reactive programming. The `rsx!` macro generates DOM construction code with Effects for reactive updates. Only changed DOM nodes are updated - no full re-renders.

## Taffy Fork

**Carried since #2080** (floats). rinch-dom depends on `taffy` from
https://github.com/joeleaver/taffy-fork, pinned by rev
(`7ba639f43ce5a154fdd239bf3806b5161e1d0bcb`, the head of joeleaver/taffy-fork#51 (item 48), on fork PRs joeleaver/taffy-fork#50 (item 47's last point), #49 (item 47) and joeleaver/taffy-fork#48 (item 46), with fork PRs #43 (item 46), #42 (item 45), #41 (item 44), #40 (item 43), #39 (items 41 and 42), #38 (item 41), #37 (item 40), #36 (item 40's gentest fix), #35 (item 39), #33 (item 38), #31 (item 37), #30 (item 36), #29 (item 35), #27 (item 34), joeleaver/taffy-fork#14 (#2541's two, `a319a29e` and `37899060`), #15 (`99d66827`, #2403 #2395 #2328), #16 (`f85df4be`, #2333), #17 (`4a6a6e73` and `20e46064`, #2392, item 29) and #18 (`1a9fe737`, `f1a3c1a1`, `31be5276`, `b76ecd84` and `4fe4d315`, #2596 #2598, item 30), #19 (`d93e6685`, #2377, item 31), #21 (`bab141f8`, `1553ab1c` and `6e4523b9`, #2700 #1280, item 32) and #22 (`6b6efe5d` and `c1b43f9a`, #2717, item 33) merged): one hundred and seven commits on the taffy `v0.14.0` tag (two of them aspect-ratio's, `77ed3108` and `85244a41`, #1561 #1562 #1570 #1571 #2536)
(item 10 is two of them, item 15 three, item 18 four, item 19 three: two and a comment, `5fd0f954`, #2403; item 47 five). It is a dependency, not a
`[patch.crates-io]` entry, so an app on rinch gets it with nothing to copy, and
Taffy's types never reach an app (nothing re-exports them). The rev is pinned
so a push to the fork's branch never changes rinch; moving it is a commit here,
and a Taffy bump rebases the one hundred and seven commits onto the new tag. All are upstream
candidates.

Since stage 4 of `docs/design/taffy-own-storage.md`, rinch-dom builds Taffy
without `taffy_tree` and keeps no `TaffyTree`: its own layout tree
(`crates/rinch-dom/src/node/layout_tree/`) implements the fork's layout traits
and holds the styles, the shape and the layout state. The items below that
change `src/tree/taffy_tree.rs` (1, 8 and the glue they add) reach rinch only
through the test oracle (`layout_tree/oracle.rs`), which lays the same trees out
with `TaffyTree` in tests; rinch's `LayoutTree::compute_layout_with_block_measure`
re-creates item 1 over its own view. The port is complete: rinch keeps no Taffy
id beside its tree either (a box is named by its DOM node's id, a measure leaf
by its IFC root's), so what rinch takes from the fork is the layout algorithms,
the style types and the `Cache`. The per-node storage items below (34, 35, 36)
describe `TaffyTree`, which only the test oracle builds now.

1. **`TaffyTree::compute_layout_with_block_measure`.** Taffy's block algorithm
   hands each in-flow child in the same block formatting context a
   `BlockContext` (the floats placed so far, `find_content_slot`,
   `place_floated_box`), but `TaffyTree`'s measure function was never given
   it, and the trait route around that (`LayoutBlockContainer`) needs
   `TaffyTree` internals that are private. The new method takes a measure
   function with a fifth argument, `Option<&mut BlockContext>`; the two
   compute sites (`layout_engine/taffy_compute.rs`'s root compute, `ifc/`'s atomic-inline
   compute) use it so an IFC root wraps its lines around floats
   (`float_wrap.rs`, `common-issues.md` "Floats"). A box laid out while floats
   of its context are active (`has_active_floats(0.0)`) is computed afresh
   rather than answered from Taffy's layout cache, whose key does not hold
   where the floats are: a paragraph would otherwise keep lines broken around a
   float that has since moved. So is a box whose last layout placed floats in
   that context (item 37, #3339). A document with no floats takes exactly the
   old path (the perf counter baselines are unchanged).
2. **`ContentSlot::height`.** `FloatContext::find_content_slot` always
   reported `f32::INFINITY`, so a caller could not tell where the room beside
   the floats next changes. It is now the distance to the end of the slot's
   segment (still infinity with no float beside it), which is how
   `FloatBands::of` walks a paragraph's height.
3. **Pending floats.** The block-measure method takes a second callback,
   `places_floats(leaf, context)`: a float right before a childless in-flow
   leaf that it accepts is sized but not placed. The leaf's measure finds it in
   `BlockContext::pending_floats()` and places it with
   `place_pending_float(index, min_y)` at the height it chooses; one it leaves
   unplaced is placed after it, where it stood. rinch accepts measure leaves
   only (`float_wrap::is_measure_leaf`): the floats before an IFC root's
   measure leaf are that root's own, placed at the top of the line each stands
   in (CSS 2.2 §9.5.1). A leaf with pending floats bypasses the layout cache too.
4. **A formatting-context root's bottom inset below its floats.** A box that
   establishes a block formatting context grew only to its floats' bottom
   margin edge, losing its bottom padding, border and scrollbar gutter: a
   padded `overflow: hidden` bar holding only floats was 30px tall where
   Chrome makes it 38. CSS 2.2 §10.6.7 grows the content box to include them.
5. **Dirty marking past uncached boxes.** A box laid out beside active floats
   keeps no cache entry, so `Cache::clear` answered `AlreadyEmpty` and
   `mark_dirty` stopped at it: text edited in a paragraph beside a float left
   its parent's cached layout in place. And an entry stored before the floats
   came was served again once they went, though the box's children had been
   laid out since. The bypass now clears the cache and counts the node
   computed (`Cache::clear_for_uncached_compute`), so marking climbs on.

6. **Sixteen measure entries per node, not nine** (#2136). Taffy 0.14's cache
   keeps nine exact-key size entries per node with clock eviction, so a node
   asked more distinct sizes per layout than that misses on every one of them
   on every layout: the cycle evicts each entry just before it is asked again.
   A grid item under a few intrinsic probes reaches ten — its min- and
   max-content widths, then its height under a min- and a max-content
   constraint at each of four column widths (Playweft's asset grid, in a
   CSS-grid panel in a flex column, is asked at 108, 115.85, 131 and 275.57) —
   and with nine a grid of 430 such cards re-measured every card whenever any
   one changed: 15,242 text measures for one changed label, 27 with sixteen.
   Sixteen is the width of the `recently_used_entries` bitmask, so going past
   it is a change of that field too. Pin:
   `perf_regression_scenarios::a_label_edit_in_a_grid_probed_at_four_widths_measures_one_card`.

7. **An auto-height grid's rows have indefinite available space** (#2139).
   A grid whose height is neither known (stretched, flexed) nor styled sizes
   its rows with `AvailableSpace::MaxContent`, whatever its parent passed
   (`compute/grid/mod.rs`, `available_grid_space`). Browsers lay a box's block
   size out from its content: Chrome 156 gives an auto-height grid of
   `overflow: hidden` cards holding 100px boxes rows of 100px in a 300px column
   flex container, a 300px grid parent and an `align-items: start` row flex
   container. Taffy shared the parent's definite height among the `auto` rows
   (69px each), and under a min-content height (the probe that gives a column
   flex item its automatic minimum size, css-flexbox-1 §4.5) sized them from
   the items' minimum contributions, zero for a scroll container, so a grid
   flex item was shrunk below its content and its rows collapsed. The spec's
   "available grid space" (css-grid-1 §11.1) does take the parent's space;
   rinch follows Chrome. A stretched or flexed height (`min-height: 0`), a
   styled `height` and a `min-height` above the content still share their
   free space among the rows; a `max-height` clamps the grid, not its rows;
   `repeat(auto-fill, …)` rows count from the grid's own height and
   `max-height` (Chrome's numbers for each). Pins:
   `crates/rinch-dom/tests/it/block_flex_and_grid/grid_contents_and_min_size_2138_2139_tests.rs`.
8. **`TaffyTree::compute_sizes_with_block_measure`** (#2141). Asks given nodes
   their size the way a parent asks a child for its contribution
   (`RunMode::ComputeSize`, no known dimensions), through the same measure
   functions as `compute_layout_with_block_measure`, and writes no final
   layout (`src/tree/taffy_tree.rs`). rinch's table column measure used it to
   ask each changed cell its max-content width between layouts without
   evicting the final-layout cache entries the next layout reuses. Nothing in
   rinch calls it since #2327, which deleted that measure (nothing had read its
   weights since #2306); the commit stays in the fork, unused.

9. **`Style::stretch_past_max_width`** (#2264). A stretched grid item with the flag fills its grid
   area's width past its `max_size.width`, which still caps the contributions the grid measures
   (`compute/grid/alignment.rs` for the final size, `GridItem::known_dimensions` for the width its
   row height is measured at). rinch sets it on every `display: table-cell` box (not a `<td>`
   displayed as a block or flex box, which is a block in an anonymous cell): a cell's `max-width` caps what
   it asks of its column and the cell is laid out at its column's width (Blink's
   `CreateCellInlineConstraint`, `SetupTableCellConstraintSpaceBuilder`); css-grid-1 §6.2 clamps
   a grid item proper, the default. With it, `compute_leaf_layout` no longer clamps a **known**
   dimension by the leaf's own min/max size (the block algorithm never did), so a cell that is
   itself an IFC leaf wraps its lines at the column's width. Most parents hand a leaf a known
   size they have already clamped, so those don't move. Two hand it an unclamped one: the
   flagged grid stretch, and flexbox's intrinsic main-size path (`compute/flexbox.rs`, about
   line 1435), which measures an item at a known cross size it doesn't clamp by the item's
   min/max. A leaf measured there now sees that size as given. The review of #2268 found no
   case among 36 non-table and 8 aspect-ratio probes where it changes Chrome-matching output. Pins: the fork's `tests/stretch_past_max_width.rs` and
   `crates/rinch-dom/tests/it/forms_and_tables/table_cell_max_width_2264_tests.rs`.
10. **`Style::proportional_column_sizing`** (#2280; commits `9a7ae9e1` and `25caf91e` on
   `rinch-patch`). The inline axis shares space between its tracks as CSS tables share it
   between columns. The Maximise Tracks step (`maximise_tracks`) shares the free space in
   stages, as a table distributes its width between the guesses of css-tables-3 (Blink's
   `DistributeInlineSizeToComputedInlineSizeAuto`): first to the tracks whose max track sizing
   function is a percentage, then to those whose max is a fixed length (a `<td width=N>`
   column, `minmax(min-content, Npx)`), then to every track; within a stage in proportion to
   each track's room to grow (growth limit minus base size), so the stage's tracks reach their
   limits at once. An `auto` column is then its min-content width plus the same fraction of its
   max-content minus min-content (CSS 2.1 §17.5.2.2). A grid gives equal shares in one pass. The
   first commit shared a fixed column's room with the auto ones' in one pass, which squeezed
   mail's spacer columns (20/560/20 came out 6/588/6); the second adds the stages. And a
   spanning item's space beyond the growth limits of the tracks it spans goes to them in
   proportion to those limits (`distribute_item_space_to_growth_limit`), as Blink shares a
   colspan cell's max-content width (`DistributeColspanCellToColumnsAuto`). The block axis is
   unchanged. rinch sets it on every automatic-layout table since #2306 (`apply_table_style`;
   before, only on a table with no width of its own, and a table with a width used `fr`
   weights): `auto` columns are `auto` tracks (`minmax(min-content, auto)` in a table with a
   width), declared ones `minmax(min-content, Npx)`; a percentage column in a table with no
   width is still an `auto` track (a percentage track alone squeezes the other columns when the
   table should widen, #2284). Pins: the fork's `tests/proportional_column_sizing.rs` and
   `crates/rinch-dom/tests/it/forms_and_tables/table_auto_column_shares_2280_tests.rs`.

12. **A table's excess, a spanning cell's minimum and a table's width floor** (#2306, #2281,
   #2266; commits `1566e27e` and `54fac8c0` on `rinch-patch`). With `proportional_column_sizing`:
   the Stretch auto Tracks step gives the width past every column's limit (Blink's "max
   guess") to the tracks with an intrinsic max and a non-zero size in proportion to their
   sizes; when every such track is empty (size 0, an email's filler cell beside its logo), to
   those in equal shares (Chrome 156: `<td width=100>` and an empty `<td>` in 400px are
   108 / 280; the first commit gave 388 / 0, review of #2329); with none to the fixed-length ones in proportion to theirs, then the percentage
   ones, then equally (`distribute_table_excess`; a grid stretches its `auto` tracks
   equally); a spanning item's base-size contribution goes to its tracks in proportion to
   their room up to their growth limits and past them in proportion to the limits
   (`distribute_item_space_to_base_size`), as Blink shares a colspan cell's min-content:
   columns of max 124 and 44 under a 295px colspan are 217.7 / 77.3 in Chrome 156, 186 / 106
   with equal shares; and a grid that resolves its own width (no known width from its parent)
   widens to its tracks (`compute/grid/mod.rs`, CSS 2.1 §17.5.2.2). rinch sets
   `item_is_table` on a table with a width of its own and automatic layout, so Taffy's block
   algorithm hands it no width and it resolves its own. Pins: the fork's
   `tests/proportional_column_sizing.rs` (seven cases) and
   `crates/rinch-dom/tests/it/forms_and_tables/table_width_distribution_2306_tests.rs`.

11. **A float is laid out in its container's run mode** (commit `6e6feeeb`, review of
   #2313/#2319). The block algorithm laid every float out with `perform_child_layout`,
   also when the container was only asked its size (`RunMode::ComputeSize`: a table's
   column measure, an auto table's or a shrink-to-fit box's intrinsic pass). That pass
   wrote the float's descendants' layouts for the room of its question, a min-content
   width, and the final layout of the float, answered from its own cache, never wrote them
   back: in a Postrinch mail the one cell of an `align=left` table came out at its
   min-content width (147 of 420) and the table's height left the wrapped cell out, so the
   next block overlapped it. It took a second root compute to show (a sibling table whose
   columns moved). A float is now laid out with the container's run mode, as an in-flow
   child is. Pins: `crates/rinch-dom/tests/it/block_flex_and_grid/float_size_pass_2313_tests.rs` (Chrome 156's
   sizes; the cell fills its table, the next block is below it).

13. **`Style::fill_max_content`** (#2322, commit `82428ec2`). A grid whose
   percentage width has no basis, asked its size (an inherent-size request with
   no parent width: its contribution to an auto table cell, a float, an
   inline-block), answers a max-content width of `FILL_MAX_CONTENT_WIDTH`
   (1,000,000), or its definite available width when that is smaller, clamped
   by its min and max widths; its min-content width is its content's
   (`compute/grid/mod.rs`, where the preferred size is read). Blink's quirk for a
   `table-layout: fixed` table with a percentage width (`kTableMaxInlineSize`):
   the box around it fills its room and the percentage resolves against that.
   Chrome 156 caps it at 1,000,000 (an inline-block in a 2,000,000px column).
   rinch sets it on a fixed table whose `width` is a percentage
   (`apply_table_style`; a mixed `calc()` reaches Taffy as a resolved length
   and does not fill, where Chrome fills). Pins: the fork's
   `tests/fill_max_content.rs` and
   `crates/rinch-dom/tests/it/block_flex_and_grid/float_intrinsic_width_2322_tests.rs`.
14. **A content-sized block resolves its children's percentages; a leaf is
   measured beside the floats it places** (#2322, #2326, commit `d82d505f`).
   Two rules of `compute/block.rs`. A block whose width came from its content
   (a float, or another box laid out with no known width) reads its children's
   styles again once it has that width (`generate_item_list`), so a
   `width: 70%` child of an auto-width float is 70% of it (it was stretched to
   the whole float). And the floats right before a leaf that places them
   (item 3) share that leaf's lines: `determine_content_based_container_width`
   measures the leaf with a block context holding those floats, sized, and
   nothing placed (`BlockContext::is_intrinsic`), except at min-content, where
   each float is its own. rinch's measure lays the paragraph out with no float
   placed and adds each float to the line it stands in
   (`float_wrap::intrinsic_width_beside_floats`), as Blink's
   `NGInlineNode::ComputeMinMaxSizes` does: a cell holding `<float 100px>` and
   83px of text is 183 wide, where it was the wider of the two and the text
   wrapped below the float. Such a leaf takes the uncached path (item 1), as
   it does in a layout. Pins: the fork's `tests/rinch_intrinsic_widths.rs` and
   `crates/rinch-dom/tests/it/block_flex_and_grid/float_intrinsic_width_2322_tests.rs`.
15. **`Style::table_rows`** (#2312, commits `4be20203`, `627ea72d` and `f1d5882c`). Sizes a
   grid's rows as Blink sizes a table's (`compute/grid/table_rows.rs`, in place
   of the block-axis track sizing algorithm, from LayoutNG's
   `table_layout_utils.cc`). A row is as tall as its tallest cell of span 1 and
   at least its track's minimum (rinch writes a row's `height` as
   `minmax(<height>, auto)`); a row with such a minimum, or a span-1 cell with
   a length `min_size.height` (a cell's `height`), is *constrained*. A
   spanning cell taller than its rows grows, in Blink's order, the rows past
   its first where another spanning cell starts (equally), else the
   unconstrained rows that hold something (in proportion to their heights),
   else the last row when all are empty, else every non-empty row in
   proportion to its height. With `TableRows::sized`, a table taller than its
   rows gives the excess to its body sections (`TableRow::body`; all sections
   when there is none) in proportion to their heights as they were before any
   spanning cell grew their rows (Blink records a section's height before its
   rowspan step; that sum is also what the table's height is compared with), and each section to its
   rows the same way less the rowspan step, the empty rows growing when every
   row that holds something is constrained; a caption row
   (`TableRow::caption`) takes none of it; and a table shorter than its rows
   and captions grows to them (block layout hands it no height,
   `BlockItemStyle::resolves_own_height`, and a size request does not stop at
   its `height`; a height handed down as `known_dimensions` grows too since
   item 19). Not modelled: percentage row
   heights. (Row baselines: item 30.) `Style` is 32 bytes bigger. rinch sets it on
   every table, `sized` off for a block standing for an anonymous table
   (`apply_table_style`). Pins: the fork's `tests/table_rows.rs` and
   `crates/rinch-dom/tests/it/forms_and_tables/table_row_heights_2312_tests.rs`.

16. **A float that reaches below every segment keeps its tail** (#2362, commit `31f83118`).
   `FloatContext::place_floated_box` wrote a float's inset only into the segments that existed
   when it was placed: when the float reached below the last of them (left floats 100x30, then
   100x50 beside it), the part below was in no segment, and `find_content_slot`, a later float
   and the lines beside it saw the full width there (a line at 40 went to x 0 in the 100px gap,
   Chrome 156 x 200; a third float 120x10 went to (0, 30), overlapping the second). That part is
   now a segment of its own. Pins: the fork's `tests/hand_written/floats.rs` (two shapes) and
   `crates/rinch-dom/tests/it/block_flex_and_grid/float_room_round3_tests.rs`.
17. **A child's horizontal margins come out of its room once** (#2361, commit `5e353dc0`). The
   width a parent hands a child is the room for the child's border box: the block algorithm
   takes the child's horizontal margins out of it (a float, a sizing-keyword width, an
   absolutely positioned box now too), grid takes them out of the area, and a block container
   child takes nothing more out. `compute_leaf_layout` took them out again, so a shrink-to-fit
   leaf was its room less its margins twice (a float of wrapping text with `margin: 0 20px` in
   300px was 220 wide, Chrome 156 260), and a flex container took its own out too. Only a
   column flex's auto cross size relied on the leaf, handing an item the whole width (a block
   there holding the text was 300). Now the leaf and a flex container take no horizontal
   margins of their own out (the vertical ones still), a column flex takes each item's out of
   the width it measures it in (`horizontal_cross_less_margins`), and the block and flex
   algorithms measure an absolutely positioned child in the area less its margins (rinch's
   `out_of_flow::absolute_leaf_inputs`, which put them back for an absolute leaf, is gone).
   Pins: the fork's `tests/leaf_margins.rs` (eleven shapes) and
   `crates/rinch-dom/tests/it/block_flex_and_grid/float_room_round3_tests.rs`.
18. **A row flex container sized to fit its content wraps in its room** (#2370, commits
   `f7079d5a`, `8fdef733`, `7eac0940` and `cac51813`). A row flex container whose width is fit-content (a float, an
   absolutely positioned box, `width: fit-content`, a grid item aligned to its start, a row in a
   column aligned to its start) took its longest line, the sum of its items' max-content flex
   bases, whatever the room: a float holding `alpha beta … kappa` (431px of Inter) in 260px of
   room was 431 x 20, Chrome 156 260 x 40; with `flex: 1 1 0` items it was 0 wide. Its width is
   now `min(max-content, max(min-content, room))` (CSS Sizing 3 §5.2,
   `flexbox.rs` `fit_content_main_size`). The max-content size is the sum of the items'
   max-content contributions: their flex bases clamped by their max and then min widths (a
   `max-width: 80px` item counts 80, not its text's width), except an item whose basis a
   `flex-basis` set, which is measured. The min-content size is the sum of the items'
   min-content contributions in a single-line container and the largest in a multi-line one
   (css-flexbox-1 §9.9.1), measured only when the max-content size does not fit, so a container
   whose content fits measures nothing new. As in Chrome, a contribution is not clamped by the
   flex base size (a `flex-shrink: 0` item overflows the float), and a scroll container item
   contributes its content's min-content size. A multi-line container whose lines fit was
   the room less its padding (it compared a border-box size with its content box's room). A
   column's main size is its height, its max-content size, and is unchanged; its width, the
   cross size, was already fit to its items. `inline-flex` was already right: rinch sizes an
   atomic inline itself. Pins: the fork's `tests/fit_content_flex.rs` (27 shapes) and
   `crates/rinch-dom/tests/it/block_flex_and_grid/fit_content_flex_tests.rs` (Chrome's numbers).
19. **A table's captions and imposed heights** (#2350 and #2358, commits `68e87bfc` and
   `4d5e0b8c`). `size_table_rows` empties the gutters on either side of a caption row: a caption
   is outside the table box, with no `border-spacing` between it and the rows or another caption
   (rinch takes the table's padding out of the caption's margins, `table_layout/mod.rs` *Captions*).
   And a sized table grows to its rows when its parent hands it its height as well: the grid grows
   past `known_dimensions.height`, `GridItemStyle` and `FlexboxItemStyle` gain
   `resolves_own_height` (as `BlockItemStyle` has), and grid item placement and the
   absolute-children code of block, flex and grid containers keep the larger of the height they
   handed the table and the one it returned. Chrome 156 grows a column flex item (`height: 40px`
   over two 30px rows: 60), a grid item stretched to a 40px track (60, overflowing the track) and
   an absolutely positioned table (60). An in-flow flex item already took the size its layout
   returns. Pins: the fork's `tests/table_rows.rs` and
   `crates/rinch-dom/tests/it/forms_and_tables/table_caption_spacing_and_imposed_height_tests.rs`.
20. **A self-sized formatting-context root fits beside floats by its own width** (#2397, commit
   `bcb98683`, fork PR joeleaver/taffy-fork#8). A box whose border box must not overlap floats
   (CSS 2.2 §9.5: a formatting-context root, a table, a block-level replaced element) goes in the
   highest slot beside the floats it fits, else below them. The fit test took an auto width as
   the width it *stretches* to in the slot, which always fits, so a box that sizes itself was put
   beside the floats whatever its width: rinch's auto table (a grid with `width: fit-content`,
   `table_layout::apply_table_style`) holding a 40px box beside a 280px float in 300px sat at
   x 280, 20px past the edge, where Chrome 156 moves it to (0, 50); the email pattern (a
   `<table align=left width=100%>` logo, then an auto spacer table) left the spacer beside the
   logo at x 300. The fit test now measures the width the box will have there, as the layout
   lays it out: a table's or replaced element's own size with the slot's stretch width
   available, declared width or not (rinch's table with a `width` widens past it to its columns'
   minimum: a `width: 50px` table holding a 100px box is 100 and moves below a 250px float in
   300px, Chrome 156 (0, 50); review of #2415), or a sizing keyword's (`fit-content`, `max-content`, …), else the stretch width as
   before. A box that stretches (an auto-width `overflow: hidden` block, a flex container) still
   takes the room beside the float however narrow, as in Chrome; a table's margins may overlap
   the float, its borders and padding count. A `display: flow-root` box is a
   formatting-context root too (#2351, by `contain: paint` on its Taffy style), so it stays beside
   the float, as in Chrome. Pins: the fork's `tests/hand_written/floats.rs` (three tests) and
   `crates/rinch-dom/tests/it/forms_and_tables/table_beside_float_2397_tests.rs` (25 shapes, Chrome's numbers).
21. **A compressible replaced child gives no length width at min-content** (commit
   `8104ec2e`, fork PR joeleaver/taffy-fork#10). A replaced child (`item_is_replaced`) whose `width` or `max-width` is a
   percentage is compressible (css-sizing-3 §5.2.2), but the block algorithm's intrinsic width
   (`determine_content_based_container_width`) took a length `width` as its contribution before
   asking it, so `<img style="width: 800px; max-width: 100%">` gave a table column, or any
   min-content measure, 800px where Chrome 156 gives it none. At a min-content width such a child
   (`BlockItem::is_compressible`) now has no known width and is asked; rinch's leaf answers with
   its percentages resolved against zero (`replaced::min_content_style`). Postrinch mail 033 drew
   a `max-width: 640px` card 872 wide and 1,120px taller than Chrome. Pins:
   `crates/rinch-dom/tests/it/forms_and_tables/compressible_replaced_min_content_tests.rs`.
22. **A compressible replaced item's intrinsic contributions in flex, grid and definite room**
   (commit `8dcab296`, #2424, #2431). Three more places took such an item's length `width` as
   what it contributes. The block algorithm's content-based width now asks a compressible child
   in definite room too (not only at min-content), and rinch's leaf answers its shrink-to-fit
   contribution, its border box capped at the room (`replaced::min_content_style`, used by the
   root compute and `compute_atomic_inline_root` alike): a float, `inline-block`, `fit-content`
   or absolutely positioned box holding `<img style="width: 800px; max-width: 100%">` in 300px
   was 800 wide (Chrome 157: 300). An inline picture is fitted the same way only in the content measure of a box being sized to fit its lines (`replaced::sizing_to_fit`: no width known or resolvable); in a box with a width it keeps the size resolved against it and overflows the line (#2445 review: fitted there, the line came out shorter than the picture). Such a measure is cached apart (`AtomicContributions::fitted`). A flex row's min-content contribution of such an item
   (`item_intrinsic_main_contribution`, `FlexItem::is_compressible`) and a grid item's
   min-content and minimum contributions in the inline axis
   (`GridItem::compressed_min_content_contribution`) are now its length `min-width` or nothing,
   floored by its padding and border: a `width: min-content` flex or grid container around one
   was 800 wide (Chrome 0). Pins: `crates/rinch-dom/tests/it/forms_and_tables/compressible_shrink_to_fit_tests.rs`.
23. **`round_layout` rounds a location as an absolute edge** (#2437, commit `c3f95c2d`, fork PR
   joeleaver/taffy-fork#11). Taffy rounded a box's size, border and padding from its cumulative
   position but its location on its own (`round(x)`), so the error in a box's absolute position grew
   by up to half a pixel per nesting level: ten levels of `padding-left: 13.774px` put the innermost
   box at 140 (Chrome 157: 137.66; the exact sum 137.74) and its right edge at 402 in a 400px column.
   The location is now `round(abs) - round(parent abs)`, so a box's rounded absolute position is the
   rounding of its exact one at any depth, and a child never overhangs its parent's rounded edge by
   rounding alone. Eight of Taffy's generated expectations recorded the old parent-relative rounding
   (`align_baseline_child_margin_percent` ×4, `rounding_fractial_input_6`/`_7` rtl ×4: a child at a
   half-pixel offset in a parent at a half-pixel position) and were updated to the absolute-edge
   answer, where each child stays inside its parent. Layout stays whole-pixel; Chrome's 1/64px layout
   units with paint-time snapping is the larger design on #2437. A scroller's exact range reads a
   child as Taffy-placed by the same rule (`paint::scrollbar::rounded_location`). Pins:
   `crates/rinch-dom/tests/it/positioning/nested_fractional_insets_2437_tests.rs`, the fork's `tests/round_location.rs`.
24. **`aspect-ratio` as css-sizing-4 has it** (#1561, #1562, #1570, #1571, commits `77ed3108` and
   `85244a41`, fork PR joeleaver/taffy-fork#12). Taffy derived ratio sizes only from a declared size, moved
   constraints into the wrong axis, and pinned what it derived as definite. Now:
   `Size::maybe_transfer_aspect_ratio` moves a `min-*`/`max-*` through the ratio only into an axis
   whose preferred size is `auto`, at every min/max site (block, leaf, flex with
   `FlexItem::preferred_size`, grid, the root): `width: 100px; aspect-ratio: 2; max-height: 30px` was
   60x30 (Chrome 157: 100x30), and the leaf's ratio floor no longer runs after the clamp or over a
   known height. `CoreStyle::ratio_height_is_content_floor` (a ratio, `min-height: auto`, not a scroll
   container) makes the ratio's height a floor under the content's
   (`Size::maybe_apply_aspect_ratio_except_floor` leaves it unknown to the parent; block, leaf, the
   absolute path and a row flex item apply it with the content), still the children's percentage
   basis when it comes from a known width. A parent still hands a box with a declared width the
   ratio's height as a definite size (a relative span's `top: 10%` resolves against it, #2427); the
   box recognises it (`Size::height_is_ratio_of_width`) and grows past it to its content; a flex item's min-content main size is floored by its
   definite cross size through the ratio. A block's height still unknown once its width is resolved
   comes through the ratio from that width, of the `box-sizing` box, so an inline-block or absolute
   box sized by its content takes its height from it (30x10 around a 30x10 child, Chrome 30x30). A flex
   item's hypothetical cross size with no size of its own comes from its main size after flexing
   (`flex: 1; aspect-ratio: 4` in 400px: 400x0, Chrome 400x100). Pins:
   `crates/rinch-dom/tests/it/block_flex_and_grid/aspect_ratio_1286_tests.rs`.
25. **Block layout places a block-level box by `justify-self` / `justify-items`** (#1985, commit
   `70e9c84b`, fork branch `rinch-justify-self-block`). css-align-3 §6.1: Taffy's block layout read
   neither, so a block child always started. `BlockContainerStyle::justify_items` and
   `BlockItemStyle::justify_self` now reach `generate_item_list`, which resolves them
   (`BlockJustify`: the share of the free inline space put before the box, `0` start, `0.5` centre,
   `1` end; `self-*` against the item's own `direction`; a baseline value starts it, as Chrome 157
   does) for every in-flow box, floats and absolute boxes aside. An aligned box's auto width is
   `fit-content` (its `size_style` width is set to the keyword, so the slot search beside floats
   measures it too). `justify_shift` moves it by that share of the room its non-auto margins leave
   (negative when it overflows, `0` under `safe`), towards the left under `rtl`; an auto inline
   margin takes the space first, so `margin: 0 auto` still centres. An in-flow box's float context
   is shifted with it, so a float inside it avoids the outer floats where it is. The legacy
   `text_align` alignment is skipped for an aligned box. Pins:
   `crates/rinch-dom/tests/it/bidi_caret_and_selection/justify_direction_1995_tests.rs` (Chrome 157).
26. **`justify-self` aligns an absolute box's static position in a block container** (#2541,
   commits `a319a29e` and `37899060` (its test, `tests/abs_justify_static.rs`), fork branch `rinch-abs-justify-self`, fork PR joeleaver/taffy-fork#14). An
   absolutely positioned child with both inline insets `auto` took the content box's start edge
   whatever its `justify-self`. `BlockItem::static_justify` (its `justify-self`, else the
   container's `justify-items`, resolved as item 25's `BlockJustify`) and `static_inline_span` (the
   content box's left and right) now reach `perform_absolute_layout_on_absolute_children`, and
   `static_aligned_x` places the box as css-position-3 §4.1 does: the static-position rectangle
   (the content box) becomes the inset-modified containing block it is aligned in — from the
   rectangle's start to the containing block's end for a start-aligned box, from the containing
   block's start to the rectangle's end for an end-aligned one, the widest span centred on the
   rectangle's centre for a centred one — so an overflowing box spills from those edges, or under
   `safe` starts there (Chrome 157: `justify-self: safe end` on a 450px box in a 400px block
   with `padding-left: 11px` puts it at 0, not 11). `normal` and `stretch` keep the old
   placement; the width is rinch's (`out_of_flow::static_anchor`). Pins: the `abs_*` rows of
   `justify_direction_1995_tests.rs`.
27. **A table's percentage columns resolve against its width less every spacing** (#2333, commit
   `f85df4be`, fork PR joeleaver/taffy-fork#16; the fork's own
   `the_excess_goes_to_a_declared_column_before_a_percentage_one` re-pinned from the old basis,
   161.6, to 160.8). Blink resolves an automatic-layout table's
   percentage column against the table's width less all `n + 1` border-spacings; a grid resolves a
   percentage track against its content box, where the gaps between the columns are. rinch carries
   the outer spacing as the table's padding, so before this only the two outer spacings were left
   out (a 30% column of a 300px table with four columns and a 4px spacing was 88, Chrome 156 84).
   `rescale_table_percent_columns` (`compute/grid/mod.rs`) scales each percentage track of a
   `proportional_column_sizing` grid by `(width - gutters) / width` before the inline track sizing
   with a known width, or before its re-run once the width is known, so every place that resolves
   it against the content width gets the table's basis. A fixed-layout table is unchanged. Pins:
   `crates/rinch-dom/tests/it/forms_and_tables/table_percent_columns_2333_tests.rs`.
28. **A table's outer size in other boxes** (#2403, #2395, #2328; commit `99d66827`, fork PR #15,
   branch `table-outer-size`). An automatic-layout table (`Style::is_auto_layout_table`:
   `proportional_column_sizing` and sized `table_rows`) is never narrower than its columns'
   minimum, whatever box it is in (CSS 2.1 §17.5.2.2), and a table's insets place it without
   sizing it. The grid widens to its columns' minimum also when its parent hands it a width (item
   12 did so only when it resolved its own), and grid placement and the absolute-children code of
   block, flex and grid containers keep the wider of the width they handed and the one returned,
   as item 19 does for heights. `BlockItemStyle`, `FlexboxItemStyle` and `GridItemStyle` gain
   `resolves_own_width`: a flex item's columns' minimum is a floor under its main size in a row
   that no `width`, `flex-basis`, `min-width` (`0` included) or shrinking lowers, and under its
   hypothetical cross size in a column; a block container's intrinsic width asks such an item its
   width, so a shrink-to-fit parent is as wide as its columns. A table (`resolves_own_height`)
   takes no width from `left`/`right` and no height from `top`/`bottom` in the absolute paths; it
   shrinks to fit the room they leave (the area less both insets and its margins), so its content
   wraps there (ten 50px boxes between `left: 10px` and `right: 10px` of 300px: 280 wide).
   rinch now hands an auto-width table's `auto` width to Taffy as `auto` (it was `fit-content`)
   with `item_is_table`, so a block parent hands it no width and the grid shrinks it to fit, while
   a flex or grid parent stretches it. Chrome 156: a `width: 100px` table of a 300px column is
   300 as a row or column flex item, a grid item, an absolutely positioned box and inside an
   inline-block, float or absolute box (all 100 before); an auto-width table is 800 as a column
   flex item or grid item in 800px (it was its content's width); two 30px rows between `top: 10px`
   and `bottom: 10px` of a 300px box are 60 tall (280). Pins: the fork's
   `tests/table_outer_size.rs` and `crates/rinch-dom/tests/it/forms_and_tables/table_outer_size_tests.rs`.
29. **A fit-content flex container's items resolve their percentages against its width** (#2392,
   commits `4a6a6e73` and `20e46064`, fork PR joeleaver/taffy-fork#17). A flex container whose width comes from its
   content and is not handed to it (a float, a grid item aligned to its start) sized itself with its
   items' percentages behaving as `auto` (css-sizing-3 §5.2.1), as Chrome does, and then laid the
   items out against no width, so `width: 50%` and `flex-basis: 50%` took the content's width: a
   float holding two `width: 50%` items "alpha beta" and "gamma delta" was 177 x 20 with items 79
   and 98, where Chrome 157 makes it 176.88 x 40 with 88.44 each. When an in-flow item has a
   percentage width, min or max width, row flex basis or margin, or the container a percentage
   column gap (`percentages_resolve_against_width`), `compute_flexbox_layout` now takes the width
   first, `min(max-content, max(min-content, room))` from its own min- and max-content widths asked
   through the cache (`compute_child_layout`; a width-only question skips the branch), and lays
   out at it. A full flex pass at the room in its place (the first version) laid nested levels out
   at ever more sizes: float > flex > `width: 90%` item nested 12 deep took 18 s in a debug build
   (review of #2611); the measures per level are now constant
   (`nested_percentage_floats_measure_linearly_in_depth`). Not an item's percentage
   padding: the item resolves that against the size it is handed, and its cache, keyed without
   that size, answers the second pass with the first's (it stays 0 there, Chrome 10% of the final
   width). An absolutely positioned box, `inline-flex` and `width: fit-content` were already
   right: their width is computed before they are laid out. Pins: the fork's
   `tests/fit_content_flex.rs` (three shapes) and the `_2392` tests of
   `crates/rinch-dom/tests/it/block_flex_and_grid/fit_content_flex_tests.rs` (Chrome's numbers).
30. **A table's handed height holds its captions; rows grow for baseline-aligned cells** (#2596,
   #2598; commits `1a9fe737`, `f1a3c1a1`, `31be5276`, `b76ecd84` and `4fe4d315`, fork PR joeleaver/taffy-fork#18, branch
   `table-caption-baseline-2596-2598` on `rinch-patch` `20e46064`). A height a parent imposes on a
   table from outside (a stretch, a flexed size, or one it measured from the table, as an
   absolutely positioned box's) is the table wrapper's, captions included; the table's own
   `height`, min and max heights and flex basis are its table box's, the captions outside (CSS
   2.2 §17.4; Blink takes the captions out of the wrapper's size and then applies the table's own
   limits to what is left). The parent says which: new `LayoutInput::known_height_is_outer`
   (in the cache key; `perform_child_layout_with_outer_height`), set for a table only, by the flex final layout
   (`FlexItem::cross_is_outer` for a stretched or measured cross size, `main_is_outer` for a
   measured or flexed main size, false only when the item's own min height raised it or it is its
   own basis; since item 46 a column's main size is always the wrapper's, and `main_is_outer` is gone), grid item placement (a stretch) and the block, flex and grid absolute paths (a
   measured height). A stretched or measured height reaches the table unclamped, since the table
   applies its own limits to its box; in the flex main axis Chrome clamps the wrapper by the max
   first (a column of 200 with `flex-grow: 1; max-height: 80px`: 80). `compute_grid_layout` then shares the
   handed height less the caption rows, clamped by the table's own content-box min and max
   (`size_table_rows`' `wrapper_height`). Chrome 156, a 13px caption over rows of 27 and 19, 3px
   spacing, 2px border: 72 as a row or column flex item and absolutely positioned (85 before);
   stretched to 200, rows sharing 174 by 27 : 19; stretched to 120 under `max-height: 80px` 93;
   stretched to 100 over `min-height: 100px` 113; `flex: 0 0 100px` in a column 113; `height:
   100px; flex: 1 1 0` in a 100px column 100 (113 before; the first version of this commit
   compared the handed height with the table's own and got four of these wrong, and the second
   called a height its own max had held the table's own: 93 where Chrome stretches a table to 85
   under `max-height: 80px`, 78 where it measures 72 under `max-height: 65px`). The flag is in the
   cache key because a row flex container's baseline pass lays a table out at the size its final
   layout then asks for, without the flag (`a_baseline_aligned_table_is_laid_out_as_its_wrapper`). And
   `Style::table_row_baseline` (rinch sets it on a cell aligned by its row's baseline and on a
   block in an anonymous cell, `apply_table_style`) makes `size_table_rows` measure the cell in
   its column with no height (`GridItem::table_row_baseline_extent`) and grow its row to the
   lowest first baseline plus the deepest extent below its own baseline of a span-1 cell (Blink's
   `RowBaselineTabulator`); a spanning cell gives its first row its baseline only, and a span-1
   cell alone in its row among such cells is not measured (it needs no more room than its own
   height, and a `display: table-cell` box is `vertical-align: baseline` by default). That
   measure is a full layout of the cell at no height, so it has a cache slot of its own
   (`Cache::get_table_baseline`, `LayoutPartialTree::table_baseline_cache_get`): kept in the
   node's one final-layout slot, it evicted the cell's final layout on every compute of its
   table, each nesting level laid its cells out twice, and a relayout that changed nothing cost
   45,046 measure calls at depth 12 (0 now, and a first layout grows linearly with the depth). A
   stretched cell is measured with `SizingMode::ContentSize`, so its `height` (`min_size`) is a
   minimum on the row and does not deepen it (Chrome 156: 75, not 90). An empty cell takes no
   part, as in rinch's `align_row_baselines`. Chrome 156: the issue's row is 70 (55 before), a
   Meyer-reset email header of a 40px logo beside 22/28 text 46 (44). Not modelled: a
   block-container cell with a `height` above its content and no line takes its baseline at the
   bottom of that height (Taffy's block layout clamps to `min_size` in either sizing mode;
   Chrome uses the content's bottom). Pins: the fork's `tests/table_captions_and_baselines.rs`,
   `crates/rinch-dom/tests/it/forms_and_tables/table_caption_outer_height_2596_tests.rs` and
   `crates/rinch-dom/tests/it/forms_and_tables/table_row_baseline_growth_2598_tests.rs`.
31. **A grid's absolute child is sized in its area less its insets** (#2377; commit `d93e6685`,
   fork PR joeleaver/taffy-fork#19, branch `abs-grid-insets-2377`). An absolutely positioned
   child of a grid container has its grid area as its containing block (css-grid-1 §9.1), so its
   `auto` width shrinks to fit in the area less its margins **and its insets**, a missing inset
   counting as zero (CSS 2.1 §10.3.7), and `fit-content`/`stretch` resolve against that room.
   `align_and_position_item` took the insets out for a table only (#2403); it now computes the
   room once (`item_room`) for every absolute item and uses it for the keyword resolution, the
   two-inset size, and the measure and layout. An in-flow item keeps the area less its margins.
   This lets rinch leave a grid's absolute children to Taffy (`out_of_flow::fit_in_layout_parent`
   used to bake `fit-content(<px>)` from the whole grid's padding box, which only Taffy can
   narrow to the area). Chrome 153: `grid-column: 2; left: 5px; margin: 0 17px 0 23px` in a 308px
   area is 263 wide (268 before). Pins: the fork's `tests/abs_grid_area_room.rs`
   and `crates/rinch-dom/tests/it/positioning/abs_grid_area_2377_tests.rs`.
32. **Replaced items: a grid's `normal` is `start`; a row measures them with its width** (#2700,
   #1280; commits `bab141f8`, `1553ab1c` and `6e4523b9`, fork PR joeleaver/taffy-fork#21, branch `fix-2700-replaced-items-v2`).
   New `Style::normal_aligns_as_start` (`GridItemStyle::normal_aligns_as_start`): a grid item whose
   `justify-self` and `align-self` are `normal` — set on neither it nor its container — is laid
   out as `start` in both axes, as a replaced element is (css-align-3 §6.1), in `GridItem::new`
   and in the final alignment (an absolutely positioned item keeps the old fallback). For that the
   container's `align-items`/`justify-items` reach `place_grid_items` as `Option`s, and rinch maps
   `align-items: normal` to `None` (it was `stretch`, which Taffy could not tell from an explicit
   one). rinch sets the flag for `replaced::measures_aspect_ratio`'s elements while they are
   replaced boxes (`replaced::normal_aligns_as_start`), not for a text control, which is
   `item_is_replaced` too and still stretches in a grid (Chrome 157), nor for an `<img>` whose load
   failed or that has no `src` and has `alt` text: Chrome lays those out as ordinary boxes, which a
   grid stretches (300x200 in a 300x200 grid). `sync_img_placeholder` rewrites the Taffy style when
   a load lands and changes the answer (loading to failed, failed to loaded). And a flex
   item with `item_is_replaced` is measured, for its flex base size and its automatic minimum size,
   with the container's definite main size as its parent's main size: its percentage padding
   resolves (it counted 0 in a row) and so does its `max-width: 100%`, so rinch's measure answers
   its natural size clamped through them with its ratio, and does not compress its min-content
   size (`replaced::contribution`). Only an item whose size, min or max size, padding or border
   is a percentage: the main size is in the measure cache's key, and a picture
   of length sizes was measured again whenever its row's width changed (`prepare_2633_tests`,
   five 24px icons in flex rows: 25 measure calls at a first show where the baseline is 20). Chrome 157, an 800x400 picture in 317px: `max-width: 100%;
   padding: 7%` in a row 361.375 wide (317 before), stretched to 153px tall 261.625 (306), in a
   grid 361.375 (317), `width: 203px` in a 153px grid 101.5 tall (153). Any other flex item keeps
   an unset main axis, as upstream. Pins: the fork's `tests/replaced_items.rs` and
   `crates/rinch-dom/tests/it/images_and_svg/replaced_items_flex_grid_abs_2700_tests.rs`.
33. **Named grid lines resolve as css-grid-2 §8.3 counts them** (#2717; commits `6b6efe5d` and `c1b43f9a`,
   fork PR joeleaver/taffy-fork#22, branch `fix-2717-named-lines`). In `compute/grid/types/named.rs`:
   a negative index past the named lines (`a -3` with two `a` lines, or `nosuch -N`) counts on
   into the implicit lines *before* the explicit grid, where both fallbacks had a sign error that
   put the line inside the grid; `span <name> N / <line>` counts back from the end line, nearest
   first (it took the first matching line from the start); both span forms read a negative line
   as the spec numbers it (`-1` is the last explicit line; it was read one line early); and a
   forward span from a line already past the explicit grid counts the implicit lines after that
   line. `find_line_index` and `find_span_line` work in positions counted from the first explicit
   line (the lines before it are `0, -1, …`), and `grid_line_at` turns one back into a
   `GridLine`. And `compute_grid_size_estimate` resolves an item's names before it counts its
   lines (it ignored named lines): an item a name puts in an implicit column before the grid, and
   auto-placed by its row, widens the implicit grid at its start, so the placement cursor starts
   there and the item takes the first free row (it was moved down one). Chrome 153: `span m / e` with `[s] 97px [m] 213px [m] 71px [e]` is the third
   column (it was the second and third); `grid-row: bar -1` with no `bar` is an implicit row
   before the grid (it was row 2). Pins: the fork's `named.rs` unit tests and
   `tests/named_lines_before_grid.rs`, and `crates/rinch-dom/tests/it/block_flex_and_grid/grid_named_lines_2704_tests.rs` (`c07`, `c09`, `c25`, `k01`–`k11`).

34. **A node costs 296 bytes in the tree, not 1,432** (fork PR #27; commits `65b434e9` and
   `0ff38d82`). Taffy's node slotmap was 12.0 MiB of the text page's 134 MiB heap and 24.0 MiB
   of the 4000-block editor's 111.5 (`examples/mem-probe`, dhat): every node's slot held a
   592-byte `Style` and a 648-byte `Cache` inline, and the slotmap grows by doubling (the editor's
   10,407 nodes sit in 16,384 slots). Two changes, neither moving a layout nor a public type:
   - **The measure cache's sixteen entries grow as they are filled.** They were a
     `[Option<CacheEntry<Size<f32>>>; 16]`, 512 bytes in every node; they are a `Vec` now (an
     `ArrayVec` without an allocator), and `CacheKey` is 4-byte aligned (20 bytes, was 24).
     Entries are filled only at the clock cursor, which walks the slots in order from the first,
     and only `clear()` empties one, so until all sixteen are full the filled ones are exactly the
     first `len`: a push fills the slot the array did, and every hit, miss and eviction is the
     array's (item 6's eviction is unchanged; `measure_entries_answer_as_the_fixed_array_did`
     runs both through 20,000 random measures, lookups and clears, slot for slot). `clear()` keeps
     the allocation. Measured, almost nothing is kept: 34 KB of entries at the end of the editor
     scene, because rinch's blocks and IFC roots are laid out, not measured by size. `Cache` is
     144 bytes (was 648).
   - **A node holds its style boxed, and the default style not at all** (`StoredStyle`,
     `src/tree/stored_style.rs`). `None` is `Style::DEFAULT`, read from the tree's one copy (a
     `static` cannot hold a `Style`: it is not `Sync`, as a length can point at a calc value);
     otherwise a `Box`, which `set_style` overwrites in place, so a restyle does not allocate.
     rinch gave every **text node** a Taffy leaf with the default style, detached from Taffy's
     tree when it is an IFC member (as they all are on the text page and in the editor): 3,000 of
     the text page's 6,004 Taffy nodes and 5,121 of the editor's 10,407, which then held 8 bytes
     of style each. (Since 2026-12-03 text inside an IFC has no Taffy node at all:
     `memory.md`, "Text inside an IFC has no Taffy node".) Elements pay a box (608 bytes with its header) beside the slot, outside the
     slotmap's doubling.

   `size_of::<NodeData>()` is 344 with the fork's default features (pinned by its
   `a_node_is_small_until_it_holds_a_style_or_measurements`, and `Cache`'s 144 by
   `the_cache_holds_its_measure_entries_out_of_line`); rinch builds without
   `content_size`, so in rinch's build a `Layout` is 76 bytes, the `Cache` 128 and
   `NodeData` 296, a 304-byte slot (dhat on `mem-probe --nodes 5000`: 69,632 slots in
   21,168,128 bytes; `memory.md`, "What Taffy holds per node"). Measured with the probe (release,
   software renderer, end of the scene): text heap 133.6 → 126.2 MiB, Taffy's share 12.0 →
   4.7 (slotmaps 3.0, boxed styles 1.7); editor heap 110.3 → 95.3 MiB, Taffy's share 24.0 → 9.0
   (slotmaps 6.0, boxed styles 3.0). Left: the two `Layout`s (92 bytes each) in every slot, the
   slotmap's doubling, and the node contexts (`NodeContext` is 144 bytes in Taffy's
   `SparseSecondaryMap`: dhat puts 1.3 MiB on the text page and 2.5 in the editor at its main
   insertion site, `ifc/setup.rs`'s `setup_inline_formatting_contexts`; a text node's `TextMeasure`
   (`build_text`) also kept a copy of its text). Since then the context is 16 bytes and names
   its DOM node (`memory.md`, fix table, "Taffy's node contexts").
   Rinch's own way out of most of the rest would be no Taffy node at all for an IFC member,
   which nothing lays out; that has since landed (#3165, `text_leaf.rs`).
   None of what is left reaches rinch since stage 4 of `docs/design/taffy-own-storage.md`, which
   holds each box's state in rinch's own layout tree instead of a `TaffyTree`.

35. **Nodes of equal style share one allocation** (fork PR #29, commits `b1cd8c1d`, `8bd376ea` and `5a8b656a`). After item
   34 every element still held its own boxed `Style` (608 bytes with its header), and a list or
   tree repeats a handful of styles over thousands of nodes. The tree now keeps a `StyleTable`
   (`src/tree/stored_style.rs`): every style a node holds, once, behind an `Rc`, found by a hash
   of the fields that most often differ (display, position, box sizing, float and clear, sizes,
   insets, margins, padding, border; no `f32` field, as `0.0 == -0.0` with other bits) and
   matched by `==`. A node given a style equal to one held takes another reference; a style
   leaves the table when its last node lets go (`remove`, `set_style`, `clear`), removed by
   pointer so a style unequal to itself (a NaN) is released too. A style only one node holds is
   rewritten in place and goes back into its bucket (one style inline; with `std` the map is a
   `HashMap`, which rehashes in place; with `alloc` only a `BTreeMap`), so a restyle still does not allocate (`tests/style_sharing_allocations.rs`,
   a counting allocator: 0 allocations in 4,000 restyles). `TaffyTree::clone` re-interns into
   a table of its own, and a cloned `StoredStyle` is a copy outside any table (a style shared
   between two trees would be counted by neither).
   `NodeData` keeps its size (296 bytes in rinch's build). No layout moves: `style(node)` is a style equal to the one set.
   Measured in `memory.md`, "Taffy shares equal styles".
36. **The rounded layout is computed when it is read** (fork PR #30, commits `3079ce65` and
   `02d4ac22`). A node kept two `Layout`s (76 bytes each in rinch's build): the unrounded one
   and the rounded one `round_layout` wrote after each compute. The rounded one depends only on
   the unrounded one and the parent's rounding origin (its unrounded location summed from the
   compute's root; item 23's location is `round(cumulative) - round(parent's)`), so `NodeData`
   now keeps that origin (`parent_rounding_origin`, a `Point<f32>`), written by a walk at the end
   of `compute_layout_with_measure` / `compute_layout_with_block_measure` when rounding is on,
   and `TaffyTree::layout` returns the rounded layout computed from the two, **by value**
   (`TaffyResult<Layout>`, was `&Layout`; rinch's three readers dropped a `*` or `.copied()`).
   The arithmetic is the old `round_layout`'s, now the public `rounded_layout` and
   `rounding_origin` that `round_layout` itself calls. A detached node keeps serving its last
   layout, as neither input changes. Two reads differ, neither reached by rinch: a tree
   computed with rounding off and read after `enable_rounding()` with no compute between used
   to read the rounded layout stored by the last rounded compute (or an empty one) and now
   rounds the new unrounded layout from the origins of that last rounded compute (zero if none
   ran); and `compute_sizes_with_block_measure`, which does not record origins, used to leave
   the last rounded layout readable where it now reads the sizes pass's (a `display: none`
   node's, zeroed). Rinch never toggles rounding and never calls that method.
   `NodeData` is 224 bytes in rinch's build (was 296), 264 with the fork's defaults (was 352);
   the size pin now runs (its old gate, `not(detailed_layout_info)`, was never met in the test
   build, as the test helpers turn the defaults on). Measured in `memory.md`, "The rounded
   layout is computed when read".
37. **A node that places floats in its block context is laid out afresh there** (fork PR
   #31, commit `53230e33`, #3339). A block in normal flow holding a float that leaves it was
   answered from its cache whenever its parent laid out again with the block itself clean (a
   later text write, a colour restyle): the cache holds its size but not the floats it places
   in the block formatting context, so the float was left out and the blocks after it were
   placed as if it were not there. `Cache::places_floats` records whether the node's last
   compute in a block context placed floats there (`BlockContext::has_placed_floats`, the
   context's float extent is finite), taken after each uncached compute in one; `Cache::clear`
   forgets it, as the next compute is uncached and records it again. `TaffyView::compute_child_layout`
   and rinch's `LayoutView::compute_child` lay such a node out afresh in a block context, as
   they do one beside floats: the block holding the float and its block ancestors up to the
   context's root. A box that loses its float is cached again. The flag sits in the cache's
   padding (`BoxLayoutState` stays 216 bytes). `tests/float_cache.rs` and
   `cache::tests::clear_forgets_placed_floats` pin it in the fork, and
   `float_text_write_3339_tests` and the #3313 oracle (whose floats leave their parents again)
   in rinch.

38. **Each level of a deep tree holds less stack** (fork PR #33, commits `29336d35` to
   `42b3a0c7`, #3177). Layout recurses once per level of nesting, and Taffy's recursive
   functions held every local of a level on the stack while the levels below were laid out:
   in a debug build a nested flex box cost 11.7 KB of Taffy frames (`compute_flexbox_layout`
   1,632, `compute_preliminary` 4,624, `determine_flex_base_size` 5,424), a block 17.9 KB and
   a grid 28.3 KB, so 140 nested flex boxes overflowed a 2 MiB thread. Each recursive function
   is now a spine that keeps only what is live across the call into the level below; the rest
   of a level's work is in `#[inline(never)]` helpers that return before it (item 39 lets a release
   build inline the ones that run once per child again). Pure code motion,
   with the large files split along the way (`flexbox/{absolute,base_size,container,cross_size,main_size}.rs`,
   `grid/{container,item_alignment,item_layout,passes}.rs`, `grid/track_sizing/*`,
   `grid/types/grid_item/contributions.rs`, `block/{absolute,container,context,float_items,in_flow,intrinsic}.rs`). rinch's per-level numbers,
   before and after, are in `paint-and-damage.md` ("Stack depth of layout, paint and hit testing");
   `tests/deep_nesting_stack.rs` lays out 100 nested containers of each kind on a 1 MiB stack.
39. **The per-item helpers are inlined again in a release build** (fork PR #35, `89c25372` and `50b2f456`,
   #3566). Item 38's `#[inline(never)]` helpers made each child of a container a few calls,
   and rinch's relayout benchmarks ran 3.6–6.4% more instructions. The helpers that run once
   per child (block's in-flow input, insets, float hand-off and placement; flex's base size,
   hypothetical cross size, intrinsic contribution and absolute-child helpers) are `#[inline]`:
   a debug build never inlines, so its frames are unchanged. Block's content-based width and
   hidden-children pass are `#[inline(never)]`, so that a release build no longer folds them into
   `compute_inner` (1,088 bytes a level with them, 560 without), which more than pays for the
   inlining. `Rect::map`, `Rect::zip_size` and the `ResolveOrZero` impls are `#[inline]`, since
   resolving each item's padding, border, margins and insets had become calls. The rule is in
   the fork's `compute/mod.rs`; the numbers are in `paint-and-damage.md` ("Stack depth of layout
   and paint").
40. **`flexbox.rs` split, and the flex final layout's per-item helpers inlined** (fork PRs #36
   and #37, rinch #3595). The 2,527-line `flexbox.rs` moves, unchanged, into
   new modules, `flexbox/{setup,lines,flexible_lengths,alignment,final_layout,balance}.rs`, and the
   existing `flexbox/cross_size.rs`. The move changed how the crate falls into codegen units, and a release build
   then inlined block's `perform_final_layout_on_in_flow_children` into `compute_inner` (496 →
   1,384 bytes), whose frame absolutely positioned and floated children pay too (1,584 → 2,480
   and 2,320 → 2,527 bytes a level); it is now `#[inline(never)]`. `final_item_layout_input` and
   `place_flex_item` are `#[inline]`: 0.36–0.43% fewer instructions on the four `list_500`
   relayout benchmarks, no level's frame larger. Fork PR #36 fixes the fork's "Generated Test
   Freshness" check, red since item 23: the generator still rounded a location parent-relative,
   so regenerating wrote item 23's eight hand-updated expectations back.
41. **Grid's and float layout's long files split, and their per-item helpers measured and kept
   out of line** (fork PRs #38 and #39, rinch #3595). The code in `grid/placement.rs`,
   `grid/explicit_grid.rs`, `grid/types/named.rs` and `float.rs` moves unchanged into modules,
   so every file under `compute/{grid,block}` and `float` is under 700 lines. The unit tests go to
   their own files, `GridLineNames` goes to `named/line_names.rs`, and the float slots and the
   floats' intrinsic width go to `float/{slots,intrinsic}.rs`. The split moved no frame by more
   than a byte and no benchmark by more than 0.01%.
   #38 also made six grid and float per-item helpers `#[inline]`, and #39 put them back to
   `#[inline(never)]`, because the instruction gain did not hold. Grid's measuring and lay-out
   helpers make a release level of nested grids 55 bytes smaller, and the float helpers a level
   of floats 48 bytes smaller. But the 430-card grid benchmark ran 0.34% fewer instructions on
   develop `4e0d9d70` and 0.21% more on `d918a90d`, and inlining only the float helpers, which
   that benchmark never calls, moved it by 0.51%: codegen layout, not work saved. The other
   per-item helpers grow a level's frame when inlined, and stay out of line too:
   - `place_grid_item`: grid +6%.
   - `resolve_grid_item`: grid +13.6%.
   - `float_avoiding_placement`: block +8%.
   - The four absolutely positioned helpers: absolutely positioned +5%.

   The fork's `compute/mod.rs` keeps the rule and these numbers. The table is in
   `paint-and-damage.md` ("Stack depth of layout and paint").

42. **The helpers the flex and block spines call to lay children out kept out of line** (fork PR
   #39, rinch #3623). Flexbox's `perform_absolute_layout_on_absolute_children` has one caller,
   the spine `compute_preliminary`, and had no inline attribute. In some rinch builds the
   optimizer inlined it, and the spine's frame grew from 328 to 1,032 bytes on every flex level,
   whether or not the level had an absolutely positioned child. A release level of nested flex
   boxes then took 1,775 to 1,919 bytes instead of 1,087, depending only on unrelated code
   elsewhere in the binary. It is now `#[inline(never)]`. So is every other helper that a spine
   calls once and that lays children out: block's `lay_out_absolute_children` and
   `content_based_outer_width`, and flexbox's `determine_flex_base_size`,
   `determine_container_main_size`, `determine_hypothetical_cross_size` and
   `calculate_children_base_lines`. These were out of line in every build measured, and are now
   kept there by attribute. On develop `d918a90d`:
   - **Stack:** flex goes from 1,775 to 1,103 bytes per level. Block, floats and absolutely
     positioned boxes take 16 bytes less (1,920, 2,304 and 1,568), and grid and paint are
     unchanged.
   - **Instructions:** the relayout benchmarks run 0.01-0.12% more, the cost of a call per
     container.
43. **The sizing keywords on `min-*`/`max-*`** (fork PR #40, rinch #1275 #3820). 0.14's
   `min_size`/`max_size` are `LengthPercentageAuto`, with no keyword to carry, so rinch laid
   `min-height: min-content` and the rest out as `auto`. They are `Size<Dimension>` now, and a
   keyword is resolved where the parent sizes the child, as css-sizing-3 §5 and each layout spec
   do for `width`/`height` (`compute/common/sizing_keyword.rs`: `resolve_min_max_keyword`,
   `with_own_stretch`): `min-content`/`max-content` are the child's content size measured under
   that available space, `fit-content` under the stretch room, `stretch` the room itself; in
   the block axis a content keyword is the content height at the used width. Block in-flow,
   float, intrinsic contributions and absolute children (`compute/block/min_max_keywords.rs`),
   flex base and cross sizes, grid item contributions and alignment
   (`compute/grid/item_alignment/min_max_keywords.rs`), flex absolute children, and a root
   block (`compute_root_layout`) resolve them; a node's own `stretch` is resolved from its
   `parent_size` less its margins, and an absolutely positioned node's insets (block, flex and grid
   containers and leaves). In an intrinsic contribution (a shrink-to-fit parent measuring a
   block child) `stretch` is no constraint: it counts as `auto` there, as in Chrome. A grid item's **minimum
   contribution** takes the `min-width` keyword only: Chrome 159 does not grow flexible rows for a
   `min-height` keyword (the item overflows its area), though it does for a length. Pinned by
   `tests/min_max_sizing_keywords.rs` (16 tests, Chrome 159's numbers; each fails without the
   change it pins) and by rinch's `tests/it/block_flex_and_grid/min_max_sizing_keywords_tests.rs`.
44. **The edges of item 43** (fork PR #41, rinch #3824), each Chrome 159's answer. A block
   child's `stretch` height, min or max height keeps a margin that **collapses through its
   parent** (an edge with no padding or border, the parent not a formatting-context root):
   `LayoutInput::block_stretch_ignores_margins`, set by the block container and in the cache
   key, whose flags are now one byte so the key stays 20 bytes. An absolutely positioned child
   with **both insets `auto`** on an axis stretches over the room its static position leaves:
   in a block container from the static position to the containing block's far edge, in a flex
   container from the edge its alignment puts it at, or the widest centred span
   (`compute/flexbox/static_edge.rs`, which placement shares); `with_own_stretch` leaves such an
   axis to the parent. (Rinch bakes the same room for a box whose containing block is further
   up: `out_of_flow/static_anchor.rs`.) A grid item's **definite size is clamped by its min and
   max sizes** in its minimum contribution, so `height: 100px; max-height: 40px` makes an
   `auto` row 40. Pinned by `tests/min_max_sizing_keywords_edges.rs` (7 tests, 5 failing
   without the change) and rinch's `min_max_sizing_keywords_edge_tests.rs`.

45. **An absolutely positioned grid item is laid out at its clamped size** (fork PR #42,
   rinch #3844). An absolute grid item sized by measuring it was laid out at the measured size
   and clamped by its min and max only after, so a `min-height: stretch` flex column laid its
   content out at the content's height (a `justify-content: flex-end` box at 0 in a 300px box;
   Chrome 159, and Taffy's block and flex containers, put it at 280). The measured size is
   clamped before layout now (`compute/grid/item_alignment.rs`), except a table's measured
   height, its wrapper's with the captions, which the table's own min and max apply to its
   table box, as in the block container. That exception (`f3398f7a`) changes no geometry, and
   no test can pin it (#3856): clamping the measured height by its max and then its min never
   raises it (measured with no height handed to it, the table grows its table box to its own min
   height, so that height is at least the min plus the captions), and a table laid out at any
   outer height up to its measured one lays itself out exactly as at its measured height, since its rows are
   never shorter than their content and its own min height still holds its table box. Laying
   it out at a height of 1 instead changed none of 26 shapes (max and min heights, caption
   sides, percentage rows and captions, borders, wrapping cells, `min-height: stretch`), in a
   grid as in a block. Its `stretch` heights were wrong in another way (#3857, item 46). **#3845 needed no change:** an absolute flex child's
   `stretch`/`fit-content` room is the bare keyword's, `safe` or not
   (`flexbox/static_edge.rs`), which is Chrome 159's: under `align-self: safe center` it sizes
   the child in the centred room and only then starts one that overflows at the start edge.
   Pinned by `tests/abspos_stretch_room.rs` (4 tests, the 3 grid ones failing without the
   change) and rinch's `abspos_stretch_room_3844_3845_tests.rs`.
46. **Whose a table's height is** (fork PRs #43 and #48, rinch #3857 and #3869). In Chrome 159:
   - A length or percentage `height`, `min-height` or `max-height` is the table box's; the captions
     come on top. A `stretch` one is the room the *wrapper* fills, captions included. A content
     keyword is the content's. The min wins over the max.
   - **Except in a column flex container** (in flow), where the item is the wrapper: its flex base
     size is the table box at its `height` or `flex-basis` (a `stretch` one too) plus the
     captions, and every min and max holds the wrapper.
   - In a grid, a table with a definite `height` contributes its outer size to its row, whatever
     the row's fixed limit. One with only a `min-height` contributes that length as it stands to a
     flexible row, captions left out.

   Taffy gave them all to the table box, so a 300px box held a 335px `height: stretch` table under
   35px of captions, and a block ignored the keyword. The fix, in three parts:
   - **The table applies its own heights, and is told whose each is.** `size_table_rows` takes a
     `TableHeight`: the height, min and max, each marked with whether it holds the captions
     (`table_box_height`, `compute/grid/table_rows.rs`). A height from the parent holds them when
     `LayoutInput::known_height_is_outer` says so. A `stretch` min or max holds them, and so does
     one the embedder resolved to a length itself, which `TableRows::wrapper_heights` says: rinch
     bakes an out-of-flow box's and an `inline-table`'s `stretch` whose containing block is not
     its Taffy parent, and the length alone looked like the table box's.
   - **A column flex container applies them instead**, to the wrapper, and says so with
     `LayoutInput::parent_applies_height_styles`, on its measures and its final layout. The table
     then ignores its own min and max. A definite base size is measured (the table at that height,
     captions added), and the table's rows and captions are a floor under its main size.
   - **A measure that read the parent's height is keyed on it.** A measure entry is found by the
     parent's *width* (upstream #911): most parents resolve a child's percentage heights and hand
     them over as known ones. A table resolves its own, and so does any container its min and max
     height, so a `max-height: 50%` one kept the size it had under the parent's old height.
     `Cache::store` now takes `reads_parent_height` (`compute::reads_parent_height`, from the
     style: a percentage or `stretch` min or max height, or `height` where the node applies it),
     a bit in the entry's key that makes a lookup compare the parent's height too. Any other
     node's entries are found as before.

   Four smaller things in Chrome 159 go with it (fork PR #48 again):
   - **A table's first baseline is its first row's** (`table_first_baseline`,
     `compute/grid/item_layout.rs`): the line its cells are aligned on, or else the bottom of its cells'
     content (its own less their smallest bottom padding and border), or its top if it has no cell
     (item 48). Captions are passed over; with no row it is its wrapper's bottom.
   - **A percentage or `stretch` min size is zero, not `auto`, while a grid's tracks are sized**, so
     a `min-height: 100%` item does not grow a `1fr` row to its content. Any item, both axes.
   - **A content keyword min or max height is measured without the parent's height**, so the box's
     own `max-height: 40%` does not hold the content that `min-height: min-content` stands for.
   - **An in-flow grid item with an auto margin is not aligned in that axis**, with room left for the
     margin or not: larger than its area, it starts at the area's start, where `center` or `end` put
     it before a scroll container's reach (`align_item_within_area`, `compute/grid/alignment.rs`).

   A parent does not clamp a table's own `height` by its min and max; the table does, and is
   measured at it to get its wrapper's height. One with no cell and no caption is a leaf, and `compute_leaf_layout`
   applies its min and max heights in every sizing mode, its height known or not
   (`CoreStyle::applies_own_height_limits`): a row measures it with none, and a `min-height` only
   its final layout applied made it overflow the row. A row flex container also measures a `height:
   stretch` table it does not align with `stretch`, to place it at the height its own max leaves.
   Pinned by `tests/table_stretch_captions.rs`, `tests/table_height_provenance.rs`,
   `tests/grid_auto_margin_overflow.rs`, a `tree::cache` test, and rinch's `forms_and_tables/table_stretch_captions_3857_tests.rs` (349 Chrome cases)
   and `table_height_provenance_3869_tests.rs` (Chrome's answers before and after a relayout,
   each relayout equal to a fresh layout).
47. **`flex-basis: content`, items over a flexible track, and a flex box's own `stretch` limits**
   (rinch #3944, fork branch `sizing-3944`). All as Chrome 159:
   - *`flex-basis: content`* (css-flexbox-1 §7.2.3): the item's main size property is not its size,
     so its `auto` cross size is not that one through its ratio, and a column gives it its content's
     height as its contribution. In a row its contribution is still the `width`'s (§9.9.1), so a row
     sized by its content, at a min- or max-content width or fitting it, does not read it from the
     basis (`FlexItem::basis_ignores_width`), and a `min-content` or `max-content` width is measured
     as such: a floated row around `flex: 0 1 content; width: 150px`
     is 150 wide whatever the item holds.
   - *A ratio is of the `box-sizing` box* (css-sizing-4 §5.1) where a flex item's cross size gives its
     main size or the reverse, and where a block container's known size gives the other: padding and
     border used to be multiplied too (`FlexItem::main_through_ratio`, `cross_through_ratio`).
   - *Minimum contributions of grid items* (css-grid-1 §11.5): an item over a flexible track counts
     with its minimum contribution (automatic minimum 0). So does every item, in a grid at its min-
     or max-content width too: the spec has "limited" min- and max-content contributions there,
     Chrome has none, and both steps are gone. A `min-width: 0` item holds no track of a
     `min-content` grid; in a `max-content` one the tracks grow to their limits (§11.6). Whether an
     item spans an `auto` or a flexible track is asked of its own tracks, not the grid's. An item
     whose size is `min-content` or `max-content` has its content as its minimum, over a flexible
     track too. A
     `min-height` keyword is no minimum contribution (padding and border are), nor is it `auto`. A
     percentage track of a grid with no size yet counts as an `auto` one. Whatever an item's minimum
     is, padding and border are the least it contributes.
   - *Growth limits* (css-grid-1 §11.5 and §11.5.1): an item that contributes nothing still makes its
     track's infinite growth limit finite (`GridTrack::plan_growth_limit_increase`), in the step for
     items of one track and in those for spanning ones. A row of empty items kept an infinite limit
     and took a share of a sidebar's height that the row beside it had room for. A `fit-content()`
     track shares a spanning item's growth up to its argument, where it was left out, and the
     argument does not hold the item's minimum. An empty cell of a table, whatever it spans, says
     nothing of its columns, whose limits stay infinite: they take a cell's space before a column of
     a set width does.
   - *The fr size of a grid sized by its content* (css-grid-1 §11.7.1) takes an item's outer
     max-content contribution: its margins count, and a row's item is as tall as at its columns'
     width (`expand_flexible_tracks` measured it with neither).
   - *Which height the rows are sized against* (`passes.rs::size_rows_at_final_height`). They are
     sized with no height first: percentages count as `auto`, a `min-height` stretches `auto` rows and
     a `max-height` holds the grid but no row. All are sized again at the grid's final height where that
     height is not simply their content's: where a row or row gap is a percentage; where `fr` rows
     depend on it (a `max-height` less than the rows, or flex factors that sum to less than 1); where
     the parent gave the grid another height than its content's; and where the height is definite.
     A `max-height` that only holds the grid's own content is such a height only where the width of an
     item, as the columns measure it, depends on its row's height (next point); else the rows overflow
     it: the parent says so by `LayoutInput::known_dimensions_are_definite`, which a grid now reads.
     An absolute box's height is definite if it comes from `height`, insets or its `aspect-ratio`
     (`absolute_height_is_definite`), else its content's.
   - *Whether an item's width depends on its row's height* (`grid/height_dependence.rs`; found by
     measuring Chrome). It does where the item, or a box in it, has an `aspect-ratio` or is a picture
     or the like, and its height comes from the row: stretched, or a percentage or `stretch` height,
     min height or max height, and so has every box between it and the grid (a plain block's child is
     not stretched, so a ratio box in one does not count). A width of a fixed length on the way ends
     it, but not a picture's own. The columns must measure the item (not fixed ones, nor `1fr` ones
     under an item with a `min-width`), and one of its rows must not be of a fixed length. So a dialog
     of a stretched 16:9 box over a scrolling body shrinks the body to its `max-height`, and one of a
     picture at its own height does not. `CoreStyle::child_stretch` says which boxes stretch their
     children, and `LayoutGridContainer::inline_boxes` which inline boxes a paragraph holds, which are
     no children of it: rinch answers from its nodes (`ifc::IfcLeaves`).
   - *A flex item measured before its line has a cross size* is stretched to its row's height only
     where the row has one, not to the room around it (`stretched_cross_size`), in which it is not
     measured either (it would miss the cache); and in a column has
     the height it has at its own `min-`, `max-` or `fit-content` width (`content_cross_space`). The
     automatic minimum width of an item with an `aspect-ratio` is its content's, not the one a
     height gives it through the ratio (§4.5), and a row sized by its content holds it.
     The item's `min-height` and `max-height` hold it too, through the ratio (css-sizing-4 §5.1,
     `FlexItem::main_limits`): an empty `16/9` item of `min-height: 50px` makes its row 89 wide.
     The ratio is of the `box-sizing` box, and the item's own `max-width` holds what comes through it.
   - *A picture's percentage height* no longer takes its height out of its row's minimum, only a
     percentage width out of its column's (`clamp_content_based_minimum`): in rows sized again under a
     `max-height`, a `width: 100%; height: 100%` picture keeps the height its width gives it.
   - *`min-*`/`max-*: stretch` on a flex container*: `compute_constants` resolved them to nothing,
     so only a size known beforehand was held by them.
   - *An item without a ratio pays for none of this* (`532a3bc7`): `FlexItem::limits_through_ratio`
     answers its own limits at once. Every item is asked it twice a layout.

   Pinned by `tests/content_basis_and_flexible_spans.rs`, and rinch's
   `block_flex_and_grid/min_max_sizing_keywords_edge_tests.rs` and `grid_track_sizing_3944_tests.rs`.
48. **What item 47 took away, and four smaller rules** (rinch #3998 and #3970, fork branch
   `rinch-3998`). All as Chrome 159:
   - *A min or max cross size through the ratio is part of an item's content size*
     (`FlexItem::hold_content_through_ratio`): its flex base size where the basis is its content, and
     its automatic minimum. An empty `16/9` box of `min-height: 50px` is 88.9 wide, in an absolute row
     too, and shrinks from there. It was held only in the row's own width and was laid out 0 wide.
     Its max main size holds it in the row's width too, also when it does not shrink
     (`intrinsic_main_contribution_inputs`): with `flex: none; max-width: 60px` it counts 60 (its own
     max, not a max height's through the ratio).
     An item without a ratio returns at once.
   - *The height a grid keeps from its first pass* (`passes.rs::rerun_track_sizing`): where a column is
     sized again because an item's width depends on its row's height (item 47's
     `height_dependence.rs`), all tracks are sized again at the height the first pass gave the grid,
     and the grid keeps it. A card in `1fr` columns with a stretched ratio box beside text stays as
     tall as its text was at the first width.
   - *A grid asked for its content's width sizes its columns twice in the same way*
     (`passes.rs::size_columns_at_row_heights`): columns, rows, then the columns again at those row
     heights, as Chrome's min- and max-content widths. The kept height is right only with this: an
     absolute `auto 1fr` grid of stretched ratio boxes beside text was measured without the boxes, its
     text then wrapped, and the rows grew out of the height it kept. A float or a centred item,
     laid out with no width known, is measured so first and then laid out in that width; with a room to
     fit in, that is the min- and the max-content width measured so (`fit_content_width`). A grid asked
     for its height alone with no width known (an `align-items: flex-start` column's item, a
     `justify-items: end` grid's) finds its width so too, and answers the height at it: the height of
     the first column pass made toasts of an avatar beside wrapping text too short. A grid without
     an item whose width depends on its row pays the walk that finds none.
   - *A row's height known but not definite* (an absolute row laid out at the height it measured) is no
     basis for its items' percentage heights, as a main size was not, nor is it the parent size they are
     measured and laid out with (`AlgoConstants::item_parent_size`): with it there, a measurement
     depended on whether the row had been laid out before, and a percentage height in an item of a
     percentage height was of the row's. A table item keeps it where
     its height is asked (`parent_size_of`): it reads its `min-height: stretch` from there, which is
     of the height the row has.
   - *A min height through a grid item's ratio does not replace its automatic min width*
     (`contributions.rs::minimum_contribution_without_content`): an `aspect-ratio: 2; min-height: 40px`
     box in a 100px row asks its `1fr` column for 200, not 80.
   - *A grid item stretched in one axis takes the other through its `box-sizing` box*
     (`Size::maybe_apply_box_sizing_aspect_ratio`): a `2/1` item with `padding: 4px` in a 24px row is
     40 wide, not 48.
   - *`min-height: stretch` in a row without a height* is its line's height less the item's margins,
     whatever its `height`, `max-height` and alignment (`floor_by_stretched_line`), a table's too.
     A table or flex box still holds itself by a smaller `max-height` when it is laid out.
   - *A table's first baseline*, in item 46.

   Pinned by the fork's `tests/ratio_minimum_and_first_pass_height.rs` and
   `tests/table_captions_and_baselines.rs`.

The fork's own tests (`tests/block_measure.rs`) cover 1–5; `tree::cache` tests cover 6; rinch's
fixtures named in 7 and 8 cover those; Taffy's suite (6,021 generated tests) passes unchanged with 7
and 9, (6,286 tests) with 10, (6,021 generated tests, 6,293 in all) with 12, (6,298 in all)
with 13 and 14, (6,021 generated, plus `tests/table_rows.rs`) with 15, (6,021 generated, plus
`tests/fit_content_flex.rs`) with 18, (6,345 in all) with 19, (6,348 in all) with 20, with 21 and with 22, and with 23 (eight generated expectations updated, item 23; 6,349 in all), with 24 (6,021 generated), with 26 (6,021 generated), with 28 (6,021 generated, 6,357 in all), with 29 (6,021 generated, 31 in `tests/fit_content_flex.rs`), with 30 (6,363 in all), with 31 (6,021 generated, 6,369 in all), and with 32 (6,373 in all on `6e4523b9`), and with 33 (6,021 generated, 6,380 in all on `c1b43f9a`), and with 34 (6,021 generated, with rinch's features and with the defaults; `tree::cache` and `tree::stored_style` unit tests pin 34), and with 35 (6,396 in all on
`5a8b656a`; `tree::stored_style` unit tests and `tests/style_sharing_allocations.rs` pin 35), and with 36 (6,021 generated; `tests/hand_written/rounding_on_read.rs` pins 36 against a
frozen copy of the old rounding arithmetic), and with 37 (19,204 tests across the default,
all-features and `taffy_tree`-only runs; `tests/float_cache.rs` pins 37), and with 38 and 39 (6,408
passed with the defaults, 6,412 with all features, `tests/deep_nesting_stack.rs` among them), and with 40 (`cargo test --tests`: 6,403 passed with the defaults, 6,407 with all features, the same as on item 39's rev counted this way; regenerating the 6,021 generated tests in Chrome changes none), and with 41 and 42 (6,403 with the defaults, unchanged), and with 43 (`cargo test --tests`: 6,419 with the defaults, 6,423 with all features, 16 of them new), and with 44 (6,426 with the defaults, 7 of them new), and with 45 (6,430 with the defaults, 6,434 with all features, 4 of them new), and with 46 (6,450 with the defaults, 6,454 with all features, 20 of them new), and with 47 (6,468 with all features, 14 of them new), and with 48 (6,477 with all features, 9 of them new).


## Parley Fork

**Carried since the parley 0.12 upgrade.** The workspace depends on `parley` from
https://github.com/joeleaver/parley-fork, pinned by rev
(`22b13a29a09afad4bdc28908500819802766da6c`, the head of joeleaver/parley-fork#32, item 36, on
`rinch-patch` at `ba21e4b`).
`rinch-patch` has fork PRs joeleaver/parley-fork#6 and #8 (items 7 and 8), #7 (item 9), #9 (item
10), #10 (items 11 and 12), #12 (`BreakLines::line_indent`, #2628), #13 (items 14 and 15), #14
(items 16 and 17), #15 (item 18), #16 (items 19 and 20, rinch #2940 and #2950), #17 (item 22,
rinch #2962), #18 (item 21, rinch #2944), #19 (item 23), #20 (item 24, rinch #3249), #21
(item 25, rinch #3380), #22 (item 26, rinch #3450), #23 (item 27, rinch #3157), #24 (item
28, rinch #3700), #25 (item 29, rinch #3717), #26 (item 30, rinch #3782 and #3781), #27 (item 31,
rinch #3831), #28 (item 32, rinch #3833 and #3834), #29 (item 33, rinch #3847) and #30 (item 34,
rinch #3860). All
of them are commits on parley's `v0.12.0` tag. Like the Taffy and Vello forks it is a
dependency, not a `[patch]` entry. The git dependency brings the fork's whole workspace (`parley_engine`, `parley_data`, `parley_emoji`,
`fontique`, `parlance`), so `rinch`'s own `parlance` line names the same repository and rev:
crates.io's `parlance` beside it would be a second copy of `GenericFamily`. Moving the rev is a
commit here; a parley bump rebases these commits onto the new tag. Nothing is filed upstream.

1. **A box that does not fit breaks before it when its parent wraps** (`f25dc8f3`,
   `parley/src/layout/line_break.rs`). The breaker allowed a break before an in-flow inline box
   only by the wrap mode of the text before it (lagged by an atom), so a box after `pre` text
   inside a `pre-wrap` span was appended past the line's end and the line went back to an
   earlier opportunity. Now the break is allowed when the text before the box wraps **or** the
   box's parent style wraps. That is wider than CSS Text 3 §5.1, which gives the opportunity to
   the nearest common ancestor of the two (`aa<span normal>[B]</span>` in a `nowrap` root has
   none between `aa` and `[B]`, and the fork's rule allows one); the fork's commit message and
   its code comment call the rule "nearest common ancestor", which is not what the code does
   (#2238). rinch matches Chrome anyway: a paragraph that holds an atomic inline and an element
   that does not wrap is broken where CSS breaks next to its boxes (`ifc::WrapSeams`), not where
   parley does, and without such an element the two rules agree. #1238 corpus `p704`
   (`[B2]q-refg` / `[I1]xyz`, Chrome 155), and with it `m420` and `p660`, known differences since
   before 0.12.

2. **fontconfig: a font is in every family it lists** (`0601dc37`,
   `fontique/src/backend/fontconfig.rs`, #2294; fork PR joeleaver/parley-fork#1). A font's
   second `FC_FAMILY` name was an alias of its first name's family, and `family_uncached`
   collected only fonts whose *first* name was the one asked for, so `'Arial Black'` was Arial
   Regular (or nothing) where a font lists "Arial, Arial Black". Every listed name is now a family
   of its own, and a family is the sorted fonts that list its name at any index
   (case-insensitively). A second name that is an RBIZ name ("Roboto Light") is now the faces that
   list it rather than the first name's whole family. Pinned by
   `crates/rinch-dom/tests/fontconfig_second_family_name_2294.rs` (a private `FONTCONFIG_FILE`).

3. **Blink's two synthetic-bold rules, and `Collection::system_family_match`** (`96699deb`,
   `fontique/src/font.rs`, `fontique/src/collection/mod.rs`, `fontique/src/backend/fontconfig.rs`;
   #2343, #2336; fork PR joeleaver/parley-fork#2). A static face registered with the
   collection (`register_fonts`, `load_fonts_from_paths`: rinch's app and test fonts, the
   counterpart of `@font-face`) is emboldened when the request is 600 or more and the face is
   under 600 (Blink's `CSSSegmentedFontFace`); a system face keeps the old rule, more than 200
   over the face (Blink's `FontCache::CreateFontPlatformData`). `FontInfo::is_registered` says
   which a face is. `system_family_match(name)` is fontconfig's answer for a family name as
   Chrome's Linux font manager asks it: the first family after `FcConfigSubstitute` and the names
   of `FcFontMatch`'s font. rinch judges it (`rinch_dom::fonts::system_substitute`); other
   backends return `None`. Pinned by fontique's own tests (the weight tables measured in Chrome
   156), `crates/rinch-dom/tests/fontconfig_metric_aliases_2336.rs` and
   `crates/rinch-dom/tests/it/text_and_fonts/faux_bold_threshold_2343.rs`.

4. **An in-flow inline box is content whatever its size** (`f081073e`,
   `parley/src/layout/line_break.rs`; #624, #1258; fork PR joeleaver/parley-fork#3). Upstream made
   a line holding no text and only zero-size in-flow boxes an invisible line box, 0 tall. CSS 2.2
   §9.4.2 counts images and inline blocks as content with no size condition, and so does Blink
   (`InlineItem::ComputeBoxProperties` leaves an atomic inline non-empty, and an inline box's
   open/close tag is non-empty when its inline-start/end border, padding or margin is non-zero;
   block-axis ones are not looked at). So a 0x0 tracking-pixel `<img>` on a line after the last
   block was dropped (a 10px block then the image: rinch 10, Chrome 156 30 at `line-height:
   20px`), and so was a line holding only an empty `<span style="padding-left: 5px">`, whose
   padding rinch hands parley as a zero-height in-flow edge box (#1426). `add_inline_box` now
   takes `in_flow`: a layout's own in-flow box is content whenever its extents are finite, a
   `vertical-align: top | bottom` one always. A box a caller places through the public
   `append_inline_box_to_line` (rinch's float boxes, `FLOAT_BOX`, placed at `0.0, 0.0`) keeps
   the old rule, so a line holding only a float stays empty, and an out-of-flow box
   (`EMPTY_IFC_BOX`) has infinitely negative extents and is not content. An empty `<span>`
   with a **negative** inline margin is non-empty too: its edge box is pushed whenever a
   margin, border or padding of that side is non-zero, whatever their sum (#2406). Pinned by the fork's `test_style_metrics.rs` (three tests) and
   `crates/rinch-dom/tests/it/inline_formatting/empty_line_strut_tests.rs` (Chrome's numbers, and the lines that must
   stay empty).

5. **An inline box puts its span's box on the line** (`5ba48da5`,
   `parley/src/layout/line_break.rs`; #1463; fork PR joeleaver/parley-fork#4). Upstream added a
   span box (and its ancestors') to a line only from a text atom, so a span holding only an
   atomic inline, or nothing, gave its line none of its own strut (CSS 2.2 §10.8.1): Chrome 157
   makes `<span style="line-height: 60px"><img 0x0></span>` 60px tall. `append_layout_inline_box`
   now adds the parent span's box chain for an in-flow or out-of-flow box (not a
   `CustomOutOfFlow` float box). A span box is not content, so a line of only out-of-flow boxes
   stays 0 tall. rinch hands an inline element that holds no text and no box a zero-size
   out-of-flow box (`ifc::EMPTY_INLINE_BOX`) so that its span reaches the line too, unless its
   strut is its parent's (`same_strut`: family, size, `line-height`, `baseline`), which is on
   the line already. Since item 17 that box is a `Strut` box, which does not cut shaping either
   (#2470). Pinned by the
   fork's `a_span_holding_only_an_inline_box_puts_its_box_on_the_line` and
   `crates/rinch-dom/tests/it/inline_formatting/inline_strut_1463_tests.rs`.

6. **`Collection::system_font_paths`: what the system scan read** (`603dd17d`, merged as
   `070603bb`; `fontique/src/backend/fontconfig.rs`, `fontique/src/collection/mod.rs`; #2537;
   fork PR joeleaver/parley-fork#5). A `SystemFontPaths` of the configuration the scan was made
   with: `config_files` (`FcConfigGetConfigFiles`), `config_dirs`, the included configuration
   directories such as `conf.d` (`FcConfigGetConfigDirs`), and `font_dirs`, the configured font
   directories whether or not they exist plus every directory below them that was scanned
   (`FcConfigGetFontDirs`). Read from the scan's own `FcConfig` under the system fonts' lock; it
   loads nothing again. Other backends, and a collection without system fonts, return empty
   lists. Upstream has no such accessor. rinch's font watch arms its inotify watches from it
   (`rinch_dom::fonts::system_font_paths`, platform.md "Refreshing the shared scan"). Pinned by
   the fork's `no_system_font_paths_without_system_fonts` and `tests/system_font_paths.rs` (a
   configuration of its own through `FONTCONFIG_FILE`). The fork has no CI runs; its tests ran
   locally, and rinch's macOS, Android and wasm lints build it off Linux.

7. **Inline boxes take a neutral's bidi level and are reordered** (`5f647439`, `d1826da3`,
   `parley/src/shape/mod.rs`, `parley/src/layout/line_break.rs`, `parley/src/layout/line.rs`;
   #2542; fork PR
   joeleaver/parley-fork#6). Upstream gave an inline box the previous text run's bidi level, or 0
   with no run before it or no text at all, and reordered a line only when a text run on it had a
   non-zero level, so a `direction: rtl` paragraph of `inline-block`s alone ran left to right
   (Chrome 157 puts the first at the right). A box is an object replacement character to UAX #9,
   a neutral (an inline element's edge box is none: item 35), and since `e932b5f0` (#2588) it takes part in the analysis as one:
   `AnalysisOptions::inline_boxes` names each box's byte index, the resolver runs over the text
   with U+FFFC at each, as Blink's inline layout puts one in its text, and
   `Analysis::inline_box_levels` holds the boxes' levels (the text's are resolved with them
   there). So a box inside the bidi controls of an element's `unicode-bidi` is embedded, isolated
   or overridden with it, and `x א<img>1234567890` keeps the image between the digits and `א`
   (N1, numbers as R). It replaced `neutral_box_level`, which read the levels on each side of a
   box after the analysis and could not see an embedding with no text in it.
   Empty text gives every box the paragraph's level, and a box at a non-zero level marks its line
   for reordering. `PositionedInlineBox::bidi_level` (and `is_rtl()`) exposes the level, which
   `text_query::inline_box_caret`, `inline_box_at_point` and `caret_on_line` read, so the caret
   beside a box and the box as drawn agree. Pinned by the fork's `tests/test_inline_box_bidi.rs`,
   the `r_inline_block*` rows of `crates/rinch-dom/tests/it/bidi_caret_and_selection/justify_direction_1995_tests.rs`,
   `inline_box_bidi_2542_tests.rs` (visual order against Chrome) and
   `caret_beside_boxes_tests::carets_and_hits_beside_a_box_at_an_rtl_paragraphs_edges_issue_2542`,
   and for the embeddings by the fork's `boxes_take_the_embedding_controls_around_them`, the
   `r_inline_block_embed` / `l_inline_block_isolate_rtl` rows and
   `bidi_base_and_unicode_bidi_tests.rs`. `parley` (113), `parley_engine` (33) and `parley_tests`
   (246) pass.

8. **A line's trailing whitespace takes the paragraph's bidi level, UAX #9 L1** (`8ac475c3`,
   `parley/src/layout/line_break.rs` `reset_trailing_whitespace_levels`,
   `parley/src/layout/data.rs`; #2594; fork PR joeleaver/parley-fork#8). Upstream left a line's
   trailing spaces at their run's level and hung only those at the paragraph's level, so in a
   left-to-right paragraph a line of Hebrew wrapped after a space kept the space inside the line,
   at the Hebrew's visual left, a space in from the start. That met every wrapped line of Hebrew
   once an `ltr` block's paragraph became left to right (#2594). `commit_line` now resets the
   line's trailing spaces, tabs and space separators (not a no-break space, bidi class CS), with
   the zero-width atoms among them (bidi controls), to the paragraph's level before they hang,
   splitting the text item they end: one run can be two line items on a line, at two levels. The
   content widths agree (any run's trailing whitespace can hang). Pinned by the fork's
   `a_lines_trailing_whitespace_takes_the_paragraphs_level`,
   `bidi_base_and_unicode_bidi_tests::a_wrapped_hebrew_line_in_a_ltr_block_starts_at_its_left`
   and `justify_hanging_spaces_1056_tests::a_right_to_left_paragraph_is_not_widened`. `parley`
   (114), `parley_engine` (33) and `parley_tests` (246) pass.

9. **`LineBreakContext` carries `word_break` and `line_break`** (`81cbd1de`,
   `parley_engine/src/analysis.rs`, `parley_engine/src/break_overrides.rs`; #2388; fork PR
   joeleaver/parley-fork#7). The configuration of the text the pair's `after` code point is in
   (the default outside the sparse `line_break` ranges). parley applies a line-break override
   after its own `anywhere` and word-break handling, so rinch's pair table erased both; with the
   configuration in its context the override steps aside there (`ifc::chrome_override`).
   `LineBreakContext` is `#[non_exhaustive]`, so no caller breaks. Pinned by the fork's
   `test_line_break_override_sees_word_break_and_line_break` and
   `crates/rinch-dom/tests/it/line_breaking/word_break_line_break_2388_tests.rs`.

10. **`BreakLines::prior_line_text_range`: the text the last committed line holds** (`7fca1472`,
    `parley/src/layout/line_break.rs`; #2604; fork PR joeleaver/parley-fork#9). `None` before the
    first line and for a line of inline boxes only. The hang pass finds where a line ended by
    summing its units' advances to the line's advance (`ifc::line_end`), which cannot place a
    zero-width character at the line's end: parley ends a line broken at a soft hyphen or a
    zero-width space after it, at the advance of the text before it. Taken for the next line's,
    the character was counted again by the next line `commit_css_line` committed by length, which
    ended a character early (`Extra&shy;ordinary` as `Extra` / `o` / `rdinary` wherever the seams
    pass re-broke the paragraph). `line_end` now moves the end past the zero-width clusters
    after it (`LineUnit::attaches`) that the line's text holds. After a space the advance cannot decide even in principle: a soft
    hyphen there has an opportunity on each side, and Chrome 157 ends the line after it when the
    line fits and at the space when it overflows (the hyphen then has a line of its own). Pinned by
    the fork's `the_prior_lines_text_range_holds_a_soft_hyphen_it_ends_with` and
    `crates/rinch-dom/tests/it/line_breaking/soft_hyphen_seams_2604_tests.rs`. Since item 11 such a line's
    advance includes its hyphen, which `line_end`'s callers take off first
    (`BreakLines::prior_line_hyphen`).

11. **A soft hyphen a line ends at draws a hyphen, and the line is fitted with it** (`9025193e`,
    `f0145798`, `parley/src/layout/line_break.rs`, `parley/src/layout/data.rs`,
    `parley_engine/src/shape/shaped_text.rs`; #2614; fork PR joeleaver/parley-fork#10). CSS Text 3
    §6.1, as Chrome 157 does it: `Extra&shy;ordinary` broken in 100px is `Extra-` (44.64px, the
    hyphen 5.73 of it) / `ordinary`; `123 Ex&shy;traordinary` in 50px is `123 ` / `Ex-` /
    `traordinary` (`123 Ex-` is 54.73); with no earlier opportunity an overflowing line takes its
    first soft hyphen (`Extra-` in 1px). `LayoutData::soft_hyphens` lists each soft hyphen that is
    a shaped cluster of its own, with its run's font's hyphen (`ShapedText::hyphen_glyph`: U+2010
    when the font has it, else U+002D, Blink's `ComputedStyle::HyphenString`). The breaker marks
    the opportunity after one only when the line fits with the hyphen, or when it has no earlier
    opportunity. A line committed `Regular` or `Emergency` (`break_next` or
    `break_next_with_length`) whose last text is a soft hyphen whose style wraps and is not
    `hyphens: none` draws it: the soft hyphen's shaped cluster is swapped for an inline-glyph
    cluster of the hyphen (`ShapedCluster::with_inline_glyph`, `ShapedText::set_shaped_cluster`).
    So the glyph runs both painters draw, the clusters every text query reads and the line's
    advance (its alignment: Chrome centres `Extra-`) all see the hyphen, and a right-to-left run
    draws it at its visual end, the left. `BreakLines::new` and `revert_to` put the plain cluster
    back for the lines no longer committed. A soft hyphen ending a `nowrap` element breaks there
    (the element's end) with no hyphen, as in Chrome. A zero-height in-flow box after the soft
    hyphen (rinch's edge box for an element's end padding, border or margin) is looked past
    (`b82d310e`, `58fa5228`, review of #2614): the line is fitted with the hyphen at the opportunity after the
    box too, and draws the hyphen inside the element, before the box (Chrome 157: `123
    Ex<span border-right:3px>tra&shy;</span>ordinary` in 77px is `123 ` / `Extra-` / `ordinary`,
    the second line 47.66 wide); `ifc::ending_hyphen` looks past end edge units likewise. Content widths measure soft hyphens as
    shaped and count the hyphen in a min-content piece that ends at one.
    `Cluster::soft_hyphen` (`SoftHyphenInfo { advance, drawn }`) is what rinch's line units
    read: `ifc::LineUnit::advance` is the soft hyphen's own 0 and `LineUnit::hyphen` the width a
    line ending there must fit (`ifc::css_line`, `ifc::line_overflows` through
    `ifc::ending_hyphen`). Since item 15 `Cluster::soft_hyphen` answers under `hyphens: none` too,
    and rinch reads `Style::hyphens` for the break after it (`LineUnit::inert_soft_hyphen`).

    The hyphen is not text. Its box is the soft hyphen's: the soft hyphen's selection rect is the
    hyphen (Chrome 157's is too, in a left-to-right line; in a right-to-left one Chrome gives the
    soft hyphen a zero-width rect; after an element's start border, padding or margin the rect
    starts after them, as every range does that starts at an edge box's byte, #2654:
    `text_query::selection_rects_for_layout`), a caret before the soft hyphen stands before the hyphen, and a
    point on the hyphen's right half is after the soft hyphen (Chrome puts the caret after it on
    all of the hyphen). Copying copies the DOM's text, the soft hyphen, never a `-`, as Chrome's
    copy does. Known difference: parley does not shape a line's end again where it breaks, so a
    kern across the soft hyphen stays (Inter kerns `x`/`t` 0.32px apart: rinch's `123 Ex-` is
    55.05, Chrome's 54.73). Pinned by the fork's `parley/src/tests/test_soft_hyphen.rs`,
    `crates/rinch-dom/tests/it/line_breaking/soft_hyphen_2614_tests.rs` and the GPU twin
    `crates/rinch/tests/it/gpu_soft_hyphen_2614.rs`.

12. **CSS `hyphens`** (`9025193e`, `cc4e92f3`; `parley/src/style/mod.rs`,
    `parley_engine/src/analysis.rs`; #2621; fork PR joeleaver/parley-fork#10). `Hyphens`
    (`StyleProperty::Hyphens`, `TextStyle::hyphens`, `Style::hyphens`) and
    `AnalysisOptions::no_hyphens`: under `hyphens: none` there is no soft wrap opportunity after a
    soft hyphen, whatever the line-break override says (`line-break: anywhere` keeps its own).
    The soft hyphen's own style decides (Chrome 157: `Extra<span hyphens:none>&shy;</span>ordinary`
    stays whole, `<span hyphens:none>Extra</span>&shy;ordinary` breaks). `auto` has no dictionary
    and is `manual`, as in Chrome without one for the content language. Stylo's servo build parses
    no `hyphens`: rinch rewrites it into `--rinch-hyphens` before Stylo parses a sheet or a
    `style` (`webkit_box::rewrite`), a custom property that inherits as `hyphens` does
    (`ComputedStyle::hyphens_none`). Chrome 157 ignores `-webkit-hyphens: none`, and so does rinch.
    rinch's own breaks (`ifc::edge_break_allowed`) take the opportunity away too
    (`LineUnit::inert_soft_hyphen`).

13. **`BreakLines::line_indent`: the indent the next line is broken with** (`998b5f69`,
    `parley/src/layout/line_break.rs`; #2628; fork PR joeleaver/parley-fork#12). The first line's, a line's after a forced break or
    one's after a soft wrap, as the last committed line ended (parley's private
    `resolve_indent`). parley takes it off the room `break_next` breaks a line in; rinch's hang
    pass judges lines against their room itself (the seams' CSS line, the overflow checks, a float
    placed beside the line's content, the NBSP and `break-spaces` re-breaks), and takes it off
    there too, and adds it back to a room it hands parley.

14. **No spacing on a soft hyphen** (`2c57acc`, `parley/src/layout/spacing.rs`,
    `parley_engine/src/shape/data.rs`; #2654; fork PR joeleaver/parley-fork#13). A soft hyphen
    takes no letter or word spacing, drawn as a hyphen or not, as in Blink (whose
    `ShapeResultSpacing` adds no letter spacing to a character it treats as a zero-width space,
    and which draws the hyphen unspaced). `CharacterFlags::is_soft_hyphen` and
    `ShapedCluster::is_soft_hyphen` carry it in bits that were free, `Spacing::gaps` reads it.
    Chrome 157 with `letter-spacing: 2px`: `Extra-` is 54.64px (`Extra` spaced, the hyphen 5.73),
    and `Extra&shy;ordinary` on one line is as wide as `Extraordinary`, 127.64. Other characters
    Blink leaves unspaced (zero-width space, joiners, bidi controls) are still spaced here.

15. **A hyphen before the white space a line breaks at** (`2c57acc`,
    `parley/src/layout/line_break.rs`, `parley/src/layout/data.rs`; #2654; fork PR
    joeleaver/parley-fork#13). A line broken at the spaces right after a soft hyphen ends at the
    soft hyphen too, as in Chrome 157 (`Extra&shy; ordinary` is `Extra- ` / `ordinary` in 60, 40
    and 30px): it is fitted with the hyphen, the spaces hanging (`LineState::fits_soft_hyphen`;
    `123 Extra&shy; ordinary` keeps `123 Extra- ` on one line from 76px, `123 Extra-` being
    75.3), it draws the hyphen (`line_end_soft_hyphen` looks back past the line's trailing white
    space that hangs), and a min-content piece ending there counts it. Only white space of the
    soft hyphen's own style keeps it (`Extra&shy;<b> </b>ordinary` draws none); Chrome asks
    whether it is the soft hyphen's own text node, so rinch differs for two text nodes of one
    element (it draws, Chrome does not) and for a preserved tab (rinch lays a tab out as a space
    of its own style, so it draws none; Chrome draws one), and Chrome fits the `<b>` case with
    the hyphen it does not draw. Before an ideographic space (U+3000) in a font that has none
    (Inter), Chrome draws the hyphen (`Extra&shy;&#x3000;ordinary`); rinch does only when the
    fallback font's space lands in the soft hyphen's run, which depends on the host's fonts (the
    soft hyphen must be in the line's last run): drawn with CI's fonts, not with every host's. A
    `break-spaces` space, which never hangs, keeps no hyphen, as in Chrome. `hyphens: none` does not matter there: the break is the space's,
    and Chrome draws the hyphen under it too. rinch's own breaks agree
    (`ifc::LineUnit::keeps_hyphen`, read by `ifc::ending_hyphen`). Pinned by the fork's
    `test_soft_hyphen.rs` and `crates/rinch-dom/tests/it/line_breaking/soft_hyphen_2654_tests.rs`.

16. **A line breaks inside a ligature, and both sides are shaped again** (`882c4dac`, `be4ba3e0`,
    `parley_engine/src/shape/shaped_text.rs`, `parley_engine/src/shape/shaper.rs`,
    `parley/src/layout/line_break.rs`, `parley/src/layout/data.rs`; #2381; fork PR
    joeleaver/parley-fork#14). parley broke lines only between shaped clusters, and a ligature
    is one cluster: the bundled Inter shapes `->` as one arrow (`calt`), and the opportunity
    Blink's ASCII pair table has between `-` and `>` (rinch hands parley that table, #2369) was
    never taken. Chrome 157 breaks there and reshapes each side: `a->b` in 1px to 30px is `a-`
    (16.34) / `>b` (20.39), a hyphen and a greater-than sign. A cluster that spans a soft wrap
    opportunity is now stored split there into pieces, a shaped cluster each
    (`ShapedText::ligature_splits`, `LigatureSplit`): joined (as shaped) the piece drawn first
    (the logically first, the last right to left) draws the ligature and the others draw
    nothing, the ligature's advance shared over them by their graphemes, so a caret between
    them stands inside it as in Chrome (`a|->b`'s caret after `-` is at 16.61) and a glyph run
    moves past a piece without glyphs by its advance (`GlyphRunIter`); each piece is
    also shaped on its own when its run is shaped, with the text on both sides as its context (so
    Arabic lam and alef broken inside lam-alef under `break-all` keep their joining forms, as in
    Chrome: lam 4.17 / alef 4.66 in a Noto Sans Arabic subset), only for such clusters, so nothing is shaped
    while breaking and ordinary text pays one scan of its multi-character clusters. A line
    committed `Regular` or `Emergency` that ends between pieces swaps the broken pieces in
    (`BreakLines::line_end_ligature`, `ShapedText::set_ligature_broken`), so that line's end and
    the next line's start draw and measure them, and adds the difference to the line's advance;
    `BreakLines::new` and `revert_to` join them again, as for soft hyphens. The breaker fits a
    line ending there with its end reshaped (`LineState::ligature_end`), and lets the piece before
    the opportunity onto a line where only the reshaped end fits (`xx a->b` in 40px is `xx a-` /
    `>b`, 38.31, where the joined `xx a→` is 41.7). rinch's own lines (the seams pass,
    `break_next_with_length`) commit through the same code, and are judged with the joined
    widths. Min-content widths do not reshape, as in Chrome: the ligature counts whole with the
    piece holding its last character (`a->b` is 25.06 at min-content, the arrow and `b`), and
    since a layout broken at no room has reshaped lines, `node::unbroken_min_content` reads
    parley's content widths when `Layout::breaks_inside_ligature`. An atom that draws no glyph
    (a joined piece) gets no letter or word spacing (`EffectiveSpacing::gaps`): glyph runs had
    no glyph to put it on, so it widened the line past what was drawn. Known differences: an
    empty element inside the arrow (`a-<span></span>>b` in 20px) breaks it where Chrome 157
    breaks the line at the same place but seems to draw the first line's arrow whole (24.25
    against rinch's `a-`, 16.34); the min-content floor read from parley's content widths when a
    line broke inside a ligature misses the opportunities rinch's own lines take and parley's do
    not (`atomic_inline_soft_wrap_1238_tests.rs` k34), so in such a paragraph it can be too wide;
    and Chrome breaks Inter's three-character `-->` after its first
    hyphen in 10px and 16px as `a--` / `>b`, rinch as `a-` / `-` / `>b` (both agree at every
    other width probed). Pinned by the fork's `parley/src/tests/test_ligature_break.rs` (Roboto's
    `fi` under `break-all`), `crates/rinch-dom/tests/it/line_breaking/ligature_break_2381_tests.rs` (Chrome
    157's lines, widths and glyphs, beside markup, the seams, right to left) and
    `url_line_break_2369_tests::every_printable_ascii_pair_breaks_as_in_chrome`, which no longer
    lists `->` as an exception.

17. **`InlineBoxKind::Strut`: a span's box with no shaping boundary** (`882c4dac`, `be4ba3e0`,
    `parley/src/inline_box.rs`, `parley/src/shape/mod.rs`, `ShapedText::split_run`; #2470; fork
    PR joeleaver/parley-fork#14). Item 5's empty-element box was `OutOfFlow`, and parley splits
    shaping items at every box, so `A<span style="font-size: 32px"></span>V` was unkerned, about
    1px wider than Chrome 157's 21px (`AV` alone is 20.98). A `Strut` box puts its span's box on
    the line as an `OutOfFlow` box does, takes no room, is no content and gives no opportunity,
    and is no shaping boundary: the text around it is shaped together and its run is split at
    it afterwards (`split_runs_at_strut_boxes`; a box inside an atom or a ligature split splits
    after it), so the halves keep the kerned advances and the box is an item between them,
    placed on the line its text position is on. Splitting the shaping at the box alone would
    not do: a box inside a run is placed after the run, on its last line. rinch hands an empty
    element a `Strut` box unless the element's `vertical-align` is not `baseline`: CSS Text 3
    §7.3 breaks shaping at such a box's boundary, and Chrome 157 does at an empty one
    (`A<span style="vertical-align: super"></span>V` is 22.09, unkerned), so that box stays
    `OutOfFlow` (`IfcText::push_empty_inline_box`'s `cuts_shaping`). Known differences: Chrome
    cuts at `vertical-align: 0px` too, which Stylo computes as `baseline`; and a non-empty span
    off the baseline still shapes with its neighbours here (parley does not split items at
    `vertical-align`). Pinned by the fork's `a_strut_box_keeps_kerning_across_it` and
    `a_strut_box_inside_a_run_stays_on_its_line`, and
    `inline_strut_1463_tests::an_empty_element_with_its_own_strut_keeps_kerning_across_it` and
    `an_empty_element_off_the_baseline_cuts_kerning`.

18. **`Collection::system_render_properties`, and default substitutions on the collection's own
    configuration** (`c8b30972`, `42fa7d93`, `fontique/src/collection/mod.rs`,
    `fontique/src/backend/fontconfig.rs`; #2773; fork PR joeleaver/parley-fork#15). A
    `SystemRenderProperties` (`antialias`, `hinting`, `hintstyle`, `rgba`, `lcdfilter`, as
    fontconfig's raw values) of `FcFontMatch`'s font for a family, substituted and
    default-substituted, on the configuration the scan was made with; `None` without fontconfig
    or system fonts. rinch's OS text settings read it (`rinch_dom::fonts::system_render_properties`,
    platform.md "The text settings read on the shared scan") instead of loading a configuration
    of its own. `FcDefaultSubstitute` takes its defaults from the process's *current*
    configuration and loads it, with its fonts, the first time (about 46 M instructions), so
    `family_match` and `render_properties` call `FcConfigSetDefaultSubstitute` with the
    collection's configuration instead (`Config::default_substitute`), found with `dlsym` on the
    loaded libfontconfig (fontconfig 2.15 and later; the bindings do not declare it, and before
    2.15 `FcDefaultSubstitute` reads no configuration and is called). Pinned by the fork's
    `no_system_render_properties_without_system_fonts`, `tests/system_render_properties.rs` (a
    private `FONTCONFIG_FILE` whose `target="font"` rule tests the matched family) and
    `the_config_default_substitution_is_found_where_fontconfig_has_it`.

19. **Each paragraph its own base direction under `BaseDirection::Auto`** (`90e833e1`,
    `parley_engine/src/bidi.rs`, `parley_engine/src/analysis.rs`, `parley/src/layout/line_break.rs`,
    `parley/src/layout/alignment.rs`; #2940; fork PR joeleaver/parley-fork#16). UAX #9 P1–P3: under
    `Auto` the text is split into paragraphs at each paragraph separator (class B, which a
    preserved newline and rinch's `<br>` are; CR LF is one), each resolved on its own with the
    base level of its own first strong character, left to right with none (and for the empty
    paragraph after a separator at the end), as CSS `unicode-bidi: plaintext` asks and Blink does.
    Before, the first strong character of all the text set every paragraph's direction:
    `<pre dir=auto>א⏎abc</pre>` put `abc` at the right. `Analysis::paragraphs` lists the
    paragraphs after the first by byte index; each line records the level of the paragraph it
    starts in (`Line::base_level`, `Line::is_rtl`), which alignment, hanging whitespace and the L1
    reset of item 8 read. `Layout::is_rtl` is the first paragraph's. rinch's IFC aligns a
    `plaintext` block within its content width (`aligned_away`), as an `rtl` one, and the "…" of
    `text-overflow` goes by the line's direction. Every other builder sets a direction, since `Auto` is parley's
    default: `ComputedStyle::base_direction` (the element's `direction`, `Auto` only under
    `plaintext`) in `build_parley_layout` (a `<textarea>`, select labels, image placeholders), a
    flex or grid text leaf (`TextMeasure::base_direction`) and the paint fallback; a tooltip takes
    its first strong character's (review of #2969: an `ltr` textarea's Hebrew-led second line had
    gone right to left). An explicit direction's paragraphs are split too since item 22.
    Pinned by
    the fork's `test_plaintext_paragraphs.rs` and `auto_resolves_each_paragraph_on_its_own`, and
    `crates/rinch-dom/tests/it/bidi_caret_and_selection/plaintext_paragraphs_2940_tests.rs` (Chrome 158).

20. **A caret at a line's logical edge beside text of another direction is at the line's edge**
    (`1a248dc4`, `3930dffd`, `parley/src/editing/cursor.rs`; #2950; fork PR
    joeleaver/parley-fork#16). `Cursor::geometry` draws a caret at a line's logical start
    (downstream, or after a hard break) or end (upstream, or before a hard break or the text's
    end), beside a cluster whose bidi level (`Run::bidi_level`, its level on the line) is not the
    paragraph's, at the line's visual start or end edge in the paragraph's direction
    (`line_edge_caret`), as Blink does: Chrome 158 draws `abc`'s offset 0 in an rtl paragraph at
    the line's right and offset 3 at its left, where parley used the run's own edges (the `a`'s
    left, the `c`'s right). `Cursor::from_point`, and rinch's own hit test by line
    (`text_query::caret_on_line`) through the public `position_at_cluster`, map a point on the outer
    half of the cluster at either visual end of a line, or past it, beside such a cluster to that
    position (Chrome 158's `caretRangeFromPoint` left of that `abc` is 3, on the `c`'s right half
    0). Where the levels agree nothing changes. Mid-line bidi boundaries are as they were. Pinned
    by the fork's `test_line_edge_caret.rs` and
    `crates/rinch-dom/tests/it/bidi_caret_and_selection/line_edge_caret_2950_tests.rs` (Chrome 158).

21. **A line holding only zero-advance atoms ends at a soft wrap opportunity, and a `<wbr>`
    after an overflow stays on the line or starts the next by its own `white-space`**
    (`27603cfd`, `c109b113`, `13ed23fd`, `a8f903b7` and `8e871f08`, `parley/src/layout/line_break.rs`,
    `parley/src/tests/test_wbr.rs`; #2944). The breaker took no opportunity while the line's
    advance was 0 (the guard against an overflowing atom making consecutive empty lines), so a
    line holding only a ZERO WIDTH SPACE (a `<wbr>`, `ifc::WBR_TEXT`) never ended at its
    opportunity: `<wbr>aaaa` in 1px was one line, where Chrome 158 gives an empty line, then
    `aaaa`. `LineState::holds_atoms` (any atom appended, of any advance) now allows it; such a
    line holds an atom, so it is never empty and lays out no atom twice.

    Where a line that overflows ends among `<wbr>`s, Chrome 158 decides by the `<wbr>`'s own
    `white-space` and by whether Blink has *noticed* the overflow. rinch pushes each `<wbr>`'s
    ZWSP in a span that wraps (#2261) carrying the element's own mode,
    `StyleProperty::Wbr(Some(mode))` (`TextStyle::wbr`, `ifc::IfcText::push_wbr`). The line's
    `Overflow` is `None`, `Unnoticed` (text that does not wrap, or an inline box, overflowed) or
    `Noticed` (text that wraps overflowed, or text that wraps came after the overflow; spaces
    that hang do not count). If the overflow is unnoticed, a `<wbr>` that wraps stays on the
    line that ends at the opportunity before it. One that does not starts the next line, which
    then ends after it (Blink's `RewindOverflow`). If the overflow is noticed, every `<wbr>`
    stays (the `kTrailing` state). In 1px:
    - `aaaa<wbr><wbr>bbbb` is `aaaa` / an empty line / `bbbb` under `nowrap`, and two lines
      under `normal`.
    - With `aaaa` alone `nowrap`, it is two lines when the second `<wbr>` is `normal`.
    - `overflow-wrap` adds no opportunity before a `<wbr>`: text that does not wrap has none
      (`aaaa<wbr>bbbb` is two lines under `nowrap` and `overflow-wrap: anywhere`).
    - An inline box that overflows at a line's start no longer ends the line at once, so the
      `<wbr>`s that stay go on its line. Nothing else joins it: a space that would hang starts
      the next line, as in Chrome 125 (`LineState::ends_after_box`;
      `tests/it/line_breaking/overflowing_box_line_end_1081_tests.rs`).
    - The opportunity after an inline box that starts the paragraph is the root's to give (or
      the box's parent's): the lagged wrap mode started every layout as `Wrap`, so
      `<div style="white-space:nowrap"><inline-block>bbbb</div>` was two lines in 1px, where
      Chrome 158 makes one (`8e871f08`).

    The empty line needs an opportunity between two ZWSPs, which rinch's `ifc::chrome_break`
    adds. `27603cfd` first let a zero-advance atom past an overflow hang in wrapping text. That
    kept a typed ZWSP after a space on the overflowing line, where the Chrome 153 pin breaks
    before it (`aaaa~bbbbbb` / ZWSP `cc`). `c109b113` replaced it with a rule keyed on the next
    text's wrap mode, which a 970-box Chrome grid showed wrong in 323 boxes. `13ed23fd`
    replaced that rule. It also gave an emergency opportunity before every `<wbr>` that does not
    wrap, under `overflow-wrap`, which was right only where an element's end stood there (see
    "Not done") and broke `tests/it/line_breaking/url_line_break_2369_tests.rs`'s `nowrap` pin; `8e871f08`
    dropped it.

    Pinned by:
    - rinch's `tests/it/line_breaking/wbr_empty_line_2944_tests.rs` (17 boxes).
    - `tests/it/line_breaking/wbr_white_space_2944_differential.rs` (the 1007 boxes of `wbr_2944/chrome158.tsv`,
      Chrome 158's heights).

    Not done: parley cannot see DOM text nodes, and Blink notices an overflow at the text node
    after the one that overflowed. So text that does not wrap, split over two elements, still
    differs. Nor can it see an element's end, where Blink breaks a line that overflows with no
    opportunity under `overflow-wrap: anywhere | break-word` when the element's parent wraps
    (`<nowrap>aaaa</nowrap><nowrap>bbbb</nowrap>` is two lines in 1px, with or without a
    `<wbr>` between). These rows, and the other base-level differences, are pinned in that
    test's `KNOWN` (#2996).

22. **An explicit direction's paragraphs are resolved on their own, and an element's bidi
    controls are reopened after a separator** (`80462346`, `a1c8b70b`, `b99a085d`, `909eb3bf`,
    `parley_engine/src/bidi/paragraphs.rs`; #2962; fork PR joeleaver/parley-fork#17). UAX #9 P1
    and X8 apply whatever the base direction. Each paragraph is resolved at the block's level, so
    a neutral that starts one takes the block's direction, not that of the strong text before
    the break. Chrome 158 puts the image in `<div dir=rtl>abc<br><img>abc` at the right; rinch
    had it left of the second `abc`. Before, item 19 split paragraphs only under `Auto`, and an
    explicit direction made the block one paragraph.

    X8 ends every explicit control at a separator. Blink reopens an element's own bidi context
    after a forced break, so an element's `unicode-bidi` (and a block's override) still runs
    across a `<br>`, while a control the author typed into the text ends there. rinch writes
    `unicode-bidi` as control characters in the text (`ifc::inline_bidi_controls`), so it tells
    parley which ones are its own: `TreeBuilder::set_reopened_bidi_controls` takes
    `InlineLayout::bidi_control_ranges`. Only those still open at a separator (nested by X6a and
    X7) are reopened at the next paragraph's start, under `Auto` too. Under `Auto` a line
    after a forced break takes its direction (its alignment, the side its spaces hang on) from
    the paragraph's first strong character inside an isolate too, while its levels are still
    resolved at P2's, which skips isolates. Blink does this with `ubidi_getBaseDirection` after
    a forced break: Chrome 158 lays out `x<br><span dir=ltr>abc</span> <img> א` as a
    left-to-right line holding `א <img> abc`, and an element's isolate carried across a `<br>`
    counts the same way. The resolver streams each
    paragraph into its resolution, so text with no separator is resolved in one pass, with no
    copy. Pinned by the fork's `test_plaintext_paragraphs.rs`
    (`an_explicit_directions_paragraphs_are_resolved_on_their_own`,
    `an_elements_embedding_runs_across_a_separator`, `the_texts_own_controls_end_at_a_separator`)
    and `crates/rinch-dom/tests/it/bidi_caret_and_selection/explicit_direction_paragraphs_2962_tests.rs` (Chrome 158: the
    reopened embedding, isolate and override, three paragraphs, an element closed between two
    breaks, an isolate in a `plaintext` block, and the text's own controls).

23. **A layout keeps about half the bytes a character** (`3f0748fb`, `parley_engine/src/shape/`,
    `parley/src/layout/`; fork PR joeleaver/parley-fork#19). Every IFC keeps its whole
    `parley::Layout` so that a width change breaks its lines again without shaping, so what a
    layout holds per character is held for every character on the page. The mem-probe's text
    page (`examples/mem-probe`, 3000 paragraphs, ~1.3 million characters) measured it at
    ~58 bytes a character, Parley holding 72.0 MiB of a 133.6 MiB heap (dhat, at the end);
    with these changes it holds 36.0 MiB of 97.4 MiB, ~29 bytes a character. Who reads what: paint reads clusters,
    glyphs, runs and styles; hit testing, carets and selection read clusters and the
    `Character`s' byte offsets and grapheme starts; re-breaking reads clusters (their cached
    first-character flags), and characters only for a cluster of several; nothing reads the
    glyph array for a cluster that holds its glyph inline, which is nearly every cluster of
    Latin text. So the per-character records all stay, made smaller, and the slack goes:
    - **The glyph array was capacity.** `ShapedText::reserve` reserved a glyph per *byte* of
      text (19.8 MiB of `Glyph` on the page, nearly all unused). It now reserves characters and
      clusters by the character count and no glyphs, and the builder shrinks a layout's shaping
      results to fit once built (`LayoutData::shrink_shaped_to_fit`).
    - **`Character` is 8 bytes** (12): its whitespace class and grapheme start are bits of
      `CharacterFlags`, now a `u16` (`Character::whitespace()`, `is_grapheme_start()`).
    - **`ShapedCluster` is 16 bytes** (20): it stores where its characters start
      (`chars_start()`). Clusters tile the characters in logical order, so a cluster's end is
      the next one's start; `ShapedText::cluster_chars` / `ShapedSlice::cluster_chars` answer
      the range.
    - **A style's underline and strikethrough are boxed**: each held a whole brush, so a
      `Style<peniko::Brush>` was three brushes big; rinch draws its own decorations and hands
      parley none.
    `Layout::heap_bytes` counts what a layout holds, capacity included. Pinned by the fork's
    `per_character_records_are_compact` (the two sizes) and
    `crates/rinch-dom/tests/it/text_and_fonts/parley_retained_bytes_tests.rs` (a paragraph's bytes a
    character, and that it breaks the same after a narrower layout). What is left per
    character is the two records, 24 bytes; going lower (a browser keeps about 10–16) means
    taking `text_byte_start` and `style_index` out of `Character` (byte offsets from a
    checkpoint every few dozen characters plus `len_utf8`, styles as runs) and a cluster's
    `style_index` with them, which touches every reader in `atom.rs` and the line breaker: a
    change of its own.

24. **`Layout::break_fit_range`: the widths a line breaking holds at** (`85fdc0d3`, `d75aee4b`,
    `parley/src/layout/line_break.rs`; fork PR joeleaver/parley-fork#20, rinch #3249). Gives
    `(lo, hi)`: every line max advance `m` with `lo <= m < hi` makes each decision the last
    breaking made, so it commits the same lines. The breaker records each comparison it makes
    against the max advance (an atom or inline box fitting or overflowing, a soft hyphen's and a
    split ligature's fit, white space hanging, and the conditional hang `commit_line` reads,
    which pins the range to the max advance) once the opportunity it belongs to commits, and
    takes back what a line reverted to its last opportunity undoes. `hi` is glyph-granular (the
    first atom that overflowed): sound, and narrower than it could be. rinch keeps a
    soft-wrapped paint layout across a width change inside the range (`ifc::WidthKeep`, see
    `layout-and-style-invalidation.md`). Pinned by the fork's `test_break_fit_range.rs` (ten
    styles, 60 widths, five widths inside each range commit the same lines; a width below `lo`
    breaks otherwise) and rinch's `paint_layout_width_keep_3249_tests.rs`.
25. **`font-optical-sizing`** (`427881e8`, `5136d2a8`; fork PR joeleaver/parley-fork#21, rinch
    #3380). `StyleProperty::FontOpticalSizing` (`TextStyle::font_optical_sizing`), `Auto` by
    default as CSS's initial value: a face with an `opsz` axis is shaped, measured and drawn at
    an optical size equal to the font size in unscaled pixels (`ResolvedStyle::optical_size`,
    the font size over the layout's scale), clamped to the axis, as Chrome does; `None` leaves
    the face's default. The size rides on the font's synthesis
    (`fontique::Synthesis::with_optical_size`, set only where `FontInfo::has_optical_size_axis`;
    `vars` grew from three slots to four), so the shaper, a run's normalized coordinates, the
    style metrics and every cache keyed on the synthesis take it, and a face without the axis is
    untouched. The author's `font-variation-settings` are applied after the synthesis, so an
    `opsz` there wins. `FontInstanceRef::synthesis` is owned so the selector can hand out the
    adjusted value. The fork's `parley_tests` snapshots push `None`, which they were drawn with.
    rinch pushes the computed value with `ComputedStyle::font_settings` (`FontSettings::
    optical_sizing`). Pinned by the fork's `test_optical_sizing.rs` and rinch's
    `font_optical_sizing_3380_tests.rs`, on the generated "Rinch Axis Test" face, against
    Chrome 159. rinch's `font_metrics` reads `ex`/`ch` at the same location since #3449
    (`platform.md`).
26. **Shape plans shared across variation locations; run metrics reused at any location**
    (`1a50d3a7`, merged as `63015037`; fork PR joeleaver/parley-fork#22, rinch #3450). Item 25
    made every font size of an `opsz` face its own location, and the shaper's plan cache was keyed on the location
    (the synthesis and the variations): a page with more sizes than its 16 entries built a plan
    for every run. A harfrust plan depends on the location only through the `GSUB`/`GPOS`
    feature variation records it selects, so `parley_engine`'s `ShapePlanId` drops the location
    and each entry keeps up to four plans, the one used being the one
    `harfrust::ShapePlanKey::matches` (`LruCache::entry_mut`). `resolve_style_metrics` reuses a
    shaped run's metrics at any location: the run's font (its synthesis, the optical size
    included) and its item's variations, read from its first character's style, fix its
    coordinates; it used to require the default location, so every style of an `opsz` face
    computed `FontMetrics::from_font_instance` again. Measured by rinch-bench's `text_opsz`
    (48 paragraphs re-shaped at 24 sizes in an `opsz` face): `auto` 41.80M → 38.31M
    instructions, `none` 35.26M either way. What `auto` still costs over `none` (about 3.0M)
    is harfrust applying each advance's `HVAR` delta (`populate_advance_widths`), which any
    shaping at a location other than the default pays; the shaper-instance cache, still keyed
    on the location, rebuilds an instance per size past 16 sizes, about 0.1M instructions in
    all in that bench (0.26%), so it was left alone. Pinned by the fork's
    `a_shared_plan_keeps_each_sizes_feature_variations` (a generated face whose `rvrn` swaps a
    glyph from opsz 40 up, shaped at six sizes through one layout context).
27. **`Run::script`: the script a run was shaped with** (`e5128710`, `97f82f8b`, merged as
    `d7aa78bb`; fork PR
    joeleaver/parley-fork#23, rinch #3157). `parley_engine`'s `ShapedRun` keeps its segment's
    script (`ShapedRun::script`), and parley's `Run::script` reports it: the script resolved over
    the whole text, so a run of characters with no script of their own (Common, Inherited,
    Unknown) has the script before them, leading ones the first real script, and a text with none
    is Latin. `rinch_dom::ink`'s second shaping sets it (`ink/drawn.rs`), where it used to let
    harfrust guess from the run's own characters, which gives no script for a run of digits at
    their own bidi level after Arabic (`platform.md`). Pinned by the fork's
    `test_run_script.rs` and rinch's `a_run_is_shaped_again_with_parleys_script`.
28. **`font-size-adjust`: each font shaped at its own adjusted size** (`1ecdddeb`, `df4a5d98`,
    `4576b3c2`, `9b8649cb`, merged as `b2a5386f`; fork PR joeleaver/parley-fork#24, rinch #3700).
    `StyleProperty::FontSizeAdjust(Option<FontSizeAdjust>)` (`TextStyle::font_size_adjust`,
    `None` by default). `parley_engine::FontSizeAdjust::used_size` is the size a font is used
    at: `factor * size / aspect`, found in steps (the fixed point until item 30), the aspect (x-height, cap height, or
    the advance of `0` or `水`, over the size) read at the font's synthesis, the used size's own
    optical size under `font-optical-sizing: auto` and the variations the caller passes, in
    whole 1/64 px rounded down (item 30 has Chrome's rounding); a missing OS/2 height is measured from its glyph hinted at the
    used size, and a missing metric takes Stylo's `from-font` fallbacks. The font selector
    records each adjusted font's size (`AdjustedFont`, one per font, size, adjustment, optical
    sizing and variations) and the engine asks it per run (`parley_engine::FontSelector::
    font_size`, by default the item's size), so text in `A, B` that `A` lacks is drawn in `B`
    at `B`'s own size, as Chrome 159 draws it. Items split where the adjustment changes. The
    style metrics read the first available font at its adjusted size, so `line-height: normal`
    grows with it; a `FontSizeRelative` line height becomes absolute at the style's computed
    size in `as_layout_style`, so a number stays relative to the computed size whatever size
    the runs are at. The text's aspect is read at the author's `font-variation-settings`
    (Chrome's `"opsz" 72` on the axis face: 17.125px at `0.6`, item 30); rinch's `ex`/`ch` units
    pass none, as Chrome reads those without them (`font_metrics/size_adjust.rs`). Without an
    adjustment nothing moves but a `None` test per font selection and per run. Pinned by the
    fork's `test_font_size_adjust.rs` and rinch's `font_size_adjust_text_3700_tests.rs`. The
    fork's test copy of the Rinch Axis Test face is rinch's current one (#3449's MVAR x-height).
29. **`font-size-adjust`'s x-height fallbacks are Chrome's** (`66eb8248`, fork PR
    joeleaver/parley-fork#25, rinch #3717). A face with no `x` glyph and no OS/2 x-height is
    sized at its ascent as the aspect, and one whose `x` has no ink at `1`, as Chrome 159 sizes
    them (Skia reads a missing glyph's height as the ascent): at 20px, `0.6` is 15px and 12px on
    rinch's two ink test faces (no `x`, an empty `x`), where both took Stylo's `0.5` (24px). The
    cap height already fell back to the ascent, the `0` advance to `0.5` and the ideographic
    advance to `1`, which Chrome agrees with. Pinned by the fork's
    `a_missing_metric_takes_chromes_fallback` (the ink faces are copied into its test assets) and
    rinch's `font_size_adjust_fallbacks_3717_tests.rs`.
30. **`font-size-adjust`'s used size is Chrome's three steps, kept across layouts** (`095d93d6`, merged as `89b7d177`;
    fork PR joeleaver/parley-fork#26, rinch #3782 and #3781). Chrome 159 does not settle on the
    fixed point: it takes three steps of `factor * size / aspect(previous)` from the computed
    size, each reading the aspect at the optical size of the step before, at Chrome's effective
    size (the step's size in whole hundredths, `kFontSizePrecisionMultiplier`), an advance
    (`ch-width`, `ic-width`) read at that size in whole 1/64 px (where `FreeType` sets it) over
    the effective size; the used size is the third step's, in hundredths, then whole 1/64 px.
    On the axis face at 20px `ch-width 0.659` steps 27.73, 25.17, 25.94 and is drawn at
    25.9375px, where the fixed point is 25.78. Measured in Chrome 159 on the axis face over 1,764
    cases (9 sizes from 10 to 64px, 49 factors from 0.45 to 0.75, `ch-width` and `ex-height`,
    `auto` and `none`): exact in 421 and 440 of each basis's 441 under `auto` and 262 and 440
    under `none`, the rest within 1/64 px but two `ch-width` cases under `auto`; eight steps
    toward the fixed point gave 34 and 194 under `auto`, and missed by up to 99/64 px. The
    layout context keeps the answers (`parley_engine::UsedSizes`, the 64 most recently used, by
    font blob, synthesis, variations, size, device scale, optical sizing and adjustment), which
    its layouts' shaping and line metrics ask, so a page of paragraphs at a few sizes searches
    once per size; `LayoutContext::take_size_adjust_searches` counts the searches (rinch's
    `size_adjust_searches`). Pinned by the fork's `the_used_size_is_three_steps_from_the_computed_size`
    and `layouts_of_one_context_search_once`, and rinch's `an_adjusted_size_is_chromes_three_steps`
    and `font_size_adjust_searches_3781_tests.rs`.
31. **A line can be aligned to a width it overflows by drift alone** (`370850c1`, merged as
    `a47151f2`; fork PR joeleaver/parley-fork#27, rinch #3831).
    `BreakLines::set_prior_line_fit_width` sets the last committed line's width, as
    `set_prior_line_width` does, and marks it to be aligned as a line that fits: end and centre
    alignment apply where its content is wider, and justification shrinks its gaps to the width
    (`amount_per_opportunity` negative). Every other line keeps `AlignmentOptions`' overflow rule,
    start-aligned. rinch's textarea paint commits a device line re-broken past the wrap with it
    (`form_control::break_line_at`): the line fits its 1x column, and Chrome 159 puts each line of
    a right-, centre- or justify-aligned box at the same CSS px at device scale 1, 1.5 and 2.
    Pinned by the fork's `tests/test_fit_width.rs` and rinch's
    `form_control::device_lines::tests::a_line_rebroken_past_the_wrap_keeps_its_alignment`.
32. **`font-size-adjust` finds fonts as Chrome's caches do, and gives three sizes** (`f92abf71` and
    `35a80875`, merged as `894251a1`; fork PR joeleaver/parley-fork#28, rinch #3833 and #3834).
    Chrome's search is two cache lookups, `lookup(adjust(lookup(size)))`, each making a font and
    adjusting once; both caches key a font by its effective size in hundredths, truncated, so a
    step whose key an earlier font holds gets that font, its effective size and the optical size
    of the size that made it. Under `none` this is the difference: 20px `ch-width 0.64375` is
    drawn at 32.171875px, not 32.1875. An advance aspect is `FreeType`'s linear advance at the
    effective size in whole 1/64 px (`freetype_advance`: the scale and the advance rounded as
    `FT_DivFix` and `FT_MulDiv` round them), not the hmtx fraction times the size; a height is
    its fraction of the effective size. `FontSizeAdjust::used_size` returns a `UsedSize`: the
    drawn `size` (whole 1/64 px), the `effective` size its heights are read at, and the
    `optical_size` `font_at` sets. rinch's provider reads `ex`/`cap` at `effective` and
    `ch`/`ic` through `freetype_advance` (#3833). Measured in Chrome 159 on the axis face with
    one `FontFace` per case (item 30's 1764 cases): the drawn size is exact in 441, 441, 441 and
    440 (was 423, 441, 266 and 440; the miss is 16px `ex-height 0.49375` under `none`, 1/64 px
    over; since item 34 441, 439, 441 and 441), and 5289 of the 5292 `10ch`/`10ex`/`10cap` widths
    (was 1960; 5286 since item 34). Chrome's caches also
    outlive the element, so a page's history can move a case (7 of 1764 measured differently
    on one page); a search here starts with no fonts. Pinned by the fork's
    `an_advance_is_freetypes_linear_advance`, `a_font_found_again_is_the_one_made_first` and
    `the_used_size_carries_the_effective_and_optical_sizes`, and rinch's
    `font_size_adjust_chrome_matrix_3833_tests.rs` (Chrome's answers in
    `font_size_adjust_chrome_3833/chrome_159.txt`).
33. **The sizes Chrome uses an unadjusted font at** (`237990f0`, merged as `22d77759`; fork PR
    joeleaver/parley-fork#29, rinch #3847). `UsedSize::made_at(size)` gives them: the effective
    size, `size` in whole hundredths truncated in `f32` (`10.11 * 100` is 1010.99994, so 10.10),
    drawn at that in whole 1/64 px, with `size` as the optical size. Chrome 159 makes every font
    so, adjusted or not, and reads every font-relative unit there: a hundred `x`s of the axis
    face at 10.11px are 50 times 10.09375px, at 13.3333px 50 times 13.328125px. rinch's provider
    reads `ex`/`cap`/`ch`/`ic` at these sizes with no adjustment (`font_metrics::scale`); text is
    shaped there since item 34. Pinned by the fork's
    `an_unadjusted_font_is_made_at_chromes_sizes` and rinch's `font_units_chrome_3847_tests.rs`.
34. **Unadjusted text is drawn at Chrome's sizes, and lines are read at the effective size**
    (`728f65cb`, `9400fe5b` and the docs-only `350b78f6`; fork PR joeleaver/parley-fork#30, rinch #3860). Text with no `font-size-adjust` is
    shaped at `UsedSize::made_at` of its font size: 16.8px (1679.9999 hundredths in `f32`) is
    16.79px, drawn at 16.78125. A run's metrics (its line, decorations and caret) are read at the
    **effective** size, adjusted or not: Chrome 159's Inter line agrees with that at 433 of 433
    sizes picked around the ones it rounds over at, with the computed size at 338 and the drawn
    size at 330. `ResolvedStyle::css_font_size` keeps the size before the layout's scale, since
    scaling and unscaling it can lose an ulp and with it a hundredth (74 of 560 sizes at 1.5).
    - **The 1/64 px step is FreeType's**, so Linux's and Android's; the hundredths are Blink's on
      every platform. rinch takes both everywhere, as item 32 does for adjusted text, so a layout
      is the same on each. The fork's line-breaking data was upstream's (Chrome 149, a system
      without the step); it is recorded again in Chrome 159 on Linux, and all 2048 cases agree
      within 1/64 px of line width.
    - **At a real device scale** (`--force-device-scale-factor=1.5`) Chrome takes both steps in
      device pixels, so 392 of 477 text widths differ slightly from scale 1. rinch takes them in
      CSS px at every scale: its layout does not depend on the scale.
    - **A height's aspect is `units * (size / upem)` over the size**, the arithmetic rinch's
      provider reads `ex` and `cap` with, and so `from-font`'s factor (#3864). As `units / upem *
      size` it could differ by an ulp and take a hundredth off the size: 48 of 636 `from-font`
      sizes on the axis face. No one form gives Chrome's answer everywhere: 12px `ex-height 0.7`
      and 16px `0.525` are now 1/64 px under, and 16px `0.49375` under `none` is exact.
    Pinned by the fork's `unadjusted_text_is_shaped_at_chromes_drawn_size` and
    `metrics_are_read_at_the_effective_size`, and rinch's `font_sizes_chrome_3860_tests.rs`.
35. **An inline element's edge boxes stand at its physical sides** (`005bf263` to `1d49df68`,
    `parley/src/inline_edges.rs`, `layout/line_break.rs`; joeleaver/parley-fork#31, rinch #3870).
    rinch pushes an inline element's margin, border and padding as inline boxes, and item 7 made
    each a neutral: in a right-to-left paragraph the end edge of `a<span padded>b</span>` went to
    the far side of the Latin run. `TreeBuilder::set_inline_edges` names, per element, what it
    holds (`InlineEdges`: its text and its boxes), its direction (`is_rtl`) and which two boxes are
    its left and right edge; a box number the layout does not have is no edge, and elements out of
    document order are put in it.
    Those take no part in the bidi analysis (the text resolves as if they were not there), and
    `reorder_with_edges` places them after a line is reordered. The rule, measured in Chrome 159:
    - the left edge stands left of the element's **leftmost item on the line**, the right edge
      right of its rightmost, an inner element's inside an outer's. For an element in one bidi run
      that is the level of the content beside the edge; in mixed text it is not:
      `דהו <span>abc אבג</span> דהו` in a left-to-right paragraph has both edges round all the
      element covers, the foreign text between its pieces included;
    - which line gets which side is still the element's `direction` (start edge on its first line,
      end edge on its last);
    - an element holding nothing on the line has its edges together, at the level of the content
      after it, or the paragraph's where none follows. An empty element without edges (a `Strut`
      box) inside another is held at that level too; rinch pushes one where its strut is not
      its parent's (#1463), and inside an element with edges always
      (`IfcText::is_inside_edges`, #3983), so the edges of `x<span>אבג<b></b></span>y` in a
      right-to-left paragraph reach round the `y`, as in Chrome;
    - L1 (item 8) looks past edges, and collapsible spaces that hang at the line's end are not
      content, and hang past an end edge pushed after them; kept ones (`keeps_trailing_spaces`) are;
    - the forced break that ends a line is content, so an element holding it reaches to the line's
      end, but the break itself is outside every edge, at that end (`split_break`): an edge after a
      break is on the break's line only.

    **The caret beside an edge** (`Cursor::geometry` and `Cursor::line_index`, from one private
    `anchor`; measured with a real selection in Chrome 159) is against the text beside it:
    - between letters that run on in one direction, after the first, before the edge;
    - at a change of direction the affinity says which letter. Downstream after text of a higher
      level, with an element's edge there or only the line's last space after it, is against that
      text and not past the edge;
    - at a line's start or end, beside text against the paragraph, at that end of the line's
      outermost *content* (`Line::content_edge`), inside the edges there. After digits that end a
      line with a hard break it is against the break (`is_against_break`).

    `Cluster::from_line_x` and `position_at_cluster` are the way back, for a point and for up and
    down alike: the outer half of the line's outermost letter is the line's end, and at a letter's
    side the position drawn there. rinch's rule for all carets is the module doc of
    `text_query/edge_caret.rs`.

    An edge's `bidi_level` says which way the line runs at that end of its element (the lower of
    the levels on the two sides), for the caret. A run is split at an element's end only where the
    order needs it, and a layout with no edges, or with every level 0 and no right-to-left
    element, keeps no data and takes no extra pass. An atomic inline is still item 7's neutral.
    Pinned by the fork's `tests/test_inline_edges.rs` and rinch's `inline_box_bidi_2542_tests.rs`
    (101 paragraphs, order against Chrome 159), `inline_outline_edges_3851_tests.rs` (pixels) and
    `caret_beside_boxes_tests.rs`.

    **What rinch does with the pieces** (#3983). The edges say how far an element reaches; its box
    is drawn, outlined and hit piece by piece, one box for each stretch of the line only it covers
    (`ifc::LineContent::pieces`, one box where the line is not `mixed`), its padding and border
    sides on the outermost two. What is still the union, one per line: the element's bounding
    rectangle (`text_query/inline.rs`) and the containing block of what is positioned in it
    (`out_of_flow/span_fragments.rs`).
36. **A character X9 removes has the level of what follows it** (joeleaver/parley-fork#32,
    `parley_engine/src/bidi/mod.rs`, rinch #3983), or the paragraph's at the end, as ICU gives it;
    it had the level of what precedes it. In a right-to-left paragraph the PDF of
    `ab x<RLE>c<PDF> d` is left of `ab`, with the space, and so is the left edge of an element
    that ends there; the caret at the end of a `unicode-bidi: embed` element is where Chrome's is.

**Hebrew and hyphens** (#2622): the UAX #14 data and rules ICU4X carries allow no break after a
hyphen or a soft hyphen between Hebrew letters (the old LB21a, `HL (HY | BA) ×`); Unicode 15.1 has
`HL (HY | BA) × [^HL]`, and Chrome 157 breaks `שלום&shy;עולם` and `שלום-עולם` there.
`ifc::chrome_break` (so the override and `ifc::TextBreaks` alike) adds the break
(`ifc::hebrew_hyphen_break`; ICU4X's data gives the soft hyphen class HH, Unicode 17's).

The other parley 0.12 line-break differences are rinch's to fix, in how it hands text to parley
(`ifc::IfcText::wrap_spaces`, `ifc::CHROME_LINE_BREAKS`) and in the seams pass
(`ifc::pre_seams_needed`, `ifc::break_overflowing_spaces`). `wrap_spaces` hands parley a `nowrap`
or `pre` element's collapsible space as wrapping where Chrome has an opportunity before it, which
Chrome decides item by item from the content before the space (`ifc::IfcText::last_wraps`,
#2238): text or a box whose element wraps allows it and one whose element does not takes it
away, an element's end passes it on (and allows it where an element that does not wrap closes
into one that does), and an element's start allows it when that element wraps and takes it away
when it does not, even an empty one. So `aa<span normal>hello</span> ccc` in a `nowrap` root
breaks after `hello` with end padding, a border or a margin on the span, or a padded child at
its end, and so do `aa<span><span normal>hello</span></span> ccc` and `aa<span normal><span
nowrap>hello</span></span> ccc`; `…hello</span><span></span> ccc` and `…hello</span><span
nowrap> ccc</span>` do not (Chrome 156). An element's end inside a `display: contents` element
closes into the nearest ancestor with a box, text that does not wrap in a contents element whose
boxed ancestor wraps takes the opportunity away, and a `<wbr>` gives one that empty elements after
it do not take away (review of #2258); a `<wbr>` right before text that does not wrap makes its
own opportunity since #2261 (`IfcText::push_wbr`). The seams and edge-box passes ask the same answer
(`ifc::UnhungSpaces::space_breaks`), and a paragraph with such a space is broken at its width
even when none of its text wraps.

Three more such breaks, all Chrome 156's (`tests/it/line_breaking/nowrap_seam_breaks_tests.rs`):
- **The end of text that does not wrap, right before wrapping text** (#2390). The opportunity
  between a `nowrap` or `pre` element's last character and the next text belongs to the element
  both are in, which wraps, so the pair decides it: `Say <span pre>abc-</span>123` breaks after
  `-`. parley takes a break's wrap mode from the text before it and has none there, so such a
  paragraph takes the seams (`UnhungSpaces::text_seams`, found by
  `RinchDocument::nowrap_text_seams` and confirmed against the text with `ifc::TextBreaks`), and
  every soft wrap of it goes through `css_line`: parley stops at an earlier opportunity than
  CSS's. Fourteen rows of the #1243 corpus (`<span pre>cccc?</span>dddd`) now match Chrome.
- **A space that hangs after a box** (#2353): there is no break before it when it wraps
  (`edge_break_allowed`), so the space after an overflowing `nowrap` run of boxes hangs on the
  run's line and what follows starts the next line at its start. One that does not wrap leaves
  the box's own opportunity (#1238 `p294`).
- **An out-of-flow box gives no opportunity of its own** (#2352): `wrap_allowed_after` looks past
  a float's box (`LineUnit::out_of_flow`) to what precedes it, so a float inside a `nowrap` run
  after content of the run keeps the run on one line, overflowing. Laid out again beside the
  floats it placed (no placer), a line holding its own float after content does not move down
  for it, as in the pass that placed it (#2331).

## Stylo Fork

**Carried since 2026-12-15** (for #3604). rinch depends on Stylo from
https://github.com/joeleaver/stylo-fork, pinned by rev (`c3b58809d90405690b014169dbecfd930699be19`,
fork PR joeleaver/stylo-fork#13 into `rinch-patch`, item 13, after #12's `7456f6cb`) in the root `Cargo.toml`'s
`[workspace.dependencies]`: `stylo`, `stylo_traits`, `stylo_dom`, `stylo_atoms`,
`stylo_static_prefs`, `servo_arc` and `selectors` all name the same repository and rev, so every
Stylo-family crate (with `stylo_derive`, `stylo_malloc_size_of`, `to_shmem` and
`to_shmem_derive`, which Stylo's own workspace names by path) is built from one checkout, and
`Cargo.lock` holds one of each. `rinch-dom` and `rinch-html` take `selectors` from the workspace.

**Branch `rinch-patch`** starts at upstream's `v0.22.0` tag, `34d25f741765a0bdb894f8271852e633299352d8`
("Bump stylo to 0.22.0, and more", servo/stylo#473). That is the commit every crate rinch used
from crates.io was published from (each crate's `.cargo_vcs_info.json` names it), and the published
sources of all eleven crates are byte-identical to the tag's directories, apart from the
workspace `README.md` that `cargo publish` copies into six of them. So pinning the tag itself
changed nothing: no perf counter baseline moved (#3617). Fork PRs merge into `rinch-patch`; nothing is
filed or pushed upstream to servo/stylo. A Stylo bump rebases the fork's commits onto the new tag.

**One `[patch.crates-io]` entry, for `selectors`.** `css-inline` (a dependency of `rinch-html`)
depends on crates.io's `selectors` 0.41. Without the patch the build would compile a second
`selectors` (and through it a second `servo_arc`) beside the fork's. Nothing would break, since no
`selectors` type crosses between css-inline and rinch (`rinch-html`'s `user_sheet.rs` has its own
`selectors` implementation, and `clean.rs` only calls `CSSInliner`), but each copy is compiled
and linked. The patch names the same repository and rev as the
workspace line, so cargo resolves both to the one package. No other crate outside the Stylo family
names a Stylo-family crate (`cargo tree -i servo_arc`, `-i stylo_atoms`, `-i to_shmem`). Move the
patch's rev with the workspace lines; a mismatch shows as two `selectors` in `Cargo.lock`.
A `[patch]` applies only to the workspace that declares it, so an app on rinch builds a second
`selectors` and `servo_arc` (crates.io's, for css-inline) unless it copies the line; no type crosses between the two
copies, and `docs/src/guide/getting-started.md` gives the line as optional. The rev in that guide
moves with this one.

The fork's commits on top of the tag:

1. **`:has()` dependencies for every compound** (fork PR #1, `df2c3cda`, rinch #3604): upstream's
   a971ee945 (Bug 2090823, landed after 0.26), cherry-picked unchanged with `-x`.
   `RelativeSelectorDependencyCollector::visit_whole_selector` reset the per-compound state but not
   `compound_state_attributes`, and it visits compounds right to left, so once one compound had
   filed a dependency every compound to its left skipped `add_non_unique_info`. A compound holding
   only a type, `*` or `:not()` (the `p` of `div:has(> p + .y)`, `*`, `:not(.y)`) got no
   `type_to_selector` / `any_to_selector` entry, and a child arriving or leaving before the `.y`
   never restyled the anchor, in Stylo's mutation invalidator and in rinch's own passes
   (then `relative_own_dependencies.rs`, gone since #3619) alike. Test: `tests/it/style_and_selectors/has_3604_3611_tests.rs`
   and the patterns added to `has_child_list_twin_3598_tests.rs`'s random oracle. A bump to a
   Stylo that has the commit drops it.
2. **`font-optical-sizing` and `font-variation-settings` are prioritary** (fork PR #2, `ff3af0b0`,
   rinch #3463; not upstream, whose `main` still cascades them in declaration order).
   `ex`, `ch`, `cap` and `ic` read the first available font at its optical size and variation
   axes (`font_metrics.rs`), and a non-prioritary longhand is applied in declaration order, so a
   `width: 10ex` declared before `font-optical-sizing: none` on the same element was computed
   with the inherited value. Chrome reads the element's own. Both now depend on `appearance`, as
   `font-weight` does, and `line-height` depends on both. Test:
   `tests/it/text_and_fonts/font_metric_units_opsz_3449_tests.rs` (three tests fail without it).
3. **The scroll-snap properties and `scrollbar-gutter` in the servo build** (fork PR #2,
   `9db87c32`, rinch #3629; not upstream). `scroll-snap-type/align/stop`, `scroll-padding-*`,
   `scroll-margin-*` (logical longhands and shorthands included) and `scrollbar-gutter` were
   `engine = "gecko"` and dropped at parse; they are behind `layout.unimplemented`, which
   `dom_impl::set_stylo_prefs` turns on. No Rust changed: their value types already built for
   servo. What rinch does with each: `paint-and-damage.md`, at the viewport propagation of the
   scroll properties, and "Scroll snapping" there. Tests:
   `tests/it/style_and_selectors/scroll_snap_properties_tests.rs`,
   `rinch/src/app/tests/scroll_padding_tests.rs`.
4. **`:has()` invalidation at the front of a child list and for `of S`** (fork PR #3,
   `6c0efca8`, rinch #3619; not upstream, whose `main` has both gaps). `can_be_ignored` no longer
   takes the next sibling as the stand-in for a mutated first child when a `+`/`~` follows the
   dependency's compound (under `div:has(> .x + .y)`, removing the first of `[.x, .x.y]` was
   skipped because `.x.y` matches `.x`), and `:nth-child(… of S)` / `:nth-last-child(… of S)` are
   filed under `TSStateForInvalidation::NTH` (never an edge state), so the position hook
   (`relative_position.rs`) finds them as it does a plain `:nth-child()`. rinch carried both as
   workarounds from #3598 to #3619 (`relative_own_dependencies.rs`, `NthOfInHas`); they are gone.
   Tests: `has_child_list_twin_3598_tests.rs`, `has_3604_3611_tests.rs`,
   `perf_has_position_scenarios.rs` (seven fail without the commit).
5. **A registered custom property in `ex`/`ch`/`cap`/`ic` sees the element's own font
   properties** (fork PR #4, `c4757294`, rinch #3632; not upstream). The `FontUnits` reference
   ensured only `font-size` (and `font-family`, through `-x-text-scale`), so `--x: 10ex` read the
   face at the inherited weight, width, style, size adjust, optical size and axes. It now applies
   every property in `FIRST_AVAILABLE_FONT_PROPERTIES` (`data.py`, with `writing-mode` and
   `text-orientation`) first (`Cascade::ensure_first_available_font`), except one whose value
   references a custom property or `attr()` not resolved yet, which is applied after the custom
   properties and read meanwhile at its inherited value, as Chrome does. Reached only with
   `@property` on, which rinch holds off; the test turns it on in a program of its own:
   `crates/rinch-dom/tests/registered_font_units_3632_tests.rs`. Which properties are postponed
   is item 7.
6. **Public accessors for `ScrollSnapType` and `ScrollSnapAlign`** (fork PR #5, `ca614381`,
   rinch #3630; not upstream). Their fields were private to Stylo, so nothing outside it could
   read a computed snap type or alignment; `axis()`, `strictness()`, `block()` and `inline()`
   return them. No behaviour changed. Read by `computed_style` for scroll snapping
   (`paint-and-damage.md`, "Scroll snapping").
7. **A font property is postponed only on a real cycle** (fork PR #6, `91fb4014`, rinch #3646;
   not upstream). Item 5 postponed a property on any reference not resolved yet, so the answer
   depended on the order custom properties are visited in (`--w2: 900; --w: var(--w2);
   font-weight: var(--w)` was applied or not as `--x` came before or after `--w`). Now:
   - The `FontUnits` node of `substitute_all`'s traversal has edges to the custom properties and
     `attr()`s that those properties' declarations reference (`visit_font_property_references`),
     so they are resolved before the font is applied. A reference that may lead back to the node
     (`may_reach`, an over-approximation: a missed path would be a real cycle edge and invalidate
     `font-size`) gets none, and its property is postponed as before; that is Chrome's answer for
     `--w: calc(var(--x) / 1px * 8); font-weight: var(--w)`.
   - Only the winning declaration decides (`apply_prioritary_declarations`): an overridden
     `font-weight: var(--w)` no longer postpones the element's own `font-weight: 900`. Only a
     fallback that is used counts (`references_resolved`).
   - Line-height depends on the same properties. The `LhUnits` node gets the same edges and
     applies the postponed properties it can before line-height; a property still postponed is
     kept out of line-height's dependencies (`Cascade::postponed_prioritary`) until the final
     pass, and line-height itself waits when such a property may lead back to the `lh` unit, which
     then reads the parent's line-height, as Chrome does.

   Tests in `registered_font_units_3632_tests.rs`; each #3646 case fails on `ca614381` or on an
   earlier commit of the PR. Item 8 narrows where the postponement applies.
8. **A font property's custom properties read the parent's font** (fork PR #7, `7144da7b`, rinch
   #3688; not upstream). Chrome applies the font properties together and builds the font after
   them, so a custom property it resolves for one of them reads the inherited font and
   line-height in every font-relative unit (`--y: 2lh; --num: calc(var(--y) / 1px * 20);
   font-weight: var(--num)` gives `--y` twice the parent's line-height, whatever the element's own
   font-size and line-height), keeps that value wherever it is read, and the weight is applied
   before a `--x: 10ch` beside it. Item 7 postponed the weight past `--x` whenever its chain held
   a font-relative unit. `resolve_font_property_chains` now runs first in `substitute_all`:
   - It resolves the references of font-size's winning declaration, with the `FontUnits` node's
     edges limited to that declaration's (`Context::font_size_pass`): font-size's references are
     cycle edges, but only its winner's (`--y: 1ex; font-size: calc(var(--y) * 3)` beside the
     weight gives `--y` its initial value; an overridden `font-size: var(--y)`, or line-height's
     `var(--y)`, does not).
   - Then what the other font properties' winning declarations reach (fallbacks where used), with
     no edge to `FontUnits` or `LhUnits` (`Context::in_font_property_chain`): nothing of the font
     is applied yet, so they read the parent's.

   Item 7's postponement is left for a winner decided by a `var()` that substitutes a revert
   keyword or by cascade flags, and for a chain through `attr()`, whose value keeps its edges.
   Outside the pass, the nodes' edges are item 9's. Tests in `parent_font_chains_3688_tests.rs`,
   against Chrome 159; each fails on `91fb4014` or on an earlier commit of the PR.
9. **`line-height: normal` is the font's, a node's cycle edges are its winner's, and `from-font`
   reads the font's own aspect** (fork PRs #8, `95a281be`, rinch #3695 and #3698, and #9; not
   upstream).
   - Servo's `Device::calc_line_height` answered 0 for `normal`, so `lh` and `rlh` against it
     were 0. `FontMetricsProvider` has a required `query_normal_line_height`, which rinch answers
     (`crate::font_metrics`) with the first available font's ascent, descent and line gap at the
     used size, each rounded to whole pixels, then summed: the height parley's quantized layout
     gives a line of it, and Chrome 159's (Inter 13px is 16, not 15.73). Asking marks font
     metrics used. rinch also hands the Device the root's line height
     (`sync_root_line_height`, beside the `rem` basis), so a descendant's `rlh` reads it; before,
     it read Stylo's initial 19.2px. A change of it restyles every descendant once some style has
     read it (`root_line_height_used`, `full_restyle_root_line_height`).
   - Outside item 8's pass, the `FontUnits`, `LhUnits` and `ColorScheme` nodes had edges to
     every declaration recorded for them, overridden ones too, and `FontUnits` to line-height's.
     `cycle_declarations` keeps each node's own property's winning declaration, and the next while
     one may substitute a revert keyword (a fallback or an `attr()`): an overridden `font-size:
     var(--y)` or `line-height: var(--y)` puts `--y` in no cycle, nor does `--y: 1em; line-height:
     var(--y)`, as in Chrome.

   - `font-size-adjust: from-font` (fork PR #9, `ee1c2646`, rinch #3701) is resolved against
     the font with `font-size-adjust: none` (`Context::query_unadjusted_font_metrics`): while
     the property is computed the style holds the inherited adjustment, which rinch's provider
     applies, so under an adjusted ancestor `from-font` read the ancestor's factor.

   Tests in `line_height_units_3695_3698_tests.rs` and `font_width_size_adjust_3687_tests.rs`
   (`from_font_under_an_adjusted_parent_reads_the_faces_own_aspect`), against Chrome 159; each
   fails on the pin before its fork PR.

10. **`font-size-adjust` after the element's own font properties** (fork PR #10, `01f42cb3`,
    rinch #3719). `from-font` queries the element's first available font, but in
    `PrioritaryPropertyId` order `font-size-adjust` comes before `font-style`,
    `font-variation-settings`, `font-weight` and `font-width`, so the query saw the parent's
    values of those (a `font-weight: 900` child of a 400 parent read the 400 face). `data.py`
    makes every first-available-font property a dependency of `font-size-adjust` (an assert
    keeps the list in step with `FIRST_AVAILABLE_FONT_PROPERTIES`), and
    `ensure_first_available_font` applies each property's own font dependencies before it
    (`ensure_first_available_font_property`, postponing it while one of them waits on an
    unresolved reference, as before). Tests in `from_font_own_font_3719_tests.rs`, against
    Chrome 159; they fail on `ee1c2646`.

    The postponed path is pinned too (#3745, `registered_font_units_3632_tests.rs`'
    `from_font_waits_for_a_postponed_font_property`): a `font-weight` waiting on a registered
    `--x: 10ex` holds `font-size-adjust: ch-width from-font` back with it, which then reads the
    face at the final weight, as Chrome 159 does in either declaration order. A `line-height` in
    `lh` met while `font-size-adjust` waits is applied after the postponed properties (item 7's
    order), so it reads the element's own adjustment, not the parent's; Chrome agrees
    (`lh_beside_a_postponed_size_adjust_reads_the_elements_own`).

11. **`-webkit-user-modify` in the servo build** (fork PR #11, `249fb262`, merged as
    `d30c31a7`, rinch #3768; not upstream). A servo-only inherited longhand in `longhands.toml`
    (`inherited_ui`, keywords `read-only | read-write | read-write-plaintext-only`, initial
    `read-only`), the three Chrome 159 parses. rinch reads its computed value to decide whether a
    focused element is editable for `:focus-visible` (`focus-and-keyboard.md`, #3758's
    paragraph), and its UA sheet maps `contenteditable` onto it. `data.py` drops a name the
    engine declares as a longhand from the counted unknown properties: Gecko counts
    `-webkit-user-modify` there, and the servo build put both lists in one phf map, a duplicate
    key. Tests in `focus_visible_user_modify_3768_tests.rs`; they fail without the property.

12. **Media queries say when they read the initial font's face; `from-font` with no x-height is
    `1`** (fork PR #12, rinch #3746 and #3717). `Device::used_media_query_font` is set when a
    media query resolves a length in `ex`, `ch`, `cap`, `ic`, `lh` or a root form (`em` and `rem`
    read only the initial size; `NoCalcLength::reference_font_size_and_length`). rinch resolves
    the initial font's face before evaluating media queries only once one has
    (`style_resolution/media_font.rs`): before, every document resolved it on each flush and
    Device install, and a font registration re-evaluated every media query. In the servo build
    `font-size-adjust: from-font` takes an aspect of `1` for a face with no x-height (rinch's
    provider answers none only for an `x` glyph with no ink), as Chrome 159 leaves such a face's
    size alone though its `ex` is half an em; gecko keeps `0.5`. Tests in
    `style_resolution/media_font_tests.rs` and `font_size_adjust_fallbacks_3717_tests.rs`; they
    fail on `01f42cb3`.
13. **Computed font sizes are not rounded, and `from-font` leaves every size alone** (`c3b58809`,
    fork PR #13, rinch #3861 and #3864; not upstream). `FontSize::quantize_font_size` only limits
    the size in the servo build. Chrome 159's computed value is the specified size at all 9531
    cases of a sweep from 10 to 64px; rounded, `20em` at 16.8px was 336.25px, not 336, and `40em`
    at 19.2px 767.5px, not 768. An animated size (`from_animated_value`) never was rounded, so no
    cache sees sizes it did not before. `font-size-adjust: from-font` divides the metric by the
    **effective** size the provider reads it at (`UsedSize::effective`); divided by the computed size, the aspect was short and the used size a
    hundredth or more under Chrome's, which is the unadjusted size in all 9531 cases. Tests in
    `font_sizes_chrome_3860_tests.rs`.

## tiny-skia Fork

**Carried since #3314 (clip masks the size of their clips).** `rinch-dom`'s software painter
depends on `tiny-skia` 0.12.0 from https://github.com/joeleaver/tiny-skia-fork, pinned by rev
(`4b1ab30f301acd62c14b5a68c52ec633ad9c8414`, on `rinch-patch`, its merge of fork PR
joeleaver/tiny-skia-fork#3, far bounds, for #3757; before it `1891061`, the merge of #2, full
masks, for #3660, and `7c7cace`, the merge of #1:
`ec91150`, masks of any size with an origin, and `a65ee0c`, the review's fixes: a faster load of
a full-size mask, `MaskCtx::load`, and origins far from the surface). The line is in one place, `crates/rinch-dom/Cargo.toml`. Like the Taffy, parley and
Vello forks it is a dependency, not a `[patch]` entry; nothing is filed upstream.

**What it changes.** A `Mask` may be smaller than the pixmap it is drawn through and sit at an
origin (`Mask::new_at`, `origin`, `set_origin`): coverage outside its rect reads 0, so a draw
through it is byte-identical to a draw through the surface-sized mask with the same bytes in that
rect and zeros elsewhere. `set_pixmap_size(Some(size))` names the pixmap a mask is used with;
`fill_path` and `intersect_path` accept a mask of another size only when it is set, so the painter
sets it on every mask it makes (`skia_painter/mask_pool.rs`, `wrap_mask`). A mask with no origin
and no pixmap size behaves as upstream's.

**Full masks (#3660).** `Mask::new_full_at(x, y, w, h)` is a mask of coverage 255 over its rect
(0 outside, as for any mask at an origin) that holds no bytes; `is_full()` says so and `data()` is
empty. `MaskCtx::load` fills 255 for the lanes inside it, so a draw through it is byte-identical
to one through a mask of 255 bytes. Anything that writes or hands out its bytes (`data_mut`,
`take`, `fill_path`, `subpixmap`) gives it its 255s first; `intersect_path` takes the path's
coverage as its bytes; `invert` and `clear` leave zeros. Equality is by coverage. The painter makes
one for every whole-pixel rect clip (`paint-and-damage.md`, "The software painter's caches"); the
fork's `tests/integration/mask_full.rs` holds it to a mask of 255s through every draw.

**Far bounds (#3757).** Upstream rounds a path's bounds to `i32` with saturation, so a fill or
clip with a side past about `±2^31` (yet under the quarter of `f32::MAX` that
`is_too_big_for_math` refuses whole, such as `Rect::new(-1e30, 3.0, 1e30, 10.0)` pushed through
`Painter`) drew nothing without anti-aliasing, and with it shifted its saturated first row past its
last: a debug assertion in `scan/path.rs`'s `walk_edges`, and wrong rows in release. The fork cuts
the bounds to the clip grown by a pixel (`scan::bounds_near_clip`) before rounding them; nothing
is drawn outside the clip and roundings at its edge are unchanged, so every fill that worked
covers the same pixels, and a far one covers what it would with its sides just past the surface.
A diagonal side is cut by the clipper in `f64`, exact to well under a pixel only while its points
are within about `1e13`. The fork's `tests/integration/huge_coords.rs` and rinch's
`skia_painter/huge_clip_3757_tests.rs` hold far sides to near ones.

**Two copies of tiny-skia.** `resvg` (SVG images, `svg_image.rs`) and `sctk-adwaita` (winit's
Wayland decorations) still depend on crates.io's `tiny-skia` 0.12.0, so the build has both. No type
crosses between them: `svg_image` (`svg_image.rs` and `svg_image/`) uses `resvg::tiny_skia` throughout and hands rinch plain
RGBA bytes, and the painter's own pixmaps and masks are the fork's. Do not pass a `Pixmap`,
`Mask` or `Transform` from one to the other; it would not compile, and converting by hand would
copy the pixels. The second copy, with this change's painter code, added 397,656 bytes to a release `hello-rinch-dom` (45,482,032 → 45,879,688, 0.9%; measured 2026-12-11). Moving `resvg` onto the fork would need a
fork of `resvg` too; a tiny-skia bump rebases the fork's commits onto the new tag.

## webrtc-rs Forks

**Carried since #3267 (screen share's far-end end, #3207).** `rinch-rtc`'s native backend
depends on `webrtc` and `rtc` (webrtc-rs 0.21.1) from https://github.com/joeleaver/webrtc-fork,
pinned by rev (`4335da25ef3711084b4b04bed644fe7b4390b8b7`, the head of joeleaver/webrtc-fork#5: #4's head,
`3e42767a`, which `rinch-patch` merged at `7fdff697`, plus #3989: the `rtc` moves, a remote track whose codings
are its receiver's, and one event entry for each receiver). Both lines in
`crates/rinch-rtc/Cargo.toml` name that repository and rev, and they are the only place either crate is named. Like the other forks it is a dependency,
not a `[patch]` entry. Nothing is filed upstream to webrtc-rs.

There are two forks, because upstream `webrtc` carries its sans-IO core, `rtc`, as a **git
submodule** (path `rtc`, a workspace of `rtc-*` crates), and its `Cargo.toml` names it by path:

- **joeleaver/rtc-fork**, `rinch-patch`: upstream `rtc` at the v0.21.1 rev (`2a732df5`) plus
  joeleaver/rtc-fork#1 and #2, merged at `f7d98a20`. A stopped transceiver's m-section is offered and
  answered with **port 0** (RFC 9429 5.2.2, 5.3.1), outside BUNDLE, with `a=inactive`.
  Upstream offered it on port 9 with `a=inactive`, so the far peer's transceiver went inactive
  and its remote track only muted. The same patch handles a remote port-0 section that has no
  direction attribute, as browsers write it: it stops the transceiver for that mid. Before the
  patch, such a section was skipped because no direction was read. With no transceiver, the
  answer still has an m-line for it, rejected (RFC 3264 6). An answer that rejects a section
  stops the offerer's transceiver (5.11), and the candidates go on the first section that is
  not rejected, not on section 0. #2 makes `inactive` a direction again: upstream stopped a
  transceiver on any remote `a=inactive` (its stand-in for the port 0 it never sent), which with
  #1 became permanent, so a section set inactive could not come back to sendrecv. An answer now
  writes the transceiver's direction intersected with the offer's reverse (RFC 3264 6.1), and
  negotiationneeded compares an answer with that (W3C webrtc 4.7.3, 5.3.2). One consequence: an
  unpatched webrtc-rs peer, which stops a transceiver by sending port 9 with `a=inactive`, now
  only mutes a rinch peer's remote track (JSEP reads that as a pause), where it used to end it.
  The tests are rtc-fork's `tests/stopped_transceiver_rejected.rs`.
  joeleaver/rtc-fork#3 (merged at `3edf00f1`, #3276) gives **every transceiver a receiver**
  (W3C webrtc 5.4: a transceiver always has one), whatever its direction. Upstream made one only
  for a direction that received, so the transceiver an answerer makes for a recvonly offer
  (sendonly) had none, and when the offerer later sent on that section `start_rtp` found no
  receiver and the track never surfaced. An undeclared SSRC still binds only to a transceiver
  whose direction receives. It also adds `RTCRtpTransceiver::kind`. Tests: rtc-fork's
  `tests/receive_after_direction_gains_recv.rs` and the `bind_undeclared_ssrc` unit tests.
  joeleaver/rtc-fork#4 (`0601ed0e`, merged at `f138483e`, #3974) binds an undeclared SSRC only once `start_rtp` has
  applied a description in which the far side sends on that section (the receiver's `receiving`
  flag). The direction alone gains `recv` with the offer, before the receiver has its track, and
  a packet in between opened a stream with no id and no kind. The flag, not "the track is
  unset": a section that receives again after a pause still has its old track. Test:
  `media_before_the_answer_opens_no_stream_and_media_after_it_opens_the_offered_one`.
  joeleaver/rtc-fork#5 (`4c62fb71`, #3989) is for **streams the description does not declare, on
  several sections**. A section with `a=msid` and neither `a=ssrc` nor rids made setting the
  answer fail unless it was the only section; now its stream opens on the section its MID names,
  else on the only one set up to receive its payload type (an open offer's sections count too), else
  nowhere (RFC 8843 9.2, as browsers do). A retransmission or FEC packet opens none. And a received track always has a kind and an id
  that no other section has, since packets reach the application by track id: one with no
  `a=msid`, or the same as another section's, gets its own, and keeps it for as long as the
  description gives the same name. **One table, `peer_connection/remote_streams/`, says whose an
  SSRC is**, with every way in and out, and the track codings, interceptor bindings and statistics
  are made from it (upstream has each keep its own). Per-section stream state is bounded and
  lasts as long as the section: learned SSRCs survive a renegotiation and a pause (upstream forgot
  them, and the sender no longer names the section by then), and go when the transceiver stops or
  the connection closes. Each layer is kept once, with 16 streams, and a section has 64 in all;
  past that the one not heard for the longest time goes. `rtc-srtp` keeps the state of 4096 remote
  SSRCs, each from its first authenticated packet on.
  Not done: an RTX stream that nothing declares is dropped, not joined to its media stream as
  Chrome does. Tests: the table's own (`any_sequence_keeps_every_stream_on_its_section` runs random
  descriptions, packets and stops against an oracle), `test_remote_ssrc_states_are_bounded`, and
  rinch's `media_answerer_section.rs`. It also names P-256 in `rtc-dtls`'s
  `Certificate::generate_self_signed`: rcgen 0.14.12's default key is P-384, which `rtc-dtls` cannot
  sign with. Calls do not use that function.
- **joeleaver/webrtc-fork**, `rinch-patch`: upstream `webrtc` at its v0.21.1 rev
  (`d658b5a8`, the release rinch took from crates.io before), with `.gitmodules` and the `rtc` gitlink pointed at rtc-fork's `f7d98a20`
  (joeleaver/webrtc-fork#1, #2), then at `3edf00f1` (#3), `0601ed0e` (#4) and `4c62fb71` (#5). #3 also adds
  `RtpTransceiver::kind`: a transceiver a remote offer made has no sender track and no receiver
  until media flows, so nothing else tells its kind (`tests/transceiver_kind.rs`). #5 also ends a
  `TrackRemote` that another one replaces on its receiver (`tests/replaced_tracks_end.rs`).

**One `rtc` in the graph.** Cargo fetches a git dependency's submodules and finds the `rtc`
package (and every `rtc-*` crate) inside webrtc-fork's checkout. So `rtc` named from the same
repository and rev is the very package `webrtc` uses. Naming crates.io's `rtc`, or rtc-fork
directly, would put a second copy beside it, and `SctpMaxMessageSize` would then be a different
type. Check with `cargo tree -p rinch-rtc -e normal -i rtc` (one `rtc`, from webrtc-fork), and
check that every `rtc-*` entry in `Cargo.lock` has webrtc-fork as its `source`.

**Moving a fix in.** Branch rtc-fork from `rinch-patch`, open the PR against `rinch-patch`, and
merge it there. Then move webrtc-fork's `rtc` gitlink to the new `rinch-patch` tip, in a PR on
webrtc-fork's `rinch-patch`. Finally, change the rev on both lines in rinch-rtc's `Cargo.toml`
to webrtc-fork's new merge commit. **Bumping webrtc-rs** rebases each fork's commits onto the
new upstream revs: rtc-fork first, then webrtc-fork with the gitlink moved. The rinch side's
`tests/it/media_screen.rs` (`a_shared_screen_reaches_the_far_peer_fitted_and_ends_when_the_person_stops`)
pins the port-0 behaviour end to end, offer and answer, and
`media_loopback::native_media_end_to_end` an inactive section coming back to sendrecv.

## TLS and its crypto provider

`rustls` does its cryptography through a *provider*, `ring` or `aws-lc-rs`. A library that
does not name one gets the one of the process, else the only one in the build; with none or
two in the build `rustls` panics. `ureq` turned on `ring` up to 3.5 and turns on `aws-lc-rs`
from 3.6, so `rinch-ws`, which had `ring`, would have panicked on every `wss://` (#3940).

- **Every rinch crate uses `ring`,** and names it: `crypto_provider()` in
  `rinch-http/src/native.rs` and in `rinch-ws/src/native/net.rs`, `agent()` in
  `rinch-tabler-icons/build.rs`; `rinch-rtc` chooses it per connection (`crypto-ring`, `rtc.md`).
- **The app's comes first.** One it installed for the process
  (`CryptoProvider::install_default`) is used by `rinch-http` and `rinch-ws`; neither ever
  installs one. `rinch-http` asks when it makes its agent, with the first request.
- **An app may have both in its build,** through another library: since each crate names its
  provider, nothing is left to choose.
- `ureq` and `rustls` are taken with `default-features = false`. Check after a bump:
  `cargo tree --workspace --target all -e all -i aws-lc-rs` must find no such package, and
  `cargo tree --workspace --target all -i ring` shows who uses `ring`.
- The tests turn on `rustls`' `custom-provider`, with which it chooses nothing by itself:
  whatever forgets to name its provider panics there, as in an app with two.

**Why `ring` and not `aws-lc-rs`.** `rinch-rtc` and the fork under it are on `ring` already, so
the other one would mean two in every app with calls, or moving all of it. It is also larger: a
release program that makes one `https://` request with `ureq` 3.6.1 is 2,933,000 bytes with
`ring` and 5,065,448 with `aws-lc-rs` (stripped, Linux x86-64, 2026-12-28), and builds in 22 s
instead of 29. Both compile C for each target; `aws-lc-sys` is a 69 MB source package. Both
have licences that allow any use (`ring`: Apache-2.0 and ISC; `aws-lc-sys` adds MIT and
BSD-3-Clause parts). **What it costs:** no
post-quantum key exchange, for which `rustls` 0.23.48 deprecates its `ring` module (hence the
`allow(deprecated)`); `rustls` 0.24 moves the providers into crates of their own, which is the
time to look at this again. Until then an app that needs one installs `aws-lc-rs`.

## yrs Fork

**Carried since 2026-12-15** (for #3485). `rinch-editor-collab` depends on yrs 0.28.2 (the
CRDT under collaborative editing) from https://github.com/joeleaver/yrs-fork, pinned by rev
(`7f8b7b9eba98958353a10e34130013d01f65b428`, the head of `sparing-deletes`, which is `rinch-patch`
at its merge of fork PR joeleaver/yrs-fork#2, `6c272c93`, plus commit 3 below) in the root
`Cargo.toml`'s `[workspace.dependencies]`. `rinch-editor-collab` and `rinch-editor-view`'s tests (which forge raw
CRDT bytes) both name it from there, so `Cargo.lock` holds one yrs. Like the other forks it is a
dependency, not a `[patch]` entry. Nothing is filed or pushed upstream to y-crdt/y-crdt. The fork
was an older fork named `joeleaver/y-crdt`, renamed; its other branches are upstream's old ones
and mean nothing to rinch.

**Branch `rinch-patch`** starts at upstream's `v0.28.2` tag, `1c77e8b456828535ed7e71284cd43a14c5d9c237`
("release v0.28.2"). The published crate's `.cargo_vcs_info.json` names that commit, and its
sources are byte-identical to the tag's `yrs/` directory (its `Cargo.toml.orig` matches the tag's
`Cargo.toml`). Fork PRs merge into `rinch-patch`.

The fork's commits on top of the tag:

1. **Deleting and collecting nested shared types without recursing** (rinch #3485).
   `TransactionMut::delete` deleted a shared type's items by recursing into each nested type,
   and `ItemContent::gc` collected them the same way through `Item::gc`, so both used stack in
   proportion to how deep the types nest, about 1.3 KB a level for the delete in a debug build.
   A peer can nest them as deep as it likes, one level a transaction, so deleting a block 5,000
   quotes deep overflowed a 1 MiB stack in the peer that deleted and in every replica that
   integrated the delete (`apply_update` reaches the same delete, then GC on commit), before
   rinch's read ran. A session poisoned by such a block (#3475) could not be healed. Both now
   keep an explicit work list, visited in the order the recursion visited, so the delete set,
   the changed types, the merge queue, the GC marks and so every encoded update are unchanged:
   a differential run of random three-peer edits (nested maps, arrays and text, deletes, syncs,
   explicit GC, GC on and off; 3,000 seeds at 60, 200 and 600 steps) against crates.io's 0.28.2
   produced identical v1 and v2 updates, delete sets and final states (compared decoded, with
   adjacent GC ranges merged: upstream squashes those in hash-map order, so two runs of the same
   code can split one differently). Visit order is not observable in encoded output (a delete
   set is sorted), so it is kept by construction, not shown by that run. Tests: the fork's `tests::deep_nesting`, and rinch's
   `depth_3475.rs` (`a_poison_from_depth_heals_when_a_peer_deletes_the_block`, 5,000 levels on a
   1 MiB stack), which overflows on crates.io's yrs. Fork PR #1: `26fd9c12` and `6668d760`.
2. **A nesting limit on decoded `Any` values** (rinch #3640, fork PR #2: `9984201c`).
   `Any::decode`, its encoding, comparison and drop recurse once per level of nested arrays
   and maps, and a level costs a peer two bytes, so a v1 update of about 1.2 KB (600 levels)
   overflowed a 1 MiB stack in a debug build while rinch decoded it (a release build at a few
   thousand). Making the decode iterative alone would not help: the decoded value is then
   dropped, re-encoded in a full-state sync and compared, all recursively, and `Any` cannot get
   a custom `Drop` without breaking every by-value `match` on it. So `Any::decode` refuses more
   than `yrs::any::MAX_NESTING_DEPTH` (**256**) levels, one level per array or map, with
   `Error::Malformed(MalformedKind::NestingTooDeep)`; 256 decode, 257 do not. Every update
   decoder reads values through it: item content and subdoc options in v1 and v2, and v2's
   JSON content. v1 carries embed and format values as JSON, read by `Any::from_json`, which
   refuses the same depth by scanning the text before serde_json parses it, so the bound holds
   even if some crate in a build turns on serde_json's `unbounded_depth`. Without that feature,
   serde_json's own recursion limit applies first (127 levels), as upstream: a v1 mark or embed value
   can nest 127 deep, a v2 one 256. Encoding is unchanged, byte for byte. rinch sees the
   refusal as any undecodable update, `CollabError::Engine("decode failed: …")`: nothing is
   applied and the session is not poisoned. rinch's own reading of `Any` (`attr_value.rs`)
   looks one level deep and keeps only scalars; the error that refuses a nested mark value
   prints it with `Debug`, which recurses, but no deeper than the limit. Tests: the fork's
   `tests::any_nesting`, and rinch's `any_depth_3640.rs`, which overflows on the earlier pin.
3. **Choosing which deletions of an update to make** (rinch #3964, branch `sparing-deletes`:
   `ab0aee28`, `d2f10b61`, `2b78efa9`, `b89a0d33`, `7f8b7b9e`). `apply_update` integrates an update's
   insertions and makes its deletions in one go, though the value that replaces a deleted one can
   be missing, and only the store knows what a deletion hits.
   `TransactionMut::apply_update_with(update, choose)` hands the delete set to `choose` in
   between; what it takes out is neither made nor parked (`apply_update` is the same with nothing
   chosen). To choose by, `ReadTxn` gets `live_map_entries` (the map entries a delete set would
   leave without a value), `live_formats` and `format_at` (the text formatting it would take from
   what stays) and `map_value` (which key an item is a value of, and whether another took its
   place). `DecoderV1::position` says how far a decoder read, by which rinch cuts an update into
   blocks. All additions; nothing encodes or integrates differently. Tests: the fork's
   `tests::chosen_deletes`. What rinch does with it: `editor.md`, "What waits".

**What still recurses.** The other walks over nested shared types are loops already (integrating
an item, an event's `path`, `is_parent_of`, observers walking up to the root), and updates are
encoded and decoded block by block, flat. `call_type_observers` recurses only through weak links
(the `weak` feature, off in rinch). `ItemPtr::redo` redoes a deleted parent by recursing, once
a level, so an `UndoManager` undoing the delete of a deep tree overflows; rinch does not use
yrs's undo manager. `ToJson` on a shared type recurses, which is why rinch's read does not use
it (`depth.rs`). Nested `Any` values still decode, encode, compare and drop by recursing, but
only as deep as the limit in commit 2 lets a peer nest them. yrs's awareness
(`sync::Awareness::state`) parses a peer's JSON into the app's own type, bounded by serde_json's
127 levels; rinch does not use it.

**Moving it.** yrs's maintainer is rewriting the API (y-crdt#795, rinch #3346). Commit 1 is two
functions (`TransactionMut::delete` with its `delete_one`, `ItemContent::gc` with its
`push_gc_children`) and one test module, kept self-contained so it is easy to redo on the
rewrite: a bump rebases the fork's commits onto the new tag and runs `tests::deep_nesting`. A
release that has made both walks iterative drops the commit. Commit 2 is a constant, one
`MalformedKind` variant, a depth argument through `Any::decode`, a text scan in
`Any::from_json`, and `tests::any_nesting`; it stays until upstream bounds value nesting itself.
Commit 3 adds functions beside `apply_update` and changes it only to call the new one; it stays
as long as rinch keeps what waits outside the document.

## AccessKit

The accessibility tree (`docs/design/accessibility-tree.md`, #2737) and the editor's tree
use **accesskit 0.24** (`rinch-editor-core`, `rinch`, `rinch-a11y`), with **accesskit_unix
0.22** (0.22.1 at least) as rinch's Linux adapter (AT-SPI over D-Bus), always on its `tokio`
feature (`accessibility.md`, "zbus and tokio"), and **accesskit_consumer 0.38**, the
version accesskit_unix itself builds on, in `rinch-a11y`'s and `rinch`'s tests only: they apply each
update to a consumer `Tree`, as a platform adapter does, and assert on what it holds. All
three come from crates.io and must move together: a consumer of another major reads a
different `TreeUpdate`. `accesskit_winit` is not used, since it binds winit 0.30 and
rinch's winit is the 0.31 fork (`app-and-windows.md` "winit Fork"); the adapters are
called directly. Windows and macOS have no adapter yet.
