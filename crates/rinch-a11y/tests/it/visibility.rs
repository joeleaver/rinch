//! `visibility`, which a descendant can undo, and presentational images
//! (#3671): what Chrome's accessibility tree leaves out, and what it keeps.

use accesskit::Role;
use rinch_core::dom::DomContent;

use crate::support::Harness;

/// The static text a screen reader reads, in tree order.
fn texts(h: &Harness) -> Vec<String> {
    h.with_role(Role::Label)
        .iter()
        .filter_map(|l| l.value().map(|v| v.to_string()))
        .collect()
}

#[test]
fn a_visible_descendant_of_a_visibility_hidden_element_is_exposed() {
    // Chrome leaves the hidden element's own text out and exposes the
    // button that shows again, with its name.
    let h = Harness::new(
        r#"<div id="v" style="visibility:hidden">Gone
             <button id="b" style="visibility:visible">Shown</button>
             <span id="still">Also gone</span>
           </div>"#,
    );
    let b = h.node("#b");
    assert!(!b.is_hidden());
    assert_eq!(b.role(), Role::Button);
    assert_eq!(b.label().as_deref(), Some("Shown"));
    assert_eq!(
        h.with_role(Role::Button).len(),
        1,
        "reachable, not under a hidden subtree"
    );
    let t = texts(&h);
    assert!(t.contains(&"Shown".to_string()), "{t:?}");
    assert!(!t.iter().any(|s| s.contains("Gone")), "{t:?}");
    // The invisible element itself offers nothing and names nothing.
    let v = h.node("#v");
    assert_eq!(v.role(), Role::GenericContainer);
    assert!(v.label().is_none());
}

#[test]
fn an_invisible_element_offers_no_actions_and_no_name() {
    let h = Harness::new(
        r#"<button id="b" style="visibility:hidden">Hidden</button>
           <button id="c">Ok<span style="visibility:hidden"> extra</span></button>"#,
    );
    let b = h.node("#b");
    assert!(!b.data().supports_action(accesskit::Action::Click));
    assert!(!b.data().supports_action(accesskit::Action::Focus));
    assert!(
        h.with_role(Role::Button)
            .iter()
            .all(|x| x.label().as_deref() != Some("Hidden"))
    );
    assert_eq!(h.node("#c").label().as_deref(), Some("Ok"));
}

#[test]
fn visibility_toggled_on_an_ancestor_keeps_the_tree_in_step() {
    let mut h = Harness::new(
        r#"<div id="v">Text<p id="p">More<span id="s" style="visibility:visible">Kept</span></p></div>"#,
    );
    h.set_attr("#v", "style", "visibility:hidden");
    h.sync();
    let t = texts(&h);
    assert_eq!(t, vec!["Kept".to_string()], "{t:?}");
    h.set_attr("#v", "style", "");
    h.sync();
    let t = texts(&h);
    assert!(
        t.contains(&"Text".to_string()) && t.contains(&"More".to_string()),
        "{t:?}"
    );
    // By class, through a stylesheet, as an app toggles it.
    let mut h = Harness::new(
        r#"<style>.off { visibility: hidden }</style>
           <div id="v"><button id="b">Go</button></div>"#,
    );
    h.set_attr("#v", "class", "off");
    h.sync();
    // Inherited: the button is invisible too, and out of the tree.
    assert!(h.with_role(Role::Button).is_empty());
    h.set_attr("#v", "class", "");
    h.sync();
    assert_eq!(h.node("#b").label().as_deref(), Some("Go"));
}

#[test]
fn an_svg_exposes_none_of_its_own_children() {
    // An unlabelled svg is presentational and a labelled one an image, whose
    // children are presentational: neither exposes its text.
    let h = Harness::new(
        r#"<svg id="plain" width="20" height="20"><text>Inner</text></svg>
           <svg id="named" aria-label="Logo" width="20" height="20"><text>Inner2</text></svg>
           <button id="b"><svg width="10" height="10"><text>Icon</text></svg>Save</button>"#,
    );
    let plain = h.node("#plain");
    assert_eq!(plain.role(), Role::GenericContainer);
    assert_eq!(plain.children().count(), 0);
    let named = h.node("#named");
    assert_eq!(named.role(), Role::Image);
    assert_eq!(named.label().as_deref(), Some("Logo"));
    assert_eq!(named.children().count(), 0);
    let t = texts(&h);
    assert!(
        !t.iter().any(|s| s.starts_with("Inner") || s == "Icon"),
        "{t:?}"
    );
    assert_eq!(h.node("#b").label().as_deref(), Some("Save"));
}

#[test]
fn hiding_and_visibility_flipping_in_one_turn_stay_in_step() {
    let mut h = Harness::new(r#"<p id="p" style="display:none;visibility:hidden">Hi</p>"#);
    h.set_attr("#p", "style", "");
    h.sync();
    assert!(texts(&h).contains(&"Hi".to_string()));
}

#[test]
fn a_class_and_aria_hidden_cleared_in_one_turn_stay_in_step() {
    let mut h = Harness::new(
        r#"<style>.x { visibility: hidden }</style><div id="d" class="x" aria-hidden="true">Hi</div>"#,
    );
    h.set_attr("#d", "class", "");
    let d = h.dom("#d");
    h.doc.remove_attribute(d, "aria-hidden");
    h.sync();
    assert!(texts(&h).contains(&"Hi".to_string()));
}

#[test]
fn a_visibility_hidden_label_still_names_its_referrer() {
    // accname reads a directly referenced target even when it is hidden.
    let h = Harness::new(
        r#"<span id="l" style="visibility:hidden">Label</span>
           <span id="d" style="visibility:hidden">More <b>words</b></span>
           <button id="b" aria-labelledby="l" aria-describedby="d">x</button>"#,
    );
    let b = h.node("#b");
    assert_eq!(b.label().as_deref(), Some("Label"));
    assert_eq!(b.description().as_deref(), Some("More words"));
}
