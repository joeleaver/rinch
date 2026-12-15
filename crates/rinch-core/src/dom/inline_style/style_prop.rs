//! [`StyleProp`]: one author's `style:` declarations, laid over an element's
//! own inline style and taken back on the next run.

use super::{
    canonical_declarations, collapse_declarations_where, serialize_declarations,
    split_declarations, split_declarations_keeping_duplicates,
};
use crate::dom::NodeHandle;

/// One declaration this author wrote, and what it has to know to take it back.
#[derive(Debug, Clone)]
struct Written {
    property: String,
    /// The value this author last wrote. If the property no longer holds it,
    /// somebody else has written it since and it is not ours to take back.
    value: String,
    /// The value it displaced — `None` when it displaced nothing and the
    /// declaration was a pure addition, so undoing it means removing it.
    displaced: Option<String>,
}

/// One author's `style:` declarations, laid over an element's own inline style.
///
/// `rsx!` emits one of these per reactive `style:` binding on a **stable** node.
/// The first `apply` merges the caller's declarations in; a later `apply` first
/// takes the previous one's declarations back, so a re-run replaces the
/// caller's own declarations rather than stacking onto them.
///
/// Three rules make "takes them back" mean what it says, and each is a case the
/// naive version got wrong:
///
/// - **A property this author still declares keeps its slot.** It is overwritten
///   in place, never removed and re-added, because re-adding appends — and a
///   declaration that moves to the end of the block changes which of two
///   colliding declarations wins. `div { style: {|| …}, mt: "8px" }` lost its
///   top margin on the first signal change that way: the caller's `margin`
///   shorthand was removed and re-appended *after* the prop's `margin-top`.
/// - **A property whose current value is not the one this author wrote is left
///   alone.** Somebody else has written it since — a component effect, a
///   `set_style`, the runtime — and reverting it to a value they never saw
///   would be this author silently undoing their work. The converse is the
///   limit of the rule: a write that is **byte-identical** to this author's
///   last value is indistinguishable from it, so it is taken to be this
///   author's and taken back with the rest. Telling two authors apart when
///   they wrote the same bytes for the same property needs a per-author shadow
///   copy of the block, which this does not keep. Reaching it takes two
///   authors writing the same bytes for one property — either the
///   same-property collision described below, which is already the caller's
///   mistake, or a component rewriting its own root style after `render` to a
///   value the caller happens to be declaring too.
/// - **What a declaration reverts to is carried forward** across re-runs in
///   which this author keeps declaring it, so the value it originally displaced
///   is still what comes back when it finally stops.
///
/// What is deliberately *not* repaired: a genuine same-property collision with
/// a style shorthand. `div { style: {|| …}, p: "12px" }` where the closure also
/// names `padding` gives the shorthand at mount (it is applied last) and the
/// closure's value from the first re-fire onward, because nothing re-asserts a
/// shorthand after the fact. Declaring one property from two props on one
/// element is the bug; making shorthands reactive is separate work.
///
/// A binding whose node is rebuilt on every run (a reactive *component*, whose
/// `render` returns a fresh element each time) must not carry state across runs
/// — the memory would describe a node that no longer exists, and could talk the
/// next run into removing a declaration the component had just written. Those
/// sites use [`NodeHandle::merge_style`], which is this with no memory.
#[derive(Debug, Default, Clone)]
pub struct StyleProp {
    /// What the last `apply` wrote, in the order it wrote it.
    applied: Vec<Written>,
    /// What the last `apply` was given and what it left in the attribute.
    last: Last,
}

/// What the last [`StyleProp::apply`] was given and what it wrote.
#[derive(Debug, Default, Clone)]
enum Last {
    /// Nothing applied yet.
    #[default]
    None,
    /// It took the verbatim path: it wrote the author's string unchanged.
    /// While the attribute still reads back as this, the whole attribute is
    /// known to be this author's and nobody else has touched it, so the next
    /// `apply` can write verbatim again instead of re-serialising.
    Verbatim(String),
    /// It composed with another author's declarations: `css` is what it was
    /// given, `written` the attribute it left.
    Merged { css: String, written: String },
}

impl Last {
    /// The `(css, attribute)` of the last apply, if there was one.
    fn css_and_written(&self) -> Option<(&str, &str)> {
        match self {
            Last::None => None,
            Last::Verbatim(css) => Some((css, css)),
            Last::Merged { css, written } => Some((css, written)),
        }
    }
}

