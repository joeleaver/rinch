//! Roles, names and states, read through the AccessKit consumer (design 2).

use accesskit::{HasPopup, Role, Toggled};

use crate::support::Harness;

#[test]
fn the_root_is_the_window_named_by_its_title() {
    let h = Harness::new("<p>hi</p>");
    let root = h.consumer.state().root();
    assert_eq!(root.role(), Role::Window);
    assert_eq!(root.label().as_deref(), Some("Test window"));
}

#[test]
fn buttons_and_links_are_named_by_their_contents() {
    let h = Harness::new(
        r#"<button id="b"> Save <span>all</span>  files </button>
           <a id="a" href="x">Open<b>s</b></a>
           <a id="plain">not a link</a>"#,
    );
    let b = h.node("#b");
    assert_eq!(b.role(), Role::Button);
    assert_eq!(b.label().as_deref(), Some("Save all files"));
    let a = h.node("#a");
    assert_eq!(a.role(), Role::Link);
    assert_eq!(a.label().as_deref(), Some("Opens"));
    assert_eq!(h.node("#plain").role(), Role::GenericContainer);
}

#[test]
fn aria_label_and_labelledby_name_an_element_in_accname_order() {
    let h = Harness::new(
        r#"<span id="l1">First</span><span id="l2">Second</span>
           <button id="both" aria-label="ignored" aria-labelledby="l1 l2">x</button>
           <button id="al" aria-label=" Close ">x</button>
           <button id="missing" aria-labelledby="nope">Fallback</button>"#,
    );
    assert_eq!(h.node("#both").label().as_deref(), Some("First Second"));
    assert_eq!(h.node("#al").label().as_deref(), Some("Close"));
    assert_eq!(h.node("#missing").label().as_deref(), Some("Fallback"));
}

#[test]
fn form_controls_are_named_by_their_labels() {
    let h = Harness::new(
        r#"<label for="name">Your name</label><input id="name" value="Ada">
           <label><input id="cb" type="checkbox" checked> Remember me</label>
           <label for="ta">Notes</label><textarea id="ta">hello</textarea>
           <input id="ph" placeholder="Search…">"#,
    );
    let name = h.node("#name");
    assert_eq!(name.role(), Role::TextInput);
    assert_eq!(name.label().as_deref(), Some("Your name"));
    assert_eq!(name.value().as_deref(), Some("Ada"));
    let cb = h.node("#cb");
    assert_eq!(cb.role(), Role::CheckBox);
    assert_eq!(cb.label().as_deref(), Some("Remember me"));
    assert_eq!(cb.toggled(), Some(Toggled::True));
    let ta = h.node("#ta");
    assert_eq!(ta.role(), Role::MultilineTextInput);
    assert_eq!(ta.label().as_deref(), Some("Notes"));
    assert_eq!(ta.value().as_deref(), Some("hello"));
    let ph = h.node("#ph");
    assert_eq!(ph.label().as_deref(), Some("Search…"));
    assert_eq!(ph.placeholder(), Some("Search…"));
}

