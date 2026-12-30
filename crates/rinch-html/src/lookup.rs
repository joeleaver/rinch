//! What css-inline looks a selector's elements up by, for
//! [`work`](crate::work).
//!
//! css-inline doesn't try a selector on every element if its last compound
//! names an id, a class, a tag or an attribute: it keeps a list of elements
//! for each. Which list it takes depends on how the selector is written, so
//! nothing here guesses from the text: the selector is compiled by the same `selectors` crate, and [`Lookup::of`]
//! reads what comes out as css-inline 0.23 does. The lists are found by the
//! same hash of the name as css-inline's, so names that share a list there
//! share it here.
//!
//! **When you bump css-inline, compare [`Lookup::of`] with its
//! `selector_anchor` and `has_required_names`, [`key`] with its `name_key`,
//! and [`lists`] with how its `Sink` fills them.**

use std::fmt;
use std::hash::{Hash, Hasher};

use cssparser::{CowRcStr, ParseError, ToCss};
use html5ever::Namespace;
use rustc_hash::FxHasher;
use selectors::SelectorList;
use selectors::parser::{Component, ParseRelative, Selector, SelectorParseErrorKind};

use crate::depth::Kind;
use crate::matcher::{Name, PseudoElement, Value};

/// One of the lists css-inline keeps, or one this estimate adds.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub(crate) enum List {
    /// Every element.
    All,
    /// What is directly in the document (`:root`).
    Root,
    Id(u64),
    Class(u64),
    Tag(u64),
    /// The elements with a tag, whichever letters are capitals. Not one of
    /// css-inline's: it tries such a selector on all elements, but only these
    /// can match.
    AnyCase(u64),
    Attribute(u64),
}

/// A name as css-inline's lists are found by.
fn key(name: &str) -> u64 {
    let mut hasher = FxHasher::default();
    name.as_bytes().hash(&mut hasher);
    hasher.finish()
}

/// The lists an element is in, sorted, each as often as it is in it: a class
/// written twice counts twice.
pub(crate) fn lists(kind: &Kind) -> Vec<List> {
    let Kind::Element { name, attrs, .. } = kind else {
        return Vec::new();
    };
    let mut lists = vec![
        List::All,
        List::Tag(key(&name.local)),
        List::AnyCase(key(&name.local.to_ascii_lowercase())),
    ];
    for a in attrs {
        lists.push(List::Attribute(key(&a.name.local)));
        match &*a.name.local {
            "id" => lists.push(List::Id(key(&a.value))),
            "class" => {
                let classes = a.value.split_ascii_whitespace();
                lists.extend(classes.map(|class| List::Class(key(class))));
            }
            _ => {}
        }
    }
    lists.sort_unstable();
    lists
}

/// Where css-inline looks for the elements a selector matches.
#[derive(Debug)]
pub(crate) struct Lookup {
    /// The elements it is tried on.
    pub(crate) tried: List,
    /// Those of them it can match.
    pub(crate) matched: List,
    /// It is left out before it is tried unless one list of each two has an
    /// element.
    pub(crate) needs: Vec<[List; 2]>,
}

impl Lookup {
    /// `None` for a selector that isn't tried at all: it doesn't compile, or
    /// asks for what no document's element is (`:hover`).
    pub(crate) fn of(selector: &str) -> Option<Self> {
        let mut css = cssparser::Parser::new(selector);
        let list = SelectorList::parse(&Css, &mut css, ParseRelative::No).ok()?;
        match list.slice() {
            [one] => Self::of_one(one),
            _ => Some(Self {
                tried: List::All,
                matched: List::All,
                needs: Vec::new(),
            }),
        }
    }

