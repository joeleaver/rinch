//! Page keys in an editor over a page that scrolls itself.

use super::*;

/// A host holding an editor (10 blocks in a fixed box, else 60) in a box —
/// `fixed`: `position: fixed`
/// (a modal's root) — over a page made 3000px taller, with — `lock`: a scroll
/// lock held by another element (rinch's `lock_scroll`).
fn mount_over_tall_page(fixed: bool, lock: bool) -> (web_sys::Element, RootHandle, EditorHandle) {
    remove_stale_hosts();
    let host = document().create_element("div").unwrap();
    host.set_attribute(HOST_MARKER, "").unwrap();
    host.set_attribute(
        "style",
        "font-family: monospace; font-size: 16px; line-height: 1.25;",
    )
    .unwrap();
    document().body().unwrap().append_child(&host).unwrap();
    let handle = create_editor();
    // Short in the fixed box, so a page runs past it; long on the page, so a
    // page lands inside it.
    let n = if fixed { 10 } else { 60 };
    let ten: String = (0..n)
        .map(|i| format!("<p>abcdefghij {i:02}</p>"))
        .collect();
    assert!(handle.load_html(&ten));
    let mounted = handle.clone();
    let root = rinch_web::mount_into(
        &host,
        ThemeProviderProps::default(),
        move |scope: &mut RenderScope| {
            let page = scope.create_element("div");
            let boxed = scope.create_element("div");
            if fixed {
                boxed.set_attribute(
                    "style",
                    "position: fixed; top: 20px; left: 20px; width: 400px; \
                     background: white",
                );
            }
            boxed.append_child(&mounted.mount(scope));
            page.append_child(&boxed);
            let tall = scope.create_element("div");
            tall.set_attribute("style", "height: 3000px");
            page.append_child(&tall);
            if lock {
                tall.set_scroll_locked(true);
            }
            page
        },
    );
    web_sys::window().unwrap().scroll_to_with_x_and_y(0.0, 0.0);
    (host, root, handle)
}

fn focus_editor_at(handle: &EditorHandle, block: usize) {
    let ed = document()
        .query_selector(&format!("[{HOST_MARKER}] [data-pm-editor]"))
        .unwrap()
        .unwrap();
    let r = ed.get_bounding_client_rect();
    let (x, y) = ((r.x() + 30.0) as f32, (r.y() + 8.0) as f32);
    mouse("mousedown", x, y);
    mouse("mouseup", x, y);
    handle.set_selection(Selection::cursor(pos_in_block(handle, block, 6)));
}

/// Review of #2028, F2 (web): an editor in a `position: fixed` box (a modal)
/// over a page that scrolls. The walk stops at the fixed box, so Page Down
/// leaves the page and takes the short editor's caret to its end — it used to
/// page the window and leave the caret where it was.
#[page_test]
fn page_down_in_a_fixed_box_leaves_the_page_behind_it() {
    let (host, root, handle) = mount_over_tall_page(true, false);
    let window = web_sys::window().unwrap();
    focus_editor_at(&handle, 2);
    assert_eq!(window.scroll_y().unwrap(), 0.0, "control: the page at 0");
    let doc_el = document().document_element().unwrap();
    assert!(
        doc_el.scroll_height() > doc_el.client_height() + 1000,
        "control: the page scrolls"
    );
    assert!(key("PageDown", false), "rinch took Page Down");
    assert_eq!(window.scroll_y().unwrap(), 0.0, "the page did not move");
    assert_eq!(
        handle.selection().head(),
        Selection::at_end(&handle.doc()).head(),
        "the caret went to the short editor's end"
    );
    root.unmount();
    host.remove();
}

/// F2 (web): the scroll lock alone, no fixed box: an editor on a page that a
/// `lock_scroll` on another element holds. Page Down leaves the page (the
/// drag auto-scroll's rule) and moves the caret a page.
#[page_test]
fn page_down_on_a_locked_page_leaves_the_page() {
    let (host, root, handle) = mount_over_tall_page(false, true);
    let window = web_sys::window().unwrap();
    assert_eq!(
        rinch_web::__scroll_lock_depth(),
        1,
        "control: the lock is held"
    );
    focus_editor_at(&handle, 0);
    let before = handle.selection().head();
    assert!(key("PageDown", false), "rinch took Page Down");
    assert_eq!(
        window.scroll_y().unwrap(),
        0.0,
        "the locked page did not move"
    );
    assert_ne!(handle.selection().head(), before, "the caret moved");
    root.unmount();
    host.remove();
    rinch_web::__reset_scroll_lock();
}

/// F2 (web): a scroller the lock leaves out is not paged either. Read-only,
/// so the page is the scroll alone: a moved caret would be revealed, and the
/// reveal is not the page key's (it ignores the lock, as an arrow key's does).
#[page_test]
async fn page_down_leaves_a_locked_out_scroller() {
    let f = Fixture::mount_with(true);
    f.start();
    f.handle.set_read_only(true);
    settle_reveal().await;
    let depth = rinch_web::__scroll_lock_depth();
    let took = key("PageDown", false);
    let top = f.scroller().scroll_top();
    // Released before asserting: a failure must not leave the page locked
    // for the tests after it.
    f.teardown();
    rinch_web::__reset_scroll_lock();
    assert_eq!(depth, 1, "control: the lock was held");
    assert!(took, "rinch took Page Down");
    assert_eq!(top, 0, "the locked-out scroller kept still");
}

/// The control for both: with neither, Page Down pages the window.
#[page_test]
async fn control_page_down_on_an_open_page_pages_the_window() {
    let (host, root, handle) = mount_over_tall_page(false, false);
    let window = web_sys::window().unwrap();
    focus_editor_at(&handle, 0);
    settle_reveal().await;
    assert!(key("PageDown", false));
    let y = window.scroll_y().unwrap();
    // The page's scrollport is the scrolling element's `clientHeight` (the
    // window less any horizontal scrollbar).
    let port = f64::from(document().document_element().unwrap().client_height());
    assert!(
        (y - (port * 0.875).round()).abs() <= 1.0,
        "a page of the window: {y} (scrollport {port})"
    );
    window.scroll_to_with_x_and_y(0.0, 0.0);
    root.unmount();
    host.remove();
}
