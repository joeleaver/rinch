use super::*;

/// a (b (c), d), e (f), g — with `open` expanded.
fn flat(open: &[&str]) -> Flat {
    let data = vec![
        TreeNodeData::new("a", "a").with_children(vec![
            TreeNodeData::new("b", "b").with_child(TreeNodeData::new("c", "c")),
            TreeNodeData::new("d", "d"),
        ]),
        TreeNodeData::new("e", "e").with_child(TreeNodeData::new("f", "f")),
        TreeNodeData::new("g", "g"),
    ];
    let open = open.iter().map(|v| v.to_string()).collect();
    Flat::of(Rc::new(data), &open)
}

fn values(flat: &Flat) -> Vec<String> {
    (0..flat.len())
        .map(|r| flat.window_row(r).node().value.clone())
        .collect()
}

#[test]
fn the_rows_are_the_open_rows_top_to_bottom_with_their_places() {
    let f = flat(&["a", "b", "e"]);
    assert_eq!(values(&f), ["a", "b", "c", "d", "e", "f", "g"]);
    let place = |v: &str| {
        let row = &f.rows[f.position(v).unwrap()];
        (row.depth, row.posinset, row.setsize)
    };
    assert_eq!(place("a"), (0, 1, 3));
    assert_eq!(place("c"), (2, 1, 1));
    assert_eq!(place("d"), (1, 2, 2));
    assert_eq!(place("g"), (0, 3, 3));
    // A closed row hides its subtree, open rows under it included.
    let f = flat(&["b", "e"]);
    assert_eq!(values(&f), ["a", "e", "f", "g"]);
    assert_eq!(f.position("c"), None);
}

#[test]
fn the_rows_are_the_order_the_keyboard_walks() {
    let data = Rc::new(vec![
        TreeNodeData::new("a", "a").with_children(vec![
            TreeNodeData::new("b", "b").with_child(TreeNodeData::new("c", "c")),
            TreeNodeData::new("d", "d"),
        ]),
        TreeNodeData::new("e", "e"),
    ]);
    let open: HashSet<String> = ["a", "b"].iter().map(|v| v.to_string()).collect();
    let shape = Shape::of(&data, None);
    let walked: Vec<String> = shape
        .visible(&open)
        .into_iter()
        .map(|r| shape.rows[r].value.clone())
        .collect();
    assert_eq!(values(&Flat::of(data, &open)), walked);
}

#[test]
fn a_row_is_the_same_row_at_the_same_depth_showing_the_same_thing() {
    let f = flat(&["a", "b", "e"]);
    let g = flat(&["a", "e"]);
    // d moved up a row (b closed): the same row.
    let d = |f: &Flat| f.window_row(f.position("d").unwrap());
    assert!(d(&f) == d(&g));
    assert!(d(&f) != f.window_row(f.position("c").unwrap()));
}

#[test]
fn the_span_is_the_rows_in_view_and_the_overscan_either_side() {
    // 100 rows of 10px, a 50px view.
    assert_eq!(span(100, 10.0, 0.0, 50.0, 3), Span { start: 0, end: 8 });
    // Scrolled into row 20 by 5px: rows 20..=25 are seen.
    assert_eq!(span(100, 10.0, 205.0, 50.0, 3), Span { start: 17, end: 29 });
    // At the end.
    assert_eq!(
        span(100, 10.0, 960.0, 50.0, 3),
        Span {
            start: 93,
            end: 100
        }
    );
    // Past the end (the scroll has not been clamped yet), and before the
    // start (an elastic overscroll).
    assert_eq!(
        span(100, 10.0, 5000.0, 50.0, 3),
        Span {
            start: 97,
            end: 100
        }
    );
    assert_eq!(span(100, 10.0, -40.0, 50.0, 3), Span { start: 0, end: 8 });
    // A view not laid out yet is taken to be UNMEASURED_VIEW_ROWS rows.
    assert_eq!(
        span(100, 10.0, 0.0, 0.0, 0),
        Span {
            start: 0,
            end: UNMEASURED_VIEW_ROWS
        }
    );
    // No rows, and a height that cannot place rows: everything.
    assert_eq!(span(0, 10.0, 0.0, 50.0, 3), Span { start: 0, end: 0 });
    assert_eq!(span(5, 0.0, 0.0, 50.0, 3), Span { start: 0, end: 5 });
}

#[test]
fn revealing_a_row_scrolls_as_little_as_it_can() {
    // A 50px view of 10px rows, scrolled to 100 (rows 10..15 seen).
    assert_eq!(reveal_scroll(12, 10.0, 100.0, 50.0), 100.0, "in view");
    assert_eq!(reveal_scroll(14, 10.0, 100.0, 50.0), 100.0, "the last seen");
    assert_eq!(
        reveal_scroll(3, 10.0, 100.0, 50.0),
        30.0,
        "above: to the top"
    );
    assert_eq!(
        reveal_scroll(15, 10.0, 100.0, 50.0),
        110.0,
        "below: to the bottom"
    );
    assert_eq!(reveal_scroll(40, 10.0, 100.0, 50.0), 360.0);
    // Half seen at the top.
    assert_eq!(reveal_scroll(9, 10.0, 95.0, 50.0), 90.0);
    // No view known: the row's top.
    assert_eq!(reveal_scroll(40, 10.0, 100.0, 0.0), 400.0);
}

#[test]
fn the_pinned_rows_are_drawn_wherever_they_are_in_order() {
    let span = Span { start: 10, end: 14 };
    assert_eq!(drawn_rows(span, &[]), [10, 11, 12, 13]);
    assert_eq!(drawn_rows(span, &[50, 12, 2]), [2, 10, 11, 12, 13, 50]);
    assert_eq!(drawn_rows(span, &[50, 50]), [10, 11, 12, 13, 50]);
}
