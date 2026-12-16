//! Live regions (design 4.3) and the actions each node offers (4.2).

use accesskit::{Action, Live, Role};

use crate::support::Harness;

#[test]
fn a_status_is_a_polite_atomic_region_named_by_its_text() {
    let h = Harness::new(r#"<div id="s" role="status">3 cards</div>"#);
    let s = h.node("#s");
    assert_eq!(s.role(), Role::Status);
    assert_eq!(s.data().live(), Some(Live::Polite));
    assert!(s.data().is_live_atomic());
    assert_eq!(s.label().as_deref(), Some("3 cards"));
}

#[test]
fn a_bare_live_div_is_a_section_so_its_changes_are_not_filtered_out() {
    let h = Harness::new(r#"<div id="r" aria-live="assertive">Saved</div>"#);
    let r = h.node("#r");
    assert_eq!(r.role(), Role::Section);
    assert_eq!(r.data().live(), Some(Live::Assertive));
    assert!(!r.data().is_live_atomic());
    assert_eq!(r.label().as_deref(), Some("Saved"));
}

#[test]
fn implicit_politeness_and_its_opt_out() {
    let h = Harness::new(
        r#"<div id="a" role="alert">Disk full</div>
           <div id="l" role="log">one</div>
           <output id="o">42</output>
           <div id="q" role="alert" aria-live="off">quiet</div>
           <div id="g">plain</div>"#,
    );
    assert_eq!(h.node("#a").data().live(), Some(Live::Assertive));
    assert!(h.node("#a").data().is_live_atomic());
    assert_eq!(h.node("#l").data().live(), Some(Live::Polite));
    assert!(!h.node("#l").data().is_live_atomic());
    assert_eq!(h.node("#o").role(), Role::Status);
    assert_eq!(h.node("#o").data().live(), Some(Live::Polite));
    assert_eq!(h.node("#q").data().live(), None);
    assert_eq!(h.node("#q").label(), None);
    assert_eq!(h.node("#g").data().live(), None);
}

#[test]
fn a_region_labelled_by_the_page_keeps_that_name() {
    let h = Harness::new(r#"<div id="s" role="status" aria-label="Board">3 cards</div>"#);
    assert_eq!(h.node("#s").label().as_deref(), Some("Board"));
}

/// rinchmon's custom-cards edit mode: each move writes one sentence into a
/// status region. AT-SPI announces a live node whose name changes, so the
/// write must rename the region.
#[test]
fn an_announcement_written_into_a_status_renames_it() {
    let mut h = Harness::new(
        r#"<div role="status" id="s" style="width:300px;height:20px"><span id="t">Edit mode</span></div>"#,
    );
    h.set_text("#t", "Moved CPU card to position 3");
    assert!(h.sync().is_some());
    assert_eq!(
        h.node("#s").label().as_deref(),
        Some("Moved CPU card to position 3")
    );
    // And again, the next move.
    h.set_text("#t", "Moved CPU card to position 4");
    assert!(h.sync().is_some());
    assert_eq!(
        h.node("#s").label().as_deref(),
        Some("Moved CPU card to position 4")
    );
}

#[test]
fn a_region_that_turns_live_is_resent_as_one() {
    let mut h = Harness::new(r#"<div id="r">Saved</div>"#);
    assert_eq!(h.node("#r").data().live(), None);
    h.set_attr("#r", "aria-live", "polite");
    assert!(h.sync().is_some());
    assert_eq!(h.node("#r").role(), Role::Section);
    assert_eq!(h.node("#r").data().live(), Some(Live::Polite));
}

fn actions(h: &Harness, sel: &str) -> Vec<Action> {
    let node = h.node(sel);
    [
        Action::Focus,
        Action::Click,
        Action::Increment,
        Action::Decrement,
        Action::SetValue,
        Action::ScrollIntoView,
    ]
    .into_iter()
    .filter(|a| node.data().supports_action(*a))
    .collect()
}

#[test]
fn each_control_offers_the_actions_it_takes() {
    let h = Harness::new(
        r#"<button id="b">Go</button>
           <button id="bd" disabled>Gone</button>
           <input id="t" aria-label="Name">
           <input id="tr" aria-label="Fixed" readonly>
           <input id="r" type="range" aria-label="Volume">
           <div id="h" data-rid="7">card</div>
           <div id="f" tabindex="-1">panel</div>
           <p id="p">text</p>
           <input id="n" type="number" aria-label="Count">
           <input id="nr" type="number" aria-label="Fixed count" readonly>
           <input id="rr" type="range" aria-label="Balance" readonly>
           <input id="ts" role="spinbutton" aria-label="Typed">
           <div id="s" role="slider" aria-label="Untabbable">x</div>
           <button id="hb" hidden>Hidden</button>"#,
    );
    use Action::*;
    assert_eq!(actions(&h, "#b"), [Focus, Click, ScrollIntoView]);
    assert_eq!(actions(&h, "#bd"), [ScrollIntoView]);
    assert_eq!(actions(&h, "#t"), [Focus, SetValue, ScrollIntoView]);
    assert_eq!(actions(&h, "#tr"), [Focus, ScrollIntoView]);
    // A native range steps from the keyboard and is set to a value (#3714).
    assert_eq!(
        actions(&h, "#r"),
        [Focus, Increment, Decrement, SetValue, ScrollIntoView]
    );
    assert_eq!(actions(&h, "#h"), [Click, ScrollIntoView]);
    assert_eq!(actions(&h, "#f"), [Focus, ScrollIntoView]);
    assert_eq!(actions(&h, "#p"), [ScrollIntoView]);
    // A number field is typed into, and stepped (#3714)...
    assert_eq!(
        actions(&h, "#n"),
        [Focus, Increment, Decrement, SetValue, ScrollIntoView]
    );
    // ...unless it is read-only, which a range never is.
    assert_eq!(actions(&h, "#nr"), [Focus, ScrollIntoView]);
    assert_eq!(
        actions(&h, "#rr"),
        [Focus, Increment, Decrement, SetValue, ScrollIntoView]
    );
    // Another input given a stepping role has no keys that step it.
    assert_eq!(actions(&h, "#ts"), [Focus, SetValue, ScrollIntoView]);
    // Stepping is arrow keys on the focused control: one that takes no
    // focus is not offered it.
    assert_eq!(actions(&h, "#s"), [ScrollIntoView]);
    // A hidden control offers nothing.
    assert_eq!(actions(&h, "#hb"), []);
}

#[test]
fn disabling_a_control_withdraws_its_actions() {
    let mut h = Harness::new(r#"<button id="b">Go</button>"#);
    h.set_attr("#b", "disabled", "");
    assert_eq!(h.sync(), Some(1));
    assert_eq!(actions(&h, "#b"), [Action::ScrollIntoView]);
}
