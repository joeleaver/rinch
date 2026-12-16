use super::*;
use crate::shell::layer_shell::{LayerSet, LayerTurn, placement_sets};
use rinch_core::element::{LayerAnchor, LayerExclusiveZone};

fn component(scope: &mut RenderScope) -> NodeHandle {
    scope.create_element("div")
}

#[test]
fn a_position_is_staged_for_the_turns_commit() {
    let mut runtime = RinchRuntime::new("t", 800, 600, component, &[]);
    runtime.main.layer = Some(LayerState::new(Some((10.0, 10.0))));
    runtime.main.stage_layer_placement((200.0, 150.0));
    assert_eq!(
        runtime.main.pending_layer,
        placement_sets((200.0, 150.0)).to_vec()
    );
    // Placed as `place_layer` places it.
    assert_eq!(runtime.main.layer.unwrap().position, Some((200.0, 150.0)));
    assert_eq!(
        runtime.main.saved_geometry.position,
        Some(Position::Logical(LogicalPosition::new(200.0, 150.0)))
    );
    // Sent, so nothing is left for the next turn.
    runtime.main.flush_layer_changes();
    assert!(runtime.main.pending_layer.is_empty());
}

#[test]
fn a_turns_changes_are_kept_in_the_order_asked() {
    let mut runtime = RinchRuntime::new("t", 800, 600, component, &[]);
    runtime.main.layer = Some(LayerState::new(None));
    runtime.main.stage_layer_placement((40.0, 30.0));
    runtime.main.pending_layer.extend([
        LayerSet::Anchor(LayerAnchor::BOTTOM),
        LayerSet::ExclusiveZone(LayerExclusiveZone::Reserve(32)),
    ]);
    let mut wanted = placement_sets((40.0, 30.0)).to_vec();
    wanted.extend([
        LayerSet::Anchor(LayerAnchor::BOTTOM),
        LayerSet::ExclusiveZone(LayerExclusiveZone::Reserve(32)),
    ]);
    assert_eq!(runtime.main.pending_layer, wanted);
}

#[test]
fn the_apps_own_surface_stages_no_position() {
    let mut runtime = RinchRuntime::new("t", 800, 600, component, &[]);
    runtime.main.layer = Some(LayerState::app_placed());
    runtime.main.stage_layer_placement((200.0, 150.0));
    assert!(runtime.main.pending_layer.is_empty());
    assert_eq!(runtime.main.saved_geometry.position, None);
}

#[test]
fn no_layer_surface_stages_nothing() {
    let mut runtime = RinchRuntime::new("t", 800, 600, component, &[]);
    runtime.main.stage_layer_placement((200.0, 150.0));
    assert!(runtime.main.pending_layer.is_empty());
}

#[test]
fn hiding_drops_what_was_staged() {
    let mut runtime = RinchRuntime::new("t", 800, 600, component, &[]);
    runtime.main.layer = Some(LayerState::new(None));
    runtime.main.stage_layer_placement((200.0, 150.0));
    runtime.hide_window();
    assert!(runtime.main.pending_layer.is_empty());
}

fn logical(w: f64, h: f64) -> Size {
    Size::Logical(LogicalSize::new(w, h))
}

fn panel_sets() -> Vec<LayerSet> {
    vec![
        LayerSet::Anchor(LayerAnchor::TOP),
        LayerSet::ExclusiveZone(LayerExclusiveZone::Reserve(60)),
    ]
}

/// The regression the live test found: the fork commits a layer
/// surface's size request when it is made, so a size asked for at once
/// and the layer changes sent at the drain's end were two commits. The
/// size is staged, and the turn is one request, in either order.
#[test]
fn a_size_goes_in_the_turns_one_request_in_either_order() {
    for size_first in [true, false] {
        let mut runtime = RinchRuntime::new("t", 800, 600, component, &[]);
        runtime.main.layer = Some(LayerState::app_placed());
        if size_first {
            assert!(runtime.main.stage_layer_size(logical(800.0, 60.0)));
            runtime.main.pending_layer.extend(panel_sets());
        } else {
            runtime.main.pending_layer.extend(panel_sets());
            assert!(runtime.main.stage_layer_size(logical(800.0, 60.0)));
        }
        assert_eq!(
            runtime.main.take_layer_turn(),
            LayerTurn::Changes(panel_sets(), Some(logical(800.0, 60.0))),
            "size first: {size_first}"
        );
        // All of it went in that one request.
        assert_eq!(runtime.main.take_layer_turn(), LayerTurn::Nothing);
    }
}

/// An overlay's position and size, in either order: one request.
#[test]
fn an_overlays_position_and_size_are_one_request() {
    for size_first in [true, false] {
        let mut runtime = RinchRuntime::new("t", 800, 600, component, &[]);
        runtime.main.layer = Some(LayerState::new(Some((40.0, 30.0))));
        if size_first {
            runtime.main.stage_layer_size(logical(300.0, 120.0));
            runtime.main.stage_layer_placement((200.0, 150.0));
        } else {
            runtime.main.stage_layer_placement((200.0, 150.0));
            runtime.main.stage_layer_size(logical(300.0, 120.0));
        }
        assert_eq!(
            runtime.main.take_layer_turn(),
            LayerTurn::Changes(
                placement_sets((200.0, 150.0)).to_vec(),
                Some(logical(300.0, 120.0))
            ),
            "size first: {size_first}"
        );
    }
}

#[test]
fn a_size_alone_is_a_size_request_and_the_newest_wins() {
    let mut runtime = RinchRuntime::new("t", 800, 600, component, &[]);
    runtime.main.layer = Some(LayerState::app_placed());
    runtime.main.stage_layer_size(logical(800.0, 40.0));
    runtime.main.stage_layer_size(logical(800.0, 60.0));
    assert_eq!(
        runtime.main.take_layer_turn(),
        LayerTurn::Size(logical(800.0, 60.0))
    );
    assert_eq!(runtime.main.take_layer_turn(), LayerTurn::Nothing);
}

#[test]
fn no_layer_surface_stages_no_size() {
    let mut runtime = RinchRuntime::new("t", 800, 600, component, &[]);
    assert!(!runtime.main.stage_layer_size(logical(300.0, 120.0)));
    assert_eq!(runtime.main.take_layer_turn(), LayerTurn::Nothing);
}

#[test]
fn hiding_keeps_a_staged_size_for_the_next_surface() {
    let mut runtime = RinchRuntime::new("t", 800, 600, component, &[]);
    runtime.main.layer = Some(LayerState::app_placed());
    runtime.main.stage_layer_size(logical(800.0, 60.0));
    runtime.hide_window();
    assert_eq!(runtime.main.take_layer_turn(), LayerTurn::Nothing);
    assert_eq!(runtime.main.saved_geometry.size, Some(logical(800.0, 60.0)));
}
