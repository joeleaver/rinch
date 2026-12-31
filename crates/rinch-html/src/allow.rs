//! An app's narrower allow-list ([`Policy::allow`](crate::Policy::allow)):
//! for a document whose format fixes what it may contain, such as a
//! protocol's message bodies, which name the elements and attributes a
//! client keeps.
//!
//! It only ever narrows. An element is kept when rinch's own list keeps it
//! *and* the app's names it; an attribute likewise. So an app that names
//! `script`, `onclick` or a `data-*` attribute rinch's DOM reads (`data-rid`,
//! `data-oninput`…) gets none of them: the safety of rinch's list does not
//! depend on the app's. Removing an element with everything inside it is
//! one thing an app adds, and removing never lets anything through.
//!
//! The other is **carrying** an attribute the format gives a meaning to
//! (OFSCP's `<img data-attachment="<id>">`) without letting it reach the DOM
//! as itself: it comes out renamed, [`CARRIED`]`<attribute>`, a name rinch's
//! DOM never reads, for the app to read back from the cleaned document.
//!
//! Only a carried value ever bears such a name. The rename is done on
//! ammonia's own output, after the cleaning, never before it: ammonia keeps
//! the attribute as itself on the elements named, and removes every
//! attribute the document wrote under a carried name, as it removes any
//! attribute it was not told to keep. Renaming before the cleaning would not
//! do: HTML does not always parse the same twice (a `<form>` in MathML can
//! turn text into elements on the second parse), so an attribute a first
//! parse never saw could reach ammonia's.

use std::borrow::Cow;
use std::collections::{HashMap, HashSet};

/// The prefix a carried attribute comes out under:
/// `data-attachment` on an `img` comes out as
/// `data-rinch-carried-data-attachment`.
pub const CARRIED: &str = "data-rinch-carried-";

/// The elements and attributes a document may keep, beyond which nothing
/// rinch's own list keeps survives.
///
/// Built with [`AllowList::new`] and its methods, so that a later rinch can
/// add to it:
///
/// ```
/// use rinch_html::AllowList;
///
/// let allow = AllowList::new()
///     .tags(["p", "a", "img"])
///     .attribute("a", "href")
///     .attribute("img", "alt")
///     .remove_with_content("iframe")
///     .carry("img", "data-attachment");
/// assert_eq!(allow.tags, ["p", "a", "img"]);
/// ```
#[derive(Debug, Clone, Default, PartialEq, Eq)]
#[non_exhaustive]
pub struct AllowList {
    /// Elements kept (lower-case names). Any other element is removed and
    /// what is inside it kept, unless [`removed_with_content`] names it.
    ///
    /// [`removed_with_content`]: AllowList::removed_with_content
    pub tags: Vec<String>,
    /// Attributes kept, as `(element, attribute)`. `"*"` for the element
    /// keeps the attribute on every kept element that rinch's own list keeps
    /// it on (so `("*", "href")` keeps `href` on `a` and nowhere else). Every
    /// other attribute is removed. A kept `href` or `src`, and a kept
    /// `style`, still go through the [`Policy`](crate::Policy)'s link and
    /// picture rules and rinch's style filter.
    pub attributes: Vec<(String, String)>,
    /// Elements removed together with everything inside them. `script`,
    /// `style` and `title` always are.
    pub removed_with_content: Vec<String>,
    /// Attributes carried through renamed, as `(element, attribute)`, `"*"`
    /// for the element meaning every kept element (see the module docs): on
    /// a kept element, `attribute` comes out as [`CARRIED`]`attribute`, its
    /// value as the document wrote it (escaped as every value is). It is
    /// never kept as itself, even where [`attributes`] names it too.
    ///
    /// Past the limits, where what is left comes out as one flat row, an
    /// inline element other than `a` and `img` (a `<span>`) is dropped for its
    /// text, and what it carried goes with it.
    ///
    /// An attribute the cleaner writes itself cannot be carried, and is
    /// left out of this list as if not named: `rel`, which rinch sets on
    /// every link. So is a name under the [`CARRIED`] prefix.
    ///
    /// [`attributes`]: AllowList::attributes
    pub carried: Vec<(String, String)>,
}

/// What rinch removes with its content whatever the app says.
const ALWAYS_REMOVED: &[&str] = &["script", "style", "title"];

/// Attributes the cleaner writes itself, which a document's value must not
/// stand in for: `rel` on links (`clean.rs` sets `link_rel`).
const WRITTEN_BY_THE_CLEANER: &[&str] = &["rel"];

impl AllowList {
    /// An empty list: no elements, no attributes. Each method adds to it.
    pub fn new() -> Self {
        Self::default()
    }

    /// Keep these elements (lower-case names).
    pub fn tags<I, S>(mut self, tags: I) -> Self
    where
        I: IntoIterator<Item = S>,
        S: Into<String>,
    {
        self.tags.extend(tags.into_iter().map(Into::into));
        self
    }

