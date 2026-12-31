//! #2542 — an inline box takes the bidi level UAX #9 gives the object
//! replacement character it stands for, a neutral: N1 counts European and
//! Arabic numbers as right to left, so a box between a Hebrew letter and
//! digits in a left-to-right paragraph runs right to left with them.
//!
//! Visual order only, from left to right, so the pins hold with any fonts:
//! Chrome 157 (`--headless=new`, `font: 16px/25px sans-serif`, 400px wide),
//! spans around the pieces (`unicode-bidi: normal`, no effect on the order):
//!
//! | paragraph | Chrome, left to right |
//! |---|---|
//! | `x א<img>1234567890` | `x`, digits 12.5, image 101.4, `א` 131.4 |
//! | `x א<img>١٢٣٤٥` | `x`, digits 12.5, image 54.5, `א` 84.5 |
//! | `x א <img> 123` | `x`, digits 12.5, image 43.6, `א` 78.1 |
//!
//! The box used to take the level of the run before it compared with the one
//! after it, and the digits' level 2 read as left to right: the box was put
//! between `x` and the digits (rinch 26.8 for the first, Chrome 126.8 at
//! another size).
//!
//! An inline element's edge boxes (its margin, border and padding, #1426) are
//! no such neutrals (#3870): see [`edges_stand_at_their_elements_sides`].

use parley::layout::PositionedLayoutItem;
use rinch_core::dom::{DomContent, DomTree};
use rinch_dom::RinchDocument;

/// The left edges of the run holding `hebrew`, the image, and the run
/// holding `digits`, in a paragraph `inner`.
fn order(inner: &str, hebrew: &str, digits: &str) -> (f32, f32, f32) {
    let mut d = RinchDocument::new();
    let body = d.body();
    let c = d.create_element("div");
    d.set_attribute(c, "style", "font:16px/25px sans-serif;width:400px");
    d.append_child(body, c);
    d.set_inner_html(c, inner);
    d.resolve_layout(800.0, 600.0);
    let img = d.query_selector_all("img")[0].0;
    let il = d.tree.get(c.0).unwrap().text_layout.as_ref().unwrap();
    let text = &il.text_content;
    let byte_of = |s: &str| text.find(s).unwrap_or_else(|| panic!("{s} in {text:?}"));
    let (h, n) = (byte_of(hebrew), byte_of(digits));
    let (mut hx, mut ix, mut nx) = (None, None, None);
    let line = il.layout.lines().next().unwrap();
    assert_eq!(il.layout.lines().count(), 1, "{inner}: one line");
    for item in line.items() {
        match item {
            PositionedLayoutItem::InlineBox(b) if b.id == img => ix = Some(b.x),
            PositionedLayoutItem::GlyphRun(g) => {
                let r = g.run().text_range();
                if r.contains(&h) {
                    hx = Some(g.offset());
                }
                if r.contains(&n) {
                    nx = Some(g.offset());
                }
            }
            _ => {}
        }
    }
    (hx.unwrap(), ix.unwrap(), nx.unwrap())
}

#[test]
fn a_box_between_hebrew_and_digits_runs_right_to_left_with_them() {
    let img = r#"<img style="width:30px;height:10px">"#;
    for (inner, digits) in [
        (format!("x \u{5d0}{img}1234567890"), "1234567890"),
        (
            format!("x \u{5d0}{img}\u{661}\u{662}\u{663}\u{664}\u{665}"),
            "\u{661}",
        ),
        (format!("x \u{5d0} {img} 123"), "123"),
    ] {
        let (hebrew, image, digit) = order(&inner, "\u{5d0}", digits);
        assert!(
            digit < image && image < hebrew,
            "{inner}: Chrome's order is digits, image, Hebrew; rinch digits {digit}, image {image}, Hebrew {hebrew}"
        );
    }
}

use Dir::{Ltr, Rtl};

#[derive(Clone, Copy, PartialEq)]
enum Dir {
    Ltr,
    Rtl,
}

/// Paragraphs with padded elements, and their lines from left to right in
/// Chrome 159. `<A …>` and `<B …>` are padded spans of the style given
/// (`<bdi A>` a `<bdi>`), `<i>` an inline-block; the Greek letters α to ι
/// stand for the Hebrew א to ט. In a line, `[A` is `A`'s left edge, `A]` its
/// right one, `#` the inline-block and `_` a space.
type Lines = &'static [(Dir, &'static str, &'static str)];

