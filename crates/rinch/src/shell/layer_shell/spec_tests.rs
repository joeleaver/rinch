//! The layer-shell choice, specs, runtime updates and namespaces.

use super::*;

fn props(non_activating: bool, layer: Option<bool>) -> WindowProps {
    WindowProps {
        non_activating,
        wayland_layer_shell: layer,
        ..Default::default()
    }
}

/// The choice: a non-activating window on Wayland, unless told
/// otherwise; never anywhere else. `skip_taskbar` alone keeps the
/// decorated toplevel.
#[test]
fn a_layer_surface_is_chosen_for_a_non_activating_wayland_window_only() {
    let w = Backend::Wayland;
    assert!(uses_layer_shell(&props(true, None), w));
    assert!(!uses_layer_shell(&props(false, None), w));
    assert!(uses_layer_shell(&props(false, Some(true)), w));
    assert!(!uses_layer_shell(&props(true, Some(false)), w));
    let skip = WindowProps {
        skip_taskbar: true,
        ..Default::default()
    };
    assert!(!uses_layer_shell(&skip, w));
    for b in [
        Backend::X11,
        Backend::Windows,
        Backend::MacOs,
        Backend::Other,
    ] {
        assert!(!uses_layer_shell(&props(true, Some(true)), b), "{b:?}");
    }
}

/// Keyboard: none for a non-activating window, on-demand for a forced
/// focusable one.
#[test]
fn the_keyboard_follows_non_activating() {
    assert!(!LayerRequest::new(&props(true, None), None, None, "a").keyboard);
    assert!(LayerRequest::new(&props(false, Some(true)), None, None, "a").keyboard);
    // Forced and non-activating: still no keyboard.
    assert!(!LayerRequest::new(&props(true, Some(true)), None, None, "a").keyboard);
}

#[cfg(freedesktop)]
#[test]
fn a_position_anchors_top_left_with_margins_and_none_centres() {
    use winit::platform::wayland::{LayerShellAnchor, LayerShellKeyboardInteractivity};
    let r = LayerRequest::new(
        &props(true, None),
        Some((130.4, 57.6)),
        Some("DP-1".into()),
        "app",
    );
    let a = r.to_winit();
    assert_eq!(a.anchor, LayerShellAnchor::TOP_LEFT);
    assert_eq!((a.margins.left, a.margins.top), (130, 58));
    assert_eq!(a.output_name.as_deref(), Some("DP-1"));
    assert_eq!(a.namespace, "app");
    assert_eq!(
        a.keyboard_interactivity,
        LayerShellKeyboardInteractivity::None
    );
    let c = LayerRequest::new(&props(true, None), None, None, "app").to_winit();
    assert_eq!(c.anchor, LayerShellAnchor::default());
}

/// The layer follows the level: `top` up to `Floating` (`always_on_top`
/// included), `overlay` above.
#[test]
fn the_layer_follows_the_window_level() {
    let at = |level| WindowProps {
        level,
        ..props(true, None)
    };
    assert!(!wants_overlay_layer(&at(WindowLevel::Normal)));
    assert!(!wants_overlay_layer(&WindowProps {
        always_on_top: true,
        ..at(WindowLevel::Normal)
    }));
    assert!(!wants_overlay_layer(&at(WindowLevel::Floating)));
    assert!(wants_overlay_layer(&at(WindowLevel::StatusBar)));
    assert!(wants_overlay_layer(&at(WindowLevel::ScreenSaver)));
}

#[test]
fn a_centred_surface_starts_its_move_from_the_centre() {
    assert_eq!(
        centred_position((1920.0, 1080.0), (300.0, 41.0)),
        (810.0, 520.0)
    );
    assert_eq!(centred_position((100.0, 100.0), (300.0, 41.0)), (0.0, 30.0));
}

// ---- The app's own surface (#2413) ----

/// A full-width bottom bar: what `examples/wayland-bar` asks for.
fn bar() -> LayerSurface {
    LayerSurface {
        anchor: LayerAnchor::BOTTOM | LayerAnchor::LEFT | LayerAnchor::RIGHT,
        exclusive_zone: LayerExclusiveZone::Reserve(32),
        compositor_size: LayerAxes::WIDTH,
        output: Some("DP-1".into()),
        ..Default::default()
    }
}

fn with_layer(surface: LayerSurface, base: WindowProps) -> WindowProps {
    WindowProps {
        wayland_layer: Some(surface),
        ..base
    }
}

