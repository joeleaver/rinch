//! `virtual_list` follows its container's height in the browser (issue #4009),
//! where the page's observers, not a layout pass, say that it changed.

use crate::page_frame::page_test;
use rinch_core::Signal;
use rinch_core::dom::RenderScope;
use rinch_core::element::ThemeProviderProps;
use std::cell::RefCell;
use std::rc::Rc;
use wasm_bindgen::JsCast;

fn document() -> web_sys::Document {
    web_sys::window().unwrap().document().unwrap()
}

/// The observers report after a layout and the refresh is the frame after.
async fn settle() {
    for _ in 0..4 {
        let frame = js_sys::Promise::new(&mut |resolve, _| {
            web_sys::window()
                .unwrap()
                .request_animation_frame(resolve.unchecked_ref())
                .unwrap();
        });
        wasm_bindgen_futures::JsFuture::from(frame).await.unwrap();
    }
}

/// Every row's height. Low, so that more than the first 20 rows, which are
/// built before any layout, fit the short window Chrome runs the tests in.
const ROW: usize = 15;

/// The rows in the DOM, in order.
fn rows(host: &web_sys::Element) -> Vec<usize> {
    let found = host.query_selector_all("[data-row-4009]").unwrap();
    (0..found.length())
        .map(|i| {
            let row: web_sys::Element = found.item(i).unwrap().dyn_into().unwrap();
            row.get_attribute("data-row-4009").unwrap().parse().unwrap()
        })
        .collect()
}

#[page_test]
async fn the_rows_follow_the_height_of_the_container() {
    let host: web_sys::HtmlElement = document().create_element("div").unwrap().unchecked_into();
    document().body().unwrap().append_child(&host).unwrap();

    let built = Rc::new(RefCell::new(Vec::new()));
    let log = built.clone();
    let items = Signal::new((0..100_000_usize).collect::<Vec<_>>());
    let root = rinch_web::mount_into(&host, ThemeProviderProps::default(), move |s| {
        let panel = s.create_element("div");
        panel.set_attribute("id", "panel-4009");
        panel.set_attribute("style", "height: 360px");
        let list = rinch_core::virtual_list(
            s,
            ROW as f64,
            items,
            |i: &usize| *i,
            0,
            move |i: usize, s: &mut RenderScope| {
                log.borrow_mut().push(i);
                let row = s.create_element("input");
                row.set_attribute(
                    "style",
                    "display: block; box-sizing: border-box; height: 15px",
                );
                row.set_attribute("data-row-4009", &i.to_string());
                row
            },
        );
        panel.append_child(&list);
        panel
    });
    let panel = document().get_element_by_id("panel-4009").unwrap();
    let size = |css: &str| panel.set_attribute("style", css).unwrap();
    settle().await;
    assert_eq!(rows(&host), (0..24).collect::<Vec<_>>(), "first layout");

    // Growing builds the new rows only, and leaves the focused one alone.
    let field: web_sys::HtmlElement = host
        .query_selector("[data-row-4009='3']")
        .unwrap()
        .unwrap()
        .unchecked_into();
    field.focus().unwrap();
    built.borrow_mut().clear();
    size("height: 390px");
    settle().await;
    assert_eq!(rows(&host), (0..26).collect::<Vec<_>>(), "grown");
    assert_eq!(*built.borrow(), [24, 25]);
    let active = document().active_element().unwrap();
    assert!(active.is_same_node(Some(&field)), "the row keeps its focus");

    // Less room inside the same box (#4021).
    let list = host.query_selector(".rinch-vlist").unwrap().unwrap();
    let list_style = list.get_attribute("style").unwrap();
    let border = "box-sizing: border-box; border-top: 90px solid";
    list.set_attribute("style", &format!("{list_style}; {border}"))
        .unwrap();
    settle().await;
    assert_eq!(rows(&host), (0..20).collect::<Vec<_>>(), "a border");
    list.set_attribute("style", &list_style).unwrap();

    // Hidden while scrolled, and shown again taller.
    size("height: 195px");
    settle().await;
    list.set_scroll_top(300);
    settle().await;
    assert_eq!(rows(&host), (20..33).collect::<Vec<_>>(), "scrolled");
    size("height: 195px; display: none");
    settle().await;
    assert_eq!(rows(&host), (20..33).collect::<Vec<_>>(), "hidden");
    size("height: 300px");
    settle().await;
    let top = list.scroll_top() as usize / ROW;
    assert_eq!(rows(&host), (top..top + 20).collect::<Vec<_>>(), "shown");

    // As tall as the whole list: the rows inside the window, no more.
    size("");
    settle().await;
    let window = document().document_element().unwrap().client_height() as usize;
    let shown = rows(&host).len();
    assert!(
        shown > 0 && shown <= window / ROW + 2,
        "{shown} rows in {window}px"
    );

    root.unmount();
    host.remove();
    settle().await;
    assert_eq!(rinch_web::__bounds_watch_count(), 0, "nothing is watched");
}

