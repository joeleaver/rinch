//! #3305 — OpenType features and variation axes reach the shaper.
//!
//! `font-variant-numeric`, `font-feature-settings`, the other
//! `font-variant-*` longhands, `font-kerning` and `font-variation-settings`
//! parsed and computed in Stylo and reached no Parley builder, so
//! `tabular-nums` changed nothing. They are now one
//! `ComputedStyle::font_settings`, pushed by every builder that shapes an
//! element's text and compared by the text caches.
//!
//! The fixtures are set in the bundled Inter, whose default digits are
//! proportional (`1` is 8.13px at 20px, `0` 12.62px) and which has `tnum`
//! (every digit 12.97px), `zero` (a slashed `0` only) and `ss01` (open
//! `3`, `4`, `6`, `9`). Each asserts glyph ids or advances against the same
//! text shaped without the feature, never an absolute id, so a new Inter
//! changes no expectation. The variation fixture uses the bundled variable
//! Space Grotesk (`wght` 300–700).

use rinch_core::dom::{DomContent, DomFocus, DomTree, NodeId};
use rinch_dom::RinchDocument;
use rinch_dom::node::RawNodeId;
use rinch_dom::testing::query_selector;

const INTER: &[u8] = include_bytes!("../../../assets/fonts/Inter-Regular.ttf");
const GROTESK: &[u8] = include_bytes!("../../../assets/fonts/SpaceGrotesk-VariableFont_wght.ttf");
const DIGITS: &str = "1234567890";

fn register(doc: &mut RinchDocument, face: &'static [u8], family: &'static str) {
    use parley::fontique::{Blob, FontInfoOverride};
    doc.font_cx.collection.register_fonts(
        Blob::new(std::sync::Arc::new(face)),
        Some(FontInfoOverride {
            family_name: Some(family),
            ..Default::default()
        }),
    );
}

/// A document with Inter as `ProbeFace` and Space Grotesk as `VarFace`, the
/// classes `.t` (`tabular-nums`) and `.n` (`normal`) defined, `css` loaded
/// and `html` in the body; laid out.
fn mount(css: &str, html: &str) -> RinchDocument {
    let mut doc = RinchDocument::new();
    register(&mut doc, INTER, "ProbeFace");
    register(&mut doc, GROTESK, "VarFace");
    doc.load_css(&format!(
        "body {{ margin: 0; font: 20px/30px ProbeFace; }} p {{ margin: 0; }} \
         .t {{ font-variant-numeric: tabular-nums; }} \
         .n {{ font-variant-numeric: normal; }} {css}"
    ));
    let body = doc.body();
    doc.set_inner_html(body, html);
    doc.resolve_layout(800.0, 400.0);
    doc
}

fn by_id(doc: &RinchDocument, id: &str) -> RawNodeId {
    query_selector(&doc.tree, &format!("#{id}"))[0]
}

fn layout_glyphs<B: parley::Brush>(layout: &parley::Layout<B>) -> Vec<(u32, f32)> {
    let mut out = Vec::new();
    for line in layout.lines() {
        for item in line.items() {
            if let parley::layout::PositionedLayoutItem::GlyphRun(run) = item {
                out.extend(run.glyphs().map(|g| (g.id, g.advance)));
            }
        }
    }
    out
}

/// The `(glyph id, advance)` of every glyph of IFC root `root`'s lines.
fn glyphs(doc: &RinchDocument, root: RawNodeId) -> Vec<(u32, f32)> {
    let inline = doc.tree.get(root).unwrap().text_layout.as_ref();
    layout_glyphs(&inline.expect("an IFC root's layout").layout)
}

fn ids(g: &[(u32, f32)]) -> Vec<u32> {
    g.iter().map(|&(id, _)| id).collect()
}

/// The glyphs of `DIGITS` in a paragraph styled `style`.
fn digits_with(style: &str) -> Vec<(u32, f32)> {
    let doc = mount("", &format!("<p id=p style='{style}'>{DIGITS}</p>"));
    glyphs(&doc, by_id(&doc, "p"))
}

