//! #1768: GPU render callback frames drawn as scene elements: placement,
//! rounding and the content box.

use super::compositor_routing_tests::*;
use super::*;

/// #1768 on a real GPU: the GPU frame is drawn **in the scene** as the
/// `RenderSurface` element's content, so it behaves as any element does.
/// Each row is a page and the pixels that show it; together they are the
/// list of what the compositor-layer path got wrong or could not do
/// (the hole was cut only from clipping ancestors, the layer ignored
/// opacity and transforms). `#[ignore]`d: needs an adapter
/// (`cargo test -p rinch --features gpu --lib -- --ignored gpu_render_callback`).
#[cfg(feature = "gpu-renderer")]
#[test]
#[ignore = "needs a GPU adapter"]
fn gpu_render_callback_frames_are_drawn_as_elements() {
    let _p = presenting_lock();
    test_gpu();
    crate::shell::renderer::set_gpu_presenting(true);
    let mut vello = vello_renderer();
    const RED: [u8; 4] = [255, 0, 0, 255];
    const WHITE: [u8; 4] = [255, 255, 255, 255];
    type Case = (
        &'static str,
        &'static str,
        &'static str,
        Option<&'static str>,
        &'static [((u32, u32), [u8; 4])],
    );
    let cases: &[Case] = &[
        (
            "an opaque background on a non-clipping ancestor is beneath it",
            "width: 400px; height: 300px; background: rgb(0, 128, 0);",
            "position: absolute; left: 50px; top: 50px; width: 100px; height: 60px;",
            None,
            &[((100, 80), RED), ((20, 20), [0, 128, 0, 255])],
        ),
        (
            "a rounded, clipping ancestor cuts its corner",
            "width: 400px; height: 300px;",
            "position: absolute; left: 50px; top: 50px; width: 100px; height: 60px; \
             overflow: hidden; border-radius: 30px;",
            None,
            &[((100, 80), RED), ((51, 51), WHITE)],
        ),
        (
            "an ancestor's opacity applies",
            "width: 400px; height: 300px; opacity: 0.5;",
            "position: absolute; left: 50px; top: 50px; width: 100px; height: 60px;",
            None,
            &[((100, 80), [255, 128, 128, 255])],
        ),
        (
            "a translucent element painted after it is above it",
            "width: 400px; height: 300px;",
            "position: absolute; left: 50px; top: 50px; width: 100px; height: 60px;",
            Some(
                "position: absolute; left: 50px; top: 50px; width: 100px; height: 60px; \
                 background: rgba(0, 0, 255, 0.5);",
            ),
            &[((100, 80), [128, 0, 127, 255])],
        ),
        (
            "z-index orders it: a lower z-index element after it in the tree is beneath it",
            "width: 400px; height: 300px; position: relative;",
            "position: absolute; left: 50px; top: 50px; width: 100px; height: 60px; z-index: 1;",
            Some(
                "position: absolute; left: 50px; top: 50px; width: 40px; height: 60px; \
                 background: rgb(0, 0, 255); z-index: 0;",
            ),
            // The sibling comes after the surface but sits below it (z 0 < 1).
            &[((60, 80), RED), ((130, 80), RED)],
        ),
        (
            "a transform on an ancestor moves and scales it",
            "width: 400px; height: 300px; transform: translate(100px, 100px) scale(0.5); \
             transform-origin: 0 0;",
            "position: absolute; left: 50px; top: 50px; width: 100px; height: 60px;",
            None,
            // Drawn at (125, 125)–(175, 155); its untransformed box is white.
            &[((150, 140), RED), ((60, 60), WHITE)],
        ),
        (
            // Review of #1861, item 3: the target was sized from the
            // rotated bounding box (60x100) and drawn `contain` into the
            // 100x60 box, so it covered 36x60 of it.
            "rotate(90deg) fills its rotated box",
            "width: 400px; height: 300px;",
            "position: absolute; left: 150px; top: 100px; width: 100px; height: 60px; \
             transform: rotate(90deg);",
            None,
            // The rotated box spans x 170..230, y 80..180 on screen.
            &[((200, 130), RED), ((200, 88), RED), ((200, 172), RED)],
        ),
        (
            "rotate(30deg) fills its rotated box near its ends",
            "width: 400px; height: 300px;",
            "position: absolute; left: 150px; top: 100px; width: 100px; height: 60px; \
             transform: rotate(30deg);",
            None,
            // Centre (200,130); local (-40, 0) is (165, 110).
            &[((200, 130), RED), ((165, 110), RED), ((235, 150), RED)],
        ),
        (
            "an overflow-clipping ancestor clips it",
            "width: 400px; height: 300px;",
            "position: absolute; left: 50px; top: 50px; width: 100px; height: 30px; \
             overflow: hidden;",
            None,
            // The wrapper clips the 60px-tall surface... its box is 30 tall.
            &[((100, 60), RED), ((100, 85), WHITE)],
        ),
    ];
    let mut failures = Vec::new();
    for (label, outer, wrap, sibling, expect) in cases {
        let surface = create_render_surface();
        let mut app = element_page(&surface, outer, wrap, *sibling);
        let at: Vec<(u32, u32)> = expect.iter().map(|e| e.0).collect();
        let got = render_pixels(&mut app, &mut vello, &at);
        for ((xy, want), got) in expect.iter().zip(got) {
            let near = want.iter().zip(got).all(|(a, b)| a.abs_diff(b) <= 2);
            if !near {
                failures.push(format!("{label}: at {xy:?} want {want:?} got {got:?}"));
            }
        }
        unregister_render_surface(surface.id());
    }
    crate::shell::renderer::set_gpu_presenting(false);
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

/// Video on the GPU window is drawn in the scene too (#1768): its frame
/// shows over an opaque, non-clipping ancestor's background, under an
/// ancestor's opacity and under a translucent element painted after it.
/// As a compositor layer it showed through clipping ancestors' backgrounds
/// only and took no opacity, and this scene had no frame at all.
#[cfg(feature = "gpu-renderer")]
#[test]
#[ignore = "needs a GPU adapter"]
fn gpu_video_frames_are_drawn_as_elements() {
    let _p = presenting_lock();
    test_gpu();
    crate::shell::renderer::set_gpu_presenting(true);
    let mut vello = vello_renderer();
    let video = create_video_surface("video-1768");
    // A 100x60 frame, opaque red: no letterbox in a 100x60 box.
    video
        .writer()
        .submit_frame(&[255u8, 0, 0, 255].repeat(100 * 60), 100, 60);
    let mut app = crate::app::RinchApp::new(move |scope: &mut RenderScope| {
        let root = scope.create_element("div");
        root.set_attribute(
            "style",
            "width: 400px; height: 300px; background: rgb(0, 128, 0); opacity: 0.5;",
        );
        let v = scope.create_element("div");
        v.set_attribute("data-viewport", "video-1768");
        v.set_attribute(
            "style",
            "position: absolute; left: 50px; top: 50px; width: 100px; height: 60px;",
        );
        root.append_child(&v);
        let over = scope.create_element("div");
        over.set_attribute(
            "style",
            "position: absolute; left: 100px; top: 50px; width: 50px; height: 60px; \
             background: rgb(0, 0, 255);",
        );
        root.append_child(&over);
        root
    });
    app.mount_component(400.0, 300.0);
    app.resolve_and_repaint(400.0, 300.0);
    let px = render_pixels(&mut app, &mut vello, &[(75, 80), (125, 80), (20, 20)]);
    crate::shell::renderer::set_gpu_presenting(false);
    unregister_render_surface(video.id());
    let near = |a: [u8; 4], b: [u8; 4]| a.iter().zip(b).all(|(x, y)| x.abs_diff(y) <= 2);
    assert!(
        near(px[0], [255, 128, 128, 255]),
        "the frame at half opacity: {:?}",
        px[0]
    );
    assert!(
        near(px[1], [128, 128, 255, 255]),
        "the element after it covers it: {:?}",
        px[1]
    );
    assert!(
        near(px[2], [128, 192, 128, 255]),
        "control: the background: {:?}",
        px[2]
    );
}

/// Review of #1861, item 4: the surface's own `border-radius` rounds its
/// frame, as an `<img>`'s content and a video's frame are rounded — on
/// the GPU route and the CPU one alike.
#[cfg(feature = "gpu-renderer")]
#[test]
#[ignore = "needs a GPU adapter"]
fn gpu_render_callback_frames_are_rounded_by_their_own_radius() {
    let _p = presenting_lock();
    test_gpu();
    let mut vello = vello_renderer();
    let mut results = Vec::new();
    for gpu in [true, false] {
        crate::shell::renderer::set_gpu_presenting(gpu);
        let surface = create_render_surface();
        surface.set_gpu_render_callback(|f| clear_to(f, [255, 0, 0, 255]));
        surface.set_render_callback(|writer, w, h| {
            writer.submit_frame(&[255, 0, 0, 255].repeat((w * h) as usize), w, h)
        });
        let mounted = surface.clone();
        let mut app = crate::app::RinchApp::new(move |scope: &mut RenderScope| {
            let root = scope.create_element("div");
            let w = scope.create_element("div");
            w.set_attribute(
                "style",
                "position: absolute; left: 50px; top: 50px; width: 100px; height: 60px;",
            );
            let node = RenderSurface {
                surface: Some(mounted.clone()),
                ..Default::default()
            }
            .render(scope, &[]);
            node.set_style("border-radius", "30px");
            w.append_child(&node);
            root.append_child(&w);
            root
        });
        app.mount_component(400.0, 300.0);
        app.resolve_and_repaint(400.0, 300.0);
        if !gpu {
            // The CPU frame reaches paint as the window's software path
            // hands it: by id.
            paint_like_paint_gpu(&mut app, 1.0);
            rinch_dom::paint::set_surface_pixels(Some(collect_surface_pixels_by_id(
                &registered_surface_ids(),
            )));
        }
        let px = render_pixels(&mut app, &mut vello, &[(100, 80), (51, 51)]);
        rinch_dom::paint::set_surface_pixels(None);
        unregister_render_surface(surface.id());
        results.push((gpu, px));
    }
    crate::shell::renderer::set_gpu_presenting(false);
    for (gpu, px) in results {
        assert_eq!(px[0], [255, 0, 0, 255], "gpu={gpu}: the frame");
        assert_eq!(px[1], [255, 255, 255, 255], "gpu={gpu}: the corner is cut");
    }
}

/// Review 3 of #1861: a surface is an element like an `<img>` — its
/// background is rounded, its border and padding are painted around the
/// frame, the frame fills the content box and is rounded by the inner
/// radius. A 100×60 surface at (50, 50), red frame, on the GPU route and
/// the CPU one.
#[cfg(feature = "gpu-renderer")]
#[test]
#[ignore = "needs a GPU adapter"]
fn gpu_render_callback_frames_sit_in_the_content_box() {
    let _p = presenting_lock();
    test_gpu();
    let mut vello = vello_renderer();
    const RED: [u8; 4] = [255, 0, 0, 255];
    const GREEN: [u8; 4] = [0, 128, 0, 255];
    const BLUE: [u8; 4] = [0, 0, 255, 255];
    const WHITE: [u8; 4] = [255, 255, 255, 255];
    type Case = (&'static str, &'static str, &'static [((u32, u32), [u8; 4])]);
    let cases: &[Case] = &[
        (
            "a rounded background is rounded",
            "border-radius: 30px; background-color: rgb(0, 0, 255)",
            &[((100, 80), RED), ((51, 51), WHITE)],
        ),
        (
            "a square border is painted around the frame",
            "border: 5px solid rgb(0, 128, 0)",
            &[
                ((52, 80), GREEN),
                ((100, 52), GREEN),
                ((100, 80), RED),
                ((56, 80), RED),
            ],
        ),
        (
            "a rounded border: the frame is cut by the inner radius",
            "border: 5px solid rgb(0, 128, 0); border-radius: 20px",
            // Radius 20 and a 5px border: the inner corner circle has
            // radius 15, centred at (70, 70). (58, 58) lies in the border
            // ring (well off its edges); (57, 65) inside the inner curve — where an outer-radius
            // clip of the content box (centre (75, 75), radius 20) would
            // cut the frame.
            &[
                ((100, 80), RED),
                ((52, 80), GREEN),
                ((51, 51), WHITE),
                ((58, 58), GREEN),
                ((57, 65), RED),
            ],
        ),
        (
            "padding is the background around the frame",
            "padding: 10px; background-color: rgb(0, 0, 255)",
            &[
                ((55, 80), BLUE),
                ((100, 55), BLUE),
                ((100, 80), RED),
                ((61, 80), RED),
            ],
        ),
    ];
    let mut failures = Vec::new();
    for (label, style, expect) in cases {
        for gpu in [true, false] {
            crate::shell::renderer::set_gpu_presenting(gpu);
            let surface = create_render_surface();
            surface.set_gpu_render_callback(|f| clear_to(f, [255, 0, 0, 255]));
            surface.set_render_callback(|writer, w, h| {
                writer.submit_frame(&[255, 0, 0, 255].repeat((w * h) as usize), w, h)
            });
            let mounted = surface.clone();
            let style: &'static str = style;
            let mut app = crate::app::RinchApp::new(move |scope: &mut RenderScope| {
                let root = scope.create_element("div");
                let w = scope.create_element("div");
                w.set_attribute(
                    "style",
                    "position: absolute; left: 50px; top: 50px; width: 100px; height: 60px;",
                );
                let node = RenderSurface {
                    surface: Some(mounted.clone()),
                    ..Default::default()
                }
                .render(scope, &[]);
                node.set_style("box-sizing", "border-box");
                for decl in style.split(';') {
                    if let Some((k, v)) = decl.split_once(':') {
                        node.set_style(k.trim(), v.trim());
                    }
                }
                w.append_child(&node);
                root.append_child(&w);
                root
            });
            app.mount_component(400.0, 300.0);
            app.resolve_and_repaint(400.0, 300.0);
            if !gpu {
                paint_like_paint_gpu(&mut app, 1.0);
                rinch_dom::paint::set_surface_pixels(Some(collect_surface_pixels_by_id(
                    &registered_surface_ids(),
                )));
            }
            let at: Vec<(u32, u32)> = expect.iter().map(|e| e.0).collect();
            let got = render_pixels(&mut app, &mut vello, &at);
            rinch_dom::paint::set_surface_pixels(None);
            for ((xy, want), got) in expect.iter().zip(got) {
                if !want.iter().zip(got).all(|(a, b)| a.abs_diff(b) <= 2) {
                    failures.push(format!(
                        "{label} gpu={gpu}: at {xy:?} want {want:?} got {got:?}"
                    ));
                }
            }
            unregister_render_surface(surface.id());
        }
    }
    crate::shell::renderer::set_gpu_presenting(false);
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

/// The frame is sized from the content box: a 100×60 surface with a 5px
/// border and 10px padding gets a 70×30 frame (at scale 1).
#[cfg(feature = "gpu-renderer")]
#[test]
#[ignore = "needs a GPU adapter"]
fn gpu_render_callback_target_is_the_content_box() {
    let _p = presenting_lock();
    test_gpu();
    crate::shell::renderer::set_gpu_presenting(true);
    let surface = create_render_surface();
    surface.set_continuous(false);
    let mounted = surface.clone();
    let mut app = crate::app::RinchApp::new(move |scope: &mut RenderScope| {
        let root = scope.create_element("div");
        let w = scope.create_element("div");
        w.set_attribute(
            "style",
            "position: absolute; left: 0; top: 0; width: 100px; height: 60px;",
        );
        let node = RenderSurface {
            surface: Some(mounted.clone()),
            ..Default::default()
        }
        .render(scope, &[]);
        node.set_style("box-sizing", "border-box");
        node.set_style("border", "5px solid green");
        node.set_style("padding", "10px");
        w.append_child(&node);
        root.append_child(&w);
        root
    });
    app.mount_component(400.0, 300.0);
    app.resolve_and_repaint(400.0, 300.0);
    let (draws, _) = record(&surface);
    paint_like_paint_gpu(&mut app, 1.0);
    let d = draws.borrow().clone();
    crate::shell::renderer::set_gpu_presenting(false);
    unregister_render_surface(surface.id());
    assert_eq!(d, vec![(70, 30)]);
    assert_eq!(surface.layout_size(), (70, 30));
}
