//! ARIA's presentational-role conflict (#3763): `role="none"` or
//! `"presentation"` is ignored on a focusable element and on one with a
//! global ARIA attribute. Every expectation was measured in Chrome 159 (CDP
//! `Accessibility.getPartialAXTree`); Chrome's ignored `none` node and its
//! `generic` are rinch's `GenericContainer`, its `sectionheader` too.

use accesskit::Role;
use rinch_core::dom::DomContent;

use crate::support::Harness;

fn role(h: &Harness, sel: &str) -> Role {
    h.node(sel).role()
}

#[test]
fn a_focusable_element_keeps_its_own_role() {
    let h = Harness::new(
        r##"<h1 id="h" role="none">A</h1>
           <button id="b" role="none">B</button>
           <button id="bd" role="none" disabled>B</button>
           <input id="i" role="none"><input id="id" role="none" disabled>
           <a id="l" href="#" role="presentation">L</a>
           <a id="nl" role="presentation">L</a>
           <h2 id="ht" role="none" tabindex="-1">T</h2>
           <h2 id="hx" role="none" tabindex="x">T</h2>
           <fieldset disabled><legend><button id="lb" role="none">x</button></legend>
             <button id="fb" role="none">x</button><a id="fa" href="#" role="none">a</a></fieldset>"##,
    );
    for (sel, want) in [
        ("#h", Role::GenericContainer),
        ("#b", Role::Button),
        ("#bd", Role::GenericContainer),
        ("#i", Role::TextInput),
        ("#id", Role::GenericContainer),
        ("#l", Role::Link),
        ("#nl", Role::GenericContainer),
        ("#ht", Role::Heading),
        ("#hx", Role::GenericContainer),
        ("#lb", Role::Button),
        ("#fb", Role::GenericContainer),
        ("#fa", Role::Link),
    ] {
        assert_eq!(role(&h, sel), want, "{sel}");
    }
}

/// When the rule applies the element takes its own role, not the next
/// token; a first `none` with no conflict wins over later tokens.
#[test]
fn the_conflict_falls_back_to_the_elements_own_role_not_the_next_token() {
    let h = Harness::new(
        r#"<h2 id="a" role="none button" aria-label="q">E</h2>
           <div id="b" role="none button" tabindex="0">E</div>
           <div id="c" role="none button">E</div>
           <h2 id="d" role="bogus none" aria-label="x">E</h2>
           <div id="e" role="button none" tabindex="0">E</div>"#,
    );
    assert_eq!(role(&h, "#a"), Role::Heading);
    assert_eq!(role(&h, "#b"), Role::GenericContainer);
    assert_eq!(role(&h, "#c"), Role::GenericContainer);
    assert_eq!(role(&h, "#d"), Role::Heading);
    assert_eq!(role(&h, "#e"), Role::Button);
}

#[test]
fn only_chromes_global_attributes_conflict_whatever_their_value() {
    let conflicting = [
        "aria-atomic=\"false\"",
        "aria-braillelabel=\"r\"",
        "aria-brailleroledescription=\"r\"",
        "aria-busy=\"false\"",
        "aria-controls=\"nope\"",
        "aria-current=\"false\"",
        "aria-describedby=\"\"",
        "aria-description=\"\"",
        "aria-details=\"nope\"",
        "aria-flowto=\"nope\"",
        "aria-keyshortcuts=\"\"",
        "aria-label=\"\"",
        "aria-labelledby=\"nope\"",
        "aria-live=\"off\"",
        "aria-owns=\"nope\"",
        "aria-relevant=\"all\"",
        "aria-roledescription=\"\"",
    ];
    let not = [
        "aria-hidden=\"false\"",
        "aria-disabled=\"true\"",
        "aria-dropeffect=\"copy\"",
        "aria-errormessage=\"z\"",
        "aria-grabbed=\"true\"",
        "aria-haspopup=\"true\"",
        "aria-invalid=\"true\"",
        "aria-checked=\"true\"",
        "aria-expanded=\"true\"",
        "aria-pressed=\"true\"",
        "title=\"t\"",
    ];
    let mut html = String::new();
    for (i, a) in conflicting.iter().chain(&not).enumerate() {
        html.push_str(&format!("<h3 id=\"h{i}\" role=\"none\" {a}>G</h3>"));
    }
    let h = Harness::new(&html);
    for (i, a) in conflicting.iter().enumerate() {
        assert_eq!(role(&h, &format!("#h{i}")), Role::Heading, "{a}");
    }
    for (i, a) in not.iter().enumerate() {
        let i = i + conflicting.len();
        assert_eq!(role(&h, &format!("#h{i}")), Role::GenericContainer, "{a}");
    }
}

/// A named `<section role="none">` is a region again, and so scopes the
/// header inside it; an unnamed one stays presentational and does not.
#[test]
fn a_named_section_with_role_none_is_a_region_and_scopes_its_header() {
    let h = Harness::new(
        r#"<section id="s" role="none" aria-label="x"><header id="h">H</header></section>
           <section id="u" role="none"><header id="b">H</header></section>"#,
    );
    assert_eq!(role(&h, "#s"), Role::Region);
    assert_eq!(role(&h, "#h"), Role::GenericContainer);
    assert_eq!(role(&h, "#u"), Role::GenericContainer);
    assert_eq!(role(&h, "#b"), Role::Banner);
}

#[test]
fn the_conflict_coming_or_going_re_derives_the_role() {
    let mut h = Harness::new(
        r#"<h3 id="h" role="none">G</h3>
           <fieldset id="f"><button id="b" role="none">B</button></fieldset>
           <section id="s" role="none"><header id="hd">H</header></section>"#,
    );
    assert_eq!(role(&h, "#h"), Role::GenericContainer);
    assert_eq!(role(&h, "#b"), Role::Button);
    h.set_attr("#h", "aria-describedby", "x");
    h.set_attr("#f", "disabled", "");
    h.set_attr("#s", "aria-label", "Named");
    h.sync();
    assert_eq!(role(&h, "#h"), Role::Heading);
    assert_eq!(role(&h, "#b"), Role::GenericContainer);
    assert_eq!(role(&h, "#s"), Role::Region);
    assert_eq!(role(&h, "#hd"), Role::GenericContainer);
    let (hn, f) = (h.dom("#h"), h.dom("#f"));
    h.doc.remove_attribute(hn, "aria-describedby");
    h.doc.remove_attribute(f, "disabled");
    h.sync();
    assert_eq!(role(&h, "#h"), Role::GenericContainer);
    assert_eq!(role(&h, "#b"), Role::Button);
}
