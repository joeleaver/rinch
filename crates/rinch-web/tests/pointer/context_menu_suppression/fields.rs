//! Text fields and editable content keep the browser's menu.

use super::*;

/// The case the issue is about. A whole-page app turns the flag on so its own
/// menus do not wear the browser's, and every text field on the page lost cut,
/// copy, paste and spelling with it.
///
/// Every text-like type is listed, and three spellings of `type` that only the
/// browser's normalisation resolves: none at all, an unknown one and one in the
/// wrong case all *are* a text field, which reading the attribute instead of
/// the `type` IDL property gets wrong.
#[page_test]
fn with_the_flag_a_text_field_keeps_the_browsers_menu() {
    const TYPES: &[&str] = &[
        "text", "search", "url", "tel", "email", "password", "number", "bogus", "Email",
    ];
    let fixture = Fixture::mount(|scope, _| {
        let wrapper = scope.create_element("div");
        wrapper.append_child(&div(scope, "ctx-control", &[]));
        for ty in TYPES {
            wrapper.append_child(&element(
                scope,
                "input",
                &format!("ctx-input-{ty}"),
                &[("type", ty)],
            ));
        }
        wrapper.append_child(&element(scope, "input", "ctx-input-untyped", &[]));
        wrapper.append_child(&element(scope, "textarea", "ctx-textarea", &[]));
        wrapper
    });

    rinch_web::set_suppress_native_context_menu(true);
    assert_control_is_suppressed(&fixture);

    for ty in TYPES {
        assert!(
            !right_click(&fixture.el(&format!("ctx-input-{ty}"))),
            "an <input type={ty:?}> is a text field: its right-click must keep \
             the browser's editing menu with the flag on"
        );
    }
    assert!(
        !right_click(&fixture.el("ctx-input-untyped")),
        "an <input> with no type is a text field"
    );
    assert!(
        !right_click(&fixture.el("ctx-textarea")),
        "a <textarea> must keep the browser's editing menu with the flag on"
    );
    assert_eq!(fixture.dispatches(), 0);
    fixture.teardown();
}

/// `readonly` and `disabled` do not take the carve-out away. A read-only
/// field's native menu still offers Copy, and what a disabled one shows is the
/// browser's business rather than rinch's.
///
/// A disabled control is the case where the event might never reach the
/// document at all, which would make the assertion pass for nothing — so a
/// disabled input under a live handler goes first and must dispatch it.
#[page_test]
fn with_the_flag_a_read_only_or_disabled_field_keeps_the_browsers_menu() {
    let fixture = Fixture::mount(|scope, count| {
        let id = scope.register_handler(move || count.set(count.get() + 1));
        let wrapper = scope.create_element("div");
        wrapper.append_child(&div(scope, "ctx-control", &[]));
        let handled = element(
            scope,
            "div",
            "ctx-disabled-handled",
            &[("data-oncontextmenu", &id.0.to_string())],
        );
        handled.append_child(&element(
            scope,
            "input",
            "ctx-disabled-under-handler",
            &[("disabled", "")],
        ));
        wrapper.append_child(&handled);
        wrapper.append_child(&element(
            scope,
            "input",
            "ctx-readonly-input",
            &[("readonly", "")],
        ));
        wrapper.append_child(&element(
            scope,
            "textarea",
            "ctx-readonly-textarea",
            &[("readonly", "")],
        ));
        wrapper.append_child(&element(
            scope,
            "input",
            "ctx-disabled-input",
            &[("disabled", "")],
        ));
        wrapper.append_child(&element(
            scope,
            "textarea",
            "ctx-disabled-textarea",
            &[("disabled", "")],
        ));
        wrapper
    });

    rinch_web::set_suppress_native_context_menu(true);
    assert_control_is_suppressed(&fixture);

    assert!(right_click(&fixture.el("ctx-disabled-under-handler")));
    assert_eq!(
        fixture.dispatches(),
        1,
        "positive control: a right-click on a disabled input must reach rinch's \
         listener, or the disabled assertions below prove nothing"
    );

    for id in [
        "ctx-readonly-input",
        "ctx-readonly-textarea",
        "ctx-disabled-input",
        "ctx-disabled-textarea",
    ] {
        assert!(
            !right_click(&fixture.el(id)),
            "#{id} is still a text field: readonly and disabled keep the carve-out"
        );
    }
    assert_eq!(fixture.dispatches(), 1);
    fixture.teardown();
}

