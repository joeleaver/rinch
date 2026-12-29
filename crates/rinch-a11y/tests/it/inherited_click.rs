//! `Click` on what sits inside a clickable element (#3683, design 4.2), as
//! Chrome offers its "click ancestor" action there, and a live region named
//! by `title` that still announces its text.

use accesskit::{Action, Role};
use rinch_core::dom::{DomContent, DomTree};

use crate::support::Harness;

fn clicks(h: &Harness, sel: &str) -> bool {
    h.node(sel).data().supports_action(Action::Click)
}

/// Whether the text node that is `sel`'s first child offers `Click`.
fn text_clicks(h: &Harness, sel: &str) -> bool {
    let n = h.node(sel);
    let t = n.children().next().expect("its text");
    assert_eq!(t.role(), Role::Label);
    t.data().supports_action(Action::Click)
}

#[test]
fn what_is_inside_a_clickable_wrapper_offers_click() {
    let h = Harness::new(
        r#"<div id="card" data-rid="7"><h3 id="h">Title</h3><p id="p">Body <span id="s">more</span></p></div>
           <div id="plain"><p id="q">Nothing</p></div>"#,
    );
    assert!(clicks(&h, "#card"));
    assert!(clicks(&h, "#h"));
    assert!(clicks(&h, "#p"));
    assert!(clicks(&h, "#s"));
    assert!(text_clicks(&h, "#h"));
    assert!(!clicks(&h, "#plain"));
    assert!(!clicks(&h, "#q"));
    assert!(!text_clicks(&h, "#q"));
}

/// Chrome offers its click-ancestor action through `aria-disabled` and
/// through a disabled fieldset (Chrome 159, `chrome://accessibility`), and a
/// mouse click there reaches the handler. Only a disabled form control stops
/// it, where a mouse click dispatches nothing (#3762, #3772). rinch's
/// `data-disabled` on a `<div>` does not: the browser does not know it, a
/// mouse click inside reaches the handler, and the shell's pointer path
/// (`rinch_dom::node_blocks_click`) runs it. The disabled element itself
/// offers nothing.
#[test]
fn only_a_disabled_form_control_between_stops_the_click() {
    let h = Harness::new(
        r#"<div data-rid="7"><button id="b" disabled><span id="s">Off</span></button></div>
           <div id="off" data-rid="8" data-disabled><span id="t">Also off</span></div>
           <div id="ao" data-rid="9" aria-disabled="true"><span id="u">Aria off</span></div>
           <div data-rid="10"><div id="ab" role="button" aria-disabled="true"><span id="v">x</span></div></div>
           <div data-rid="11"><fieldset id="f" disabled><span id="fs">Body</span>
             <button id="fb"><span id="fbs">In a disabled fieldset's button</span></button></fieldset></div>"#,
    );
    for sel in ["#u", "#v", "#f", "#fs", "#t"] {
        assert!(clicks(&h, sel), "{sel}");
    }
    assert!(text_clicks(&h, "#u"));
    assert!(text_clicks(&h, "#fs"));
    for sel in ["#ao", "#ab", "#b", "#s", "#off", "#fb", "#fbs"] {
        assert!(!clicks(&h, sel), "{sel}");
    }
    assert!(!text_clicks(&h, "#s"));
    assert!(!text_clicks(&h, "#fbs"));
}

