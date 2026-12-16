//! Which ancestors take the landmark from a `header` or `footer`, and when
//! a `region` is one (#3715). Every expectation here was measured in Chrome
//! 159 (`Accessibility.getPartialAXTree`): Chrome's `sectionheader` and
//! `sectionfooter` are rinch's `GenericContainer`, its unnamed-region
//! `generic` too.

use accesskit::Role;
use rinch_core::dom::{DomContent, DomTree};

use crate::support::Harness;

/// Whether the header or footer `sel` is the page's landmark.
fn is_page_landmark(h: &Harness, sel: &str) -> bool {
    matches!(h.node(sel).role(), Role::Banner | Role::ContentInfo)
}

#[test]
fn a_region_takes_no_landmark_named_or_not() {
    let h = Harness::new(
        r#"<div role="region"><header id="bare"></header></div>
           <div role="region" aria-label="Named"><header id="named"></header></div>
           <div role="region" title="t"><header id="titled"></header></div>
           <span id="t">T</span>
           <div role="region" aria-labelledby="t"><footer id="labelled"></footer></div>
           <section role="region" aria-label="a"><header id="named-section"></header></section>
           <div role="region" aria-label="z"><div role="region"><header id="nested"></header></div></div>"#,
    );
    for sel in [
        "#bare",
        "#named",
        "#titled",
        "#labelled",
        "#named-section",
        "#nested",
    ] {
        assert!(is_page_landmark(&h, sel), "{sel}");
    }
}

#[test]
fn a_section_takes_it_only_with_no_role_of_its_own() {
    let h = Harness::new(
        r#"<section><header id="bare"></header></section>
           <section aria-label="S"><header id="named"></header></section>
           <section role="region"><header id="unnamed-region"></header></section>
           <section role="foo"><header id="unknown"></header></section>
           <section role="none"><header id="none"></header></section>
           <section role="generic"><footer id="generic"></footer></section>
           <section role="button"><header id="button"></header></section>
           <article role="presentation"><header id="article"></header></article>
           <nav role="button"><header id="nav"></header></nav>
           <main role="none"><header id="main"></header></main>"#,
    );
    for sel in ["#bare", "#named", "#unnamed-region", "#unknown"] {
        assert!(!is_page_landmark(&h, sel), "{sel}");
    }
    for sel in ["#none", "#generic", "#button", "#article", "#nav", "#main"] {
        assert!(is_page_landmark(&h, sel), "{sel}");
    }
}

#[test]
fn an_unnamed_region_gives_way_to_the_next_role_token() {
    let h = Harness::new(
        r#"<div role="region article"><header id="unnamed"></header></div>
           <div role="region article" aria-label="n"><header id="named"></header></div>
           <div role="foo article"><header id="unknown-first"></header></div>
           <div role="none article"><header id="none-first"></header></div>
           <div id="b" role="region button">x</div>"#,
    );
    assert!(!is_page_landmark(&h, "#unnamed"));
    assert!(is_page_landmark(&h, "#named"));
    assert!(!is_page_landmark(&h, "#unknown-first"));
    assert!(is_page_landmark(&h, "#none-first"));
    assert_eq!(h.node("#b").role(), Role::Button);
}

#[test]
fn a_region_is_one_only_with_a_name() {
    let h = Harness::new(
        r#"<span id="empty"></span><span id="full">F</span><span id="hid" hidden>H</span>
           <div id="bare" role="region">x</div>
           <div id="blank" role="region" aria-label="  ">x</div>
           <div id="missing" role="region" aria-labelledby="nothing">x</div>
           <div id="to-empty" role="region" aria-labelledby="empty">x</div>
           <div id="to-hidden" role="region" aria-labelledby="hid">x</div>
           <div id="one-of" role="region" aria-labelledby="nothing full">x</div>
           <section id="s-bare">x</section>
           <section id="s-blank" aria-label=" ">x</section>
           <section id="s-missing" aria-labelledby="nothing">x</section>
           <section id="s-title" title="">x</section>
           <section id="s-label" aria-label="L">x</section>"#,
    );
    for sel in [
        "#bare",
        "#blank",
        "#missing",
        "#s-bare",
        "#s-blank",
        "#s-missing",
    ] {
        assert_eq!(h.node(sel).role(), Role::GenericContainer, "{sel}");
    }
    for sel in ["#to-empty", "#to-hidden", "#one-of", "#s-title", "#s-label"] {
        assert_eq!(h.node(sel).role(), Role::Region, "{sel}");
    }
}

#[test]
fn a_role_written_on_a_section_re_derives_its_header() {
    let mut h = Harness::new(r#"<section id="s"><div><header id="h">Top</header></div></section>"#);
    assert!(!is_page_landmark(&h, "#h"));
    h.set_attr("#s", "role", "none");
    h.sync();
    assert!(is_page_landmark(&h, "#h"));
    h.set_attr("#s", "role", "article");
    h.sync();
    assert!(!is_page_landmark(&h, "#h"));
}

#[test]
fn a_regions_label_arriving_later_makes_it_one_and_frees_its_header() {
    let mut h = Harness::new(
        r#"<div id="host"></div>
           <div id="r" role="region" aria-labelledby="lbl">x</div>
           <section id="s" role="region" aria-labelledby="lbl"><header id="h"></header></section>"#,
    );
    assert_eq!(h.node("#r").role(), Role::GenericContainer);
    assert!(
        !is_page_landmark(&h, "#h"),
        "an unnamed region is the section"
    );
    let host = h.dom("#host");
    let span = h.doc.create_element("span");
    h.doc.set_attribute(span, "id", "lbl");
    h.doc.append_child(host, span);
    h.sync();
    assert_eq!(h.node("#r").role(), Role::Region);
    assert_eq!(h.node("#s").role(), Role::Region);
    assert!(is_page_landmark(&h, "#h"), "a named region takes nothing");
    h.doc.remove_child(host, span);
    h.sync();
    assert_eq!(h.node("#r").role(), Role::GenericContainer);
    assert!(!is_page_landmark(&h, "#h"));
}
