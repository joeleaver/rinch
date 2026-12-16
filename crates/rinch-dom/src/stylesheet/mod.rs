//! CSS stylesheet for class-based styling.
//!
//! Parses a subset of CSS (class selectors, `:root` variables) and resolves
//! class attributes to property maps. Supports `var(--name)` resolution and
//! `rem` to `px` conversion.
//!
//! Uses Mozilla's `cssparser` for tokenization and rule parsing, and the
//! `selectors` crate for proper selector parsing and matching.

mod parser;
pub mod selector_impl;
mod var_resolution;

pub use selector_impl::*;
pub use var_resolution::{compute_merged_styles, compute_merged_styles_with_state};

use std::collections::HashMap;

use cssparser::{Parser, StyleSheetParser};

use selectors::context::{
    MatchingContext, MatchingForInvalidation, MatchingMode, NeedsSelectorFlags, QuirksMode,
    SelectorCaches,
};
use selectors::matching::matches_selector_list;
use selectors::parser::{ParseRelative, SelectorList};

use parser::RinchRuleParser;
use selector_impl::RinchSelectorParser;

// ---------------------------------------------------------------------------
// Public types
// ---------------------------------------------------------------------------

/// A parsed CSS rule: selectors + property map.
#[derive(Debug, Clone)]
pub struct CssRule {
    /// The raw selector text (kept for :root detection and debugging).
    pub selector_text: String,
    /// Parsed selector list from the selectors crate.
    pub selectors: Option<SelectorList<RinchSelectorImpl>>,
    /// Property name -> (value, is_important).
    pub properties: HashMap<String, (String, bool)>,
}

/// A stylesheet that stores CSS rules and variables.
#[derive(Debug, Clone)]
pub struct Stylesheet {
    /// CSS rules in source order.
    pub rules: Vec<CssRule>,
    /// CSS custom properties from `:root` blocks.
    pub variables: HashMap<String, String>,
}

impl Default for Stylesheet {
    fn default() -> Self {
        Self::new()
    }
}

impl Stylesheet {
    /// Create an empty stylesheet.
    pub fn new() -> Self {
        Self {
            rules: Vec::new(),
            variables: HashMap::new(),
        }
    }

    /// Parse a CSS string and return a new Stylesheet.
    pub fn parse(css: &str) -> Self {
        let mut stylesheet = Self::new();
        stylesheet.add_css(css);
        stylesheet
    }

    /// Parse CSS and merge into this stylesheet.
    pub fn add_css(&mut self, css: &str) {
        let css = css.trim();
        if css.is_empty() {
            return;
        }

        let mut parser = Parser::new(css);
        let mut rule_parser = RinchRuleParser;

        for result in StyleSheetParser::new(&mut parser, &mut rule_parser) {
            let rule = match result {
                Ok(r) => r,
                Err(_) => continue,
            };

            if rule.properties.is_empty() {
                continue;
            }

            // Handle :root selector — extract variables
            if rule.selector_text.trim() == ":root" {
                for (k, (v, _)) in &rule.properties {
                    if k.starts_with("--") {
                        self.variables.insert(k.clone(), v.clone());
                    }
                }
                continue;
            }

            // Try to parse selector with the selectors crate
            let selector_text = rule.selector_text.clone();
            let parsed = {
                let mut sel_parser = Parser::new(&selector_text);
                SelectorList::parse(&RinchSelectorParser, &mut sel_parser, ParseRelative::No).ok()
            };

            if parsed.is_none() {
                tracing::warn!("Failed to parse selector: {:?}", selector_text);
                // Still store the rule without parsed selectors for debugging
                continue;
            }

            self.rules.push(CssRule {
                selector_text,
                selectors: parsed,
                properties: rule.properties,
            });
        }
    }

    /// Recursively resolve `var(--name)` references in a value.
    /// Returns the resolved value. Handles cycles via max depth.
    pub fn resolve_var(&self, value: &str) -> String {
        self.resolve_var_depth(value, 0)
    }

    fn resolve_var_depth(&self, value: &str, depth: usize) -> String {
        if depth > 10 || !value.contains("var(") {
            return value.to_string();
        }

        let mut result = String::with_capacity(value.len());
        let mut remaining = value;

        while let Some(start) = remaining.find("var(") {
            result.push_str(&remaining[..start]);
            let after_var = &remaining[start + 4..];

            // Find matching closing paren, handling nested parens
            let mut depth_paren = 1;
            let mut end = 0;
            for (i, ch) in after_var.char_indices() {
                match ch {
                    '(' => depth_paren += 1,
                    ')' => {
                        depth_paren -= 1;
                        if depth_paren == 0 {
                            end = i;
                            break;
                        }
                    }
                    _ => {}
                }
            }

            if depth_paren != 0 {
                // Malformed — just append the rest
                result.push_str(&remaining[start..]);
                return result;
            }

            let inner = &after_var[..end].trim();
            // inner might be `--name` or `--name, fallback`
            let (var_name, fallback) = if let Some(comma_pos) = inner.find(',') {
                (
                    inner[..comma_pos].trim(),
                    Some(inner[comma_pos + 1..].trim()),
                )
            } else {
                (*inner, None)
            };

            if let Some(resolved) = self.variables.get(var_name) {
                let resolved = self.resolve_var_depth(resolved, depth + 1);
                result.push_str(&resolved);
            } else if let Some(fb) = fallback {
                let resolved = self.resolve_var_depth(fb, depth + 1);
                result.push_str(&resolved);
            } else {
                // Unresolved, keep original
                result.push_str(&remaining[start..start + 4 + end + 1]);
            }

            remaining = &after_var[end + 1..];
        }

        result.push_str(remaining);
        result
    }