    fn of_one(selector: &Selector<Sheet>) -> Option<Self> {
        let mut needs = Vec::new();
        for component in selector.iter_raw_match_order() {
            match component {
                Component::ID(id) => needs.push([List::Id(key(id)); 2]),
                Component::Class(class) => needs.push([List::Class(key(class)); 2]),
                Component::LocalName(tag) => {
                    needs.push([&tag.name, &tag.lower_name].map(|name| List::Tag(key(name))));
                }
                Component::NonTSPseudoClass(PseudoClass::Never) => return None,
                _ => {}
            }
        }
        let (mut list, mut attribute, mut any_case) = (None, None, None);
        for component in selector.iter_raw_match_order() {
            match component {
                Component::Combinator(_) => break,
                Component::Root => {
                    list = Some(List::Root);
                    break;
                }
                Component::ID(id) => {
                    list.get_or_insert(List::Id(key(id)));
                }
                Component::Class(class) => {
                    list.get_or_insert(List::Class(key(class)));
                }
                Component::LocalName(tag) if tag.name == tag.lower_name => {
                    list.get_or_insert(List::Tag(key(&tag.name)));
                }
                Component::LocalName(tag) => {
                    any_case = Some(List::AnyCase(key(&tag.lower_name)));
                }
                Component::AttributeInNoNamespace { local_name, .. } => {
                    attribute.get_or_insert(local_name);
                }
                Component::AttributeInNoNamespaceExists {
                    local_name,
                    local_name_lower,
                } if local_name == local_name_lower => {
                    attribute.get_or_insert(local_name);
                }
                _ => {}
            }
        }
        let tried = list
            .or(attribute.map(|name| List::Attribute(key(name))))
            .unwrap_or(List::All);
        let matched = match any_case {
            Some(tag) if tried == List::All => tag,
            _ => tried,
        };
        Some(Self {
            tried,
            matched,
            needs,
        })
    }
}

/// Compiles what css-inline compiles.
struct Css;

impl<'i> selectors::Parser<'i> for Css {
    type Impl = Sheet;
    type Error = SelectorParseErrorKind;

    fn parse_non_ts_pseudo_class(
        &self,
        name: CowRcStr<'i>,
    ) -> Result<PseudoClass, ParseError<SelectorParseErrorKind>> {
        match &*name.to_ascii_lowercase() {
            "any-link" | "link" => Ok(PseudoClass::Link),
            "visited" | "active" | "focus" | "hover" | "enabled" | "disabled" | "checked"
            | "indeterminate" => Ok(PseudoClass::Never),
            _ => Err(ParseError::custom(
                SelectorParseErrorKind::UnsupportedPseudoClassOrElement,
            )),
        }
    }
}

/// The pseudo-classes css-inline knows beyond the structural ones.
#[derive(Debug, Clone, PartialEq, Eq)]
enum PseudoClass {
    Link,
    /// One that no element of a document matches.
    Never,
}

impl ToCss for PseudoClass {
    fn to_css<W: fmt::Write>(&self, dest: &mut W) -> fmt::Result {
        dest.write_str(match self {
            Self::Link => ":link",
            Self::Never => ":hover",
        })
    }
}

impl selectors::parser::NonTSPseudoClass for PseudoClass {
    fn is_active_or_hover(&self) -> bool {
        *self == Self::Never
    }
    fn is_user_action_state(&self) -> bool {
        *self == Self::Never
    }
}

#[derive(Debug, Clone)]
struct Sheet;

impl selectors::SelectorImpl for Sheet {
    type ExtraMatchingData<'a> = std::marker::PhantomData<&'a ()>;
    type AttrValue = Value;
    type Identifier = Name;
    type LocalName = Name;
    type NamespaceUrl = Namespace;
    type NamespacePrefix = Name;
    type BorrowedNamespaceUrl = Namespace;
    type BorrowedLocalName = Name;
    type NonTSPseudoClass = PseudoClass;
    type PseudoElement = PseudoElement;
}

#[cfg(test)]
mod tests {
    use super::{List, Lookup, key};

    /// As css-inline's own tests have it.
    #[test]
    fn a_selector_is_looked_up_as_css_inline_does() {
        let tag = |name| List::Tag(key(name));
        let class = |name| List::Class(key(name));
        let attribute = |name| List::Attribute(key(name));
        for (selector, tried) in [
            ("div > p", tag("p")),
            ("div#a.b", tag("div")),
            ("#a.b", List::Id(key("a"))),
            ("DIV.item", class("item")),
            (".Item", class("Item")),
            ("\\70", tag("p")),
            ("*|p", tag("p")),
            ("P", List::All),
            ("\\50", List::All),
            ("linearGradient", List::All),
            ("*", List::All),
            ("[data-x] *", List::All),
            ("[hidden]", attribute("hidden")),
            ("[Hidden]", List::All),
            ("[data-x]#a", List::Id(key("a"))),
            ("p:root", List::Root),
        ] {
            assert_eq!(Lookup::of(selector).unwrap().tried, tried, "{selector}");
        }
        assert_eq!(Lookup::of("P").unwrap().matched, List::AnyCase(key("p")));
        for never in ["a:hover", "p::before", "p,", "x|p"] {
            assert!(Lookup::of(never).is_none(), "{never}");
        }
    }
}