#[test]
fn tabular_nums_gives_every_digit_one_advance() {
    let plain = digits_with("");
    let tabular = digits_with("font-variant-numeric: tabular-nums");
    assert_eq!(plain.len(), DIGITS.len());
    assert_eq!(tabular.len(), DIGITS.len());
    let first = tabular[0].1;
    assert!(
        tabular.iter().all(|&(_, a)| a == first),
        "tabular digits share one advance: {tabular:?}"
    );
    assert!(
        plain.iter().any(|&(_, a)| a != plain[0].1),
        "the default digits are proportional, or this fixture proves nothing: {plain:?}"
    );
    assert!(
        plain.iter().zip(&tabular).all(|(p, t)| p.0 != t.0),
        "every digit took its tabular glyph"
    );
}

#[test]
fn slashed_zero_swaps_the_zero_alone() {
    let plain = ids(&digits_with(""));
    let slashed = ids(&digits_with("font-variant-numeric: slashed-zero"));
    assert_eq!(plain[..9], slashed[..9], "only the 0 changes");
    assert_ne!(plain[9], slashed[9], "the 0 took its slashed glyph");
}

#[test]
fn font_feature_settings_reaches_the_shaper() {
    let plain = ids(&digits_with(""));
    let ss01 = ids(&digits_with("font-feature-settings: \"ss01\""));
    // Inter's ss01 opens 3, 4, 6 and 9, and leaves the rest.
    let changed: Vec<char> = DIGITS
        .chars()
        .zip(plain.iter().zip(&ss01))
        .filter(|(_, (p, s))| p != s)
        .map(|(c, _)| c)
        .collect();
    assert_eq!(changed, ['3', '4', '6', '9']);
    // `font-feature-settings: "tnum"` is `tabular-nums` spelled as a tag.
    assert_eq!(
        digits_with("font-feature-settings: \"tnum\""),
        digits_with("font-variant-numeric: tabular-nums")
    );
}

/// CSS Fonts 4 §7.2: `font-feature-settings` is applied after the
/// `font-variant-*` features, so it wins for a tag both name.
#[test]
fn font_feature_settings_overrides_a_variant_for_the_same_tag() {
    assert_eq!(
        digits_with("font-variant-numeric: tabular-nums; font-feature-settings: \"tnum\" 0"),
        digits_with("")
    );
}

/// A span's features apply to its own text, and a span at `normal` inside a
/// featured parent turns them back off (`inline_style_props`).
#[test]
fn a_span_shapes_its_own_text_with_its_own_features() {
    let doc = mount(
        "",
        "<p id=a>1<span class=t>1</span></p><p id=b class=t>1<span class=n>1</span></p>",
    );
    let a = ids(&glyphs(&doc, by_id(&doc, "a")));
    let b = ids(&glyphs(&doc, by_id(&doc, "b")));
    assert_eq!(a.len(), 2);
    assert_ne!(a[0], a[1], "the span's 1 is tabular, the root's is not");
    assert_eq!(
        b,
        [a[1], a[0]],
        "the root is tabular and the `normal` span resets"
    );
}

/// A `display: contents` wrapper pushes a span only when its style differs
/// from its parent's (`same_inline_text_style`), so the features must be
/// part of that comparison or a wrapper that only changes them is skipped.
#[test]
fn a_contents_wrapper_that_only_changes_features_is_not_skipped() {
    let doc = mount(
        "",
        "<p id=a>1<span class=t style='display: contents'>1</span></p>",
    );
    let a = ids(&glyphs(&doc, by_id(&doc, "a")));
    assert_eq!(a.len(), 2);
    assert_ne!(a[0], a[1], "the wrapper's 1 is tabular");
}