#[rustfmt::skip]
const ONE_LINE: Lines = &[
    (Rtl, "xαβγ<A><b style='font-size:30px'></b></A>ab", "[AA]abγβαx"),
    (Rtl, "x<A>αβγ<b style='font-size:30px'></b></A>y", "[AyγβαA]x"),
    (Ltr, "αβγ<A>δεζ</A>", "[AζεδA]γβα"),
    (Ltr, "<A>αβγ</A>δεζ", "ζεδ[AγβαA]"),
    (Ltr, "abc <A>αβγ</A> def", "abc_[AγβαA]_def"),
    (Ltr, "αβγ <A>abc</A> δεζ", "γβα_[AabcA]_ζεδ"),
    (Ltr, "x <A>abc αβγ</A> y", "x_[Aabc_γβαA]_y"),
    (Ltr, "δεζ <A>abc αβγ</A> δεζ", "ζεδ_[Aabc_ζεδ_γβαA]"),
    (Ltr, "δεζ <A>αβγ abc</A> δεζ", "[Aγβα_ζεδ_abcA]_ζεδ"),
    (Ltr, "ab <A>cd αβγ</A>δεζ ef", "ab_[Acd_ζεδγβαA]_ef"),
    (Ltr, "a<A>b<B>c</B></A>", "a[Ab[BcB]A]"),
    (Ltr, "αβγ<A>δ<B>ε</B></A>", "[A[BεB]δA]γβα"),
    (Ltr, "αβγ<A>δε<br></A>", "[AεδγβαA]"),
    (Ltr, "one <A>two<br></A>three", "one_[AtwoA]|three"),
    (Ltr, "x<A>m β</A>γ", "x[Am_γβA]"),
    (Rtl, "abg<A>de<br></A>x", "[AabgdeA]|x"),
    (Ltr, "αβγ<A></A>ab", "γβα[AA]ab"),
    (Ltr, "ab<A></A>αβγ", "abγβα[AA]"),
    (Ltr, "αβγ<A></A>δεζ", "ζεδ[AA]γβα"),
    (Ltr, "αβγ <A>12</A> 3", "3_[A12A]_γβα"),
    (Rtl, "a<A>b</A>", "a[AbA]"),
    (Rtl, "<A>a</A>b", "[AaA]b"),
    (Rtl, "abc <A>αβγ</A>", "[AγβαA]_abc"),
    (Rtl, "αβγ <A>abc</A> δεζ", "ζεδ_[AabcA]_γβα"),
    (Rtl, "<A>αβγ abc</A>", "[Aabc_γβαA]"),
    (Rtl, "x <A>abc αβγ</A> y", "y_[Aγβα_x_abcA]"),
    (Rtl, "δεζ <A>abc αβγ</A> δεζ", "ζεδ_[Aγβα_abcA]_ζεδ"),
    (Rtl, "a<A>b<B>c</B></A>", "a[Ab[BcB]A]"),
    (Rtl, "ab<A></A>", "[AA]ab"),
    (Rtl, "αβγ<A></A>ab", "[AA]abγβα"),
    (Rtl, "αβγ <A>ab </A>", "[AabA]_γβα"),
    (Ltr, "δεζ <A direction:rtl>abc αβγ</A> δεζ", "ζεδ_[Aabc_ζεδ_γβαA]"),
    (Ltr, "x <A direction:ltr>abc αβγ</A> y", "x_[Aabc_γβαA]_y"),
    (Rtl, "x <A direction:ltr>abc αβγ</A> y", "y_[Aγβα_x_abcA]"),
    (Ltr, "ab αβγ <bdi A>δεζ</A>: 12", "ab_12_:[AζεδA]_γβα"),
    (Ltr, "αβγ <bdi A>ab δεζ</A> 12", "12_[Aab_ζεδA]_γβα"),
    (Rtl, "ab αβγ <bdi A>δεζ</A>: 12", "12_:[AζεδA]_γβα_ab"),
    (Ltr, "ab <A unicode-bidi:embed;direction:rtl>cd ef!</A> gh", "ab_[A!cd_efA]_gh"),
    (Ltr, "ab <A unicode-bidi:isolate;direction:rtl>cd ef!</A> gh", "ab_[A!cd_efA]_gh"),
    (Ltr, "αβγ <A unicode-bidi:isolate;direction:ltr>δεζ ab!</A> ηθι", "ιθη_[Aζεδ_ab!A]_γβα"),
    (Ltr, "ab <A unicode-bidi:bidi-override;direction:rtl>cd</A> ef", "ab_[AdcA]_ef"),
    (Ltr, "ab <A unicode-bidi:bidi-override;direction:rtl>cd<B>ef</B></A>", "ab_[A[BfeB]dcA]"),
    (Ltr, "ab <A>x<B unicode-bidi:embed;direction:rtl>c αβγ</B></A> d", "ab_[Ax[Bγβα_cB]A]_d"),
    (Rtl, "ab <A unicode-bidi:embed;direction:rtl>cd ef!</A> gh", "gh_[A!cd_efA]_ab"),
    (Rtl, "αβγ <A unicode-bidi:embed;direction:ltr>δεζ ab!</A> ηθι", "ιθη_[Aζεδ_ab!A]_γβα"),
    (Rtl, "αβγ <A unicode-bidi:bidi-override;direction:ltr>δεζ</A>", "[AδεζA]_γβα"),
    (Ltr, "δεζ <A>x <B>abc αβγ</B></A> δεζ", "ζεδ_[Ax_[Babc_ζεδ_γβαB]A]"),
    (Rtl, "δεζ <A>x <B>abc αβγ</B></A> δεζ", "ζεδ_[A[Bγβα_x_abcB]A]_ζεδ"),
    (Ltr, "αβγ<A></A><B></B>δεζ", "ζεδ[BB][AA]γβα"),
    (Ltr, "αβγ<A><B></B></A>δεζ", "ζεδ[A[BB]A]γβα"),
    (Ltr, "αβγ<A>δεζ<B></B></A>ab", "[Aζεδγβα[BB]A]ab"),
    (Rtl, "αβγ<A>δεζ<B></B></A>ab", "[A[BB]abζεδA]γβα"),
    (Ltr, "αβγ <A><i></i></A> δεζ", "ζεδ_[A#A]_γβα"),
    (Ltr, "ab<A>αβγ<i></i></A>", "ab[Aγβα#A]"),
    (Rtl, "ab<A>αβγ<i></i></A>", "[A#γβαA]ab"),
    (Ltr, "αβγ $<A>12</A> x", "$[A12A]_γβα_x"),
    (Ltr, "αβγ <A>δεζ<br></A>x", "[Aζεδ_γβαA]|x"),
    (Ltr, "αβγ <A>δεζ<br>ηθι ab</A> cd", "[Aζεδ_γβα|ιθη_abA]_cd"),
    (Ltr, "x <A direction:rtl>ab<br>cd</A> y", "x_abA]|[Acd_y"),
    (Rtl, "αβγ <A>δεζ<br>ηθι ab</A> cd", "ζεδA]_γβα|[Aab_cd_ιθη"),
    (Rtl, "x <A direction:rtl>ab<br>cd</A> y", "x_abA]|[Acd_y"),
    (Ltr, "αβγ<A><br><br></A>δεζ", "γβα[A|A]|ζεδ"),
    (Rtl, "αβγ<A><br><br></A>δεζ", "A]γβα|[A|ζεδ"),
    (Ltr, "αβγ<A><br>δεζ</A>δεζ", "γβα[A|ζεδζεδA]"),
    (Rtl, "αβγ<A><br>δεζ</A>δεζ", "A]γβα|ζεδ[Aζεδ"),
    // An empty element with no edges, in its parent's font, and the control
    // that ends an embedding, have a place in the element round them (#3983).
    (Rtl, "x<A>αβγ<b></b></A>y", "[AyγβαA]x"),
    (Rtl, "ab <A>x<b style='unicode-bidi:embed;direction:rtl'>c</b></A> d", "d_[Aab_xcA]"),
];

