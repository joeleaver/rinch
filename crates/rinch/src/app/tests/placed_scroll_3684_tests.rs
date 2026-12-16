//! #3684: a placed scroll (`scroll_to_fraction`) with the page as the placed
//! scroller, when the page or a sideways scroller around the target scrolls
//! smoothly, on desktop: the twin of
//! `rinch-web/tests/it/document/placed_scroll_3684.rs`, so both backends are
//! pinned to one answer.
//!
//! A `scroll-behavior: smooth` scroller is not moved by the call: it is left
//! where it was, and glides to where the placement puts it from the next
//! frame (`scroll_into_view.rs`, #2291). The fixtures are #3652's page
//! fixtures (`placed_scroll_3652_tests.rs`), so the end positions are theirs.
use super::*;

const VP: (f32, f32) = (800.0, 656.0);
const FRAME_MS: f64 = 10.0;

struct Placed {
    app: RinchApp,
    /// The ids' nodes, `body` for the page.
    nodes: Vec<u64>,
}

impl Placed {
    /// Mount `html` (with `body { margin: 0 }`, no scrollbars and `css`),
    /// place `#t` at `fraction`, and run the frame that applies it.
    fn new(html: &str, css: &str, fraction: f32, ids: &[&str]) -> Self {
        let html = html.to_string();
        let mut app = RinchApp::new(move |scope: &mut RenderScope| {
            let root = scope.create_element("div");
            root.set_inner_html(&html);
            root
        });
        app.mount_component(VP.0, VP.1);
        app.doc.as_ref().unwrap().borrow_mut().load_css(&format!(
            "body {{ margin: 0 }} * {{ scrollbar-width: none }} {css}"
        ));
        app.resolve_and_repaint(VP.0, VP.1);
        app.doc
            .as_ref()
            .unwrap()
            .borrow_mut()
            .set_animation_clock_ms(Some(1_000_000.0));
        let (t, nodes) = {
            use rinch_core::dom::DomTree;
            let d = app.doc.as_ref().unwrap().borrow();
            let id = |sel: &str| match sel {
                "body" => d.tree.body_id,
                _ => d.query_selector(&format!("#{sel}")).unwrap().0,
            };
            (id("t"), ids.iter().map(|s| id(s)).collect::<Vec<_>>())
        };
        {
            use rinch_core::dom::DomScroll;
            let mut d = app.doc.as_ref().unwrap().borrow_mut();
            d.request_scroll_to_fraction(rinch_core::dom::NodeId(t), fraction, 0.0);
            d.tree.invalidation.dirty_nodes.insert(t);
        }
        app.resolve_and_repaint(VP.0, VP.1);
        Placed { app, nodes }
    }

    /// Each id's `(scrollLeft, scrollTop)`.
    fn offsets(&self) -> Vec<(f64, f64)> {
        let d = self.app.doc.as_ref().unwrap().borrow();
        self.nodes
            .iter()
            .map(|&n| d.tree.nodes[n].scroll_offset)
            .collect()
    }

    /// Frames until nothing glides (at most 3 s), and the offsets then.
    fn settle(&mut self) -> Vec<(f64, f64)> {
        for _ in 0..300 {
            if !self.app.wheel_scroll_animating() {
                break;
            }
            self.app
                .doc
                .as_ref()
                .unwrap()
                .borrow_mut()
                .advance_animation_clock_ms(FRAME_MS);
            self.app
                .handle_event(PlatformEvent::AboutToWait, (VP.0 as u32, VP.1 as u32), 1.0);
            if self.app.has_pending_layout() {
                self.app.resolve_and_repaint(VP.0, VP.1);
            }
        }
        assert!(
            !self.app.wheel_scroll_animating(),
            "still gliding after 3 s"
        );
        self.offsets()
    }
}

/// The fixture of #3652's page test: the 300px-tall target in a 100px-tall
/// sideways `#x` 3,000px down the page, 500px along it.
const PAGE: &str = "<div style=\"height:3000px\"></div>\
     <div id=x style=\"width:200px;height:100px;overflow-x:auto;overflow-y:hidden\">\
     <div id=t style=\"width:50px;height:300px;margin-left:500px\"></div>\
     <div style=\"width:1000px;height:0\"></div></div>\
     <div style=\"height:3000px\"></div>";

/// Where the page stops for the placement (#3652's derivation, in
/// `placed_scroll_3652_tests.rs`): the target is measured clipped to `#x`,
/// 100px tall, so the page puts `#x`'s top, 3,000px down, 100px above the
/// bottom of the 656px-tall viewport ([`VP`]): 3,000 - (656 - 100) = 2,444.
const PAGE_END: f64 = 3000.0 - (VP.1 as f64 - 100.0);

/// Where `#x` stops: the target's right edge (500 + 50) at the right of its
/// 200px: 350.
const X_END: f64 = 500.0 + 50.0 - 200.0;

/// A smooth page (`html { scroll-behavior: smooth }`, the viewport's) does
/// not jump: it is still at the top when the call's frame ends, and glides to
/// [`PAGE_END`] (2,444), where #3652's instant page stops. `#x` is not
/// smooth, so it is brought in at once ([`X_END`], 350).
#[test]
fn a_smooth_page_glides_to_the_placement() {
    let mut p = Placed::new(
        PAGE,
        "html { scroll-behavior: smooth }",
        1.0,
        &["body", "x"],
    );
    let now = p.offsets();
    assert_eq!(now[0].1, 0.0, "the page did not jump");
    assert_eq!(now[1].0, X_END, "`#x` is not smooth: brought in at once");
    let end = p.settle();
    assert_eq!(end[0].1, PAGE_END, "the page glided to the placement");
    assert_eq!(end[1].0, X_END);
}

/// A smooth sideways `#x` around the target does not jump either: it is at 0
/// when the call's frame ends and glides to [`X_END`]. The page, measured
/// with the target clipped to `#x` where `#x` is headed, is placed at once at
/// [`PAGE_END`].
#[test]
fn a_smooth_inner_scroller_glides_on_the_page_path() {
    let mut p = Placed::new(PAGE, "#x { scroll-behavior: smooth }", 1.0, &["body", "x"]);
    let now = p.offsets();
    assert_eq!(now[1].0, 0.0, "`#x` did not jump");
    assert_eq!(
        now[0].1, PAGE_END,
        "the page placed the clipped target at once"
    );
    let end = p.settle();
    assert_eq!(end[1].0, X_END, "`#x` glided to bring the target in");
    assert_eq!(end[0].1, PAGE_END);
}