/// A flex container's own text is a leaf, measured and painted from the
/// layout `shape_text_leaf` builds from `TextMeasure`.
#[test]
fn a_flex_containers_text_leaf_is_shaped_with_the_features() {
    let leaf_of = |class: &str| {
        let doc = mount(
            ".f { display: flex; }",
            &format!("<div id=f class='f {class}'>1111</div>"),
        );
        let f = by_id(&doc, "f");
        let text = doc.tree.nodes[f].children[0];
        let layout = doc.tree.nodes[text]
            .cached_text_parley
            .as_ref()
            .expect("the leaf's layout");
        (layout_glyphs(layout), layout.width())
    };
    let (plain, plain_w) = leaf_of("");
    let (tabular, tabular_w) = leaf_of("t");
    assert!(ids(&plain).iter().zip(ids(&tabular)).all(|(p, t)| *p != t));
    assert!(
        tabular_w > plain_w + 10.0,
        "four tabular 1s are wider than four proportional ones: {plain_w} vs {tabular_w}"
    );
}

/// A change of the features alone re-shapes the text and re-measures its
/// box: they are in both `same_text_layout_inputs` and
/// `same_measured_text_inputs`.
#[test]
fn a_restyle_of_the_features_alone_reshapes_and_resizes() {
    let mut doc = mount(
        ".ib { display: inline-block; }",
        "<p><span id=s class=ib>1111</span></p>",
    );
    let s = by_id(&doc, "s");
    let before = glyphs(&doc, s);
    let before_w = doc.tree.nodes[s].layout.width;
    doc.set_attribute(NodeId(s), "class", "ib t");
    doc.resolve_layout(800.0, 400.0);
    let after = glyphs(&doc, s);
    let after_w = doc.tree.nodes[s].layout.width;
    assert!(ids(&before).iter().zip(ids(&after)).all(|(b, a)| *b != a));
    assert!(
        after_w > before_w + 10.0,
        "the box was measured again: {before_w} -> {after_w}"
    );
    // And back: the cached layout of the tabular text is dropped in turn.
    doc.set_attribute(NodeId(s), "class", "ib");
    doc.resolve_layout(800.0, 400.0);
    assert_eq!(glyphs(&doc, s), before);
    assert_eq!(doc.tree.nodes[s].layout.width, before_w);
}

/// A button's label width is shaped with the features, and its cache
/// (`cached_label_width`) keys on them.
#[test]
fn a_button_label_is_measured_with_the_features() {
    let mut doc = mount(
        "input { font: 20px ProbeFace; }",
        "<input id=b type=button value=1111>",
    );
    let b = by_id(&doc, "b");
    let plain = doc.tree.nodes[b].layout.width;
    doc.set_attribute(NodeId(b), "class", "t");
    doc.resolve_layout(800.0, 400.0);
    let tabular = doc.tree.nodes[b].layout.width;
    assert!(
        tabular > plain + 10.0,
        "the label was measured again with tabular digits: {plain} -> {tabular}"
    );
}

/// An `<input>`'s value is shaped by `ComputedStyle::build_parley_layout`
/// (#320), and its layout is cached on `hash_text_layout_inputs`: the caret
/// after `1111` moves with the features, and moves back when they go.
#[test]
fn a_text_fields_value_is_shaped_with_the_features() {
    let mut doc = mount("input { font: 20px ProbeFace; }", "<input id=i value=1111>");
    let i = NodeId(by_id(&doc, "i"));
    let caret_end = |doc: &mut RinchDocument| {
        doc.resolve_layout(800.0, 400.0);
        let start = doc.text_caret_rect(i, Some(0)).expect("a caret").x;
        doc.text_caret_rect(i, Some(4)).expect("a caret").x - start
    };
    let plain = caret_end(&mut doc);
    doc.set_attribute(i, "class", "t");
    let tabular = caret_end(&mut doc);
    doc.set_attribute(i, "class", "");
    let back = caret_end(&mut doc);
    assert!(tabular > plain + 10.0, "{plain} -> {tabular}");
    assert_eq!(back, plain);
}

