//! What a stylesheet's selectors require, as Stylo parses them (#3315).
//!
//! A component sheet is installed only once an element carries one of its
//! trigger classes ([`rinch_core::ComponentSheet::triggers`]). That is sound
//! only if no rule in the sheet can match before then: every selector must
//! require one of those classes. This module answers what each selector
//! requires, so a test can hold every catalog entry to it.

use servo_arc::Arc as ServoArc;
use style::context::QuirksMode;
use style::media_queries::MediaList;
use style::shared_lock::{SharedRwLock, SharedRwLockReadGuard};
use style::stylesheets::{AllowImportRules, CssRule, Origin, Stylesheet};

/// One selector of a sheet and the classes it requires.
#[derive(Debug, Clone)]
pub struct SelectorAudit {
    /// The selector, serialized.
    pub selector: String,
    /// The classes an element (the subject or one the selector's combinators
    /// reach) must carry for the selector to match: its classes outside any
    /// functional pseudo-class (`:not()`, `:is()`, `:where()`, `:has()`…),
    /// and for a nested rule its parent rule's as well. Empty means the
    /// selector can match with no class anywhere in the document.
    pub required_classes: Vec<String>,
}

/// What a sheet holds, as far as installing it on demand is concerned.
#[derive(Debug, Clone, Default)]
pub struct SheetAudit {
    /// Every style rule's selectors, nested rules included.
    pub selectors: Vec<SelectorAudit>,
    /// The names of the sheet's `@keyframes` rules.
    pub keyframes: Vec<String>,
    /// Rules that apply without matching an element (`@font-face`,
    /// `@property`, `@counter-style`, `@import`, …): a sheet holding one is
    /// not safe to install on demand. Each is named by its kind.
    pub unconditional_rules: Vec<String>,
}

/// Parse `css` as an author sheet and audit it.
pub fn audit_sheet(css: &str) -> SheetAudit {
    let lock = SharedRwLock::new();
    let media = ServoArc::new(lock.wrap(MediaList::empty()));
    let sheet = Stylesheet::from_str(
        css,
        crate::layout::BLANK_URL_DATA.clone(),
        Origin::Author,
        media,
        lock.clone(),
        None,
        None,
        QuirksMode::NoQuirks,
        AllowImportRules::Yes,
    );
    let guard = lock.read();
    let mut audit = SheetAudit::default();
    walk(
        sheet.contents.read_with(&guard).rules(&guard),
        &guard,
        &[],
        &mut audit,
    );
    audit
}

fn walk(
    rules: &[CssRule],
    guard: &SharedRwLockReadGuard,
    parent_classes: &[String],
    audit: &mut SheetAudit,
) {
    use style::shared_lock::ToCssWithGuard;
    for rule in rules {
        match rule {
            CssRule::Style(locked) => {
                let style = locked.read_with(guard);
                for selector in style.selectors.slice() {
                    let mut required = parent_classes.to_vec();
                    for class in required_classes(selector) {
                        if !required.contains(&class) {
                            required.push(class);
                        }
                    }
                    audit.selectors.push(SelectorAudit {
                        selector: cssparser::ToCss::to_css_string(selector),
                        required_classes: required,
                    });
                }
                // A nested rule matches only where its parent does, so it
                // requires the parent's classes too. With several parent
                // selectors only the classes they all require are certain.
                let shared = shared_classes(style.selectors.slice(), parent_classes);
                if let Some(nested) = &style.rules {
                    walk(nested.read_with(guard).0.as_slice(), guard, &shared, audit);
                }
            }
            CssRule::Keyframes(locked) => {
                audit
                    .keyframes
                    .push(locked.read_with(guard).name.as_atom().to_string());
            }
            CssRule::Media(_)
            | CssRule::Supports(_)
            | CssRule::Container(_)
            | CssRule::LayerBlock(_)
            | CssRule::Scope(_)
            | CssRule::StartingStyle(_)
            | CssRule::Document(_) => walk(rule.children(guard), guard, parent_classes, audit),
            CssRule::LayerStatement(_) | CssRule::Namespace(_) => {}
            other => {
                let text = other.to_css_string(guard);
                let kind = text
                    .split(['{', ' '])
                    .next()
                    .unwrap_or_default()
                    .to_string();
                audit.unconditional_rules.push(kind);
            }
        }
    }
}

/// The classes `selector` requires outside functional pseudo-classes.
fn required_classes(
    selector: &selectors::parser::Selector<style::selector_parser::SelectorImpl>,
) -> Vec<String> {
    use selectors::parser::Component;
    let mut out: Vec<String> = Vec::new();
    for component in selector.iter_raw_match_order() {
        if let Component::Class(atom) = component {
            let name = atom.to_string();
            if !out.contains(&name) {
                out.push(name);
            }
        }
    }
    out
}

/// The classes every one of `selectors` requires, with `parent` added.
fn shared_classes(
    selectors: &[selectors::parser::Selector<style::selector_parser::SelectorImpl>],
    parent: &[String],
) -> Vec<String> {
    let mut iter = selectors.iter().map(required_classes);
    let mut shared = iter.next().unwrap_or_default();
    for classes in iter {
        shared.retain(|c| classes.contains(c));
    }
    let mut out = parent.to_vec();
    for class in shared {
        if !out.contains(&class) {
            out.push(class);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn negated_and_functional_classes_are_not_required() {
        let audit = audit_sheet(
            ".a .b:not(.c) {} :is(.d, .e) {} [data-x]:where(.f) {} .g { & .h {} } \
             @media (min-width: 1px) { .i {} } @keyframes spin {} @font-face { font-family: x; }",
        );
        let got: Vec<(String, Vec<String>)> = audit
            .selectors
            .iter()
            .map(|s| (s.selector.clone(), s.required_classes.clone()))
            .collect();
        let req = |sel: &str| {
            got.iter()
                .find(|(s, _)| s == sel)
                .unwrap_or_else(|| panic!("no {sel} in {got:?}"))
                .1
                .clone()
        };
        let mut ab = req(".a .b:not(.c)");
        ab.sort();
        assert_eq!(ab, ["a", "b"]);
        assert!(req(":is(.d, .e)").is_empty());
        assert!(req("[data-x]:where(.f)").is_empty());
        assert_eq!(req(".g"), ["g"]);
        let mut nested = req("& .h");
        nested.sort();
        assert_eq!(nested, ["g", "h"]);
        assert_eq!(req(".i"), ["i"]);
        assert_eq!(audit.keyframes, ["spin"]);
        assert_eq!(audit.unconditional_rules, ["@font-face"]);
    }
}
