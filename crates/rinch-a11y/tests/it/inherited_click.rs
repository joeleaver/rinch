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

#[test]
fn a_disabled_element_between_stops_the_click() {
    let h = Harness::new(
        r#"<div data-rid="7"><button id="b" disabled><span id="s">Off</span></button></div>
           <div id="off" data-rid="8" data-disabled><span id="t">Also off</span></div>
           <div id="ao" data-rid="9" aria-disabled="true"><span id="u">Aria off</span></div>
           <div data-rid="10"><div role="button" aria-disabled="true"><span id="v">x</span></div></div>"#,
    );
    assert!(!clicks(&h, "#ao"));
    assert!(!clicks(&h, "#u"));
    assert!(!text_clicks(&h, "#u"));
    assert!(!clicks(&h, "#v"));
    assert!(!clicks(&h, "#b"));
    assert!(!clicks(&h, "#s"));
    assert!(!text_clicks(&h, "#s"));
    assert!(!clicks(&h, "#off"));
    assert!(!clicks(&h, "#t"));
}

#[test]
fn a_handler_arriving_or_leaving_on_an_ancestor_re_derives_its_descendants() {
    let mut h = Harness::new(r#"<div id="w"><p><span id="s">Go</span></p></div>"#);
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
    assert!(!clicks(&h, "#s"));
    h.doc.remove_attribute(w, "aria-disabled");
    h.sync();
    assert!(clicks(&h, "#s"));
    h.doc.remove_attribute(w, "data-rid");
    h.sync();
    assert!(!clicks(&h, "#s"));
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

/// HTML exempts a disabled fieldset's first `<legend>` child from its
/// disabling, so what is inside it is clicked through to an ancestor's
/// handler as the shell would (#3715). Chrome offers its click-ancestor
/// action there (Chrome 159, `chrome://accessibility`).
#[test]
fn a_disabled_fieldsets_first_legend_still_clicks_through() {
    let h = Harness::new(
        r#"<div data-rid="7"><fieldset id="f" disabled>
             <legend id="l"><span id="s">In legend</span></legend>
             <span id="b">In body</span>
             <legend id="l2"><span id="s2">Second legend</span></legend>
             <div><legend id="deep"><span id="s3">Not a child</span></legend></div>
           </fieldset></div>
           <div data-rid="8"><fieldset data-disabled><legend><span id="d">Data</span></legend></fieldset></div>
           <div data-rid="9"><fieldset aria-disabled="true"><legend><span id="a">Aria</span></legend></fieldset></div>"#,
    );
    assert!(clicks(&h, "#l"));
    assert!(clicks(&h, "#s"));
    assert!(text_clicks(&h, "#s"));
    assert!(clicks(&h, "#d"));
    for sel in ["#f", "#b", "#l2", "#s2", "#deep", "#s3", "#a"] {
        assert!(!clicks(&h, sel), "{sel}");
    }
}

#[test]
fn a_legend_put_first_takes_the_exemption_from_the_old_one() {
    let mut h = Harness::new(
        r#"<div data-rid="7"><fieldset id="f" disabled><legend id="l"><span id="s">Old</span></legend></fieldset></div>"#,
    );
    assert!(clicks(&h, "#s"));
    let f = h.dom("#f");
    let old = h.dom("#l");
    let new = h.doc.create_element("legend");
    h.doc.set_attribute(new, "id", "n");
    let span = h.doc.create_element("span");
    h.doc.set_attribute(span, "id", "ns");
    h.doc.append_child(new, span);
    h.doc.insert_before(f, new, old);
    h.sync();
    assert!(clicks(&h, "#ns"));
    assert!(!clicks(&h, "#s"), "no longer the first legend");
    h.doc.remove_child(f, new);
    h.sync();
    assert!(clicks(&h, "#s"));
    // And `disabled` becoming `aria-disabled` takes it away.
    h.doc.remove_attribute(f, "disabled");
    h.set_attr("#f", "aria-disabled", "true");
    h.sync();
    assert!(!clicks(&h, "#s"));
}
