//! Which nodes are disabled when an ancestor is (#3762). Every expectation
//! was measured in Chrome 159 (CDP `Accessibility.getPartialAXTree`, its
//! `disabled` property): a disabled fieldset disables its controls and not
//! itself, and `aria-disabled="true"` disables the focusable elements
//! inside it.

use accesskit::Action;
use rinch_core::dom::DomContent;

use crate::support::Harness;

fn disabled(h: &Harness, sel: &str) -> bool {
    h.node(sel).is_disabled()
}

#[test]
fn a_disabled_fieldset_disables_its_controls_not_itself() {
    let h = Harness::new(
        r##"<fieldset id="fs" disabled>
             <legend><input id="l1"></legend>
             <legend><input id="l2"></legend>
             <input id="i"><button id="b">b</button><textarea id="t"></textarea>
             <select id="sel"><option id="o">1</option></select>
             <input id="af" aria-disabled="false">
             <a id="a" href="#">a</a><div id="rb" role="button" tabindex="0">rb</div>
             <fieldset id="inner"><legend><input id="il"></legend><input id="ii"></fieldset>
           </fieldset>
           <fieldset id="dd" data-disabled><input id="ddi"></fieldset>"##,
    );
    for sel in [
        "#l2", "#i", "#b", "#t", "#sel", "#o", "#af", "#il", "#ii", "#ddi",
    ] {
        assert!(disabled(&h, sel), "{sel}");
    }
    for sel in ["#fs", "#l1", "#a", "#rb", "#inner", "#dd"] {
        assert!(!disabled(&h, sel), "{sel}");
    }
    assert!(h.node("#l1").data().supports_action(Action::Focus));
    // Chrome reads a link or a `tabindex` element in a disabled fieldset as
    // enabled and focuses it, and so does rinch's runtime since #3771
    // (`node_is_disabled_in_tree` reaches only the fieldset's form
    // controls), so they offer `Focus`.
    assert!(h.node("#a").data().supports_action(Action::Focus));
    assert!(h.node("#rb").data().supports_action(Action::Focus));
    assert!(!h.node("#i").data().supports_action(Action::Focus));
}

/// HTML `disabled` on an element that cannot be disabled does nothing
/// (#3874): measured in Chrome 159, whose tree marks none of these disabled
/// and focuses each. rinch's own `data-disabled` still disables a `<div>`.
#[test]
fn disabled_off_a_form_control_disables_nothing() {
    let h = Harness::new(
        r##"<div id="d" disabled tabindex="0">d</div>
           <span id="s" disabled tabindex="0">s</span>
           <a id="a" href="#" disabled>a</a>
           <x-el id="x" disabled tabindex="0">x</x-el>
           <div id="dd" data-disabled tabindex="0">dd</div>"##,
    );
    for sel in ["#d", "#s", "#a", "#x"] {
        assert!(!disabled(&h, sel), "{sel}");
        assert!(h.node(sel).data().supports_action(Action::Focus), "{sel}");
    }
    assert!(disabled(&h, "#dd"));
    assert!(!h.node("#dd").data().supports_action(Action::Focus));
}

#[test]
fn aria_disabled_disables_the_focusable_elements_inside_it() {
    let h = Harness::new(
        r##"<div id="g" role="group" aria-disabled="true">
             <input id="gi"><a id="ga" href="#">a</a><div id="gt" tabindex="-1">t</div>
             <div id="gd">d</div><h3 id="gh">h</h3>
             <div role="group" aria-disabled="false"><input id="gf"></div>
             <div aria-disabled="foo"><input id="gfoo"></div>
             <input id="own" aria-disabled="false">
             <div><div><button id="deep">x</button></div></div>
           </div>
           <div id="up" aria-disabled=" TRUE "><input id="upi"></div>
           <button id="bf" disabled aria-disabled="false">x</button>"##,
    );
    for sel in [
        "#g", "#gi", "#ga", "#gt", "#gfoo", "#deep", "#up", "#upi", "#bf",
    ] {
        assert!(disabled(&h, sel), "{sel}");
    }
    for sel in ["#gd", "#gh", "#gf", "#own"] {
        assert!(!disabled(&h, sel), "{sel}");
    }
    assert!(!h.node("#gi").data().supports_action(Action::Focus));
}

#[test]
fn a_disabled_select_or_optgroup_disables_its_options_not_the_group() {
    let h = Harness::new(
        r#"<select id="s" disabled><option id="so">1</option></select>
           <select size="3"><optgroup id="og" disabled><option id="ogo">1</option></optgroup>
             <option id="ok">2</option><option id="own" disabled>3</option></select>"#,
    );
    for sel in ["#s", "#so", "#ogo", "#own"] {
        assert!(disabled(&h, sel), "{sel}");
    }
    for sel in ["#og", "#ok"] {
        assert!(!disabled(&h, sel), "{sel}");
    }
}

/// Each flip re-derives what is inside, and the harness checks every sync
/// against a full rebuild.
#[test]
fn an_ancestors_disabling_coming_or_going_re_derives_what_is_inside() {
    let mut h = Harness::new(
        r#"<fieldset id="f"><input id="i"></fieldset>
           <div id="g" role="group"><div><input id="gi"></div></div>
           <select id="s"><option id="o">1</option></select>
           <select size="2"><optgroup id="og"><option id="ogo">1</option></optgroup></select>"#,
    );
    for sel in ["#i", "#gi", "#o", "#ogo"] {
        assert!(!disabled(&h, sel), "{sel}");
    }
    h.set_attr("#f", "disabled", "");
    h.set_attr("#g", "aria-disabled", "true");
    h.set_attr("#s", "disabled", "");
    h.set_attr("#og", "disabled", "");
    h.sync();
    for sel in ["#i", "#gi", "#o", "#ogo"] {
        assert!(disabled(&h, sel), "{sel}");
    }
    h.set_attr("#g", "aria-disabled", "false");
    h.sync();
    assert!(!disabled(&h, "#gi"));
    for (sel, attr) in [("#f", "disabled"), ("#s", "disabled"), ("#og", "disabled")] {
        let n = h.dom(sel);
        h.doc.remove_attribute(n, attr);
    }
    h.sync();
    for sel in ["#i", "#o", "#ogo"] {
        assert!(!disabled(&h, sel), "{sel}");
    }
}

/// An assistive technology's `Click` is carried out by the rules the tree
/// offered it by: through a disabled fieldset and an `aria-disabled`
/// wrapper, not through a disabled control, and not on a disabled node
/// (`click_is_live`, which the shell checks before it clicks).
#[test]
fn a_click_is_live_where_the_tree_offers_it() {
    let h = Harness::new(
        r#"<div data-rid="7">
             <fieldset disabled><span id="fs">Body</span><button id="fb"><span id="fbs">x</span></button></fieldset>
             <div aria-disabled="true"><span id="as">Aria</span></div>
             <button id="b" aria-disabled="true">x</button>
             <button disabled><a id="l" href="/x">x</a><b data-rid="7" id="h"><i id="hi">x</i></b></button>
           </div>"#,
    );
    let tree = &h.doc.tree;
    for (sel, live) in [
        ("#fs", true),
        ("#as", true),
        ("#fb", false),
        ("#fbs", false),
        ("#b", false),
        ("#l", false),
        ("#h", true),
        ("#hi", true),
    ] {
        assert_eq!(
            rinch_a11y::click_is_live(tree, h.by_selector(sel)),
            live,
            "{sel}"
        );
        assert_eq!(
            h.node(sel).data().supports_action(Action::Click),
            live,
            "{sel}"
        );
    }
}