/// `font-variation-settings` sets an axis of a variable face. Space
/// Grotesk's one axis is `wght`, 300 to 700; its advances barely move with
/// weight, so the runs' normalized coordinate is what is asserted: ordered
/// with the value, and the very coordinate `font-weight` (which fontique
/// turns into the same axis on a variable face) gives at that value. The
/// default instance is not 0 there, as `font-weight: 400` sets the axis too.
#[test]
fn font_variation_settings_sets_the_axis() {
    let shaped = |style: &str| {
        let doc = mount(
            "",
            &format!("<p id=p style='font-family: VarFace; {style}'>Hamburgefonts</p>"),
        );
        let p = by_id(&doc, "p");
        let inline = doc.tree.get(p).unwrap().text_layout.as_ref().unwrap();
        let mut coords = Vec::new();
        for line in inline.layout.lines() {
            for item in line.items() {
                if let parley::layout::PositionedLayoutItem::GlyphRun(run) = item {
                    let raw: &[i16] = bytemuck::cast_slice(run.run().normalized_coords());
                    coords.push(raw.to_vec());
                }
            }
        }
        (coords, glyphs(&doc, p))
    };
    let (default, _) = shaped("");
    let (bold, bold_glyphs) = shaped("font-variation-settings: \"wght\" 700");
    let (light, _) = shaped("font-variation-settings: \"wght\" 300");
    // One run; parley stores no coordinates for the face's default
    // instance, which is the axis at 0.
    let wght = |c: &[Vec<i16>]| -> i16 {
        assert_eq!(c.len(), 1, "one run: {c:?}");
        c[0].first().copied().unwrap_or(0)
    };
    assert!(
        wght(&light) < wght(&default) && wght(&default) < wght(&bold),
        "light {light:?} < default {default:?} < bold {bold:?}"
    );
    // The axis value is the one `font-weight` sets on the same face.
    let (weight700, weight700_glyphs) = shaped("font-weight: 700");
    assert_eq!(bold, weight700);
    assert_eq!(bold_glyphs, weight700_glyphs);
    assert_eq!(light, shaped("font-weight: 300").0);
}

/// The order the properties fold into one list in, and how the debug tools
/// show it: the variant longhands and `font-kerning` first, then
/// `font-feature-settings`, which Stylo computes sorted by tag.
#[test]
fn the_properties_fold_into_one_list_in_precedence_order() {
    let doc = mount(
        "#p { font-variant-ligatures: none; font-kerning: none; \
              font-variant-numeric: oldstyle-nums diagonal-fractions; \
              font-variant-caps: small-caps; font-variant-position: super; \
              font-variant-east-asian: jis04 full-width; \
              font-variant-alternates: historical-forms; \
              font-feature-settings: \"liga\" 1, \"cv05\" 3; \
              font-variation-settings: \"wght\" 650; }",
        "<p id=p>x<span id=s>y</span></p>",
    );
    let expected_features = "\"liga\" 0, \"clig\" 0, \"dlig\" 0, \"hlig\" 0, \"calt\" 0, \
        \"onum\" 1, \"frac\" 1, \"jp04\" 1, \"fwid\" 1, \"smcp\" 1, \"sups\" 1, \"kern\" 0, \
        \"hist\" 1, \"cv05\" 3, \"liga\" 1";
    for id in ["p", "s"] {
        // Inherited, so the span carries the paragraph's lists.
        let cs = &doc.tree.nodes[by_id(&doc, id)].computed_style;
        assert_eq!(cs.font_settings.features_css(), expected_features, "#{id}");
        assert_eq!(cs.font_settings.variations_css(), "\"wght\" 650", "#{id}");
    }
    let json = serde_json::to_value(&*doc.tree.nodes[by_id(&doc, "p")].computed_style).unwrap();
    assert_eq!(json["font_settings"]["variations"], "\"wght\" 650");
    // `normal` everywhere is no list at all.
    let body = &doc.tree.nodes[doc.body().0].computed_style;
    assert!(body.font_settings.is_normal());
    assert_eq!(body.font_settings.features_css(), "normal");
}