/// Only a *text-like* input is exempt. The native menu on a checkbox or a
/// button has nothing to edit, so the flag takes it as it takes a plain div.
#[page_test]
fn with_the_flag_a_non_text_input_is_still_suppressed() {
    const TYPES: &[&str] = &[
        "checkbox", "radio", "button", "submit", "reset", "range", "color", "file",
    ];
    let fixture = Fixture::mount(|scope, _| {
        let wrapper = scope.create_element("div");
        for ty in TYPES {
            wrapper.append_child(&element(
                scope,
                "input",
                &format!("ctx-input-{ty}"),
                &[("type", ty)],
            ));
        }
        wrapper
    });

    rinch_web::set_suppress_native_context_menu(true);
    for ty in TYPES {
        assert!(
            right_click(&fixture.el(&format!("ctx-input-{ty}"))),
            "an <input type={ty:?}> is not a text field: the flag suppresses it"
        );
    }
    assert_eq!(fixture.dispatches(), 0);
    fixture.teardown();
}

/// `contenteditable` is read as the browser computes it, through
/// `isContentEditable`: it is inherited, `""` and `plaintext-only` turn it on,
/// a `contenteditable="false"` island turns it off for its own subtree, and an
/// editable host inside that island turns it back on. An attribute selector
/// gets the island wrong in one direction or the other.
///
/// An SVG element has no `isContentEditable`, so an icon inside an editable
/// host is answered by its nearest HTML ancestor.
#[page_test]
fn with_the_flag_editable_content_keeps_the_browsers_menu_and_a_false_island_does_not() {
    let fixture = Fixture::mount(|scope, _| {
        let wrapper = scope.create_element("div");
        wrapper.append_child(&div(scope, "ctx-control", &[]));

        let host = element(scope, "div", "ctx-ce", &[("contenteditable", "true")]);
        host.append_child(&element(scope, "span", "ctx-ce-span", &[]));
        host.append_child(&element(scope, "svg", "ctx-ce-svg", &[]));
        let island = element(
            scope,
            "div",
            "ctx-ce-island",
            &[("contenteditable", "false")],
        );
        island.append_child(&element(scope, "span", "ctx-ce-island-span", &[]));
        let reopened = element(
            scope,
            "div",
            "ctx-ce-reopened",
            &[("contenteditable", "true")],
        );
        reopened.append_child(&element(scope, "span", "ctx-ce-reopened-span", &[]));
        island.append_child(&reopened);
        host.append_child(&island);
        wrapper.append_child(&host);

        let empty = element(scope, "div", "ctx-ce-empty", &[("contenteditable", "")]);
        empty.append_child(&element(scope, "span", "ctx-ce-empty-span", &[]));
        wrapper.append_child(&empty);
        let plain = element(
            scope,
            "div",
            "ctx-ce-plaintext",
            &[("contenteditable", "plaintext-only")],
        );
        plain.append_child(&element(scope, "span", "ctx-ce-plaintext-span", &[]));
        wrapper.append_child(&plain);
        wrapper
    });

    rinch_web::set_suppress_native_context_menu(true);
    assert_control_is_suppressed(&fixture);

    for id in [
        "ctx-ce",
        "ctx-ce-span",
        "ctx-ce-svg",
        "ctx-ce-reopened",
        "ctx-ce-reopened-span",
        "ctx-ce-empty-span",
        "ctx-ce-plaintext-span",
    ] {
        assert!(
            !right_click(&fixture.el(id)),
            "#{id} is editable content: it must keep the browser's editing menu"
        );
    }
    for id in ["ctx-ce-island", "ctx-ce-island-span"] {
        assert!(
            right_click(&fixture.el(id)),
            "#{id} is inside a contenteditable=\"false\" island, which is not \
             editable: the flag suppresses it"
        );
    }
    assert_eq!(fixture.dispatches(), 0);
    fixture.teardown();
}

/// The field is the `<input>` itself, not whatever wraps it: a label, an icon
/// section and the wrapper around a text field are not editable, so the flag
/// still suppresses a right-click on them — which is where an app's own menu
/// for the row would be.
#[page_test]
fn with_the_flag_a_label_or_icon_beside_a_text_field_is_still_suppressed() {
    let fixture = Fixture::mount(|scope, _| {
        let wrapper = element(scope, "div", "ctx-field-wrapper", &[]);
        let label = element(scope, "label", "ctx-field-label", &[]);
        label.append_child(&scope.create_text("Name"));
        wrapper.append_child(&label);
        let row = element(scope, "div", "ctx-field-row", &[]);
        let icon = element(scope, "span", "ctx-field-icon", &[]);
        icon.append_child(&scope.create_text("@"));
        row.append_child(&icon);
        row.append_child(&element(scope, "input", "ctx-field-input", &[]));
        wrapper.append_child(&row);
        wrapper
    });

    rinch_web::set_suppress_native_context_menu(true);
    for id in [
        "ctx-field-wrapper",
        "ctx-field-label",
        "ctx-field-row",
        "ctx-field-icon",
    ] {
        assert!(
            right_click(&fixture.el(id)),
            "#{id} is beside the text field, not in it: the flag suppresses it"
        );
    }
    assert!(
        !right_click(&fixture.el("ctx-field-input")),
        "and the field itself keeps the browser's menu"
    );
    fixture.teardown();
}
