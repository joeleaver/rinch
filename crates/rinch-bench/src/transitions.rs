//! `transition_frames`: ten frames in the middle of running transitions, on
//! the 500-row list (#3984).
//!
//! A `color` transition goes through the cascade, so each of its frames
//! restyles every element that inherits it. The variants say what those cost:
//!
//! - `parent`: the list alone transitions its `color`.
//! - `parent_and_rows`: every row transitions the `color` it inherits too, the
//!   `transition: all` of a component library. A row heads for the value the
//!   list's transition ends at; before #3984 all of them turned to a new
//!   target on each frame.
//! - `parent_and_labels`: the same with nothing but a text in each row, so no
//!   row hands a sample on and a frame is the rows' own restyle alone.
//! - `rows`: every row transitions its own `opacity` and nothing is inherited,
//!   which is to pay nothing for the other two.

use rinch_core::dom::{DomContent, DomTree};

use crate::{
    LIST_CSS, LIST_ROWS, ListFixture, SIZE, TinySkiaPainter, build_list_with, new_document,
};

const FRAMES: u32 = 10;
const FRAME_MS: f64 = 16.0;

fn build(css: &str) -> ListFixture {
    start(build_list_with(&format!("{LIST_CSS}{css}")))
}

/// `body > div.list > LIST_ROWS × div.row`, each row holding its text alone.
fn build_labels(css: &str) -> ListFixture {
    let mut doc = new_document();
    doc.load_css(&format!("{LIST_CSS}{css}"));
    let body = doc.body();
    let list = doc.create_element("div");
    doc.set_attribute(list, "class", "list");
    let mut rows = Vec::with_capacity(LIST_ROWS);
    let mut texts = Vec::with_capacity(LIST_ROWS);
    for i in 0..LIST_ROWS {
        let row = doc.create_element("div");
        doc.set_attribute(row, "class", "row");
        let text = doc.create_text(&format!("Row number {i} with some text"));
        doc.append_child(row, text);
        doc.append_child(list, row);
        rows.push(row);
        texts.push(text);
    }
    doc.append_child(body, list);
    let mut f = ListFixture {
        doc,
        list,
        rows,
        texts,
        painter: TinySkiaPainter::new(SIZE.0, SIZE.1),
    };
    f.layout();
    f.layout();
    start(f)
}

/// Pin the clock, set off the transitions of `.alt`, and go a few frames in.
fn start(mut f: ListFixture) -> ListFixture {
    let start = f.doc.animation_now_ms();
    f.doc.set_animation_clock_ms(Some(start));
    f.layout();
    let list = f.list;
    f.doc.set_attribute(list, "class", "list alt");
    f.layout();
    // Past the frames that start the rows' transitions.
    for _ in 0..3 {
        frame(&mut f);
    }
    f
}

fn frame(f: &mut ListFixture) {
    let now = f.doc.animation_now_ms();
    f.doc.set_animation_clock_ms(Some(now + FRAME_MS));
    f.doc.tick_transitions();
    f.layout();
}

/// A `color` transition on the list that every row transitions as well.
const PARENT_AND_ROWS: &str = "
    .list { color: rgb(0, 0, 0); transition: color 1s linear; }
    .list.alt { color: rgb(0, 0, 200); }
    .row { transition: all 1s linear; }
";

/// The list in transition from one `color` to another.
pub fn setup_transition_parent() -> ListFixture {
    build(
        ".list { color: rgb(0, 0, 0); transition: color 1s linear; }
         .list.alt { color: rgb(0, 0, 200); }",
    )
}

/// The same, over rows that transition everything themselves.
pub fn setup_transition_parent_and_rows() -> ListFixture {
    build(PARENT_AND_ROWS)
}

/// The same, over rows that are a text each.
pub fn setup_transition_parent_and_labels() -> ListFixture {
    build_labels(PARENT_AND_ROWS)
}

/// Every row in transition from one `opacity` to another.
pub fn setup_transition_rows() -> ListFixture {
    build(
        ".row { transition: opacity 1s linear; }
         .alt .row { opacity: 0.2; }",
    )
}

/// Ten frames: the tick, then layout.
pub fn op_transition_frames(mut f: ListFixture) -> ListFixture {
    for _ in 0..FRAMES {
        frame(&mut f);
    }
    f
}