#[test]
fn a_password_field_exposes_its_length_not_its_text() {
    let h = Harness::new(r#"<input id="p" type="password" value="hunter2">"#);
    let p = h.node("#p");
    assert_eq!(p.role(), Role::PasswordInput);
    assert_eq!(p.value().as_deref(), Some("•••••••"));
}

#[test]
fn images_headings_and_structure() {
    let h = Harness::new(
        r#"<img id="i" alt="A cat"><img id="deco" alt="">
           <h2 id="h">Title</h2><div id="lvl" role="heading" aria-level="4">Sub</div>
           <ul id="ul"><li id="li">one</li></ul>
           <nav id="nav"></nav><main id="main"></main><dialog id="d" open></dialog>"#,
    );
    assert_eq!(h.node("#i").role(), Role::Image);
    assert_eq!(h.node("#i").label().as_deref(), Some("A cat"));
    assert_eq!(h.node("#deco").role(), Role::GenericContainer);
    let heading = h.node("#h");
    assert_eq!((heading.role(), heading.level()), (Role::Heading, Some(2)));
    assert_eq!(heading.label().as_deref(), Some("Title"));
    assert_eq!(h.node("#lvl").level(), Some(4));
    assert_eq!(h.node("#ul").role(), Role::List);
    assert_eq!(h.node("#li").role(), Role::ListItem);
    assert_eq!(h.node("#nav").role(), Role::Navigation);
    assert_eq!(h.node("#main").role(), Role::Main);
    assert_eq!(h.node("#d").role(), Role::Dialog);
}

#[test]
fn landmarks_only_at_the_pages_level_and_row_headers() {
    let h = Harness::new(
        r#"<header id="page-h"></header><footer id="page-f"></footer>
           <article><header id="card-h"></header><footer id="card-f"></footer></article>
           <form id="anon"></form><form id="named" aria-label="Search"></form>
           <table><tr><th id="col">A</th><th id="row" scope="row">B</th></tr></table>"#,
    );
    assert_eq!(h.node("#page-h").role(), Role::Banner);
    assert_eq!(h.node("#page-f").role(), Role::ContentInfo);
    assert_eq!(h.node("#card-h").role(), Role::GenericContainer);
    assert_eq!(h.node("#card-f").role(), Role::GenericContainer);
    assert_eq!(h.node("#anon").role(), Role::GenericContainer);
    assert_eq!(h.node("#named").role(), Role::Form);
    assert_eq!(h.node("#col").role(), Role::ColumnHeader);
    assert_eq!(h.node("#row").role(), Role::RowHeader);
}

#[test]
fn a_textarea_is_its_value_and_does_not_expose_its_text_twice() {
    let h = Harness::new(r#"<textarea id="t">Hello there</textarea>"#);
    let t = h.node("#t");
    assert_eq!(t.role(), Role::MultilineTextInput);
    assert_eq!(t.value().as_deref(), Some("Hello there"));
    assert_eq!(t.children().count(), 0);
}

#[test]
fn an_explicit_role_wins_by_its_first_known_token() {
    let h = Harness::new(
        r#"<div id="t" role="bogus tab" aria-selected="true">One</div>
           <div id="none" role="presentation">x</div>
           <input id="sw" type="checkbox" role="switch">"#,
    );
    let t = h.node("#t");
    assert_eq!(t.role(), Role::Tab);
    assert!(t.is_selected() == Some(true));
    assert_eq!(t.label().as_deref(), Some("One"));
    assert_eq!(h.node("#none").role(), Role::GenericContainer);
    let sw = h.node("#sw");
    assert_eq!(sw.role(), Role::Switch);
    assert_eq!(sw.toggled(), Some(Toggled::False));
}

#[test]
fn states_disabled_expanded_required_invalid_popup() {
    let h = Harness::new(
        r#"<button id="d" disabled>a</button>
           <button id="dd" data-disabled>b</button>
           <button id="ex" aria-expanded="true" aria-haspopup="listbox">c</button>
           <input id="r" required aria-invalid="true" readonly>"#,
    );
    assert!(h.node("#d").is_disabled());
    assert!(h.node("#dd").is_disabled());
    let ex = h.node("#ex");
    assert_eq!(ex.data().is_expanded(), Some(true));
    assert_eq!(ex.has_popup(), Some(HasPopup::Listbox));
    let r = h.node("#r");
    assert!(r.is_required());
    assert!(r.is_read_only());
    assert!(r.data().invalid().is_some());
}

#[test]
fn a_select_shows_its_choice_and_its_options_their_selectedness() {
    let h = Harness::new(
        r#"<select id="s"><option id="o1">Red</option><option id="o2" selected>Green</option></select>"#,
    );
    let s = h.node("#s");
    assert_eq!(s.role(), Role::ComboBox);
    assert_eq!(s.value().as_deref(), Some("Green"));
    assert_eq!(h.node("#o1").is_selected(), Some(false));
    assert_eq!(h.node("#o2").is_selected(), Some(true));
    assert_eq!(h.node("#o2").label().as_deref(), Some("Green"));
}

#[test]
fn a_range_input_and_aria_values_are_numeric() {
    let h = Harness::new(
        r#"<input id="r" type="range" min="0" max="10" step="2" value="4">
           <div id="aria" role="slider" aria-valuenow="30" aria-valuemin="0" aria-valuemax="50" aria-valuetext="30 percent"></div>"#,
    );
    let r = h.node("#r");
    assert_eq!(r.role(), Role::Slider);
    assert_eq!(r.numeric_value(), Some(4.0));
    assert_eq!(r.min_numeric_value(), Some(0.0));
    assert_eq!(r.max_numeric_value(), Some(10.0));
    assert_eq!(r.numeric_value_step(), Some(2.0));
    let a = h.node("#aria");
    assert_eq!(a.numeric_value(), Some(30.0));
    assert_eq!(a.value().as_deref(), Some("30 percent"));
}

/// A range or number input exposes the numbers the input itself holds
/// (#3714): a range's value sanitized onto its range and step, as Chrome's
/// slider reads it, so a screen reader and a step agree on where it is.
#[test]
fn native_numeric_inputs_expose_their_sanitized_numbers() {
    let h = Harness::new(
        r#"<input id="over" type="range" value="150">
           <input id="off" type="range" min="0" max="10" step="3">
           <input id="flip" type="range" min="10" max="5">
           <input id="any" type="range" step="any" value="12.5">
           <input id="n" type="number" min="1" value="7">
           <input id="nan" type="number" value="+3">"#,
    );
    let over = h.node("#over");
    assert_eq!(over.numeric_value(), Some(100.0), "clamped to the maximum");
    assert_eq!(over.numeric_value_step(), Some(1.0));
    assert_eq!(
        h.node("#off").numeric_value(),
        Some(6.0),
        "halfway, onto the step"
    );
    let flip = h.node("#flip");
    assert_eq!(
        flip.max_numeric_value(),
        Some(10.0),
        "max below min reads as min"
    );
    assert_eq!(flip.numeric_value(), Some(10.0));
    let any = h.node("#any");
    assert_eq!(any.numeric_value(), Some(12.5));
    assert_eq!(any.numeric_value_step(), None);
    let n = h.node("#n");
    assert_eq!(n.role(), Role::SpinButton);
    assert_eq!(n.numeric_value(), Some(7.0));
    assert_eq!(n.min_numeric_value(), Some(1.0));
    assert_eq!(n.max_numeric_value(), None);
    assert_eq!(n.numeric_value_step(), Some(1.0));
    assert_eq!(
        h.node("#nan").numeric_value(),
        None,
        "+3 is no valid number"
    );
}

#[test]
fn hidden_content_is_left_out_and_out_of_names() {
    let h = Harness::new(
        r#"<button id="b">Shown<span style="display:none">Gone</span><span aria-hidden="true">Icon</span></button>
           <div id="h" hidden><button>Hidden</button></div>
           <div id="v" style="visibility:hidden">x</div>"#,
    );
    assert_eq!(h.node("#b").label().as_deref(), Some("Shown"));
    assert!(h.node("#h").is_hidden());
    // `visibility` leaves the element and its own text out, not its
    // subtree (the visibility tests).
    assert!(h.node("#v").children().all(|t| t.is_hidden()));
    assert!(
        h.with_role(Role::Button)
            .iter()
            .all(|b| b.label().as_deref() != Some("Hidden"))
    );
}

#[test]
fn text_is_static_text_and_metadata_is_not_emitted() {
    let h = Harness::new(r#"<p id="p">Hello   world</p><script>var x;</script><!-- c -->"#);
    let labels = h.with_role(Role::Label);
    assert!(
        labels
            .iter()
            .any(|l| l.value().as_deref() == Some("Hello world"))
    );
    let body = h.consumer.state().root().children().next().unwrap();
    let html_children = body.children().count();
    assert!(html_children >= 1);
    assert!(
        h.with_role(Role::Label)
            .iter()
            .all(|l| l.value().as_deref() != Some("var x;"))
    );
}

#[test]
fn elements_have_bounds_in_logical_pixels() {
    let h = Harness::new(
        r#"<div id="b" role="button" style="position:absolute; left:10px; top:20px; width:100px; height:30px">x</div>"#,
    );
    let b = h.node("#b").data().bounds().expect("bounds");
    assert_eq!((b.x0, b.y0, b.x1, b.y1), (10.0, 20.0, 110.0, 50.0));
}

#[test]
fn a_select_only_combobox_shows_its_choice_as_its_value() {
    let h = Harness::new(
        r#"<span id="l">Fruit</span>
           <div id="c" role="combobox" aria-labelledby="l" aria-expanded="false"><span>Pear</span></div>"#,
    );
    let c = h.node("#c");
    assert_eq!(c.role(), Role::ComboBox);
    assert_eq!(c.label().as_deref(), Some("Fruit"));
    assert_eq!(c.value().as_deref(), Some("Pear"));
}

#[test]
fn row_group_headers_and_a_form_named_by_its_title() {
    let h = Harness::new(
        r#"<table><tbody><tr><th id="rg" scope="rowgroup">G</th><td>x</td></tr></tbody></table>
           <form id="f" title="Sign in"></form>"#,
    );
    assert_eq!(h.node("#rg").role(), Role::RowHeader);
    let f = h.node("#f");
    assert_eq!(f.role(), Role::Form);
    assert_eq!(f.label().as_deref(), Some("Sign in"));
}

#[test]
fn a_header_inside_a_landmark_role_is_not_the_pages_banner() {
    // HTML-AAM scopes a header or footer to the page only outside sectioning
    // content and outside elements with these roles.
    let h = Harness::new(
        r#"<div role="main"><header id="m"></header></div>
           <div role="navigation"><footer id="n"></footer></div>
           <div role="region" aria-label="R"><header id="r"></header></div>
           <div role="complementary"><header id="c"></header></div>
           <div role="article"><footer id="a"></footer></div>
           <div role="button"><header id="other"></header></div>"#,
    );
    for sel in ["#m", "#n", "#r", "#c", "#a"] {
        assert_eq!(h.node(sel).role(), Role::GenericContainer, "{sel}");
    }
    assert_eq!(h.node("#other").role(), Role::Banner);
}

#[test]
fn a_role_written_on_an_ancestor_re_derives_its_header() {
    let mut h = Harness::new(r#"<div id="w"><div><header id="h">Top</header></div></div>"#);
    assert_eq!(h.node("#h").role(), Role::Banner);
    h.set_attr("#w", "role", "main");
    h.sync();
    assert_eq!(h.node("#h").role(), Role::GenericContainer);
    h.set_attr("#w", "role", "presentation");
    h.sync();
    assert_eq!(h.node("#h").role(), Role::Banner);
}
