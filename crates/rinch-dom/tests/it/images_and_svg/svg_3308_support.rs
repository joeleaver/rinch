//! What the #3308 SVG tests share: a 100x100 document holding one
//! `<svg viewBox="0 0 100 100">` at the origin (a user unit is a pixel), its
//! renderers, pixel probes, a transition's start, and a partial repaint
//! checked against a full paint.

use peniko::Brush;
use rinch_core::dom::{DomContent, DomTree, NodeId};
use rinch_dom::RinchDocument;
use rinch_dom::paint::painter::Painter;
use rinch_dom::transition::types::TransitionProperty;

pub(super) const G: [u8; 4] = [0, 128, 0, 255];
pub(super) const E: [u8; 4] = [0, 0, 0, 0];

/// The clock every document starts at.
pub(super) const T0: f64 = 1_000_000.0;

/// A 100x100 document holding one `<svg viewBox="0 0 100 100">` at the
/// origin with `markup` inside, under the stylesheet `css`, with transitions
/// on and the clock pinned at [`T0`].
pub(super) fn doc(css: &str, markup: &str) -> RinchDocument {
    let mut d = RinchDocument::new();
    d.set_animation_clock_ms(Some(T0));
    d.load_css(css);
    let body = d.body();
    let host = d.create_element("div");
    d.append_child(body, host);
    d.set_inner_html(
        host,
        &format!(
            "<svg viewBox=\"0 0 100 100\" style=\"position: absolute; left: 0; top: 0; \
             display: block; width: 100px; height: 100px\">{markup}</svg>"
        ),
    );
    d.tree.animations.transitions_enabled = true;
    d.resolve_layout(100.0, 100.0);
    d
}

/// A renderer: paints a 100x100 document and answers each pixel, RGBA.
pub(super) type Render<'a> = &'a dyn Fn(&mut RinchDocument) -> Box<dyn Fn(u32, u32) -> [u8; 4]>;

pub(super) fn paint_into(d: &mut RinchDocument, painter: &mut dyn Painter) {
    let mut cx: parley::LayoutContext<Brush> = parley::LayoutContext::new();
    rinch_dom::paint::paint_document(
        &d.tree,
        painter,
        1.0,
        (100.0, 100.0),
        &mut d.font_cx,
        &mut cx,
    );
}

#[cfg(feature = "software-renderer")]
pub(super) fn tiny_skia(d: &mut RinchDocument) -> Box<dyn Fn(u32, u32) -> [u8; 4]> {
    let mut p = rinch_dom::paint::skia_painter::TinySkiaPainter::new(100, 100);
    paint_into(d, &mut p);
    let data = p.pixels().to_vec();
    Box::new(move |x, y| {
        let i = ((y * 100 + x) * 4) as usize;
        [data[i], data[i + 1], data[i + 2], data[i + 3]]
    })
}

pub(super) fn vello(
    gpu: &crate::svg_stroke_properties_tests::gpu::Gpu,
    d: &mut RinchDocument,
) -> Box<dyn Fn(u32, u32) -> [u8; 4]> {
    let mut vp = rinch_dom::paint::vello_painter::VelloPainter::new();
    paint_into(d, &mut vp);
    let px = gpu.render(vp.scene());
    Box::new(move |x, y| px[(y * 100 + x) as usize])
}

/// Assert every probe, reporting all that differ.
pub(super) fn probes(
    what: &str,
    pixel: &dyn Fn(u32, u32) -> [u8; 4],
    want: &[(u32, u32, [u8; 4])],
) {
    let wrong: Vec<String> = want
        .iter()
        .filter(|&&(x, y, w)| pixel(x, y) != w)
        .map(|&(x, y, w)| format!("({x},{y}) want {w:?} got {:?}", pixel(x, y)))
        .collect();
    assert!(wrong.is_empty(), "{what}: {wrong:#?}");
}

/// Set `id`'s class to `class`, resolve, and answer when the transition of
/// `prop` it started began.
pub(super) fn start(
    d: &mut RinchDocument,
    id: &str,
    class: &str,
    prop: TransitionProperty,
) -> (NodeId, f64) {
    let node = d.query_selector(id).expect(id);
    d.set_attribute(node, "class", class);
    d.resolve_layout(100.0, 100.0);
    let start = d
        .tree
        .animations
        .active_transitions
        .get(&node.0)
        .and_then(|t| t.get(&prop))
        .unwrap_or_else(|| panic!("{class:?} should have started a {prop:?} transition"))
        .start_time_ms;
    (node, start)
}

#[cfg(feature = "software-renderer")]
pub(super) const VP: (f32, f32) = (300.0, 300.0);

#[cfg(feature = "software-renderer")]
pub(super) fn full_paint(
    d: &mut RinchDocument,
    p: &mut rinch_dom::paint::skia_painter::TinySkiaPainter,
) {
    p.fill_white();
    let mut cx: parley::LayoutContext<Brush> = parley::LayoutContext::new();
    rinch_dom::paint::paint_document(&d.tree, p, 1.0, VP, &mut d.font_cx, &mut cx);
}

/// Repaint `damage` into `p` as the shell's frame does (each rect cleared to
/// white, the paint clipped to the damage) and assert the result is a full
/// paint's, within 1 per channel: the clip's own anti-aliasing rounds an
/// edge's blend a step differently.
#[cfg(feature = "software-renderer")]
pub(super) fn repaint_matches_full(
    d: &mut RinchDocument,
    p: &mut rinch_dom::paint::skia_painter::TinySkiaPainter,
    damage: &rinch_dom::paint::DamageRegion,
    what: &str,
) {
    use peniko::kurbo::Rect;
    let rects = damage.rects().to_vec();
    for r in &rects {
        let r = r
            .intersect(Rect::new(0.0, 0.0, VP.0 as f64, VP.1 as f64))
            .expand();
        p.clear_rect_white(
            r.x0 as u32,
            r.y0 as u32,
            r.width() as u32,
            r.height() as u32,
        );
    }
    p.push_damage_clip(damage);
    rinch_dom::paint::set_dirty_rects(Some(&rects));
    let mut cx: parley::LayoutContext<Brush> = parley::LayoutContext::new();
    rinch_dom::paint::paint_document(&d.tree, p, 1.0, VP, &mut d.font_cx, &mut cx);
    rinch_dom::paint::set_dirty_region(None);
    p.pop_layer();
    let mut q = rinch_dom::paint::skia_painter::TinySkiaPainter::new(VP.0 as u32, VP.1 as u32);
    full_paint(d, &mut q);
    let bad: Vec<(usize, usize)> = p
        .pixels()
        .chunks(4)
        .zip(q.pixels().chunks(4))
        .enumerate()
        .filter(|(_, (a, b))| a.iter().zip(b.iter()).any(|(x, y)| x.abs_diff(*y) > 1))
        .map(|(i, _)| (i % VP.0 as usize, i / VP.0 as usize))
        .collect();
    assert!(
        bad.is_empty(),
        "{what}: {} pixels of the partial repaint are not the full paint's, first {:?} \
         (damage {rects:?})",
        bad.len(),
        &bad[..bad.len().min(5)]
    );
}