/// 300px wide, in Inter at 20px: words long enough to wrap in any font.
#[rustfmt::skip]
const WRAPPED: Lines = &[
    (Ltr, "<A>abcdefabcdef abcdefabcdef</A>", "[Aabcdefabcdef|abcdefabcdefA]"),
    (Ltr, "x <A>αβγδεζαβγδεζ abcdefabcdef</A> y", "x_[Aζεδγβαζεδγβα|abcdefabcdefA]_y"),
    (Ltr, "α <A>αβγδεζαβγδεζ abcdefabcdef</A> β", "[Aζεδγβαζεδγβα_α|abcdefabcdefA]_β"),
    (Ltr, "α <A>β </A>αβγδεζαβγδεζαβγ", "[AβA]_α|γβαζεδγβαζεδγβα"),
    (Ltr, "α <A>b </A>αβγδεζαβγδεζαβγ", "α_[AbA]|γβαζεδγβαζεδγβα"),
    (Ltr, "x <A direction:rtl>abcdefabcdef abcdefabcdef</A> y", "x_abcdefabcdefA]|[Aabcdefabcdef_y"),
    (Ltr, "x <A direction:rtl>αβγδεζαβγδεζ αβγδεζαβγδεζ</A> y", "x_ζεδγβαζεδγβαA]|[Aζεδγβαζεδγβα_y"),
    (Ltr, "ab <A>αβγ   </A>", "ab_[AγβαA]"),
    (Ltr, "αβγ <A>ab   </A>", "γβα_[AabA]"),
    (Rtl, "x <A>αβγδεζαβγδεζ abcdefabcdef</A> y", "ζεδγβαζεδγβαA]_x|[Aabcdefabcdef_y"),
    (Rtl, "x <A>abcdefabcdef αβγδεζαβγδεζ</A> y", "x_abcdefabcdefA]|y_[Aζεδγβαζεδγβα"),
    (Rtl, "α <A>β </A>αβγδεζαβγδεζαβγ", "[AβA]_α|γβαζεδγβαζεδγβα"),
    (Rtl, "α <A>b </A>αβγδεζαβγδεζαβγ", "[AbA]_α|γβαζεδγβαζεδγβα"),
    (Rtl, "ab <A>αβγ   </A>", "[AγβαA]_ab"),
    (Rtl, "αβγ <A>ab   </A>", "[AabA]_γβα"),
    (Rtl, "ab<A></A> cdefcdefcdefcdefcdefcdef", "[AA]ab|cdefcdefcdefcdefcdefcdef"),
    (Rtl, "αβγ ab<A></A> cdefcdefcdefcdefcdefcdef", "[AA]ab_γβα|cdefcdefcdefcdefcdefcdef"),
    // An empty element after a break opportunity stays before it, though it
    // does not fit; one in an element that holds what follows does not (#3983).
    (Ltr, "abcdefabcdef <A></A>next", "abcdefabcdef[AA]|next"),
    (Ltr, "abcdefabcdef <b><A></A>next</b>", "abcdefabcdef|[AA]next"),
    // Straight after a word it goes with the word, but at the paragraph's end;
    // one that holds a line break is not empty.
    (Ltr, "abcdef abcdef<A></A> next", "abcdef|abcdef[AA]|next"),
    (Ltr, "abcdef abcdefgh<A></A>", "abcdef_abcdefgh[AA]"),
    (Ltr, "abcdef abcdefabcdef<A><br></A>next", "abcdef|abcdefabcdef[AA]|next"),
    (Ltr, "<A>abcdef <b></b></A>next next", "[AabcdefA]|next_next"),
];

