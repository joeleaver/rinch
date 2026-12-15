//! The inline-style parser's tests.

use super::*;

pub(super) fn names(decls: &[(String, String)]) -> Vec<&str> {
    decls.iter().map(|(k, _)| k.as_str()).collect()
}

pub(super) fn value<'a>(decls: &'a [(String, String)], property: &str) -> Option<&'a str> {
    decls
        .iter()
        .find(|(k, _)| k == property)
        .map(|(_, v)| v.as_str())
}

#[test]
fn a_trailing_semicolon_and_stray_whitespace_are_not_declarations() {
    let decls = split_declarations("  color : red ;  gap:4px;  ");
    assert_eq!(names(&decls), ["color", "gap"]);
    assert_eq!(value(&decls, "color"), Some("red"));
    assert_eq!(value(&decls, "gap"), Some("4px"));
}

/// A `;` inside a quoted `url()` is part of the value. This is not a corner
/// case in practice: `;base64,` is in every data-URI background there is,
/// and a naive split leaves `background-image: url("data:image/svg+xml`
/// behind.
#[test]
fn a_data_uri_keeps_its_semicolons_and_colons() {
    let css = r#"background-image: url("data:image/svg+xml;base64,PHN2Zz48L3N2Zz4="); color: red"#;
    let decls = split_declarations(css);
    assert_eq!(names(&decls), ["background-image", "color"]);
    assert_eq!(
        value(&decls, "background-image"),
        Some(r#"url("data:image/svg+xml;base64,PHN2Zz48L3N2Zz4=")"#)
    );
}

/// The same value **unquoted**, which is legal CSS and takes the bracket
/// arm of the scanner rather than the quote arm.
#[test]
fn an_unquoted_url_keeps_its_semicolons() {
    let decls = split_declarations("background: url(data:image/png;base64,AAA=) no-repeat");
    assert_eq!(names(&decls), ["background"]);
    assert_eq!(
        value(&decls, "background"),
        Some("url(data:image/png;base64,AAA=) no-repeat")
    );
}

/// A `;` inside a **quoted** value is part of it. Separate from the
/// bracket cases above: every other fixture whose value carries a `;` is
/// inside `url(…)`, so deleting the scanner's quote arm left all of them
/// green while `content: "a;b"` split into `("content", "\"a")`.
#[test]
fn a_quoted_semicolon_is_not_a_separator() {
    let decls = split_declarations(r#"content: "a;b"; color: red"#);
    assert_eq!(names(&decls), ["content", "color"]);
    assert_eq!(value(&decls, "content"), Some(r#""a;b""#));
    // An escaped closing quote does not end the string either.
    let decls = split_declarations(r#"content: "a\";b"; color: red"#);
    assert_eq!(names(&decls), ["content", "color"]);
}

#[test]
fn a_comment_is_not_a_separator_and_does_not_close_on_its_own_opener() {
    let decls = split_declarations("color: red /*; gap: 1px */; margin: 0");
    assert_eq!(names(&decls), ["color", "margin"]);
    let decls = split_declarations("/*/ still a comment; */ color: red");
    assert_eq!(names(&decls), ["color"]);
    assert_eq!(value(&decls, "color"), Some("red"));
    // A comment inside the property name is removed — but it leaves the
    // space that keeps `col` and `or` two identifiers, so this is NOT a
    // `color` declaration. This fixture said it was until the #706 review
    // round: measured in Chrome 150, `col/**/or: red` produces an **empty**
    // `cssText` and no `color`, so merging them was rinch inventing a
    // declaration the author did not write. `col or` is not a property
    // Stylo knows either, so it is dropped at the cascade, which is the
    // browser's outcome by a different route.
    let decls = split_declarations("col/**/or: red");
    assert_eq!(names(&decls), ["col or"]);
    // …but `/*` inside a string is a string.
    let decls = split_declarations(r#"content: "/*"; color: red"#);
    assert_eq!(names(&decls), ["content", "color"]);
}

/// A `/*` inside an **unquoted** `url(…)` is part of the URL, not a
/// comment — a url-token is one token and CSS never looks inside it.
///
/// Both shapes are here because they fail differently and the second is
/// the destructive one. Stripping a *terminated* `/*b*/` resolves a
/// **different image**, quietly; an *unterminated* `/*` runs to the end of
/// the string, so it would swallow every declaration after it. Measured in
/// Chrome 150: `background-image: url(http://a/*b*/c.png)` serialises back
/// with the `/*b*/` intact (#670 review, F1).
#[test]
fn a_comment_marker_inside_an_unquoted_url_is_part_of_the_url() {
    let decls = split_declarations("background-image: url(http://a/*b*/c.png)");
    assert_eq!(
        value(&decls, "background-image"),
        Some("url(http://a/*b*/c.png)")
    );

    // The unterminated opener: the declaration *after* it must survive.
    let decls = split_declarations("background-image: url(http://a/*b.png); color: red");
    assert_eq!(names(&decls), ["background-image", "color"]);
    assert_eq!(
        value(&decls, "background-image"),
        Some("url(http://a/*b.png)")
    );
    assert_eq!(value(&decls, "color"), Some("red"));
}

/// The positive control for the rule above, and the reason it is spelled
/// as "a url-token" rather than "anything in brackets": a comment inside
/// any *other* function is still a comment, which is what Chrome does.
///
/// Without it, a bracket-depth spelling of the same fix would pass the
/// `url()` fixture while diverging from the browser everywhere else, and
/// nothing would say so.
#[test]
fn a_comment_inside_any_other_function_is_still_stripped() {
    let decls = split_declarations("width: calc(10px /* x */ + 5px)");
    // Three spaces: the two the author wrote around the comment, plus the
    // one it was replaced with.
    assert_eq!(value(&decls, "width"), Some("calc(10px   + 5px)"));

    // `url("…")` is a function taking a string, not a url-token — but the
    // `/*` is inside the string, so it survives for the *other* reason.
    let decls = split_declarations(r#"background-image: url("http://a/*b*/c.png")"#);
    assert_eq!(
        value(&decls, "background-image"),
        Some(r#"url("http://a/*b*/c.png")"#)
    );

    // And `url` has to start the identifier: `myurl(` is an ordinary
    // function, so a comment inside it goes.
    let decls = split_declarations("background-image: myurl(a/*b*/c)");
    assert_eq!(value(&decls, "background-image"), Some("myurl(a c)"));
}

/// A removed comment leaves a **space**, because a comment ends the token
/// before it even though it is not a token itself. Deleting it textually
/// glues two tokens into one, and all three of these were measured wrong
/// in Chrome 150 before the #706 review round:
///
/// | input | rinch before | Chrome |
/// |---|---|---|
/// | `font-family: Foo/*c*/Bar` | `FooBar` — a *different* family | `"Foo Bar"` |
/// | `letter-spacing: 1/*c*/px` | `1px` — a valid declaration | invalid, dropped |
/// | `col/**/or: red` | a `color` declaration | no declaration at all |
///
/// The first is the one that matters: it is silent, well-formed, and names
/// something else — the same shape as the `url()` defect the review found.
#[test]
fn a_removed_comment_still_separates_the_tokens_it_sat_between() {
    let decls = split_declarations("font-family: Foo/*c*/Bar");
    assert_eq!(value(&decls, "font-family"), Some("Foo Bar"));

    let decls = split_declarations("letter-spacing: 1/*c*/px");
    assert_eq!(value(&decls, "letter-spacing"), Some("1 px"));
}

/// A custom property's value keeps an *interior* comment verbatim, where
/// an ordinary property's does not (#713, fixed).
///
/// Measured in Chrome 150: `--x: 1px /* c */ 2px` reads back as
/// `"1px /* c */ 2px"` — the comment survives byte for byte — while a
/// *leading* one is trimmed like whitespace (`--x: /* c */red` →
/// `"red"`), and so, by the same rule, is a *trailing* one
/// (`--x: red /* c */` → `"red"`). An ordinary property gets none of
/// this: `color: red /* c */ blue` still loses its comment to a single
/// space (`a_removed_comment_still_separates_the_tokens_it_sat_between`
/// pins that half, unchanged by this fix).
///
/// The *unterminated* case needs no carve-out: an unterminated comment
/// runs to the end of the input either way (CSS's own rule, and Chrome's),
/// so a custom property's value still ends at the comment's start and the
/// declaration after it is still gone.
#[test]
fn a_comment_in_a_custom_property_value_is_kept_verbatim_when_interior() {
    let decls = split_declarations("--x: 1px /* c */ 2px; color: red");
    assert_eq!(value(&decls, "--x"), Some("1px /* c */ 2px"));
    assert_eq!(value(&decls, "color"), Some("red"));

    // Leading: trimmed like whitespace.
    let decls = split_declarations("--x: /* c */red");
    assert_eq!(value(&decls, "--x"), Some("red"));

    // Trailing: trimmed the same way (not measured in the issue, but the
    // same CSSOM rule — a trailing comment is whitespace too).
    let decls = split_declarations("--x: red /* c */");
    assert_eq!(value(&decls, "--x"), Some("red"));

    // Both ends at once, with the interior one still kept.
    let decls = split_declarations("--x: /* lead */ 1px /* mid */ 2px /* trail */");
    assert_eq!(value(&decls, "--x"), Some("1px /* mid */ 2px"));

    // Unterminated: still eats the rest of the input, same as before.
    let decls = split_declarations("--x: a /* b; color: red");
    assert_eq!(names(&decls), ["--x"]);
    assert_eq!(value(&decls, "--x"), Some("a"));

    // An ordinary property is untouched by any of this.
    let decls = split_declarations("color: red /* c */ blue");
    assert_eq!(value(&decls, "color"), Some("red   blue"));
}

/// A `/*` that CSS does not see as a comment at all — inside a string, or
/// inside an unquoted `url(…)` — is kept literally in a custom property's
/// value too, same as it already is for an ordinary one. Neither is a
/// *comment* to preserve or trim; both are just text the value contains.
#[test]
fn a_custom_propertys_url_and_string_exemptions_match_an_ordinary_propertys() {
    let decls = split_declarations(r#"--x: "a /* not a comment */ b""#);
    assert_eq!(value(&decls, "--x"), Some(r#""a /* not a comment */ b""#));

    let decls = split_declarations("--bg: url(http://a/*b*/c.png)");
    assert_eq!(value(&decls, "--bg"), Some("url(http://a/*b*/c.png)"));
}

/// `!important` on a custom property is still detected across a dedup
/// collision, even though the stored value may carry a raw (unstripped)
/// comment the naive `is_important` Scanner was never meant to see.
#[test]
fn important_on_a_custom_property_survives_a_comment_and_a_collision() {
    let decls = split_declarations("--x: 1px /* c */ !important; --x: 2px");
    assert_eq!(value(&decls, "--x"), Some("1px /* c */ !important"));
}

/// A `\` escapes the byte after it outside a string as well as inside, so
/// `url(http://a/x\)y;z.png)` is one url-token and its `;` is not a
/// separator.
///
/// The escape used to be honoured by `unquoted_url_end` and not by
/// `Scanner` — one rule in two places, disagreeing, which is exactly what
/// this module exists to stop. Measured in Chrome 150: `background-image`
/// reads back `url("http://a/x)y;z.png")` with the `color: red` after it
/// intact (#706 review round, item 3).
#[test]
fn an_escaped_paren_inside_a_url_does_not_end_it() {
    let decls = split_declarations(r"background-image: url(http://a/x\)y;z.png); color: red");
    assert_eq!(names(&decls), ["background-image", "color"]);
    assert_eq!(
        value(&decls, "background-image"),
        Some(r"url(http://a/x\)y;z.png)")
    );
    assert_eq!(value(&decls, "color"), Some("red"));
}

/// `!important` is part of the value and survives a round trip, so a merge
/// cannot quietly demote a declaration the author marked.
#[test]
fn important_survives_a_round_trip() {
    let decls = split_declarations("color: red !important");
    assert_eq!(value(&decls, "color"), Some("red !important"));
    assert_eq!(serialize_declarations(&decls), "color: red !important");
}

/// A property declared twice collapses to the last value at the **last**
/// position, the way CSSOM does — measured in Chrome 150, where
/// `margin: 1px; color: red; gap: 2px; color: blue` has a `cssText` of
/// `margin: 1px; gap: 2px; color: blue;`.
///
/// Two other properties either side, because a two-element list gives the
/// same answer whichever position rule is in force. The position is what
/// makes this more than cosmetic: see
/// `rsx_style_prop::a_repeated_property_collapses_where_css_says_it_does`,
/// which asserts the computed `left` it decides.
#[test]
fn a_repeated_property_keeps_the_last_position_and_the_last_value() {
    let decls = split_declarations("a: 1; color: red; b: 2; color: blue");
    assert_eq!(names(&decls), ["a", "b", "color"]);
    assert_eq!(value(&decls, "color"), Some("blue"));
}

#[test]
fn a_part_with_no_colon_is_dropped() {
    let decls = split_declarations("color: red; nonsense; : 4px; gap: 4px");
    assert_eq!(names(&decls), ["color", "gap"]);
}

/// The other half of #722: `split_declarations_keeping_duplicates` is the
/// one case where this module deliberately does NOT collapse — every
/// declaration comes back, in order, duplicates and all, so a caller that
/// can hand the re-joined string to something validity-aware (Stylo, a
/// browser's CSSOM) gets to let *that* decide instead of this parser
/// guessing. Kills the mutant that has this function call
/// `split_declarations` instead of doing its own un-collapsed walk.
#[test]
fn keeping_duplicates_returns_every_declaration_uncollapsed() {
    let decls = split_declarations_keeping_duplicates("a: 1; color: red; b: 2; COLOR: blue");
    assert_eq!(names(&decls), ["a", "color", "b", "color"]);
    assert_eq!(decls[1].1, "red");
    assert_eq!(decls[3].1, "blue");
}

/// Case folding, comment stripping and the custom-property verbatim
/// recovery are shared with `split_declarations` — only the final
/// per-name collapse is skipped. If this regressed to a plain textual
/// split, a custom property's commented value would come back wrong.
#[test]
fn keeping_duplicates_still_normalises_names_and_keeps_custom_values_verbatim() {
    let decls = split_declarations_keeping_duplicates("--x: 1px /* c */ 2px; COLOR: red");
    assert_eq!(names(&decls), ["--x", "color"]);
    assert_eq!(decls[0].1, "1px /* c */ 2px");
}

/// Styles in the serialiser's own form, and near misses of it.
const CANONICAL_CORPUS: &[&str] = &[
    "color: red",
    "color: red; padding: 4px",
    "width: var(--rinch-spacing-md)",
    "--Foo: 1px; --foo: 2px",
    "background-image: url(\"data:image/svg+xml;base64,AA==\"); color: red",
    "content: \"a; b: c\"; gap: 2px",
    "color: red !important; gap: 2px",
    "color: red; color: blue",
    // Refused, though it round-trips: an empty value is left to the full
    // path, which costs only the allocation the reading saves.
    "color: ",
    // Near misses: each is not what the serialiser writes.
    "color: red;",
    "color: red;padding: 4px",
    "color: red;  padding: 4px",
    " color: red",
    "color:red",
    "color:  red",
    "color: red ",
    "COLOR: red",
    "color",
    ": red",
    "color: red; ; gap: 2px",
    "color: /* c */ red",
    "",
];

/// Whatever `canonical_declarations` accepts round-trips through the parser
/// and the serialiser unchanged, and reads as the parser's pairs; every near
/// miss in the corpus is refused (#3389).
#[test]
fn canonical_declarations_accepts_exactly_the_serialisers_form() {
    for &css in CANONICAL_CORPUS {
        let parsed = split_declarations_keeping_duplicates(css);
        let round_trip = !css.is_empty() && serialize_declarations(&parsed) == css;
        match canonical_declarations(css) {
            Some(decls) => {
                assert!(round_trip, "{css:?} was accepted but does not round-trip");
                let pairs: Vec<(String, String)> =
                    decls.map(|(k, v)| (k.to_string(), v.to_string())).collect();
                assert_eq!(pairs, parsed, "{css:?}");
            }
            // A sufficient reading: a refusal only sends the caller the long
            // way, so it is checked against the corpus's own split below.
            None => {}
        }
    }
    let accepted: Vec<&str> = CANONICAL_CORPUS
        .iter()
        .copied()
        .filter(|css| canonical_declarations(css).is_some())
        .collect();
    assert_eq!(
        accepted,
        CANONICAL_CORPUS[..8],
        "the first eight, and only those"
    );
}