    /// Keep `attribute` on `element` (`"*"`: wherever rinch keeps it).
    pub fn attribute(mut self, element: impl Into<String>, attribute: impl Into<String>) -> Self {
        self.attributes.push((element.into(), attribute.into()));
        self
    }

    /// Remove `element` together with everything inside it.
    pub fn remove_with_content(mut self, element: impl Into<String>) -> Self {
        self.removed_with_content.push(element.into());
        self
    }

    /// Carry `attribute` on `element` (`"*"`: on every kept element) through
    /// renamed ([`AllowList::carried`]).
    pub fn carry(mut self, element: impl Into<String>, attribute: impl Into<String>) -> Self {
        self.carried.push((element.into(), attribute.into()));
        self
    }

    /// Narrow `builder`, set up with rinch's own list, to this one. `marks`
    /// are attributes rinch adds itself (the user sheet's), kept on every
    /// element.
    pub(crate) fn narrow<'a>(&'a self, builder: &mut ammonia::Builder<'a>, marks: &[&'a str]) {
        let removed: HashSet<&str> = ALWAYS_REMOVED
            .iter()
            .copied()
            .chain(self.removed_with_content.iter().map(String::as_str))
            .collect();

        let rinch_tags = builder.clone_tags();
        let tags: HashSet<&str> = self
            .tags
            .iter()
            .map(String::as_str)
            .filter(|t| rinch_tags.contains(t) && !removed.contains(t))
            .collect();

        let rinch_generic = builder.clone_generic_attributes();
        let rinch_tag_attributes = builder.clone_tag_attributes();
        let rinch_keeps = |tag: &str, attribute: &str| {
            rinch_generic.contains(attribute)
                || rinch_tag_attributes
                    .get(tag)
                    .is_some_and(|kept| kept.contains(attribute))
        };
        let mut generic: HashSet<&str> = marks.iter().copied().collect();
        let mut per_tag: HashMap<&str, HashSet<&str>> = HashMap::new();
        for (tag, attribute) in &self.attributes {
            let (tag, attribute) = (tag.as_str(), attribute.as_str());
            if tag == "*" {
                if rinch_generic.contains(attribute) {
                    generic.insert(attribute);
                } else {
                    for &kept in tags.iter().filter(|&&t| rinch_keeps(t, attribute)) {
                        per_tag.entry(kept).or_default().insert(attribute);
                    }
                }
            } else if tags.contains(tag) && rinch_keeps(tag, attribute) {
                per_tag.entry(tag).or_default().insert(attribute);
            }
        }
        // A carried attribute is kept as itself through the cleaning, then
        // renamed ([`carry`]) before rinch's DOM sees it.
        for (tag, attribute) in self.carried_attributes() {
            if tag == "*" {
                generic.insert(attribute);
            } else if tags.contains(tag) {
                per_tag.entry(tag).or_default().insert(attribute);
            }
        }

        builder
            .tags(tags)
            .clean_content_tags(removed)
            .generic_attributes(generic)
            .tag_attributes(per_tag);
    }

    /// The carried attributes, as `(element, attribute)`, leaving out any
    /// the cleaner writes itself and any named under the carried prefix (a
    /// name the cleaning must always remove).
    fn carried_attributes(&self) -> impl Iterator<Item = (&str, &str)> {
        self.carried
            .iter()
            .map(|(tag, attribute)| (tag.as_str(), attribute.as_str()))
            .filter(|(_, attribute)| {
                !attribute.starts_with(CARRIED) && !WRITTEN_BY_THE_CLEANER.contains(attribute)
            })
    }
}

/// `cleaned`, ammonia's output, with the carried attributes renamed. Borrowed
/// when nothing is carried.
///
/// It isn't parsed for that. Ammonia keeps no element whose text is raw, so
/// html5ever wrote every `<` in a text or a value as `&lt;`: each `<` is a tag,
/// ` name="value"` for each attribute, and no value holds a `"`.
pub(crate) fn carry<'a>(cleaned: &'a str, allow: &AllowList) -> Cow<'a, str> {
    let carried: Vec<_> = allow.carried_attributes().collect();
    if carried.is_empty() {
        return Cow::Borrowed(cleaned);
    }
    let mut out = String::with_capacity(cleaned.len());
    let mut rest = cleaned;
    while let Some(at) = rest.find('<') {
        let start = at + 1;
        let name = rest[start..].find([' ', '>']).unwrap_or(0);
        let tag = &rest[start..start + name];
        out.push_str(&rest[..start + name]);
        rest = &rest[start + name..];
        while let Some(attribute) = rest.strip_prefix(' ') {
            let Some((name, value)) = attribute.split_once("=\"") else {
                break;
            };
            let Some((value, after)) = value.split_once('"') else {
                break;
            };
            out.push(' ');
            if carried
                .iter()
                .any(|&(on, carried)| carried == name && (on == "*" || on == tag))
            {
                out.push_str(CARRIED);
            }
            out.extend([name, "=\"", value, "\""]);
            rest = after;
        }
    }
    out.push_str(rest);
    Cow::Owned(out)
}