/// The same, `white-space: pre-wrap`.
#[rustfmt::skip]
const PRE_WRAP: Lines = &[
    (Ltr, "x <A>αβγδεζαβγδεζ abcdefabcdef</A> y", "x_[Aζεδγβαζεδγβα_|abcdefabcdefA]_y"),
    (Ltr, "α <A>β </A>αβγδεζαβγδεζαβγ", "[Aβ_α_A]|γβαζεδγβαζεδγβα"),
    (Ltr, "α <A>b </A>αβγδεζαβγδεζαβγ", "α_[Ab_A]|γβαζεδγβαζεδγβα"),
    (Ltr, "x <A direction:rtl>abcdefabcdef abcdefabcdef</A> y", "x_abcdefabcdef_A]|[Aabcdefabcdef_y"),
    (Ltr, "x <A direction:rtl>αβγδεζαβγδεζ αβγδεζαβγδεζ</A> y", "x_ζεδγβαζεδγβα_A]|[Aζεδγβαζεδγβα_y"),
    (Rtl, "x <A>αβγδεζαβγδεζ abcdefabcdef</A> y", "_ζεδγβαζεδγβαA]_x|[Aabcdefabcdef_y"),
    (Rtl, "x <A>abcdefabcdef αβγδεζαβγδεζ</A> y", "_x_abcdefabcdefA]|y_[Aζεδγβαζεδγβα"),
    (Rtl, "x α <A>β </A>αβγδεζαβγδεζαβγ", "[A_βA]_α_x|γβαζεδγβαζεδγβα"),
    (Rtl, "α <A>b </A>αβγδεζαβγδεζαβγ", "[A_bA]_α|γβαζεδγβαζεδγβα"),
    (Ltr, "ab <A>αβγ   </A>", "ab_[Aγβα___A]"),
    (Ltr, "ab <A>αβγ</A>   ", "ab_[AγβαA]___"),
    (Rtl, "ab <A>αβγ   </A>", "[A___γβαA]_ab"),
    (Rtl, "ab <A>αβγ</A>   ", "___[AγβαA]_ab"),
    (Rtl, "αβγ <A>ab   </A>", "[A___abA]_γβα"),
    (Rtl, "αβγ <A>ab</A>   ", "___[AabA]_γβα"),
];

