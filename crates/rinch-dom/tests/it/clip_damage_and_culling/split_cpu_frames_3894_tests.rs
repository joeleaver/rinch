//! #3894: a `RenderSurface`'s CPU frame leaves the scene only where the host
//! names the surface (`set_surface_split_ids`), and its slice says that the
//! texels are not multiplied by their alpha. No GPU: what the scenes encode.
use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use parley::LayoutContext;
use peniko::Brush;
use peniko::kurbo::Rect;
use rinch_core::dom::{DomContent, DomTree};
use rinch_dom::RinchDocument;
use rinch_dom::paint::slicing::SurfaceSlice;
use rinch_dom::paint::vello_painter::VelloPainter;
use rinch_dom::paint::{
    SurfacePixelData, has_surface_gpu_images, set_surface_pixels, set_surface_split_ids,
};

const VIEWPORT: (f32, f32) = (200.0, 120.0);
const IMAGE: u32 = vello::low_level::vello_encoding::DrawTag::IMAGE.0;

/// The slices, and the images left in the window's scene, of a page with
/// surfaces 1 and 2 (both 40×26 with a frame of 20×13), `ids` splittable.
fn paint(ids: Option<&[usize]>) -> (Vec<SurfaceSlice>, usize) {
    let mut doc = RinchDocument::new();
    let body = doc.body();
    for (id, x) in [("1", 20), ("2", 120)] {
        let surface = doc.create_element("div");
        doc.set_attribute(surface, "data-render-surface", id);
        let style =
            format!("position: absolute; left: {x}px; top: 12px; width: 40px; height: 26px");
        doc.set_attribute(surface, "style", &style);
        doc.append_child(body, surface);
    }
    doc.resolve_layout(VIEWPORT.0, VIEWPORT.1);

    let pixels = || SurfacePixelData {
        data: Arc::new([200, 100, 50, 128].repeat(20 * 13)),
        width: 20,
        height: 13,
        opaque: false,
    };
    set_surface_pixels(Some(HashMap::from([(1, pixels()), (2, pixels())])));
    set_surface_split_ids(ids.map(|ids| ids.iter().copied().collect::<HashSet<_>>()));
    assert_eq!(has_surface_gpu_images(), ids.is_some_and(|i| !i.is_empty()));
    let mut painter = VelloPainter::new();
    painter.begin_slicing(Rect::new(0.0, 0.0, 200.0, 120.0));
    let mut layout_cx: LayoutContext<Brush> = LayoutContext::new();
    rinch_dom::paint::paint_document(
        &doc.tree,
        &mut painter,
        1.0,
        VIEWPORT,
        &mut doc.font_cx,
        &mut layout_cx,
    );
    let slices = painter.take_slices();
    set_surface_split_ids(None);
    set_surface_pixels(None);
    let tags = &painter.scene().encoding().draw_tags;
    (slices, tags.iter().filter(|t| t.0 == IMAGE).count())
}

#[test]
fn a_named_surfaces_cpu_frame_is_split_as_straight_alpha() {
    let (slices, images) = paint(Some(&[2]));
    assert_eq!(slices.len(), 1);
    assert_eq!(slices[0].surface_id, 2);
    assert_eq!(slices[0].extents, (20, 13), "the frame's own size");
    assert!(slices[0].straight_alpha);
    assert_eq!(images, 1, "the other is drawn in the scene");
}

#[test]
fn a_cpu_frame_nobody_named_stays_in_the_scene() {
    for ids in [None, Some(&[][..]), Some(&[7][..])] {
        let (slices, images) = paint(ids);
        assert!(slices.is_empty(), "{ids:?}");
        assert_eq!(images, 2, "{ids:?}");
    }
}