    /// Convert `rem` units to `px` (1rem = 16px) in potentially compound values.
    pub fn resolve_unit(value: &str) -> String {
        let value = value.trim();
        // Quick check — if no 'rem' anywhere, return as-is
        if !value.contains("rem") {
            return value.to_string();
        }
        // Split on whitespace, convert each part
        let parts: Vec<String> = value
            .split_whitespace()
            .map(|part| {
                if let Some(rem_str) = part.strip_suffix("rem")
                    && let Ok(num) = rem_str.parse::<f64>()
                {
                    return format!("{}px", num * 16.0);
                }
                part.to_string()
            })
            .collect();
        parts.join(" ")
    }

    /// Re-parse CSS and update only `:root` variables (no rule duplication).
    /// Use this when theme CSS changes at runtime to update CSS custom properties
    /// without re-adding all the non-`:root` rules.
    pub fn update_variables_from_css(&mut self, css: &str) {
        let css = css.trim();
        if css.is_empty() {
            return;
        }

        self.variables.clear();

        let mut parser = Parser::new(css);
        let mut rule_parser = RinchRuleParser;

        for result in StyleSheetParser::new(&mut parser, &mut rule_parser) {
            let rule = match result {
                Ok(r) => r,
                Err(_) => continue,
            };
            if rule.selector_text.trim() == ":root" {
                for (k, (v, _)) in &rule.properties {
                    if k.starts_with("--") {
                        self.variables.insert(k.clone(), v.clone());
                    }
                }
            }
        }
    }

    /// Resolve all units in a value: var() first, then rem.
    /// Viewport units (vh/vw) are left as-is for the layout engine to resolve.
    pub fn resolve_value(&self, value: &str) -> String {
        let resolved = self.resolve_var(value);
        Self::resolve_unit(&resolved)
    }

    /// Match a space-separated class string against all rules.
    /// Returns merged properties (later rules override earlier ones).
    /// Compound selectors `.a.b` only match if all classes are present.
    /// Respects !important: an !important value won't be overridden by a non-!important value.
    pub fn match_classes(&self, class_attr: &str) -> HashMap<String, (String, bool)> {
        self.match_classes_with_tag(class_attr, None)
    }

    /// Match with both classes and an optional tag name.
    pub fn match_classes_with_tag(
        &self,
        class_attr: &str,
        tag: Option<&str>,
    ) -> HashMap<String, (String, bool)> {
        let classes: Vec<&str> = class_attr.split_whitespace().collect();
        let state = ElementState {
            classes: classes.iter().map(|s| s.to_string()).collect(),
            tag: tag.map(|t| t.to_string()),
            ..Default::default()
        };
        self.match_element(&state, &[])
    }

    /// Match rules against an element with full state (pseudo-classes, ancestors, attributes).
    pub fn match_element(
        &self,
        element: &ElementState,
        ancestors: &[ElementState],
    ) -> HashMap<String, (String, bool)> {
        // Note: we don't early-return on empty classes/tag because universal selectors (*)
        // and attribute selectors can still match.

        // Build the chain: [element, parent, grandparent, ...]
        let mut chain = Vec::with_capacity(1 + ancestors.len());
        chain.push(element.clone());
        chain.extend_from_slice(ancestors);

        let elem = RinchElement {
            index: 0,
            chain: &chain,
        };

        // Track (value, important, specificity, source_order) per property
        // to implement correct CSS cascade: !important > specificity > source order
        let mut result: HashMap<String, (String, bool, u32, usize)> = HashMap::new();
        let mut caches = SelectorCaches::default();

        for (rule_index, rule) in self.rules.iter().enumerate() {
            if let Some(ref selector_list) = rule.selectors {
                let mut context = MatchingContext::new(
                    MatchingMode::Normal,
                    None,
                    &mut caches,
                    QuirksMode::NoQuirks,
                    NeedsSelectorFlags::No,
                    MatchingForInvalidation::No,
                );

                if matches_selector_list(selector_list, &elem, &mut context) {
                    // Compute max specificity of matching selectors in this rule
                    let specificity = selector_list
                        .slice()
                        .iter()
                        .map(|s| s.specificity())
                        .max()
                        .unwrap_or(0);

                    for (k, (v, imp)) in &rule.properties {
                        let should_insert =
                            if let Some((_, existing_imp, existing_spec, existing_order)) =
                                result.get(k)
                            {
                                if *imp && !existing_imp {
                                    // New is !important, existing is not -> new wins
                                    true
                                } else if !imp && *existing_imp {
                                    // Existing is !important, new is not -> existing wins
                                    false
                                } else {
                                    // Same importance level: higher specificity wins,
                                    // equal specificity: later source order wins
                                    specificity > *existing_spec
                                        || (specificity == *existing_spec
                                            && rule_index >= *existing_order)
                                }
                            } else {
                                true
                            };

                        if should_insert {
                            result.insert(k.clone(), (v.clone(), *imp, specificity, rule_index));
                        }
                    }
                }
            }
        }

        // Strip specificity/order tracking from result
        result
            .into_iter()
            .map(|(k, (v, imp, _, _))| (k, (v, imp)))
            .collect()
    }

    /// Resolve class-based styles for a node, with var() and rem resolution.
    pub fn resolve_class_styles(&self, class_attr: &str) -> HashMap<String, String> {
        let props = self.match_classes(class_attr);
        let mut result = HashMap::new();
        for (k, (v, _)) in props {
            let resolved = self.resolve_value(&v);
            result.insert(k, resolved);
        }
        result
    }
}

#[cfg(test)]
mod tests;