fn hebrew(s: &str) -> String {
    let letter = |c| "αβγδεζηθι".chars().position(|g| g == c);
    s.chars()
        .map(|c| letter(c).map_or(c, |n| char::from_u32(0x5d0 + n as u32).unwrap()))
        .collect()
}

/// An empty document with this crate's Inter as `ProbeFace`.
fn document() -> RinchDocument {
    use parley::fontique::{Blob, FontInfoOverride};
    const FACE: &[u8] = include_bytes!("../../../assets/fonts/Inter-Regular.ttf");
    let mut doc = RinchDocument::new();
    doc.font_cx.collection.register_fonts(
        Blob::new(std::sync::Arc::new(FACE)),
        Some(FontInfoOverride {
            family_name: Some("ProbeFace"),
            ..Default::default()
        }),
    );
    doc
}

/// The lines of `markup`, each from left to right as in [`Lines`].
fn drawn(dir: Dir, style: &str, markup: &str) -> String {
    let mut html = markup.replace("<bdi A>", "<bdi class=A>").replace(
        "<i>",
        "<i style='display:inline-block;width:20px;height:10px'>",
    );
    for k in ["A", "B"] {
        html = html
            .replace(&format!("<{k}>"), &format!("<span class={k}>"))
            .replace(
                &format!("</{k}>"),
                if html.contains("<bdi") {
                    "</bdi>"
                } else {
                    "</span>"
                },
            );
        while let Some(at) = html.find(&format!("<{k} ")) {
            let end = at + html[at..].find('>').unwrap();
            let own = format!("<span class={k} style='{}'>", &html[at + 3..end]);
            html.replace_range(at..=end, &own);
        }
    }
    let mut d = document();
    d.load_css(
        ".A { padding-left: 101px; padding-right: 103px }
         .B { padding-left: 107px; padding-right: 113px }",
    );
    let body = d.body();
    let c = d.create_element("div");
    let dir = if dir == Rtl { "rtl" } else { "ltr" };
    d.set_attribute(
        c,
        "style",
        &format!("font:20px/40px ProbeFace;font-kerning:none;direction:{dir};{style}"),
    );
    d.append_child(body, c);
    d.set_inner_html(c, &hebrew(&html));
    d.resolve_layout(1200.0, 800.0);
    let il = d.tree.get(c.0).unwrap().text_layout.as_ref().unwrap();
    let mut lines = Vec::new();
    for line in il.layout.lines() {
        // `(x, order at one x, what is there)`.
        let mut at: Vec<(f32, usize, String)> = Vec::new();
        for item in line.items() {
            let PositionedLayoutItem::InlineBox(b) = item else {
                continue;
            };
            let what = match b.width as i32 {
                101 => "[A",
                103 => "A]",
                107 => "[B",
                113 => "B]",
                // An empty element's strut, which draws nothing.
                0 => "",
                _ => "#",
            };
            at.push((b.x, at.len(), what.into()));
        }
        let mut range = line.text_range();
        if !style.contains("pre-wrap") {
            // The spaces a line ends in hang and have no width in Chrome.
            range.end = range.start + il.text_content[range.clone()].trim_end_matches(' ').len();
        }
        for (i, c) in il.text_content[range.clone()].char_indices() {
            let i = range.start + i;
            let Some(cluster) = parley::layout::Cluster::from_byte_index(&il.layout, i) else {
                continue;
            };
            if cluster.advance() > 0.0 {
                let c = if c == ' ' { '_' } else { c };
                at.push((cluster.visual_offset().unwrap(), 1000 + i, c.into()));
            }
        }
        at.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)));
        lines.push(at.into_iter().map(|a| a.2).collect::<String>());
    }
    lines.join("|")
}

/// The left edge of an inline element is left of its leftmost piece on the
/// line and the right one right of its rightmost, whatever the direction of
/// either; with nothing in it on the line they are together where its content
/// would be (#3870). They used to be reordered as neutrals: the end edge of
/// `a<span padded>b</span>` in a right-to-left paragraph was drawn left of `a`.
#[test]
fn edges_stand_at_their_elements_sides() {
    let mut wrong = Vec::new();
    for (style, table) in [
        ("width:1000px", ONE_LINE),
        ("width:300px", WRAPPED),
        ("width:300px;white-space:pre-wrap", PRE_WRAP),
    ] {
        for &(dir, markup, chrome) in table {
            let got = drawn(dir, style, markup);
            if got != hebrew(chrome) {
                wrong.push(format!(
                    "{style} {markup}\n  rinch  {got}\n  chrome {}",
                    hebrew(chrome)
                ));
            }
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}
