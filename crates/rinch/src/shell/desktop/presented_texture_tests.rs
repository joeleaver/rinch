use super::platform_renderer::presented_texture;

/// #1799: once the layers are gone the window is presented from the UI
/// texture, and a screenshot must read that, not the composited texture
/// the last frame with layers left behind.
#[test]
fn a_screenshot_reads_the_ui_texture_once_the_layers_are_gone() {
    let (composited, ui) = ("composited", "ui");
    assert_eq!(
        *presented_texture(Some(&composited), &ui, true),
        "composited"
    );
    assert_eq!(*presented_texture(Some(&composited), &ui, false), "ui");
    assert_eq!(*presented_texture(None, &ui, false), "ui");
    assert_eq!(*presented_texture(None, &ui, true), "ui");
}

/// #2215: what `on_frame_composited` is handed is the presented texture,
/// with the alpha it holds: the composited texture's premultiplied
/// colour while there are layers, the UI texture's straight colour else.
#[test]
fn the_handed_over_frame_is_the_presented_texture_with_its_alpha() {
    use super::presented_frame;
    use crate::composited_frame::FrameAlpha::{Premultiplied, Straight};
    let (composited, ui) = ("composited", "ui");
    let got = |c: Option<&'static str>, layers| {
        let (t, a) = presented_frame(c, ui, layers);
        (t, a)
    };
    assert_eq!(got(Some(composited), true), ("composited", Premultiplied));
    assert_eq!(got(Some(composited), false), ("ui", Straight));
    assert_eq!(got(None, true), ("ui", Straight));
    assert_eq!(got(None, false), ("ui", Straight));
}
