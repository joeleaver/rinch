//! Which tag names are **SVG content** (#688, #3274).
//!
//! rinch carries no element namespace, so "is this element SVG?" is answered
//! from its tag name. Two places ask: `rinch-dom` folds HTML attribute names
//! and keeps SVG ones as written (`attr_name.rs`), and `rsx!`'s transparent
//! wrappers pick `<g>` over `<div style="display:contents">` under an SVG
//! parent (`contents_wrapper.rs`). One list serves both.

/// Whether an element with this tag name is **SVG content**, and therefore has
/// case-**sensitive** attribute names (`rinch-dom`'s `attr_name`, #688) and
/// takes an SVG `<g>`, not an HTML `<div>`, as a transparent wrapper
/// ([`create_contents_wrapper`](super::create_contents_wrapper), #3274).
///
/// Exact match, not case-insensitive: these are the canonical SVG spellings,
/// which is what `rsx!` validates against (`rinch-macros`' `SVG_TAGS`) and what
/// an HTML parser produces after its own name adjustment.
///
/// **Four SVG element names are deliberately absent** — `a`, `script`, `style`
/// and `title`. Each is also an HTML element name, rinch has no namespace to
/// tell the two apart, and the HTML reading is overwhelmingly the likely one
/// (`<a ID="x">` is real markup; an `<a>` inside an `<svg>` is rare).
///
/// For **three** of them the choice is free: SVG's `script`, `style` and
/// `title` carry no camelCase attribute, so folding their names changes no
/// spelling that matters. **`a` is not free**, and saying otherwise would be a
/// convenient falsehood: SVG's conditional-processing attributes
/// `requiredExtensions` and `systemLanguage` apply to `<a>` along with every
/// other container element, and inside an `<svg>` this folds them to
/// `requiredextensions` / `systemlanguage`. It costs nothing *today* — nothing
/// in the workspace reads either name, and `paint/svg.rs`'s child dispatch
/// handles `path`, `rect`, `circle`, `line`, `polyline` and `polygon` and drops
/// everything else (`a` included) through a `_ => {}` arm — but it is a real
/// deviation to weigh again if conditional processing ever arrives, not an
/// absence of one.
///
/// `foreignObject` **is** here — the element itself is SVG — but its HTML
/// descendants are not, and they fall out correctly without a special case,
/// because their own tags are HTML ones.
#[inline]
pub fn is_svg_content_tag(tag: &str) -> bool {
    may_be_svg_content(tag.as_bytes()) && SVG_CONTENT_TAGS.binary_search(&tag).is_ok()
}

/// Whether some name of [`SVG_CONTENT_TAGS`] has `tag`'s length and first
/// letter. Damage asks [`is_svg_content_tag`] of every box it measures, and
/// this answers for most HTML ones (`div`, `p`, `button`) without the search.
#[inline]
fn may_be_svg_content(tag: &[u8]) -> bool {
    match (tag.first(), FIRST_LETTERS.get(tag.len())) {
        (Some(first), Some(letters)) => letters & (1 << (first & 63)) != 0,
        _ => false,
    }
}

/// By length, the first letters of the names in [`SVG_CONTENT_TAGS`]: bit
/// `letter & 63`, which no two ASCII letters share.
const FIRST_LETTERS: [u64; LONGEST + 1] = {
    let mut letters = [0; LONGEST + 1];
    let mut i = 0;
    while i < SVG_CONTENT_TAGS.len() {
        let tag = SVG_CONTENT_TAGS[i].as_bytes();
        letters[tag.len()] |= 1 << (tag[0] & 63);
        i += 1;
    }
    letters
};

/// The length of the longest name in [`SVG_CONTENT_TAGS`]; one longer fails
/// the build of [`FIRST_LETTERS`].
const LONGEST: usize = "feComponentTransfer".len();

/// The SVG element names, minus the four that collide with HTML — see
/// [`is_svg_content_tag`]. Sorted by ASCII order (uppercase sorts *before*
/// lowercase, so `feBlend` precedes `feColorMatrix`), which
/// `svg_content_tags_are_sorted` pins for the `binary_search`.
pub const SVG_CONTENT_TAGS: &[&str] = &[
    "animate",
    "animateMotion",
    "animateTransform",
    "circle",
    "clipPath",
    "defs",
    "desc",
    "discard",
    "ellipse",
    "feBlend",
    "feColorMatrix",
    "feComponentTransfer",
    "feComposite",
    "feConvolveMatrix",
    "feDiffuseLighting",
    "feDisplacementMap",
    "feDistantLight",
    "feDropShadow",
    "feFlood",
    "feFuncA",
    "feFuncB",
    "feFuncG",
    "feFuncR",
    "feGaussianBlur",
    "feImage",
    "feMerge",
    "feMergeNode",
    "feMorphology",
    "feOffset",
    "fePointLight",
    "feSpecularLighting",
    "feSpotLight",
    "feTile",
    "feTurbulence",
    "filter",
    "foreignObject",
    "g",
    "hatch",
    "hatchpath",
    "image",
    "line",
    "linearGradient",
    "marker",
    "mask",
    "metadata",
    "mpath",
    "path",
    "pattern",
    "polygon",
    "polyline",
    "radialGradient",
    "rect",
    "set",
    "stop",
    "svg",
    "switch",
    "symbol",
    "text",
    "textPath",
    "tspan",
    "use",
    "view",
];

#[cfg(test)]
mod tests {
    use super::*;

    /// `binary_search` is only a search on a sorted slice, and the ordering
    /// that matters here is ASCII's, where `feBlend` < `feColorMatrix` because
    /// `B` < `C` and `linearGradient` sorts after `line` because a prefix comes
    /// first. A hand-maintained list is exactly where that goes wrong.
    #[test]
    fn svg_content_tags_are_sorted() {
        let mut sorted = SVG_CONTENT_TAGS.to_vec();
        sorted.sort_unstable();
        assert_eq!(SVG_CONTENT_TAGS, sorted.as_slice());
        let mut deduped = sorted.clone();
        deduped.dedup();
        assert_eq!(sorted, deduped, "no duplicates");
    }

    /// The four names left out, and the reason they are left out: each is an
    /// HTML element name too. This is a transcription pin — if one is ever
    /// added, this test is where the trade-off has to be re-argued.
    ///
    /// The trade-off is **not** uniform across the four, and `a` is the one
    /// that costs something: SVG's `requiredExtensions` / `systemLanguage`
    /// apply to it, so inside an `<svg>` those two names fold. Nothing reads
    /// them and the SVG painter never descends into an `<a>`, so it is inert
    /// rather than free — see [`is_svg_content_tag`].
    #[test]
    fn the_html_ambiguous_svg_names_are_absent() {
        for name in ["a", "script", "style", "title"] {
            assert!(
                !is_svg_content_tag(name),
                "{name} is an HTML element name as well; see is_svg_content_tag"
            );
        }
    }
}
