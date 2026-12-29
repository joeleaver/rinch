//! #3927: a frame can be sliced for one viewport and erase another in the
//! scene. The embed overlay's GPU test of that
//! (`tests/main_thread/embed_game_viewport_base_layer_1866.rs`) sees pixels
//! only; this pins, with no GPU, that its page takes that path.

use super::*;

#[test]
fn one_viewport_is_split_and_a_turned_one_is_not() {
    let mut app = RinchApp::new(|scope: &mut RenderScope| {
        let root = scope.create_element("div");
        root.set_inner_html(include_str!(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/tests/main_thread/embed_two_viewports_3927.html"
        )));
        root
    });
    app.mount_component(400.0, 300.0);
    app.resolve_and_repaint(400.0, 300.0);
    let (_, change) = app.build_overlay_frame(1.0, (400, 300), (400, 300), None, &[]);
    // A tainted frame is painted again with no slices.
    let regions: Vec<_> = change
        .expect("a paint")
        .add
        .iter()
        .map(|s| (s.region, s.tainted))
        .collect();
    assert_eq!(regions, [((21, 21, 120, 258), false)]);
}
