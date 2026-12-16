//! The caret map between model characters and the host's flat bytes.

use super::*;

// ── A15: char→flat-byte caret map (the off-by-one-prone part) ─────────────

/// #891: the host's generated text is stepped over both ways. `ab` + an
/// `::after`'s "XYZ" (host 2..5, at model 2) + `cd` + a `::before`'s "Q"
/// (host 7..8, at model 4) + `ef`, laid out `abXYZcdQef`.
#[test]
fn generated_flat_ranges_are_stepped_over_both_ways() {
    let g = [
        GeneratedFlatRange {
            start: 2,
            end: 5,
            after: true,
        },
        GeneratedFlatRange {
            start: 7,
            end: 8,
            after: false,
        },
    ];
    // Model 2 is at the `::after`'s start: before it. Model 4 is at the
    // `::before`'s start: past it.
    let host: Vec<usize> = (0..=6).map(|m| host_flat_byte(&g, m)).collect();
    assert_eq!(host, vec![0, 1, 2, 6, 8, 9, 10]);
    // Every host byte inside generated text is the model byte it stands at.
    let model: Vec<usize> = (0..=10).map(|h| model_flat_byte(&g, h)).collect();
    assert_eq!(model, vec![0, 1, 2, 2, 2, 2, 3, 4, 4, 5, 6]);
    for m in 0..=6 {
        assert_eq!(model_flat_byte(&g, host_flat_byte(&g, m)), m);
    }
    // None: the identity.
    assert_eq!(host_flat_byte(&[], 7), 7);
    assert_eq!(model_flat_byte(&[], 7), 7);
}

/// rinch-dom's flat offsets as they were until #1122: a `<br>` is
/// `"\n"`, a tab four spaces. Kept as the case of a host whose tab is
/// several bytes.
const DESKTOP: FlatWidths = FlatWidths {
    line_break: 1,
    tab: 4,
    substituted: &[
        ('\u{2028}', 5),
        ('\u{2029}', 5),
        ('\u{85}', 3),
        ('\u{c}', 0),
    ],
};
/// The browser's: a `<br>` has no text, a tab is its one character.
const WEB: FlatWidths = FlatWidths::UTF8;

#[test]
fn textblock_flat_byte_spans_runs_and_multibyte() {
    // paragraph(text("ab",[bold]), text("é"), text("cd")) — flat text "abécd",
    // where 'é' is one char but two UTF-8 bytes.
    let s = schema();
    let p = s
        .branch(
            "paragraph",
            Fragment::from_children(vec![
                s.text_with_marks("ab", vec![mk(&s, "bold", Default::default())])
                    .unwrap(),
                s.text("é").unwrap(),
                s.text("cd").unwrap(),
            ]),
        )
        .unwrap();
    assert_eq!(textblock_flat_byte(&p, 0, WEB), 0); // start
    assert_eq!(textblock_flat_byte(&p, 2, WEB), 2); // after "ab"
    assert_eq!(textblock_flat_byte(&p, 3, WEB), 4); // after "é" — past its 2 bytes
    assert_eq!(textblock_flat_byte(&p, 4, WEB), 5); // after "c"
    assert_eq!(textblock_flat_byte(&p, 5, WEB), 6); // end
}

/// A hard break is worth the host's `line_break_flat_bytes` in the caret map
/// (#1099), an image nothing, and the two halves of the map invert each
/// other around both. `ab<br>cd<img>ef`: model chars a0 b1 br2 c3 d4 img5 e6 f7.
#[test]
fn the_caret_map_gives_a_break_the_hosts_bytes_and_an_image_none() {
    let s = schema();
    use rinch_editor_core::Attrs;
    let leaf = |name: &str, attrs: Attrs| s.create_node(name, attrs, Fragment::empty()).unwrap();
    let img = Attrs::new().with("src", "x.png");
    let p = s
        .branch(
            "paragraph",
            Fragment::from_children(vec![
                s.text("ab").unwrap(),
                leaf("hard_break", Attrs::new()),
                s.text("cd").unwrap(),
                leaf("image", img),
                s.text("ef").unwrap(),
            ]),
        )
        .unwrap();
    // rinch-dom: the `<br>` is one byte, `"ab\ncdef"`.
    let desktop: Vec<usize> = (0..=8)
        .map(|c| textblock_flat_byte(&p, c, DESKTOP))
        .collect();
    assert_eq!(desktop, [0, 1, 2, 3, 4, 5, 5, 6, 7]);
    // The browser: no byte for either leaf, `"abcdef"`.
    let web: Vec<usize> = (0..=8).map(|c| textblock_flat_byte(&p, c, WEB)).collect();
    assert_eq!(web, [0, 1, 2, 2, 3, 4, 4, 5, 6]);
    // The inverse: the `"\n"` byte (2) is before the break, the next after
    // it; an image's shared byte (5 / 4) reads as the side before it.
    let back: Vec<usize> = (0..=7).map(|b| ifc_byte_to_char(&p, b, DESKTOP)).collect();
    assert_eq!(back, [0, 1, 2, 3, 4, 5, 7, 8]);
    let back_web: Vec<usize> = (0..=6).map(|b| ifc_byte_to_char(&p, b, WEB)).collect();
    assert_eq!(back_web, [0, 1, 2, 4, 5, 7, 8]);
}

/// A tab is worth the host's `tab_flat_bytes` in the caret map (#1109),
/// across runs and beside a multibyte char, and a byte inside a tab's four
/// is before it for the first, after it for the rest. `a\té` + bold `\tb`: chars a0 tab1 é2 tab3 b4.
#[test]
fn the_caret_map_gives_a_tab_the_hosts_bytes() {
    let s = schema();
    let p = s
        .branch(
            "paragraph",
            Fragment::from_children(vec![
                s.text("a\té").unwrap(),
                s.text_with_marks("\tb", vec![mk(&s, "bold", Default::default())])
                    .unwrap(),
            ]),
        )
        .unwrap();
    // rinch-dom: `"a    é    b"`, é two bytes.
    let desktop: Vec<usize> = (0..=5)
        .map(|c| textblock_flat_byte(&p, c, DESKTOP))
        .collect();
    assert_eq!(desktop, [0, 1, 5, 7, 11, 12]);
    let web: Vec<usize> = (0..=5).map(|c| textblock_flat_byte(&p, c, WEB)).collect();
    assert_eq!(web, [0, 1, 2, 4, 5, 6]);
    // Inverse: bytes 2 inside the first tab (1..5) is before it (1), 3 and
    // 4 after it (2); 6 inside é reads after it; 8 before the second tab.
    let back: Vec<usize> = (0..=12).map(|b| ifc_byte_to_char(&p, b, DESKTOP)).collect();
    assert_eq!(back, [0, 1, 1, 2, 2, 2, 3, 3, 3, 4, 4, 4, 5]);
    let back_web: Vec<usize> = (0..=6).map(|b| ifc_byte_to_char(&p, b, WEB)).collect();
    assert_eq!(back_web, [0, 1, 2, 3, 3, 4, 5]);
}
