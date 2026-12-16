//! [`one_step`](super::one_step), which [`fit_after_delete`](super::fit_after_delete)
//! uses to make its deletion and paste one step (#3679 asked for its check
//! to be tested): it gives a step only when that step makes the document
//! the two made, and `None` otherwise, so the caller falls back to the
//! plain fit.
use super::{applied, fit_step, one_step};
use crate::model::{Node, Slice};
use crate::schema::Schema;
use crate::serialize::{node_to_html, slice_from_html};
use crate::transform::step::Step;
use crate::transform::steps::ReplaceStep;

fn doc(s: &Schema, html: &str) -> Node {
    s.branch("doc", slice_from_html(s, html).unwrap().content)
        .unwrap()
}

/// `<p>x</p><h2>[abc</h2><p>c]d</p>` with the range deleted, then `<p>1</p>`
/// pasted at the heading's start: the two steps, and what they made.
fn two_steps(s: &Schema) -> (Node, Box<dyn Step>, Box<dyn Step>, Node) {
    let before = doc(s, "<p>x</p><h2>abc</h2><p>cd</p>");
    let first: Box<dyn Step> = Box::new(ReplaceStep::new(4, 10, Slice::empty()));
    let deleted = applied(&before, first.as_ref()).unwrap();
    assert_eq!(node_to_html(&deleted), "<p>x</p><h2>d</h2>");
    let clip = slice_from_html(s, "<p>1</p>").unwrap();
    let second = fit_step(&deleted, 4, 4, &clip).unwrap().step;
    let done = applied(&deleted, second.as_ref()).unwrap();
    assert_eq!(node_to_html(&done), "<p>x</p><h2>1d</h2>");
    (before, first, second, done)
}

#[test]
fn the_one_step_makes_what_the_two_made() {
    let s = Schema::starter_kit();
    let (before, first, second, done) = two_steps(&s);
    let step = one_step(&before, &done, first.as_ref(), second.as_ref(), 4, 10).expect("one step");
    assert_eq!(applied(&before, step.as_ref()).unwrap(), done);
}

#[test]
fn no_step_when_it_would_not_make_the_document_given() {
    // A `done` the two steps did not make, changed before what they
    // changed: the step replaces only what they changed, from `<h2>` on,
    // so it cannot make `<p>z</p>`, and is refused.
    let s = Schema::starter_kit();
    let (before, first, second, _) = two_steps(&s);
    let other = doc(&s, "<p>z</p><p>x</p><h2>1d</h2>");
    assert!(one_step(&before, &other, first.as_ref(), second.as_ref(), 4, 10).is_none());
}