/// `wayland_layer` wins over the shorthands: a layer surface whatever
/// `wayland_layer_shell` says (`Some(false)` included), on Wayland only.
#[test]
fn an_explicit_layer_surface_wins_over_the_shorthands() {
    let w = Backend::Wayland;
    for (non_activating, shell) in [
        (false, None),
        (true, None),
        (false, Some(false)),
        (true, Some(false)),
        (false, Some(true)),
    ] {
        let p = with_layer(bar(), props(non_activating, shell));
        assert!(uses_layer_shell(&p, w), "{non_activating} {shell:?}");
        for b in [
            Backend::X11,
            Backend::Windows,
            Backend::MacOs,
            Backend::Other,
        ] {
            assert!(!uses_layer_shell(&p, b), "{b:?}");
        }
    }
}

/// The surface is the app's exactly: `non_activating` does not take its
/// keyboard, `level` does not move its layer, `x`/`y` are not its
/// margins and `WindowProps::output` is not its output.
#[test]
fn an_explicit_layer_surface_is_sent_as_given() {
    let surface = LayerSurface {
        keyboard: LayerKeyboard::Exclusive,
        layer: LayerShellLayer::Bottom,
        margins: LayerMargins {
            top: 0,
            right: 4,
            bottom: 6,
            left: 4,
        },
        ..bar()
    };
    let p = with_layer(
        surface.clone(),
        WindowProps {
            non_activating: true,
            level: WindowLevel::ScreenSaver,
            x: Some(300),
            y: Some(200),
            output: Some("HDMI-A-1".into()),
            ..Default::default()
        },
    );
    let spec = LayerSpec::for_window(&p, Some((300.0, 200.0)), None, "deskrinch-bar");
    assert_eq!(spec.surface, surface);
    assert_eq!(spec.namespace, "deskrinch-bar");
}

/// An output chosen since (`set_current_window_output`, or none after
/// the compositor closed the surface) replaces the surface's own.
#[test]
fn a_chosen_output_replaces_the_surfaces_own() {
    let p = with_layer(bar(), WindowProps::default());
    let o = |output| LayerSpec::for_window(&p, None, output, "a").surface.output;
    assert_eq!(o(None), Some("DP-1".into()));
    assert_eq!(o(Some(Some("eDP-1".into()))), Some("eDP-1".into()));
    assert_eq!(o(Some(None)), None);
}

/// The shorthands are exactly the overlay configuration they always
/// were, now spelled as a `LayerSurface`.
#[test]
fn the_shorthands_are_todays_overlay_configuration() {
    let placed = LayerSpec::for_window(&props(true, None), Some((130.4, 57.6)), None, "app");
    assert_eq!(
        placed.surface,
        LayerSurface {
            layer: LayerShellLayer::Top,
            anchor: LayerAnchor::TOP | LayerAnchor::LEFT,
            margins: LayerMargins {
                top: 58,
                left: 130,
                right: 0,
                bottom: 0
            },
            exclusive_zone: LayerExclusiveZone::KeepClear,
            keyboard: LayerKeyboard::None,
            output: None,
            output_id: None,
            compositor_size: LayerAxes::NONE,
            namespace: None,
        }
    );
    let raised = WindowProps {
        level: WindowLevel::StatusBar,
        output: Some("DP-2".into()),
        ..props(false, Some(true))
    };
    let centred = LayerSpec::for_window(&raised, None, None, "app").surface;
    assert_eq!(centred.layer, LayerShellLayer::Overlay);
    assert_eq!(centred.anchor, LayerAnchor::NONE);
    assert_eq!(centred.keyboard, LayerKeyboard::OnDemand);
    assert_eq!(centred.output, Some("DP-2".into()));
    let moved = LayerSpec::for_window(&raised, None, Some(Some("DP-3".into())), "app");
    assert_eq!(moved.surface.output, Some("DP-3".into()));
}

/// The overlay reaches the fork exactly as before: through `LayerSpec`
/// and through `LayerRequest` the same attributes.
#[cfg(freedesktop)]
#[test]
fn the_shorthands_reach_the_fork_as_before() {
    use winit::platform::wayland::{
        LayerShellAnchor, LayerShellCompositorSize, LayerShellKeyboardInteractivity,
        LayerShellLayer as L,
    };
    let p = props(true, None);
    let r = LayerRequest::new(&p, Some((10.0, 20.0)), Some("DP-1".into()), "app");
    let spec = LayerSpec::for_window(
        &WindowProps {
            output: Some("DP-1".into()),
            ..p
        },
        Some((10.0, 20.0)),
        None,
        "app",
    );
    let a = spec.to_winit();
    assert_eq!(a, r.to_winit());
    assert_eq!(a.layer, L::Top);
    assert_eq!(a.anchor, LayerShellAnchor::TOP_LEFT);
    assert_eq!(a.exclusive_zone, 0);
    assert_eq!(
        a.keyboard_interactivity,
        LayerShellKeyboardInteractivity::None
    );
    assert_eq!(a.compositor_size, LayerShellCompositorSize::default());
}

