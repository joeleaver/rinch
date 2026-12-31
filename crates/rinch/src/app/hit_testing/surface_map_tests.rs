//! The raw input map against the hit test it mirrors: for each page, at every
//! point of a grid, the surface the map finds is the one a press there
//! reaches (none on a scrollbar, whose press is the scroller's), and the
//! point is the same one in the surface's own space.

use super::*;
use crate::app::RinchApp;
use crate::raw_input::map::SurfaceMap;
use crate::raw_input::route::Place;
use rinch_core::dom::{NodeHandle, RenderScope};

const W: f32 = 400.0;
const H: f32 = 300.0;

/// `(tag, style, text, children)`; the tag `sN` is a surface's `div`.
struct El(&'static str, &'static str, Vec<El>);

fn build(scope: &mut RenderScope, el: &El) -> NodeHandle {
    if el.0 == "#" {
        return scope.create_text(el.1);
    }
    let surface = el.0.strip_prefix('s').filter(|n| n.parse::<u32>().is_ok());
    let node = scope.create_element(if surface.is_some() { "div" } else { el.0 });
    if let Some(id) = surface {
        node.set_attribute("data-render-surface", id);
    }
    node.set_attribute("style", el.1);
    for child in &el.2 {
        node.append_child(&build(scope, child));
    }
    node
}

/// What a press at the point reaches, by the walk presses use.
fn pressed(tree: &rinch_dom::NodeTree, raw: &[usize], x: f32, y: f32) -> Option<(usize, f32, f32)> {
    if find_scrollbar_hit(tree, x, y).is_some() {
        return None;
    }
    let hit = hit_test(tree, x, y)?;
    let (id, _, lx, ly) = RinchApp::find_render_surface_at_full(tree, hit, x, y)?;
    raw.contains(&id).then_some((id, lx, ly))
}

/// Compare the two over the page, and answer how many points were surface
/// 1's, 2's, 3's and nobody's.
#[track_caller]
fn compare(root: El) -> [usize; 4] {
    let raw = [1, 2, 3];
    let mut app = RinchApp::new(move |scope: &mut RenderScope| build(scope, &root));
    app.mount_component(W, H);
    app.resolve_and_repaint(W, H);
    let doc = app.doc.as_ref().unwrap().borrow();
    let map: SurfaceMap = surface_map(&doc.tree, &raw);
    let mut counts = [0; 4];
    let (mut x, mut y) = (0.37, 0.61);
    while y < H {
        while x < W {
            let want = pressed(&doc.tree, &raw, x, y);
            let got = map.surface_at((x, y));
            assert_eq!(got, want.map(|w| w.0), "at ({x}, {y})");
            if let Some((id, lx, ly)) = want {
                let (mx, my) = map.local(id, (x, y)).unwrap();
                assert!(
                    (mx - lx).abs() < 0.01 && (my - ly).abs() < 0.01,
                    "at ({x}, {y}): ({mx}, {my}) in the map, ({lx}, {ly}) pressed"
                );
            }
            counts[got.map_or(3, |id| id - 1)] += 1;
            x += 3.1;
        }
        x = 0.37;
        y += 2.7;
    }
    counts
}

const FILL: &str = "width: 400px; height: 300px";

/// A box at `left/top/width/height` with more style.
fn abs(tag: &'static str, style: &'static str, kids: Vec<El>) -> El {
    El(tag, style, kids)
}

#[test]
fn overlays_are_holes_and_what_passes_the_pointer_is_not() {
    let [one, _, _, none] = compare(El(
        "div",
        "position: relative; width: 400px; height: 300px",
        vec![
            abs("s1", FILL, vec![]),
            // A button over it, a see-through box over it, and one that lets
            // the pointer through.
            abs(
                "div",
                "position: absolute; left: 30px; top: 20px; width: 90px; height: 40px; \
                 background: red; border-radius: 12px",
                vec![],
            ),
            abs(
                "div",
                "position: absolute; left: 200px; top: 20px; width: 60px; height: 60px",
                vec![],
            ),
            abs(
                "div",
                "position: absolute; left: 0px; top: 150px; width: 400px; height: 100px; \
                 pointer-events: none; background: blue",
                vec![El(
                    "div",
                    "margin-left: 50px; width: 40px; height: 30px; pointer-events: auto",
                    vec![],
                )],
            ),
            abs(
                "div",
                "position: absolute; left: 300px; top: 20px; width: 60px; height: 60px; \
                 visibility: hidden",
                vec![],
            ),
        ],
    ));
    assert!(one > 0 && none > 0, "{one} {none}");
}

