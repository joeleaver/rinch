use super::rewrite;

#[test]
fn a_sheet_without_webkit_is_borrowed() {
    assert!(matches!(
        rewrite("a { display: flex }", false),
        std::borrow::Cow::Borrowed(_)
    ));
}

#[test]
fn box_flex_becomes_a_custom_property_and_a_negative_one_is_left() {
    assert_eq!(
        rewrite("-webkit-box-flex: 1.5; -webkit-box-flex: -1", true),
        "--rinch-webkit-box-flex: 1.5; -webkit-box-flex: -1"
    );
}

#[test]
fn pack_align_and_direction_become_custom_properties_issue_2581() {
    assert_eq!(
        rewrite(
            "-webkit-box-pack: Center; -webkit-box-align: baseline !important; \
             -webkit-box-direction: reverse; -webkit-box-pack: left",
            true
        ),
        "--rinch-webkit-box-pack: Center; --rinch-webkit-box-align: baseline !important; \
         --rinch-webkit-box-direction: reverse; -webkit-box-pack: left"
    );
    assert_eq!(
        super::rewrite::supports_prelude("@supports (-webkit-box-pack: end) {"),
        "@supports (--rinch-webkit-box-pack: end) {"
    );
}

#[test]
fn the_clamp_pattern_becomes_flow_root_and_custom_properties() {
    let got = rewrite(
        ".c { display: -webkit-box; -webkit-box-orient: vertical; -WEBKIT-line-clamp: 2 !important }",
        false,
    );
    assert_eq!(
        got,
        ".c { display: flow-root; --rinch-webkit-display: -webkit-box; \
         --rinch-webkit-box-orient: vertical; --rinch-webkit-line-clamp: 2 !important}"
    );
}

#[test]
fn an_inline_box_becomes_inline_block_and_keeps_its_importance() {
    assert_eq!(
        rewrite("display:-webkit-inline-box !important", true),
        "display: inline-block !important; --rinch-webkit-display: -webkit-inline-box !important"
    );
}

#[test]
fn an_invalid_clamp_is_left_for_stylo_to_drop() {
    assert_eq!(
        rewrite("a{-webkit-line-clamp: 0}b{-webkit-line-clamp: 1.5}", false),
        "a{-webkit-line-clamp: 0}b{-webkit-line-clamp: 1.5}"
    );
}

#[test]
fn preludes_strings_and_comments_are_copied() {
    let css = "@media (min-width: 1px) { .a[title=\"x;y{\"] { /* display: -webkit-box */ \
               content: \"display: -webkit-box\"; color: red } } .b{display:-webkit-box}";
    assert_eq!(
        rewrite(css, false),
        "@media (min-width: 1px) { .a[title=\"x;y{\"] { /* display: -webkit-box */ \
         content: \"display: -webkit-box\"; color: red } } .b{display: flow-root; --rinch-webkit-display: -webkit-box}"
    );
}