/// An explicit surface in the fork's terms: the bar reserves 32 px at
/// the bottom and leaves its width to the compositor.
#[cfg(freedesktop)]
#[test]
fn an_explicit_surface_reaches_the_fork_field_for_field() {
    use winit::platform::wayland::{LayerShellCompositorSize, LayerShellKeyboardInteractivity};
    let a = surface_to_winit(
        &LayerSurface {
            keyboard: LayerKeyboard::OnDemand,
            layer: LayerShellLayer::Background,
            ..bar()
        },
        "bar",
    );
    assert!(a.anchor.bottom && a.anchor.left && a.anchor.right && !a.anchor.top);
    assert_eq!(a.exclusive_zone, 32);
    assert_eq!(
        a.compositor_size,
        LayerShellCompositorSize {
            width: true,
            height: false
        }
    );
    assert_eq!(a.output_name.as_deref(), Some("DP-1"));
    assert_eq!(a.namespace, "bar");
    assert_eq!(
        a.layer,
        winit::platform::wayland::LayerShellLayer::Background
    );
    assert_eq!(
        a.keyboard_interactivity,
        LayerShellKeyboardInteractivity::OnDemand
    );
}

#[test]
fn exclusive_zones_are_the_protocols_values() {
    assert_eq!(LayerExclusiveZone::KeepClear.protocol_value(), 0);
    assert_eq!(LayerExclusiveZone::Ignore.protocol_value(), -1);
    assert_eq!(LayerExclusiveZone::Reserve(48).protocol_value(), 48);
    assert_eq!(
        LayerExclusiveZone::Reserve(u32::MAX).protocol_value(),
        i32::MAX
    );
}

/// The compositor assigns an axis only where it is anchored to both
/// edges; asked anywhere else, the axis is named for the warning.
#[test]
fn only_an_axis_anchored_to_both_edges_is_the_compositors() {
    let b = bar();
    assert_eq!(b.assigned_axes(), LayerAxes::WIDTH);
    assert_eq!(unassignable_axes(&b), LayerAxes::NONE);
    let both = LayerSurface {
        compositor_size: LayerAxes::BOTH,
        ..bar()
    };
    assert_eq!(both.assigned_axes(), LayerAxes::WIDTH);
    assert_eq!(unassignable_axes(&both), LayerAxes::HEIGHT);
    let wallpaper = LayerSurface {
        anchor: LayerAnchor::ALL,
        compositor_size: LayerAxes::BOTH,
        ..Default::default()
    };
    assert_eq!(wallpaper.assigned_axes(), LayerAxes::BOTH);
    let corner = LayerSurface {
        anchor: LayerAnchor::TOP | LayerAnchor::RIGHT,
        compositor_size: LayerAxes::BOTH,
        ..Default::default()
    };
    assert_eq!(corner.assigned_axes(), LayerAxes::NONE);
    assert_eq!(unassignable_axes(&corner), LayerAxes::BOTH);
}

/// At run time every field but the output goes through its setter, in
/// a fixed order; nothing changed is nothing sent.
#[test]
fn a_runtime_change_is_one_setter_per_changed_field() {
    assert_eq!(layer_update(&bar(), &bar()), LayerUpdate::Apply(vec![]));
    let taller = LayerSurface {
        exclusive_zone: LayerExclusiveZone::Reserve(48),
        ..bar()
    };
    assert_eq!(
        layer_update(&bar(), &taller),
        LayerUpdate::Apply(vec![LayerSet::ExclusiveZone(LayerExclusiveZone::Reserve(
            48
        ))])
    );
    let top = LayerSurface {
        layer: LayerShellLayer::Overlay,
        anchor: LayerAnchor::TOP | LayerAnchor::LEFT | LayerAnchor::RIGHT,
        margins: LayerMargins {
            top: 8,
            ..Default::default()
        },
        keyboard: LayerKeyboard::Exclusive,
        compositor_size: LayerAxes::NONE,
        ..taller.clone()
    };
    assert_eq!(
        layer_update(&taller, &top),
        LayerUpdate::Apply(vec![
            LayerSet::Layer(LayerShellLayer::Overlay),
            LayerSet::Anchor(top.anchor),
            LayerSet::Margins(top.margins),
            LayerSet::Keyboard(LayerKeyboard::Exclusive),
            LayerSet::CompositorSize(LayerAxes::NONE),
        ])
    );
}