#[test]
fn what_is_in_a_surface_is_the_surface() {
    let [one, two, ..] = compare(El(
        "div",
        FILL,
        vec![El(
            "s1",
            "position: relative; width: 300px; height: 200px",
            vec![
                El(
                    "div",
                    "position: absolute; left: 260px; top: 170px; width: 90px; height: 90px",
                    vec![],
                ),
                El(
                    "s2",
                    "position: absolute; left: 20px; top: 20px; width: 50px; height: 50px",
                    vec![],
                ),
            ],
        )],
    ));
    assert!(one > 0 && two > 0);
}

#[test]
fn z_index_and_paint_order_decide() {
    let [one, two, three, _] = compare(El(
        "div",
        "position: relative; z-index: 0; width: 400px; height: 300px",
        vec![
            abs(
                "s1",
                "position: absolute; left: 0; top: 0; width: 200px; height: 200px; z-index: 2",
                vec![],
            ),
            abs(
                "s2",
                "position: absolute; left: 100px; top: 100px; width: 200px; height: 150px; \
                 z-index: 1",
                vec![],
            ),
            abs(
                "s3",
                "position: absolute; left: 50px; top: 50px; width: 330px; height: 230px; \
                 z-index: -1",
                vec![],
            ),
            El("div", "width: 90px; height: 280px", vec![]),
        ],
    ));
    assert!(one > 0 && two > 0 && three > 0);
}

#[test]
fn clips_scrolls_and_the_boxes_that_escape_them() {
    let [one, two, three, _] = compare(El(
        "div",
        "position: relative; width: 400px; height: 300px",
        vec![El(
            "div",
            "margin-left: 20px; width: 200px; height: 120px; overflow: hidden; \
                 border: 7px solid black",
            vec![
                El("s1", "width: 350px; height: 60px", vec![]),
                // Its containing block is outside the clip.
                abs(
                    "s2",
                    "position: absolute; left: 150px; top: 80px; width: 200px; height: 90px",
                    vec![],
                ),
                abs(
                    "s3",
                    "position: fixed; left: 5px; top: 200px; width: 80px; height: 70px",
                    vec![],
                ),
            ],
        )],
    ));
    assert!(one > 0 && two > 0 && three > 0);
}

#[test]
fn a_transformed_clip_holds_its_fixed_boxes() {
    let [one, ..] = compare(El(
        "div",
        "position: relative; width: 400px; height: 300px",
        vec![El(
            "div",
            "margin: 40px; width: 150px; height: 120px; overflow: hidden; \
             transform: rotate(17deg) scale(1.2)",
            vec![abs(
                "s1",
                "position: fixed; left: 60px; top: 50px; width: 200px; height: 200px",
                vec![],
            )],
        )],
    ));
    assert!(one > 0);
}

#[test]
fn transforms_nest() {
    let [one, ..] = compare(El(
        "div",
        FILL,
        vec![El(
            "div",
            "margin: 30px; width: 300px; height: 200px; transform: scale(0.7) translate(20px, 9px)",
            vec![El(
                "s1",
                "width: 160px; height: 110px; margin-left: 33px; transform: rotate(-31deg)",
                vec![El(
                    "div",
                    "margin-left: 10px; width: 400px; height: 20px; transform: skewX(20deg)",
                    vec![],
                )],
            )],
        )],
    ));
    assert!(one > 0);
}

#[test]
fn a_scrollers_bars_are_the_interfaces() {
    let tall = |s: &'static str| El(s, "width: 200px; height: 700px", vec![]);
    let [one, two, ..] = compare(El(
        "div",
        "display: flex; width: 400px; height: 300px",
        vec![
            El(
                "div",
                "width: 170px; height: 200px; overflow: auto",
                vec![tall("s1")],
            ),
            // The scroller is itself inside the surface.
            El(
                "s2",
                "width: 200px; height: 250px",
                vec![El(
                    "div",
                    "width: 150px; height: 150px; overflow-y: scroll",
                    vec![El("div", "width: 10px; height: 500px", vec![])],
                )],
            ),
        ],
    ));
    assert!(one > 0 && two > 0);
}

