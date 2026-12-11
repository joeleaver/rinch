//! #3315: each component sheet's trigger classes cover it.
//!
//! A document parses a component sheet only once an element carries one of
//! the sheet's `TRIGGERS` (`rinch_components::styles::CATALOG`). That is sound
//! only while no rule in the sheet can match before then, so every selector
//! in it, as Stylo parses it, must require a class of one of those BEM
//! blocks (`ComponentSheet::block_of`); the sheet
//! may hold no rule that applies without matching an element (`@font-face`,
//! `@property`…); and its `@keyframes` may be used by no other sheet, which
//! could be installed without it.
//!
//! On a failure the message lists, for each sheet, a trigger list that
//! covers it: paste it into that sheet's module.

use rinch_components::styles::CATALOG;
use rinch_core::ComponentSheet;
use rinch_dom::css_audit::{SheetAudit, audit_sheet};

/// The blocks of the classes each selector requires.
fn required_blocks(classes: &[String]) -> Vec<&str> {
    classes
        .iter()
        .map(|c| ComponentSheet::block_of(c))
        .collect()
}

/// A small trigger list covering `audit`: for each selector not yet covered,
/// the block it requires that the most selectors require.
fn covering_triggers(audit: &SheetAudit) -> Vec<String> {
    let mut count = std::collections::HashMap::<&str, usize>::new();
    for s in &audit.selectors {
        for b in required_blocks(&s.required_classes) {
            *count.entry(b).or_default() += 1;
        }
    }
    let mut chosen: Vec<String> = Vec::new();
    for s in &audit.selectors {
        let blocks = required_blocks(&s.required_classes);
        if blocks.iter().any(|b| chosen.iter().any(|c| c == b)) {
            continue;
        }
        if let Some(best) = blocks
            .iter()
            .max_by_key(|b| (count[*b], std::cmp::Reverse(**b)))
        {
            chosen.push(best.to_string());
        }
    }
    chosen.sort();
    chosen
}

#[test]
fn every_selector_requires_a_trigger_class() {
    let mut wrong = Vec::new();
    let mut suggestions = Vec::new();
    for sheet in &CATALOG {
        let audit = audit_sheet(&(sheet.css)());
        assert!(
            !audit.selectors.is_empty(),
            "{}: no selectors parsed",
            sheet.name
        );
        let mut bad = false;
        for s in &audit.selectors {
            if s.required_classes.is_empty() {
                wrong.push(format!(
                    "{}: `{}` requires no class, so the sheet cannot wait for one",
                    sheet.name, s.selector
                ));
            } else if !required_blocks(&s.required_classes)
                .iter()
                .any(|b| sheet.triggers.contains(b))
            {
                wrong.push(format!(
                    "{}: `{}` requires no class of its trigger blocks (it requires {:?})",
                    sheet.name, s.selector, s.required_classes
                ));
                bad = true;
            }
        }
        for rule in &audit.unconditional_rules {
            wrong.push(format!("{}: {rule} applies without a match", sheet.name));
        }
        // A trigger no selector requires installs the sheet for nothing.
        for t in sheet.triggers {
            if !audit
                .selectors
                .iter()
                .any(|s| required_blocks(&s.required_classes).contains(t))
            {
                wrong.push(format!("{}: trigger `{t}` is in no selector", sheet.name));
                bad = true;
            }
        }
        if bad {
            suggestions.push(format!(
                "{}: pub const TRIGGERS: &[&str] = &{:?};",
                sheet.name,
                covering_triggers(&audit)
            ));
        }
    }
    assert!(
        wrong.is_empty(),
        "{}\n\ncovering lists:\n{}",
        wrong.join("\n"),
        suggestions.join("\n")
    );
}

#[test]
fn keyframes_are_used_only_by_their_own_sheet() {
    let texts: Vec<(&str, String)> = CATALOG.iter().map(|s| (s.name, (s.css)())).collect();
    let mut wrong = Vec::new();
    for (name, css) in &texts {
        for keyframes in audit_sheet(css).keyframes {
            for (other, other_css) in &texts {
                if other != name && other_css.contains(&keyframes) {
                    wrong.push(format!("`{keyframes}` of {name} is named in {other}"));
                }
            }
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

#[test]
fn every_sheet_has_a_distinct_name() {
    let mut names: Vec<&str> = CATALOG.iter().map(|s| s.name).collect();
    names.sort_unstable();
    names.dedup();
    assert_eq!(names.len(), CATALOG.len());
}
