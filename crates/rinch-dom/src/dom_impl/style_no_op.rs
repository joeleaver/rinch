//! [`write_leaves_style_as_is`]: whether a `set_styles` write would leave the
//! inline style as it is, told without the merge (#3389).

use rinch_core::dom::canonical_declarations;

use super::longhands::{Longhands, declarations_overlap};

/// Whether writing `properties` over the inline style `existing` leaves it
/// exactly as it is, decided without the merge's allocations (#3389): a
/// sufficient test, so `false` only means "merge and compare".
///
/// It holds when `existing` is in the merge's own serialised form
/// ([`canonical_declarations`]: re-joining it changes nothing), no property in
/// it repeats (the duplicate collapse would rewrite it), none is `!important`
/// (a write can expand one into longhands), and each written property is
/// already declared with exactly the value written, with no later
/// declaration covering it (which would move it to the end). Then every
/// write the merge makes puts back what was there.
///
/// That is a reactive style shorthand re-running with the value it already
/// wrote — `div { w: {|| …} }` — which otherwise split, collapsed and
/// re-serialised the whole attribute only to find it unchanged.
pub(super) fn write_leaves_style_as_is(existing: &str, properties: &[(&str, &str)]) -> bool {
    // Cheapest refusals first: this runs before every `set_styles` merge, and
    // most writes change a value (a drag moving `left`), which the plain
    // search refuses without reading the attribute's structure.
    if existing.contains('!')
        || !properties
            .iter()
            .all(|&(_, value)| existing.contains(value))
    {
        return false;
    }
    let Some(decls) = canonical_declarations(existing) else {
        return false;
    };
    // The merge's name rule (`normalize_property_name`) against names the
    // canonical form already holds normalised.
    let names = |property: &str, name: &str| {
        if property.starts_with("--") {
            name == property
        } else {
            name.eq_ignore_ascii_case(property)
        }
    };
    let held_as_written = properties.iter().all(|&(property, value)| {
        decls
            .clone()
            .find(|&(name, _)| names(property, name))
            .is_some_and(|(_, held)| held == value)
    });
    if !held_as_written {
        return false;
    }
    let repeats = decls
        .clone()
        .enumerate()
        .any(|(i, (name, _))| decls.clone().skip(i + 1).any(|(k, _)| k == name));
    if repeats {
        return false;
    }
    properties.iter().all(|&(property, _)| {
        let mut rest = decls
            .clone()
            .skip_while(|&(name, _)| !names(property, name));
        let Some((name, _)) = rest.next() else {
            return false;
        };
        let written = Longhands::of(name);
        rest.all(|(k, _)| !declarations_overlap(written, Longhands::of(k)))
    })
}

#[cfg(test)]
mod tests {
    use rinch_core::dom::{DomContent, DomTree};

    use super::write_leaves_style_as_is;
    use crate::RinchDocument;

    /// Inline styles: the serialiser's own form, and each thing that makes a
    /// write rewrite the attribute (a repeat, an `!important`, a later
    /// shorthand covering the property, another spelling).
    const STYLES: &[&str] = &[
        "width: var(--rinch-spacing-md)",
        "color: red; padding: 4px",
        "padding: 4px; color: red",
        "left: 10px; inset: 0",
        "inset: 0; left: 10px",
        "margin-top: 2px; margin: 0",
        "left: 10px; inset-inline-start: 3px",
        "color: red; color: blue",
        "color: red !important; padding: 4px",
        "inset: 0 !important; left: 10px",
        "--Foo: 1px; --foo: 2px",
        "color:red",
        "color: red;",
        "COLOR: red",
        "color: /* c */ red",
        "content: \"a; b: c\"; color: red",
        "background-image: url(data:image/png;base64,AA==); color: red",
        "font-family: \"A\\\"B\"; color: red",
        "--gap: 1px  2px; color: red",
        "--gap: calc( 1px + 2px ); color: red",
    ];

    /// Writes, each against every style.
    const WRITES: &[&[(&str, &str)]] = &[
        &[("width", "var(--rinch-spacing-md)")],
        &[("color", "red")],
        &[("COLOR", "red")],
        &[("color", "red"), ("padding", "4px")],
        &[("padding", "4px")],
        &[("left", "10px")],
        &[("margin-top", "2px")],
        &[("--Foo", "1px")],
        &[("--foo", "1px")],
        &[("color", " red")],
        &[("color", "blue")],
        &[("content", "\"a; b: c\"")],
        &[("--gap", "1px  2px")],
        &[("--gap", "calc( 1px + 2px )")],
    ];

    /// The test is sound: wherever it answers that a write leaves the style
    /// as it is, the merge it stands in for leaves exactly that string. And
    /// it answers so for the shapes a re-running binding produces.
    #[test]
    fn it_is_true_only_where_the_merge_changes_nothing() {
        let mut doc = RinchDocument::new();
        let node = doc.create_element("div");
        let mut skipped = Vec::new();
        for &style in STYLES {
            doc.set_attribute(node, "style", style);
            for &write in WRITES {
                if !write_leaves_style_as_is(style, write) {
                    continue;
                }
                assert_eq!(
                    doc.merged_inline_style(node.0, write),
                    style,
                    "{write:?} over {style:?} was taken for a no-op"
                );
                skipped.push((style, write[0].0));
            }
        }
        // The positive control: the common re-runs are recognised.
        for expected in [
            ("width: var(--rinch-spacing-md)", "width"),
            ("color: red; padding: 4px", "color"),
            ("color: red; padding: 4px", "padding"),
            ("color: red; padding: 4px", "COLOR"),
            ("inset: 0; left: 10px", "left"),
            ("--Foo: 1px; --foo: 2px", "--Foo"),
            ("content: \"a; b: c\"; color: red", "content"),
            ("content: \"a; b: c\"; color: red", "color"),
            (
                "background-image: url(data:image/png;base64,AA==); color: red",
                "color",
            ),
            ("font-family: \"A\\\"B\"; color: red", "color"),
            ("--gap: calc( 1px + 2px ); color: red", "--gap"),
        ] {
            assert!(skipped.contains(&expected), "{expected:?} not recognised");
        }
        // And refused where the merge would move or rewrite something.
        for refused in [
            ("left: 10px; inset: 0", "left"),
            ("margin-top: 2px; margin: 0", "margin-top"),
            ("left: 10px; inset-inline-start: 3px", "left"),
            ("color: red; color: blue", "color"),
            ("color: red !important; padding: 4px", "padding"),
            ("color:red", "color"),
            ("--Foo: 1px; --foo: 2px", "--foo"),
        ] {
            assert!(!skipped.contains(&refused), "{refused:?} taken for a no-op");
        }
    }
}