/// A new output makes the surface again: the protocol fixes it when the
/// surface is made. Any other change with it rides along.
#[test]
fn a_new_output_makes_the_surface_again() {
    for output in [Some("HDMI-A-1".to_string()), None] {
        let moved = LayerSurface {
            output,
            exclusive_zone: LayerExclusiveZone::Ignore,
            ..bar()
        };
        assert_eq!(layer_update(&bar(), &moved), LayerUpdate::Recreate);
    }
}

/// An output chosen by id (#2658) is an output change too: the surface is
/// made again on it, also when the name stays the same.
#[test]
fn a_new_output_id_makes_the_surface_again() {
    let by_id = |id| LayerSurface {
        output_id: Some(rinch_core::element::OutputId::from_raw(id)),
        ..bar()
    };
    assert_eq!(layer_update(&bar(), &by_id(42)), LayerUpdate::Recreate);
    assert_eq!(layer_update(&by_id(42), &by_id(43)), LayerUpdate::Recreate);
    assert_eq!(layer_update(&by_id(42), &bar()), LayerUpdate::Recreate);
    assert_eq!(
        layer_update(&by_id(42), &by_id(42)),
        LayerUpdate::Apply(vec![])
    );
}

/// A window placed by an output id that no connected output has is
/// refused; a connected id, a name, no output, and any backend but
/// Wayland are not (#2658).
#[test]
fn only_a_gone_output_id_on_wayland_is_stale() {
    use rinch_core::element::OutputId;
    let placed = |output_id: Option<u64>, output: Option<&str>| WindowProps {
        wayland_layer: Some(LayerSurface {
            output_id: output_id.map(OutputId::from_raw),
            output: output.map(str::to_owned),
            ..bar()
        }),
        ..Default::default()
    };
    let w = Backend::Wayland;
    assert_eq!(
        stale_output_id(&placed(Some(42), None), w, &[41]),
        Some(OutputId::from_raw(42))
    );
    assert_eq!(stale_output_id(&placed(Some(42), None), w, &[41, 42]), None);
    assert_eq!(stale_output_id(&placed(None, Some("DP-9")), w, &[41]), None);
    assert_eq!(stale_output_id(&placed(None, None), w, &[]), None);
    assert_eq!(
        stale_output_id(&placed(Some(42), None), Backend::X11, &[]),
        None
    );
    // An overlay shorthand has no id.
    assert_eq!(stale_output_id(&props(true, None), w, &[]), None);
}

/// An output chosen at run time by name (`set_current_window_output`, or
/// none after the compositor closed the surface) replaces the surface's
/// id too: the id would otherwise win over it in the fork.
#[test]
fn a_chosen_output_replaces_the_surfaces_id() {
    let p = WindowProps {
        wayland_layer: Some(LayerSurface {
            output_id: Some(rinch_core::element::OutputId::from_raw(42)),
            ..bar()
        }),
        ..Default::default()
    };
    let kept = LayerSpec::for_window(&p, None, None, "a").surface;
    assert_eq!(kept.output_id.map(|id| id.raw()), Some(42));
    for chosen in [Some("DP-2".to_string()), None] {
        let s = LayerSpec::for_window(&p, None, Some(chosen.clone()), "a").surface;
        assert_eq!((s.output, s.output_id), (chosen, None));
    }
}

/// The app places its own surface: a fresh state has no position and no
/// gesture, and is marked so the shell starts none.
#[test]
fn an_app_placed_surface_has_no_position() {
    let s = LayerState::app_placed();
    assert!(s.app_placed);
    assert_eq!((s.position, s.applied(), s.gesture), (None, None, None));
    assert_eq!(s.follow((5.0, 5.0)), None);
    assert!(!LayerState::new(Some((1.0, 2.0))).app_placed);
}

/// A move to the other edge with a new margin and zone is one set of
/// changes for the fork: one commit, every property in it.
#[cfg(freedesktop)]
#[test]
fn a_change_of_several_properties_is_one_set_of_changes() {
    let moved = LayerSurface {
        anchor: LayerAnchor::TOP | LayerAnchor::LEFT | LayerAnchor::RIGHT,
        margins: LayerMargins {
            top: 6,
            ..Default::default()
        },
        exclusive_zone: LayerExclusiveZone::Reserve(48),
        ..bar()
    };
    let LayerUpdate::Apply(sets) = layer_update(&bar(), &moved) else {
        panic!("no output change");
    };
    assert_eq!(sets.len(), 3);
    let c = winit_changes(&sets);
    let a = c.anchor.expect("the anchors");
    assert!(a.top && a.left && a.right && !a.bottom);
    assert_eq!(c.margins.map(|m| m.top), Some(6));
    assert_eq!(c.exclusive_zone, Some(48));
    assert_eq!(
        (c.layer, c.keyboard_interactivity, c.compositor_size),
        (None, None, None),
        "what did not change is not sent"
    );
}