#[test]
fn floats_text_and_inline_boxes() {
    let [one, two, three, _] = compare(El(
        "div",
        "width: 400px; height: 300px; font-family: sans-serif; font-size: 20px; line-height: 30px",
        vec![
            El("s1", "float: left; width: 120px; height: 80px", vec![]),
            El(
                "div",
                "",
                vec![
                    El("#", "some words that go round it and then ", vec![]),
                    El(
                        "s2",
                        "display: inline-block; width: 50px; height: 40px",
                        vec![],
                    ),
                    El("#", " wrap onto more lines than one, and more", vec![]),
                    El(
                        "span",
                        "position: relative; left: 12px; top: 40px",
                        vec![El("#", "moved over", vec![])],
                    ),
                ],
            ),
            El(
                "s3",
                "width: 300px; height: 90px; margin-top: -30px",
                vec![],
            ),
        ],
    ));
    assert!(one > 0 && two > 0 && three > 0);
}

#[test]
fn a_hidden_blocks_visible_words_are_a_hole() {
    let [one, _, _, none] = compare(El(
        "div",
        "position: relative; width: 300px; height: 200px; font-family: sans-serif; \
         font-size: 20px; line-height: 40px",
        vec![
            El("s1", "width: 300px; height: 200px", vec![]),
            abs(
                "div",
                "position: absolute; left: 10px; top: 10px; width: 280px; visibility: hidden",
                vec![
                    El("#", "hidden words, then ", vec![]),
                    El(
                        "span",
                        "visibility: visible",
                        vec![El("#", "shown ones", vec![])],
                    ),
                    El("#", " and hidden again", vec![]),
                ],
            ),
        ],
    ));
    // The page outside the surface is nobody's too; the words add to it.
    let outside = (400.0 * 300.0 - 300.0 * 200.0) / (3.1 * 2.7);
    assert!(one > 0 && none as f32 > outside + 50.0, "{one} {none}");
}

#[test]
fn a_surface_with_no_raw_handler_is_the_interfaces() {
    // `s9` is not among the raw ones: it covers `s1` and is a hole in it.
    let [one, _, _, none] = compare(El(
        "div",
        "position: relative; width: 400px; height: 300px",
        vec![
            El("s1", FILL, vec![]),
            abs(
                "s9",
                "position: absolute; left: 100px; top: 100px; width: 100px; height: 100px",
                vec![],
            ),
        ],
    ));
    assert!(one > 0 && none > 0);
}

#[test]
fn text_over_a_negative_surface_is_a_hole_in_it() {
    // In a box, and in an inline element, each a stacking context (#3982).
    const ROOT: &str = "position: relative; z-index: 0; font-size: 20px; line-height: 40px";
    const IN_BOX: &str = "position: absolute; z-index: -1; left: 0px; top: 0px; width: 300px; \
                          height: 90px";
    const ON_LINE: &str = "display: inline-block; position: relative; z-index: -1; left: 50px; \
                           width: 100px; height: 40px";
    let words = || El("#", "some words", vec![]);
    let [one, _, _, none] = compare(El("div", ROOT, vec![words(), El("s1", IN_BOX, vec![])]));
    let outside = (400.0 * 300.0 - 300.0 * 90.0) / (3.1 * 2.7);
    assert!(one > 0 && none as f32 > outside + 50.0, "{one} {none}");

    let span = El("span", ROOT, vec![El("s1", ON_LINE, vec![]), words()]);
    let [one, ..] = compare(El("div", "", vec![span]));
    // Half of it is under the words.
    assert!(one > 0 && (one as f32) < 80.0 * 40.0 / (3.1 * 2.7), "{one}");

    // By the element, its own rows and its padding, not by the line.
    let mixed = vec![
        El("i", "pointer-events: none", vec![words()]),
        El(
            "i",
            "padding: 6px 20px; position: relative; top: 5px",
            vec![words()],
        ),
        El("i", "line-height: 90px", vec![words()]),
        El("s1", IN_BOX, vec![]),
    ];
    let [one, ..] = compare(El("div", ROOT, mixed));
    assert!(one > 0);
}