/// A list as tall as its items, in a scroller of the same shadow root: no
/// scroll and no DOM write in there reaches the document (#4021).
#[page_test]
async fn the_rows_follow_a_scroller_inside_a_shadow_root() {
    let outer = document().create_element("div").unwrap();
    document().body().unwrap().append_child(&outer).unwrap();
    let shadow = outer
        .attach_shadow(&web_sys::ShadowRootInit::new(web_sys::ShadowRootMode::Open))
        .unwrap();
    let scroller = document().create_element("div").unwrap();
    scroller
        .set_attribute("style", "height: 150px; overflow: auto")
        .unwrap();
    shadow.append_child(&scroller).unwrap();
    let above = document().create_element("div").unwrap();
    scroller.append_child(&above).unwrap();
    let host: web_sys::HtmlElement = document().create_element("div").unwrap().unchecked_into();
    scroller.append_child(&host).unwrap();

    let items = Signal::new((0..100_000_usize).collect::<Vec<_>>());
    let root = rinch_web::mount_into(&host, ThemeProviderProps::default(), move |s| {
        rinch_core::virtual_list(
            s,
            ROW as f64,
            items,
            |i: &usize| *i,
            0,
            |i: usize, s: &mut RenderScope| {
                let row = s.create_element("div");
                row.set_attribute("style", "height: 15px");
                row.set_attribute("data-row-4009", &i.to_string());
                row
            },
        )
    });
    settle().await;
    let first = |host| rows(host)[0];
    assert_eq!(first(&host), 0);

    scroller.set_scroll_top(100 * ROW as i32);
    settle().await;
    let scrolled = first(&host);
    assert!(scrolled > 80, "scrolled: from row {scrolled}");

    // Moved by a write to an element beside it, with no scroll.
    scroller
        .set_attribute(
            "style",
            "height: 150px; overflow: auto; overflow-anchor: none",
        )
        .unwrap();
    settle().await;
    above.set_attribute("style", "height: 300px").unwrap();
    settle().await;
    assert_eq!(first(&host), scrolled - 20, "300px of the list came in");

    root.unmount();
    outer.remove();
    settle().await;
    assert!(!rinch_web::__bounds_watch_installed(), "nothing listens");
}

/// A row wider than the list brings a horizontal scrollbar, which takes the
/// room the last row in view was in. The row stays, and so does the bar: the
/// list used to drop it, get its room back, and build it again, for ever
/// (#4021).
#[page_test]
async fn a_wide_last_row_and_its_scrollbar_come_to_rest() {
    let host: web_sys::HtmlElement = document().create_element("div").unwrap().unchecked_into();
    document().body().unwrap().append_child(&host).unwrap();
    // One pixel of row 30 is in view at 300, so a bar of any width covers it.
    host.set_attribute("style", "width: 200px; height: 151px")
        .unwrap();

    let built = Rc::new(RefCell::new(Vec::new()));
    let log = built.clone();
    let items = Signal::new((0..1000_usize).collect::<Vec<_>>());
    let root = rinch_web::mount_into(&host, ThemeProviderProps::default(), move |s| {
        let panel = s.create_element("div");
        panel.set_attribute("style", "height: 151px");
        let list = rinch_core::virtual_list(
            s,
            ROW as f64,
            items,
            |i: &usize| *i,
            0,
            move |i: usize, s: &mut RenderScope| {
                log.borrow_mut().push(i);
                let row = s.create_element("div");
                let width = if i == 30 { "600px" } else { "auto" };
                row.set_attribute("style", &format!("height: 15px; width: {width}"));
                row.set_attribute("data-row-4009", &i.to_string());
                row
            },
        );
        panel.append_child(&list);
        panel
    });
    settle().await;
    let list = host.query_selector(".rinch-vlist").unwrap().unwrap();
    list.set_scroll_top(300);
    settle().await;
    assert_eq!(rows(&host), (20..31).collect::<Vec<_>>());
    assert!(list.client_height() < 151, "the bar takes room");

    built.borrow_mut().clear();
    for _ in 0..5 {
        settle().await;
    }
    assert_eq!(*built.borrow(), [0_usize; 0], "at rest");
    assert_eq!(rows(&host), (20..31).collect::<Vec<_>>(), "all in view");

    root.unmount();
    host.remove();
    settle().await;
}
