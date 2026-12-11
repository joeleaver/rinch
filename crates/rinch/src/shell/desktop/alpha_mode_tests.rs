use super::{AttachStack, PresentStep, attach_stack, present_step, surface_alpha_mode};
use crate::shell::compositor::PresentAlpha as P;
use wgpu::CompositeAlphaMode as A;

/// #2646 review: a hidden window's prepared renderer, built with an adapter
/// chosen with no surface, presents with its own stack only while no
/// other device is published, and publishes it only once a window is
/// presented to (`attach_window`). A refusal makes the show build a
/// renderer for its window; nothing it never presented with is pinned.
#[test]
fn a_prepared_renderers_stack_is_used_until_another_is_published() {
    assert_eq!(attach_stack(true, None), AttachStack::Own);
    assert_eq!(attach_stack(true, Some(true)), AttachStack::Shared);
    assert!(matches!(
        attach_stack(true, Some(false)),
        AttachStack::Refuse(_)
    ));
    assert_eq!(attach_stack(false, Some(true)), AttachStack::Shared);
    assert_eq!(attach_stack(false, Some(false)), AttachStack::Shared);
    assert!(matches!(attach_stack(false, None), AttachStack::Refuse(_)));
}

#[test]
fn a_lost_frame_invalidates_the_ui_texture_and_nothing_else_does() {
    use super::UiTextureState;
    use peniko::Color;
    use rinch_dom::perf::FullRepaintReason as Reason;
    use vello::FrameCheck;
    let white = Color::WHITE;
    let mut ui = UiTextureState::default();
    assert_eq!(ui.invalid_reason(white), Some(Reason::FirstFrame));
    ui.begin_render();
    ui.rendered(white);
    assert_eq!(ui.invalid_reason(white), None);
    ui.note_check(FrameCheck::Pending);
    ui.note_check(FrameCheck::Settled);
    assert_eq!(ui.invalid_reason(white), None, "these repaint nothing");
    ui.note_check(FrameCheck::Lost);
    assert_eq!(ui.invalid_reason(white), Some(Reason::Invalidated));
    // Settling later does not forgive it.
    ui.note_check(FrameCheck::Settled);
    assert_eq!(ui.invalid_reason(white), Some(Reason::Invalidated));
    ui.rendered(white);
    assert_eq!(ui.invalid_reason(white), None, "the full frame repairs it");
    // The other reasons are unchanged.
    assert_eq!(
        ui.invalid_reason(Color::TRANSPARENT),
        Some(Reason::Invalidated)
    );
    ui.resized();
    assert_eq!(ui.invalid_reason(white), Some(Reason::Resize));
}

#[test]
fn an_opaque_window_keeps_auto() {
    assert_eq!(
        surface_alpha_mode(false, &[A::Opaque, A::PreMultiplied]),
        A::Auto
    );
}

/// Vulkan on Wayland (RADV, KWin) offers `Opaque` and `PreMultiplied`;
/// `Auto` took `Opaque` and a transparent overlay came out black.
#[test]
fn a_transparent_window_blends_where_it_can() {
    assert_eq!(
        surface_alpha_mode(true, &[A::Opaque, A::PreMultiplied]),
        A::PreMultiplied
    );
    assert_eq!(
        surface_alpha_mode(true, &[A::Opaque, A::PostMultiplied, A::PreMultiplied]),
        A::PreMultiplied
    );
    assert_eq!(
        surface_alpha_mode(true, &[A::Opaque, A::PostMultiplied]),
        A::PostMultiplied
    );
    assert_eq!(
        surface_alpha_mode(true, &[A::Opaque, A::Inherit]),
        A::Inherit
    );
    assert_eq!(surface_alpha_mode(true, &[A::Opaque]), A::Auto);
}

/// Vello stores straight alpha: a premultiplied surface gets it
/// premultiplied (a straight copy showed 50% white over green as opaque
/// white), a straight one gets it as it is, and an opaque window's
/// frame is copied as before.
#[test]
fn the_present_step_matches_the_surfaces_alpha() {
    // Vello's render texture.
    assert_eq!(
        present_step(A::PreMultiplied, false, true),
        PresentStep::Pass(P::Premultiply)
    );
    assert_eq!(
        present_step(A::PreMultiplied, false, false),
        PresentStep::Pass(P::Premultiply)
    );
    assert_eq!(
        present_step(A::Inherit, false, true),
        PresentStep::Pass(P::Premultiply)
    );
    assert_eq!(present_step(A::Auto, false, true), PresentStep::Copy);
    assert_eq!(present_step(A::Opaque, false, true), PresentStep::Copy);
    assert_eq!(
        present_step(A::Auto, false, false),
        PresentStep::Pass(P::Straight),
        "a Bgra8 surface is written whole, not blended over an uncleared image"
    );
    // The composited layers (premultiplied).
    assert_eq!(
        present_step(A::PreMultiplied, true, true),
        PresentStep::Copy
    );
    assert_eq!(present_step(A::Auto, true, true), PresentStep::Copy);
    #[cfg(not(target_os = "macos"))]
    {
        assert_eq!(
            present_step(A::PostMultiplied, false, true),
            PresentStep::Copy
        );
        assert_eq!(
            present_step(A::PostMultiplied, false, false),
            PresentStep::Pass(P::Straight)
        );
        assert_eq!(
            present_step(A::PostMultiplied, true, true),
            PresentStep::Pass(P::Unpremultiply)
        );
    }
    #[cfg(target_os = "macos")]
    {
        assert_eq!(
            present_step(A::PostMultiplied, false, true),
            PresentStep::Pass(P::Premultiply)
        );
        assert_eq!(
            present_step(A::PostMultiplied, true, true),
            PresentStep::Copy
        );
    }
}
