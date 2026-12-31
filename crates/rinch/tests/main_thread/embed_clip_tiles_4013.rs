//! #4013: a clip on one axis is a rect ten million pixels long on the other,
//! and the GPU draws what it holds: every frame, partial or whole, as the
//! software painter does.
//!
//! The clip's long edges start more than 65536 of Vello's tiles above or
//! beside the target, more than `path_count.wgsl` could number, so the tile
//! column or row an edge crossed was drawn from whatever an earlier frame had
//! left in the segment buffer (joeleaver/vello-fork#32, whose `long_lines.rs`
//! holds the shaders themselves).
//!
//! Needs an adapter, so it is `#[ignore]`d:
//!     cargo test -p rinch --features gpu --test main_thread -- embed_clip_tiles_4013:: --ignored

use crate::embed_partial_3933_plan::{H, Page, Px, W, gpu, read_back};
use crate::ui_thread::on_ui_thread;
use rinch::embed::RinchOverlayRenderer;

/// How many pixels are off by more than `by` levels in some channel.
fn differ(a: &Px, b: &Px, by: u8) -> usize {
    let off = |(a, b): &(&[u8; 4], &[u8; 4])| (0..4).any(|c| a[c].abs_diff(b[c]) > by);
    a.iter().zip(b).filter(off).count()
}

#[test]
#[ignore = "needs a GPU adapter"]
fn gpu_a_one_axis_clip_draws_what_it_holds_4013() {
    on_ui_thread(|| {
        let (device, queue) = gpu();
        let new = || RinchOverlayRenderer::new(&device, W, H, wgpu::TextureFormat::Rgba8Unorm);
        // The issue's clip, one on the other axis and one inside the other,
        // each crossing tiles of its own.
        let text = "<div style='width: 60px; height: 30px; background: rgb(250, 210, 90)'>\
                    four words hang</div>";
        let x = format!("<div style='overflow-x: clip; width: 50px; height: 8px'>{text}</div>");
        let y = format!("<div style='overflow-y: clip; width: 40px; height: 21px'>{text}</div>");
        let both = format!("<div style='overflow-y: clip; width: 70px; height: 19px'>{x}</div>");
        for scale in [1.0, 1.25, 1.5] {
            let mut pages = [Page::new(scale), Page::new(scale), Page::new(scale)];
            for page in &pages {
                for (i, (left, top, html)) in [(20, 30, &x), (120, 25, &y), (205, 34, &both)]
                    .into_iter()
                    .enumerate()
                {
                    let at = format!("position: absolute; left: {left}px; top: {top}px");
                    page.boxes[i].set_attribute("style", &at);
                    page.boxes[i].set_inner_html(html);
                }
            }
            let (mut overlay, mut reference) = (new(), new());
            // A small box moves past the clips, over and under their edges.
            for step in 0..14 {
                for page in &mut pages {
                    let style = format!(
                        "position: absolute; left: {}px; top: {}px; width: 6px; height: 5px; \
                         background: rgb(0, 0, 255)",
                        12 + step * 19,
                        22 + step % 3 * 14
                    );
                    page.boxes[3].set_attribute("style", &style);
                    page.ctx.update(&[]);
                }
                let [part, whole, soft] = &mut pages;
                let _ = overlay.render(&device, &queue, &mut part.ctx);
                let got = read_back(&device, &queue, overlay.texture());
                reference.repaint_all();
                let _ = reference.render(&device, &queue, &mut whole.ctx);
                let want = read_back(&device, &queue, reference.texture());
                let logical = |px: u32| (f64::from(px) / scale).round() as u32;
                let size = (logical(W), logical(H));
                let (px, w, h) = soft.ctx.app_mut().build_pixels(scale, size, true);
                assert_eq!((w, h), (W, H));
                let software: Px = px.as_chunks::<4>().0.to_vec();
                // The two painters antialias a little apart; a lost tile is
                // off by the whole colour.
                let off = differ(&want, &software, 110);
                assert_eq!(off, 0, "scale {scale}, step {step}: whole, not software's");
                let off = differ(&got, &want, 0);
                assert_eq!(off, 0, "scale {scale}, step {step}: partial, not whole's");
            }
        }
    });
}
