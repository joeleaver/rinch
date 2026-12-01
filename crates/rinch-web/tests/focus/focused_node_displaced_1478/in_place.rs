//! Writes that make the focused owner unfocusable where it is.

use super::*;

/// What a write in place did to the focus, per engine.
///
/// Chrome 153 blurs the focused element **inside** three attribute writes
/// (`hidden` on it; `tabindex` or `contenteditable` removed from an element
/// focusable only through it), so there the entry must have heard it, which it
/// did not while the listener ran under the write's borrow. No Firefox was
/// measured: there the fixture pins only that the write lands and the document
/// is usable.
fn assert_blurred_inside_the_write(f: &Fx) {
    if engine::is_gecko() {
        return;
    }
    assert_eq!(
        f.seen.left.get(),
        1,
        "Chrome blurs inside this write, and the entry heard it"
    );
    assert!(f.seen.wrote.get(), "and its handle write landed");
}

/// Chrome 153 fires nothing inside these writes, nor inside the forced layout
/// after them: it drops such a focus later, or (`disabled`) not at all.
fn assert_no_blur_inside_the_write(f: &Fx) {
    if engine::is_gecko() {
        return;
    }
    assert_eq!(f.seen.left.get(), 0, "Chrome fires no focusout here");
}

/// A write that makes the focused element unfocusable in place, then a
/// geometry read (which forces style and layout), with a live key entry.
fn in_place(n: &'static str, tag: &str, write: impl FnOnce(&Fx), check: fn(&Fx)) {
    let f = fixture(tag, n);
    write(&f);
    let _ = f.trigger.get_layout_bounds();
    let _ = f.other.get_layout_bounds();
    check(&f);
    f.assert_usable();
    f.done();
}

#[page_test]
fn hiding_the_focused_owner_with_the_hidden_attribute() {
    in_place(
        "hidden",
        "button",
        |f| {
            f.trigger.write_attribute("hidden", "true");
            assert!(by_id("trigger-hidden").has_attribute("hidden"));
        },
        assert_blurred_inside_the_write,
    );
}

/// A `<div>` is focusable only through its `tabindex`.
#[page_test]
fn removing_the_tabindex_that_made_the_owner_focusable() {
    in_place(
        "tabindex",
        "div tabindex",
        |f| {
            f.trigger.remove_attribute("tabindex");
            assert!(!by_id("trigger-tabindex").has_attribute("tabindex"));
        },
        assert_blurred_inside_the_write,
    );
}

#[page_test]
fn removing_the_contenteditable_that_made_the_owner_focusable() {
    in_place(
        "editable",
        "div contenteditable",
        |f| {
            f.trigger.remove_attribute("contenteditable");
            assert!(!by_id("trigger-editable").has_attribute("contenteditable"));
        },
        assert_blurred_inside_the_write,
    );
}

/// The roving-tabindex write: the focused item stays focusable, so it keeps
/// the focus in every engine. (Blurring before any `tabindex` write would
/// lose it.)
#[page_test]
fn rewriting_the_tabindex_of_the_focused_owner_keeps_its_focus() {
    let f = fixture("div tabindex", "roving");
    f.trigger.set_attribute("tabindex", "-1");
    f.trigger.set_attribute("tabindex", "0");
    assert_eq!(active_id(), "trigger-roving", "still focused");
    assert_eq!(f.seen.left.get(), 0, "focus did not leave");
    f.assert_usable();
    f.done();
}

#[page_test]
fn disabling_the_focused_owner() {
    in_place(
        "disabled",
        "button",
        |f| f.trigger.write_attribute("disabled", "true"),
        assert_no_blur_inside_the_write,
    );
}

#[page_test]
fn hiding_an_ancestor_of_the_focused_owner() {
    in_place(
        "displaynone",
        "button",
        |f| f.wrap.set_style("display", "none"),
        assert_no_blur_inside_the_write,
    );
    in_place(
        "hiddenwrap",
        "button",
        |f| f.wrap.write_attribute("hidden", "true"),
        assert_no_blur_inside_the_write,
    );
}