#[test]
fn a_handler_arriving_or_leaving_on_an_ancestor_re_derives_its_descendants() {
    let mut h = Harness::new(r#"<button id="w"><span><span id="s">Go</span></span></button>"#);
    assert!(!clicks(&h, "#s"));
    h.set_attr("#w", "data-rid", "3");
    h.sync();
    assert!(clicks(&h, "#s"));
    assert!(text_clicks(&h, "#s"));
    h.set_attr("#w", "disabled", "");
    h.sync();
    assert!(!clicks(&h, "#s"));
    let w = h.dom("#w");
    h.doc.remove_attribute(w, "disabled");
    h.sync();
    assert!(clicks(&h, "#s"));
    h.set_attr("#w", "aria-disabled", "true");
    h.sync();
    assert!(clicks(&h, "#s"), "aria-disabled stops no inherited click");
    h.doc.remove_attribute(w, "data-rid");
    h.sync();
    assert!(!clicks(&h, "#s"));
}

/// A `data-rid` whose handler is freed (its scope disposed, the attribute
/// left behind) is no handler: the tree passes it by and climbs on, as the
/// shell's click walk does (`rinch_dom::live_click_handler`, #3770). Where
/// nothing live is above, nothing offers `Click`.
#[test]
fn a_stale_handler_is_passed_by() {
    let mut h = Harness::new(
        r#"<div id="lone" data-rid="1"><span id="t">Gone</span></div>
           <div data-rid="2"><div id="mid" data-rid="3"><span id="m">Through</span></div></div>"#,
    );
    assert!(clicks(&h, "#t") && clicks(&h, "#m"), "live before the free");
    for sel in ["#lone", "#mid"] {
        h.free_handler(sel);
    }
    let live = |h: &Harness, sel: &str| rinch_a11y::click_is_live(&h.doc.tree, h.by_selector(sel));
    // At action time, before the tree knows.
    assert!(live(&h, "#m"), "the live handler above the stale one");
    // The tree re-derives an element whose gate changed with its next write.
    for sel in ["#lone", "#mid"] {
        h.set_attr(sel, "class", "x");
    }
    h.sync();
    for sel in ["#lone", "#t"] {
        assert!(!clicks(&h, sel), "{sel}");
    }
    assert!(!text_clicks(&h, "#t"));
    assert!(clicks(&h, "#mid") && clicks(&h, "#m"));
}

/// Inside a disabled form control what has a live handler of its own, or one
/// between it and the control, is clicked, as a mouse click there runs that
/// handler (Chrome 159, #3945); nothing else is, since the click stops at the
/// control (`rinch_dom::click_handler_from`, #3772).
#[test]
fn a_click_inside_a_disabled_control_stops_at_the_control() {
    let h = Harness::new(
        r#"<div data-rid="1"><button id="b" disabled data-rid="5"><span id="inner" data-rid="2"><span id="s" tabindex="0">In</span></span><span id="p" tabindex="0">Plain</span></button></div>
           <div data-rid="3"><button><span id="on" data-rid="4"><span id="o" tabindex="0">On</span></span></button></div>"#,
    );
    let live = |sel: &str| rinch_a11y::click_is_live(&h.doc.tree, h.by_selector(sel));
    assert!(!clicks(&h, "#b") && !live("#b"), "the control itself");
    assert!(
        !clicks(&h, "#p") && !live("#p"),
        "no handler below the control"
    );
    // The last two: the same markup in an enabled button.
    for sel in ["#inner", "#s", "#on", "#o"] {
        assert!(clicks(&h, sel) && live(sel), "{sel}");
    }
}

#[test]
fn a_live_region_named_by_its_title_announces_its_text() {
    // Only `aria-label` and `aria-labelledby` keep a region's own name: a
    // `title` is a description, and the text is what is announced.
    let mut h = Harness::new(
        r#"<div id="r" role="status" title="Sync state">Idle</div>
           <div id="a" role="status" aria-label="Fixed">Idle</div>"#,
    );
    let r = h.node("#r");
    assert_eq!(r.label().as_deref(), Some("Idle"));
    assert_eq!(r.description().as_deref(), Some("Sync state"));
    h.set_text("#r", "Saving");
    h.sync();
    assert_eq!(h.node("#r").label().as_deref(), Some("Saving"));
    assert_eq!(h.node("#a").label().as_deref(), Some("Fixed"));
}

/// A disabled fieldset disables its controls, except those inside its
/// first `<legend>` child (HTML), and stops nothing else: what is inside a
/// disabled control is not clicked through it, and everything else is
/// (Chrome 159, #3715, #3762).
#[test]
fn a_disabled_fieldset_stops_the_click_only_at_its_disabled_controls() {
    let h = Harness::new(
        r#"<div data-rid="7"><fieldset id="f" disabled>
             <legend id="l"><button id="lb"><span id="s">In legend</span></button></legend>
             <span id="b">In body</span>
             <button id="bb"><span id="bs">Body button</span></button>
             <legend id="l2"><button id="l2b"><span id="s2">Second legend</span></button></legend>
             <div><legend id="deep"><button id="db"><span id="s3">Not a child</span></button></legend></div>
           </fieldset></div>
           <div data-rid="8"><fieldset data-disabled><legend><button><span id="d">Data</span></button></legend>
             <button><span id="d2">Data body</span></button></fieldset></div>
           <div data-rid="9"><fieldset id="af" aria-disabled="true"><legend><button id="ab"><span id="a">Aria</span></button></legend></fieldset></div>"#,
    );
    for sel in ["#f", "#l", "#lb", "#s", "#b", "#l2", "#deep", "#d", "#a"] {
        assert!(clicks(&h, sel), "{sel}");
    }
    assert!(text_clicks(&h, "#s"));
    assert!(text_clicks(&h, "#b"));
    for sel in [
        "#bb", "#bs", "#l2b", "#s2", "#db", "#s3", "#d2", "#af", "#ab",
    ] {
        assert!(!clicks(&h, sel), "{sel}");
    }
}

#[test]
fn a_legend_put_first_takes_the_exemption_from_the_old_one() {
    let mut h = Harness::new(
        r#"<div data-rid="7"><fieldset id="f" disabled><legend id="l"><button id="ob"><span id="s">Old</span></button></legend></fieldset></div>"#,
    );
    assert!(clicks(&h, "#s"));
    assert!(!h.node("#ob").is_disabled());
    let f = h.dom("#f");
    let old = h.dom("#l");
    let new = h.doc.create_element("legend");
    let button = h.doc.create_element("button");
    h.doc.set_attribute(button, "id", "nb");
    let span = h.doc.create_element("span");
    h.doc.set_attribute(span, "id", "ns");
    h.doc.append_child(button, span);
    h.doc.append_child(new, button);
    h.doc.insert_before(f, new, old);
    h.sync();
    assert!(clicks(&h, "#ns"));
    assert!(!h.node("#nb").is_disabled());
    assert!(!clicks(&h, "#s"), "no longer the first legend");
    assert!(h.node("#ob").is_disabled());
    h.doc.remove_child(f, new);
    h.sync();
    assert!(clicks(&h, "#s"));
    assert!(!h.node("#ob").is_disabled());
    // `disabled` becoming `aria-disabled` disables the button, legend or
    // not, and stops no click.
    h.doc.remove_attribute(f, "disabled");
    h.set_attr("#f", "aria-disabled", "true");
    h.sync();
    assert!(h.node("#ob").is_disabled());
    assert!(clicks(&h, "#s"));
}
