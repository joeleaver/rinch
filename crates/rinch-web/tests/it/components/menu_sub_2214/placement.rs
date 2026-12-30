//! Where a submenu's flyout goes: past a clipping panel, at the viewport's
//! edges, and when its content or the page changes size.

use super::*;

/// A clipping (capped, scrolling) panel does not clip the flyout.
#[page_test]
fn a_clipping_panel_does_not_clip_the_flyout() {
    dropdown(
        "position: fixed; left: 100px; top: 40px; line-height: 0;".into(),
        Some("max-height: 100px; overflow-y: auto;"),
    );
    click(&row("s-new"));
    let p = center(&el("i-folder"));
    assert!(
        p.0 > rect(&el("panel")).2,
        "premise: outside the panel's clip"
    );
    let hit = doc().element_from_point(p.0 as f32, p.1 as f32).unwrap();
    assert!(
        el("i-folder").contains(Some(&hit)),
        "hit {:?}",
        hit.outer_html()
    );
}

/// At the viewport's right and bottom edges: flipped left, shifted up.
#[page_test]
fn at_the_edge_it_flips_left_and_shifts_up() {
    let (vw, vh) = viewport();
    // Root panel fits below its trigger; Deep's five rows would not.
    let left = vw - 240.0;
    let top = vh - 180.0;
    dropdown(
        format!("position: fixed; left: {left}px; top: {top}px; line-height: 0;"),
        None,
    );
    click(&row("s-new"));
    click(&row("s-deep"));
    let panel = rect(&el("panel"));
    assert!(
        panel.3 <= vh,
        "premise: the root panel is below its trigger, inside"
    );
    let fly = rect(&flyout("s-new"));
    assert!(
        (fly.2 - (panel.0 + 3.0)).abs() < 0.6,
        "flipped left: {fly:?} {panel:?}"
    );
    let deep = rect(&flyout("s-deep"));
    assert!(
        deep.3 <= vh - 4.0 + 0.6,
        "shifted up inside: {deep:?} vh={vh}"
    );
}

/// A row that grows while the flyout is open: placed again, inside.
#[page_test]
async fn a_flyout_whose_content_grows_is_placed_again() {
    two_subs();
    click(&row("s-new"));
    let style = doc().create_element("style").unwrap();
    style.set_text_content(Some(
        ".fixture-2214 { --rinch-dropdown-menu-sub-width: auto; } #i-file { width: 600px; }",
    ));
    doc().body().unwrap().append_child(&style).unwrap();
    sleep_ms(100).await;
    let fly = rect(&flyout("s-new"));
    let file = rect(&el("i-file"));
    style.remove();
    let (vw, _) = viewport();
    assert!(fly.2 >= file.2 - 0.6, "holds its row: {fly:?} {file:?}");
    assert!(fly.2 <= vw + 0.6, "inside the viewport: {fly:?} vw={vw}");
}

/// A page scrollbar appearing is not a window resize: `clientWidth` shrinks
/// by the scrollbar, the window does not, and the submenus stay open (second
/// review of #2216).
#[page_test]
async fn a_page_scrollbar_appearing_does_not_close_the_submenu() {
    dropdown(
        "position: fixed; left: 100px; top: 40px; line-height: 0;".into(),
        None,
    );
    click(&row("s-new"));
    let de = doc().document_element().unwrap();
    let w0 = de.client_width();
    let tall = doc().create_element("div").unwrap();
    tall.set_attribute("style", "height: 5000px; width: 10px;")
        .unwrap();
    doc().body().unwrap().append_child(&tall).unwrap();
    sleep_ms(100).await;
    // A bounds change of a row re-runs the placement check.
    click(&row("s-deep"));
    sleep_ms(100).await;
    let w1 = de.client_width();
    let (new_open, deep_open) = (is_open("s-new"), is_open("s-deep"));
    tall.remove();
    assert!(w1 < w0, "premise: a scrollbar took width ({w0} -> {w1})");
    assert!(new_open && deep_open, "New {new_open}, Deep {deep_open}");
}