/// `font-kerning: normal` and `common-ligatures` turn their features on;
/// the paired `no-*` keywords turn them off.
#[test]
fn ligature_and_kerning_keywords_map_to_their_features() {
    let doc = mount(
        "#a { font-variant-ligatures: common-ligatures discretionary-ligatures \
              no-historical-ligatures contextual; font-kerning: normal; } \
         #b { font-variant-ligatures: no-common-ligatures no-discretionary-ligatures \
              historical-ligatures no-contextual; font-variant-numeric: lining-nums \
              proportional-nums stacked-fractions ordinal; }",
        "<p id=a>x</p><p id=b>x</p>",
    );
    let css = |id| {
        doc.tree.nodes[by_id(&doc, id)]
            .computed_style
            .font_settings
            .features_css()
    };
    assert_eq!(
        css("a"),
        "\"liga\" 1, \"clig\" 1, \"dlig\" 1, \"hlig\" 0, \"calt\" 1, \"kern\" 1"
    );
    assert_eq!(
        css("b"),
        "\"liga\" 0, \"clig\" 0, \"dlig\" 0, \"hlig\" 1, \"calt\" 0, \
         \"lnum\" 1, \"pnum\" 1, \"afrc\" 1, \"ordn\" 1"
    );
}

/// A closed `<select>` is as wide as its widest label, cached on the node
/// against `hash_text_layout_inputs`: the features are in that hash, so a
/// change of them alone shapes the labels again.
#[test]
fn a_selects_widest_label_is_shaped_again_when_the_features_change() {
    let mut doc = mount(
        "select { font: 20px ProbeFace; }",
        "<select id=s><option>1111</option></select>",
    );
    let s = by_id(&doc, "s");
    let plain = doc.tree.nodes[s].layout.width;
    doc.set_attribute(NodeId(s), "class", "t");
    doc.resolve_layout(800.0, 400.0);
    let tabular = doc.tree.nodes[s].layout.width;
    assert!(
        tabular > plain + 10.0,
        "the label was shaped again with tabular digits: {plain} -> {tabular}"
    );
    doc.set_attribute(NodeId(s), "class", "");
    doc.resolve_layout(800.0, 400.0);
    assert_eq!(doc.tree.nodes[s].layout.width, plain);
}

/// #3379: a list marker's digits are tabular, as Chrome's UA `::marker {
/// font-variant-numeric: tabular-nums }` draws them, and the item's own
/// numeric variant does not reach it (the UA rule sets the property on the
/// marker, so nothing is inherited). Both marker positions are shaped so.
#[test]
fn a_list_markers_digits_are_tabular_whatever_the_items_variant() {
    let doc = mount(
        "",
        "<p id=t class=t>10.</p>\
         <ol start=10><li>a</li></ol>\
         <ol start=10><li style='font-variant-numeric: oldstyle-nums slashed-zero'>b</li></ol>\
         <ol start=10 style='list-style-position: inside'><li>c</li></ol>",
    );
    let tabular = glyphs(&doc, by_id(&doc, "t"));
    let plain = mount("", "<p id=p>10.</p>");
    assert_ne!(
        ids(&glyphs(&plain, by_id(&plain, "p"))),
        ids(&tabular),
        "Inter's default digits are not its tabular ones, or this proves nothing"
    );
    // The marker is its item's first child, out of the selector engine's
    // reach as a pseudo-element.
    let items = query_selector(&doc.tree, "li");
    assert_eq!(items.len(), 3);
    // The two outside markers are IFC roots of their own: their glyphs (the
    // marker is `10. `, a space after the period) are the tabular
    // paragraph's.
    for &li in &items[..2] {
        let marker = doc.tree.get(li).unwrap().children[0];
        assert!(doc.tree.get(marker).unwrap().is_pseudo_element);
        assert_eq!(
            glyphs(&doc, marker)[..3],
            tabular[..],
            "an outside marker's digits"
        );
    }
    // The inside marker is the first span of its item's line.
    let line = glyphs(&doc, items[2]);
    assert_eq!(
        ids(&line[..3]),
        ids(&tabular),
        "an inside marker's digits: {line:?}"
    );
}