fn named(namespace: Option<&str>) -> LayerSurface {
    LayerSurface {
        namespace: namespace.map(str::to_string),
        ..bar()
    }
}

/// #2821: a surface is made with its own namespace, else the app id; an
/// overlay, which names none, with the app id.
#[test]
fn a_surface_is_named_by_its_namespace_else_the_app_id() {
    let dock = LayerSpec::for_window(
        &with_layer(named(Some("dock")), WindowProps::default()),
        None,
        None,
        "org.example.Bar",
    );
    assert_eq!(dock.namespace, "dock");
    let unnamed = LayerSpec::for_window(
        &with_layer(named(None), WindowProps::default()),
        None,
        None,
        "org.example.Bar",
    );
    assert_eq!(unnamed.namespace, "org.example.Bar");
    let overlay = LayerSpec::for_window(&props(true, None), None, None, "org.example.Bar");
    assert_eq!(overlay.namespace, "org.example.Bar");
}

/// #2821: the namespace is what reaches the fork.
#[cfg(freedesktop)]
#[test]
fn the_namespace_reaches_the_fork() {
    let spec = LayerSpec::for_window(
        &with_layer(named(Some("desktop")), WindowProps::default()),
        None,
        None,
        "org.example.Wallpaper",
    );
    assert_eq!(spec.to_winit().namespace, "desktop");
}

/// #2821: a live surface keeps the namespace it was made with, whatever
/// a run-time change names, and says so once.
#[test]
fn a_live_surface_keeps_its_namespace_and_warns_once() {
    let mut kept = NamespaceKept::default();
    let mut desktop = named(Some("desktop"));
    let warning = kept.keep(&named(Some("dock")), &mut desktop, "org.example.Bar");
    assert_eq!(desktop.namespace.as_deref(), Some("dock"));
    let warning = warning.expect("the first refusal is warned of");
    assert!(
        warning.contains("\"desktop\"") && warning.contains("\"dock\""),
        "{warning}"
    );
    let mut again = named(Some("notification"));
    assert_eq!(
        kept.keep(&named(Some("dock")), &mut again, "org.example.Bar"),
        None,
        "a second refusal is not warned of"
    );
    assert_eq!(again.namespace.as_deref(), Some("dock"));
    let mut other_window = NamespaceKept::default();
    let mut desktop = named(Some("desktop"));
    assert!(
        other_window
            .keep(&named(Some("dock")), &mut desktop, "org.example.Bar")
            .is_some(),
        "another window's first refusal is warned of too: the flag is per window"
    );
}

/// #2821: a window renamed while hidden is made under the new name, and
/// a refusal on that surface is warned of again; a refusal on a surface
/// made again under the kept name (a new output) is not.
#[test]
fn a_surface_made_under_a_new_name_warns_again() {
    let mut kept = NamespaceKept::default();
    let mut refused = named(Some("desktop"));
    assert!(
        kept.keep(&named(Some("dock")), &mut refused, "app")
            .is_some()
    );
    // Hidden, renamed `desktop` (no live surface, nothing kept) and
    // shown: the surface is made as `desktop`.
    let mut again = named(Some("tooltip"));
    let warning = kept.keep(&named(Some("desktop")), &mut again, "app");
    assert!(
        warning.is_some_and(|w| w.contains("stays \"desktop\"")),
        "a refusal on the surface made as desktop is warned of"
    );
    assert_eq!(again.namespace.as_deref(), Some("desktop"));
    let mut repeat = named(Some("dialog"));
    assert_eq!(
        kept.keep(&named(Some("desktop")), &mut repeat, "app"),
        None,
        "and once only"
    );
}

/// #2821: a change that names the namespace the surface already has (its
/// own, or the app id it fell back to) is no refusal.
#[test]
fn the_same_namespace_is_no_refusal() {
    let mut kept = NamespaceKept::default();
    let mut same = named(Some("dock"));
    assert_eq!(kept.keep(&named(Some("dock")), &mut same, "app"), None);
    let mut app_id = named(Some("app"));
    assert_eq!(kept.keep(&named(None), &mut app_id, "app"), None);
    assert_eq!(app_id.namespace, None, "it stays the app id");
    let mut other = named(Some("dock"));
    assert!(
        kept.keep(&named(None), &mut other, "app").is_some(),
        "nothing was refused before, so the first refusal is warned of"
    );
    assert_eq!(other.namespace, None);
}
