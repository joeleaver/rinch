use super::*;

fn output(id: u64, name: Option<&str>, x: f64, w: f64, scale: f64) -> Output {
    Output {
        id: OutputId::from_raw(id),
        name: name.map(str::to_owned),
        position: (x, 0.0),
        size: (w, 1080.0),
        scale,
    }
}

#[test]
fn equal_lists_have_no_changes() {
    let list = vec![
        output(1, Some("DP-1"), 0.0, 1920.0, 1.0),
        output(4, None, 1920.0, 1280.0, 1.5),
    ];
    assert_eq!(output_changes(&list, &list), vec![]);
    assert_eq!(output_changes(&[], &[]), vec![]);
}

#[test]
fn an_output_plugged_in_is_added_and_one_unplugged_is_removed() {
    let dp1 = output(1, Some("DP-1"), 0.0, 1920.0, 1.0);
    let hdmi = output(2, Some("HDMI-A-1"), 1920.0, 1920.0, 1.0);
    assert_eq!(
        output_changes(std::slice::from_ref(&dp1), &[dp1.clone(), hdmi.clone()]),
        vec![OutputChange::Added(hdmi.clone())]
    );
    assert_eq!(
        output_changes(&[dp1.clone(), hdmi.clone()], std::slice::from_ref(&dp1)),
        vec![OutputChange::Removed(hdmi.clone())]
    );
    // Everything unplugged, and the first output of a session.
    assert_eq!(
        output_changes(std::slice::from_ref(&dp1), &[]),
        vec![OutputChange::Removed(dp1.clone())]
    );
    assert_eq!(
        output_changes(&[], std::slice::from_ref(&dp1)),
        vec![OutputChange::Added(dp1)]
    );
}

#[test]
fn a_rescaled_or_moved_output_is_changed_not_replaced() {
    let before = output(1, Some("DP-1"), 0.0, 3840.0, 1.0);
    let rescaled = output(1, Some("DP-1"), 0.0, 2560.0, 1.5);
    assert_eq!(
        output_changes(
            std::slice::from_ref(&before),
            std::slice::from_ref(&rescaled)
        ),
        vec![OutputChange::Changed {
            before: before.clone(),
            after: rescaled,
        }]
    );
    let moved = output(1, Some("DP-1"), 100.0, 3840.0, 1.0);
    assert_eq!(
        output_changes(std::slice::from_ref(&before), std::slice::from_ref(&moved)),
        vec![OutputChange::Changed {
            before,
            after: moved,
        }]
    );
}

#[test]
fn removals_come_first_then_additions_and_changes_in_the_new_order() {
    let a = output(11, Some("A"), 0.0, 100.0, 1.0);
    let b = output(12, Some("B"), 100.0, 100.0, 1.0);
    let b2 = output(12, Some("B"), 100.0, 200.0, 1.0);
    let c = output(13, Some("C"), 300.0, 100.0, 1.0);
    assert_eq!(
        output_changes(&[a.clone(), b.clone()], &[c.clone(), b2.clone()]),
        vec![
            OutputChange::Removed(a),
            OutputChange::Added(c),
            OutputChange::Changed {
                before: b,
                after: b2
            },
        ]
    );
}

/// Two outputs of one name (two macOS monitors of one model) are told
/// apart by their ids: unplugging the first is the first's removal. Paired
/// by name in order, as before #2658, it read as the second's removal and
/// the first moved onto the second's place.
#[test]
fn two_outputs_of_one_name_are_told_apart_by_id() {
    let first = output(21, Some("Monitor #1234"), 0.0, 100.0, 1.0);
    let second = output(22, Some("Monitor #1234"), 100.0, 100.0, 1.0);
    let list = [first.clone(), second.clone()];
    assert_eq!(output_changes(&list, &list), vec![]);
    assert_eq!(
        output_changes(&list, std::slice::from_ref(&second)),
        vec![OutputChange::Removed(first.clone())]
    );
    assert_eq!(
        output_changes(&list, std::slice::from_ref(&first)),
        vec![OutputChange::Removed(second)]
    );
}

/// An id handed to another monitor (X11: a CRTC reassigned when a dock
/// connects) is another output, not one renamed: `eDP-1` removed and
/// `DP-1` added. A name gained or lost under one id is the same output.
#[test]
fn an_id_under_another_name_is_another_output() {
    let laptop = output(63, Some("eDP-1"), 0.0, 1920.0, 1.0);
    let dock = output(63, Some("DP-1"), 0.0, 2560.0, 1.0);
    assert_eq!(
        output_changes(std::slice::from_ref(&laptop), std::slice::from_ref(&dock)),
        vec![OutputChange::Removed(laptop), OutputChange::Added(dock)]
    );
    let unnamed = output(5, None, 0.0, 1920.0, 1.0);
    let named = output(5, Some("DP-3"), 0.0, 1920.0, 1.0);
    assert_eq!(
        output_changes(std::slice::from_ref(&unnamed), std::slice::from_ref(&named)),
        vec![OutputChange::Changed {
            before: unnamed,
            after: named
        }]
    );
}

