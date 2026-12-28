//! #3928: "follow the newest line" in the browser, the twin of desktop's
//! `rinch/src/app/tests/scroll_range_3928_tests.rs`: a write in the batch that
//! adds rows ends at the new end, an infinite offset is the end, and neither
//! end is passed.

use crate::page_frame::page_test;
use rinch::prelude::*;
use rinch_core::element::ThemeProviderProps;

#[page_test]
fn a_write_in_the_batch_that_grows_the_log_ends_at_its_new_end() {
    let document = web_sys::window().unwrap().document().unwrap();
    let host = document.create_element("div").unwrap();
    document.body().unwrap().append_child(&host).unwrap();
    let out = std::rc::Rc::new(std::cell::RefCell::new(None));
    let slot = out.clone();
    let root = rinch_web::mount_into(&host, ThemeProviderProps::default(), move |scope| {
        let log = scope.create_element("div");
        log.set_attribute("style", "width: 200px; height: 100px; overflow: auto");
        let rows: Vec<NodeHandle> = (0..40)
            .map(|_| {
                let row = scope.create_element("div");
                row.set_attribute("style", "width: 500px; height: 20px");
                row
            })
            .collect();
        *slot.borrow_mut() = Some((log.clone(), rows));
        log
    });
    let (log, rows) = out.borrow_mut().take().unwrap();
    let end = || log.scroll_height() - log.client_height();
    let mut rows = rows.iter();
    let mut grow = |n: usize| rows.by_ref().take(n).for_each(|r| log.append_child(r));

    grow(20);
    log.set_scroll_top(log.scroll_height());
    assert!(end() >= 300.0, "positive control: {}", end());
    assert_eq!(log.scroll_top(), end());
    grow(10);
    log.scroll_to_bottom();
    assert_eq!(log.scroll_top(), end());
    grow(10);
    log.scroll_to(None, Some(f64::INFINITY), ScrollBehavior::Instant);
    assert_eq!(log.scroll_top(), end());
    log.set_scroll_left(f64::INFINITY);
    assert_eq!(log.scroll_left(), log.scroll_width() - log.client_width());
    log.set_scroll_top(-40.0);
    log.set_scroll_left(f64::NEG_INFINITY);
    assert_eq!((log.scroll_left(), log.scroll_top()), (0.0, 0.0));

    root.unmount();
    host.remove();
}