impl StyleProp {
    /// Lay `css` over the node's inline style, taking the previous `apply`'s
    /// declarations back first.
    pub fn apply(&mut self, node: &NodeHandle, css: &str) {
        // The same declarations again, over an attribute that still reads as
        // what the last apply left: that apply's result is this one's too,
        // and `applied` already describes it, so there is nothing to write or
        // to remember. Checked against what the node holds, never only
        // against what was last written, because another author may have
        // written the attribute since. The common shape is a binding whose
        // effect re-runs with an unchanged value, and this keeps that run
        // from reading, splitting and re-serialising the attribute (#3389).
        if let Some((last_css, written)) = self.last.css_and_written()
            && last_css == css
            && node.with_attribute("style", |now| now == Some(written))
        {
            return;
        }
        // Nothing to compose with: write the author's string through untouched.
        // This is the overwhelmingly common case — an HTML element carries no
        // inline style until `rsx!` gives it one, and a reactive binding that
        // is the element's only author stays in this arm on every fire — and
        // keeping it verbatim means a `style:` prop reads back exactly as
        // written wherever there is nobody to compose with. Decided on the
        // attribute in place: a copy of it was an allocation per changed
        // write (#3527).
        let untouched = node.with_attribute("style", |now| {
            let existing = now.unwrap_or_default();
            match &self.last {
                Last::Verbatim(last) => last == existing,
                _ => existing.trim().is_empty() && self.applied.is_empty(),
            }
        });
        if untouched {
            node.set_attribute("style", css);
            self.remember_verbatim(css);
            return;
        }

        let existing = node.get_attribute("style").unwrap_or_default();
        let incoming = split_declarations(css);
        // Only the properties this author writes or takes back are collapsed
        // (#1355): another author's duplicate — `color: notacolor !important;
        // color: blue` from markup — reaches the backend's parser as written,
        // where validity decides it (Chrome computes blue). Collapsing it here
        // kept the invalid important one, which Stylo then dropped (black).
        let mut decls = split_declarations_keeping_duplicates(&existing);
        collapse_declarations_where(&mut decls, |name| {
            incoming.iter().any(|(k, _)| k == name)
                || self.applied.iter().any(|w| w.property == name)
        });

        // 1. Take back the declarations this author is no longer making. One it
        //    *is* still making keeps its slot — step 2 overwrites it where it
        //    stands, which is what stops a re-run from reordering the block.
        for previous in &self.applied {
            if incoming.iter().any(|(k, _)| *k == previous.property) {
                continue;
            }
            let Some(at) = decls.iter().position(|(k, _)| *k == previous.property) else {
                continue;
            };
            if decls[at].1 != previous.value {
                continue;
            }
            match &previous.displaced {
                Some(value) => decls[at].1 = value.clone(),
                None => {
                    decls.remove(at);
                }
            }
        }

        // 2. Lay this author's declarations on, in place wherever the property
        //    is already declared.
        let mut applied = Vec::with_capacity(incoming.len());
        for (property, value) in incoming {
            let displaced = match decls.iter_mut().find(|(k, _)| *k == property) {
                Some(slot) => {
                    let was = std::mem::replace(&mut slot.1, value.clone());
                    match self.applied.iter().find(|w| w.property == property) {
                        // Overwriting our own previous value: what this
                        // declaration reverts to has not changed.
                        Some(previous) if previous.value == was => previous.displaced.clone(),
                        _ => Some(was),
                    }
                }
                None => {
                    decls.push((property.clone(), value.clone()));
                    None
                }
            };
            applied.push(Written {
                property,
                value,
                displaced,
            });
        }

        let written = serialize_declarations(&decls);
        node.set_attribute("style", &written);
        self.applied = applied;
        self.last = Last::Merged {
            css: css.to_string(),
            written,
        };
    }

    /// Remember a verbatim write of `css`: its declarations, none of which
    /// displaced anything, and the string itself.
    ///
    /// In the buffers the last apply left wherever `css` is in the form
    /// [`serialize_declarations`] writes with no property twice (every
    /// `format!`ed `style:` value is): its pairs are then exactly what
    /// [`split_declarations`] reads, so a binding whose value changes on
    /// every run (`padding: {n}px`) costs no allocation here once its
    /// strings have room (#3527). Anything else is split as before.
    fn remember_verbatim(&mut self, css: &str) {
        if !self.overwrite_applied(css) {
            self.applied = split_declarations(css)
                .into_iter()
                .map(|(property, value)| Written {
                    property,
                    value,
                    displaced: None,
                })
                .collect();
        }
        match &mut self.last {
            Last::Verbatim(last) => {
                last.clear();
                last.push_str(css);
            }
            last => *last = Last::Verbatim(css.to_owned()),
        }
    }

    /// [`Self::remember_verbatim`]'s in-place half: overwrite `applied` with
    /// the pairs of `css`, and answer `true`, if `css` is canonical with no
    /// property twice. On `false` `applied` is left part-written, for the
    /// caller to replace.
    fn overwrite_applied(&mut self, css: &str) -> bool {
        let Some(pairs) = canonical_declarations(css) else {
            return false;
        };
        let mut n = 0;
        for (property, value) in pairs {
            // A repeated property is collapsed by `split_declarations`,
            // which these pairs are not.
            if self.applied[..n].iter().any(|w| w.property == property) {
                return false;
            }
            match self.applied.get_mut(n) {
                Some(written) => {
                    written.property.clear();
                    written.property.push_str(property);
                    written.value.clear();
                    written.value.push_str(value);
                    written.displaced = None;
                }
                None => self.applied.push(Written {
                    property: property.to_owned(),
                    value: value.to_owned(),
                    displaced: None,
                }),
            }
            n += 1;
        }
        self.applied.truncate(n);
        true
    }
}