/// An output with no name (a `wl_output` older than version 4) keeps its
/// identity through a change (#2658): rescaled, it is changed, not removed
/// and added again; and of two unnamed outputs, the one unplugged is the
/// one removed.
#[test]
fn an_unnamed_output_keeps_its_identity() {
    let before = output(5, None, 0.0, 100.0, 1.0);
    let after = output(5, None, 0.0, 100.0, 2.0);
    assert_eq!(
        output_changes(std::slice::from_ref(&before), std::slice::from_ref(&after)),
        vec![OutputChange::Changed {
            before: before.clone(),
            after,
        }]
    );
    let other = output(6, None, 0.0, 100.0, 1.0);
    assert_eq!(
        output_changes(
            &[before.clone(), other.clone()],
            std::slice::from_ref(&other)
        ),
        vec![OutputChange::Removed(before)]
    );
    // Another id is another output, whatever the name says.
    let named = output(1, Some("DP-1"), 0.0, 100.0, 1.0);
    let replugged = output(7, Some("DP-1"), 0.0, 100.0, 1.0);
    assert_eq!(
        output_changes(
            std::slice::from_ref(&named),
            std::slice::from_ref(&replugged)
        ),
        vec![OutputChange::Removed(named), OutputChange::Added(replugged)]
    );
}

/// `output_ids` stays equal through a move, resize or rescale, and changes
/// only when an output comes or goes; `output(id)` follows the output and
/// is `None` once it is gone (#2705).
#[test]
fn output_ids_stay_equal_while_output_follows_its_changes() {
    use std::cell::RefCell;
    use std::rc::Rc;

    let a = OutputId::from_raw(1);
    let seen = Rc::new(RefCell::new(Vec::<Option<(f64, f64)>>::new()));
    let effect = rinch_core::Effect::new({
        let seen = seen.clone();
        move || {
            seen.borrow_mut()
                .push(super::output(a).map(|o| (o.position.0, o.scale)))
        }
    });
    publish(
        vec![
            output(1, Some("DP-1"), 0.0, 1920.0, 1.0),
            output(2, None, 1920.0, 1280.0, 1.0),
        ],
        OutputTracking::Live,
    );
    let ids_runs = Rc::new(std::cell::Cell::new(0));
    let ids_effect = rinch_core::Effect::new({
        let ids_runs = ids_runs.clone();
        move || {
            output_ids();
            ids_runs.set(ids_runs.get() + 1);
        }
    });
    assert_eq!(ids_runs.get(), 1);
    let ids = output_ids();
    assert_eq!(ids, [a, OutputId::from_raw(2)]);
    publish(
        vec![
            output(1, Some("DP-1"), 50.0, 2560.0, 1.5),
            output(2, None, 2610.0, 1280.0, 2.0),
        ],
        OutputTracking::Live,
    );
    assert_eq!(output_ids(), ids, "moved, resized, rescaled: the same ids");
    assert_eq!(
        ids_runs.get(),
        1,
        "and a reader of the ids did not run again"
    );
    // The platform's order, as published.
    publish(
        vec![
            output(2, None, 0.0, 1280.0, 2.0),
            output(1, Some("DP-1"), 1280.0, 2560.0, 1.5),
        ],
        OutputTracking::Live,
    );
    assert_eq!(
        output_ids(),
        [OutputId::from_raw(2), a],
        "in the list's order"
    );
    assert_eq!(ids_runs.get(), 2, "a reorder is a change");
    publish(
        vec![output(2, None, 0.0, 1280.0, 2.0)],
        OutputTracking::Live,
    );
    assert_eq!(output_ids(), [OutputId::from_raw(2)]);
    assert_eq!(ids_runs.get(), 3);
    assert_eq!(
        *seen.borrow(),
        vec![
            None,
            Some((0.0, 1.0)),
            Some((50.0, 1.5)),
            Some((1280.0, 1.5)),
            None
        ],
        "`output(id)` follows its output and is None once it is gone"
    );
    drop(effect);
    drop(ids_effect);
}

#[test]
fn publishing_wakes_readers_once_and_only_for_a_change() {
    use std::cell::RefCell;
    use std::rc::Rc;

    let seen: Rc<RefCell<Vec<(usize, OutputTracking)>>> = Rc::default();
    let effect = rinch_core::Effect::new({
        let seen = seen.clone();
        move || {
            let n = outputs().len();
            let tracking = output_tracking();
            seen.borrow_mut().push((n, tracking));
        }
    });
    let one = vec![output(1, Some("DP-1"), 0.0, 1920.0, 1.0)];
    publish(one.clone(), OutputTracking::Live);
    // The same list again wakes nothing.
    publish(one.clone(), OutputTracking::Live);
    let two = vec![one[0].clone(), output(3, Some("DP-2"), 1920.0, 1920.0, 1.0)];
    publish(two.clone(), OutputTracking::Live);
    assert_eq!(
        *seen.borrow(),
        vec![
            (0, OutputTracking::NotListed),
            // The list and the tracking together: one run.
            (1, OutputTracking::Live),
            (2, OutputTracking::Live),
        ]
    );
    assert_eq!(outputs(), two);
    drop(effect);
}
