//! The order of the cascade layers of the author sheets, and the restyle a
//! sheet change that reorders them needs (#2694, `sheets.rs`' module docs:
//! "Layer order").

use style::stylesheets::DocumentStyleSheet;

use crate::RinchDocument;

/// One segment of a cascade layer's full name: a named layer's ident, or an
/// anonymous layer (`@layer { … }`, `@import … layer`), which is a layer of
/// its own per rule and is identified by that rule.
#[derive(Clone, PartialEq, Eq, Hash, Debug)]
pub(crate) enum LayerSegment {
    Named(style::values::AtomIdent),
    Anonymous(usize),
}

/// A cascade layer's full name, outermost first (`a.b` is `[a, b]`).
pub(crate) type LayerPath = Vec<LayerSegment>;

/// [`RinchDocument::walk_author_layers`]'s visitor: a sheet, a layer's full
/// name, and the rule holding that layer's rules (`None` for a name only
/// declared); answering false skips the rule's children.
type SheetLayerVisitor<'f> = dyn FnMut(&DocumentStyleSheet, &[LayerSegment], Option<&style::stylesheets::CssRule>) -> bool
    + 'f;

/// Walks the effective rules of a list of sheets for the rules that declare
/// cascade layers, in the order Stylo registers them
/// (`CascadeData::add_rule_list`).
struct LayerWalk<'a, 'g> {
    guard: &'a style::shared_lock::SharedRwLockReadGuard<'g>,
    device: &'a style::device::Device,
    custom_media: &'a style::stylesheets::CustomMediaMap,
}

impl LayerWalk<'_, '_> {
    /// Calls `f` with every layer each rule in `rules` declares (and, for a
    /// dotted name, each of its prefixes first), nested in `parent`. `f` gets
    /// the rule whose children belong to the layer — an `@layer` block or a
    /// layered `@import` — with the layer's full name, `None` for a name
    /// only declared (a prefix, an `@layer a, b;` statement); answering false
    /// skips that rule's children.
    fn walk(
        &self,
        rules: &[style::stylesheets::CssRule],
        parent: &[LayerSegment],
        f: &mut dyn FnMut(&[LayerSegment], Option<&style::stylesheets::CssRule>) -> bool,
    ) {
        use style::stylesheets::import_rule::ImportLayer;
        use style::stylesheets::{CssRule, EffectiveRules, RulesIterator};

        for rule in rules {
            let mut effective = true;
            let children =
                RulesIterator::<EffectiveRules, &style::stylesheets::CustomMediaMap>::children(
                    rule,
                    self.device,
                    self.device.quirks_mode(),
                    self.custom_media,
                    self.guard,
                    &mut effective,
                );
            if !effective {
                continue;
            }
            let layer: Option<(Option<&style::stylesheets::layer_rule::LayerName>, usize)> =
                match rule {
                    CssRule::LayerBlock(block) => Some((block.name.as_ref(), arc_addr(block))),
                    CssRule::Import(lock) => match &lock.read_with(self.guard).layer {
                        ImportLayer::Named(name) => Some((Some(name), 0)),
                        ImportLayer::Anonymous => Some((None, arc_addr(lock))),
                        ImportLayer::None => None,
                    },
                    CssRule::LayerStatement(statement) => {
                        for name in &statement.names {
                            let mut path = parent.to_vec();
                            for segment in name.layer_names() {
                                path.push(LayerSegment::Named(segment.clone()));
                                f(&path, None);
                            }
                        }
                        continue;
                    }
                    _ => None,
                };
            match layer {
                Some((name, anonymous)) => {
                    let mut path = parent.to_vec();
                    match name {
                        Some(name) => {
                            let segments = name.layer_names();
                            for (i, segment) in segments.iter().enumerate() {
                                path.push(LayerSegment::Named(segment.clone()));
                                if i + 1 < segments.len() {
                                    f(&path, None);
                                }
                            }
                        }
                        None => path.push(LayerSegment::Anonymous(anonymous)),
                    }
                    if f(&path, Some(rule)) {
                        self.walk(children, &path, f);
                    }
                }
                None => self.walk(children, parent, f),
            }
        }
    }
}

/// A sheet's address, which keys `layered_sheets`.
fn sheet_addr(sheet: &DocumentStyleSheet) -> usize {
    arc_addr(&sheet.0)
}

/// The address of an `Arc`-held rule, which names an anonymous layer.
fn arc_addr<T>(arc: &style::servo_arc::Arc<T>) -> usize {
    &**arc as *const T as usize
}

impl RinchDocument {
    /// The author sheets that declare a cascade layer, in cascade order: the
    /// rest cannot change the layer order.
    fn author_sheets(&self) -> Vec<DocumentStyleSheet> {
        use style::stylesheets::Origin;
        if self.layered_sheets.is_empty() {
            return Vec::new();
        }
        (0..self.stylist.sheet_count(Origin::Author))
            .filter_map(|i| self.stylist.sheet_at(Origin::Author, i))
            .filter(|sheet| self.layered_sheets.contains(&sheet_addr(sheet)))
            .cloned()
            .collect()
    }

    /// Record whether a just-parsed author sheet declares a cascade layer
    /// anywhere: an `@layer` block or statement, or a layered `@import`, at
    /// any depth and whatever its conditions.
    pub(crate) fn note_sheet_layers(&mut self, sheet: &DocumentStyleSheet) {
        use style::stylesheets::import_rule::ImportLayer;
        use style::stylesheets::{CssRule, StylesheetInDocument};
        fn declares(rules: &[CssRule], guard: &style::shared_lock::SharedRwLockReadGuard) -> bool {
            rules.iter().any(|rule| {
                match rule {
                    CssRule::LayerBlock(_) | CssRule::LayerStatement(_) => return true,
                    CssRule::Import(lock)
                        if !matches!(lock.read_with(guard).layer, ImportLayer::None) =>
                    {
                        return true;
                    }
                    _ => {}
                }
                declares(rule.children(guard), guard)
            })
        }
        let layered = {
            let guard = self.tree.guard.read();
            declares(sheet.contents(&guard).rules(&guard), &guard)
        };
        let addr = sheet_addr(sheet);
        if layered {
            self.layered_sheets.insert(addr);
        } else {
            self.layered_sheets.remove(&addr);
        }
    }

    /// Recompute the saved author layer order without invalidating anything:
    /// for a change that restyles the whole document anyway (a media flip),
    /// after which a later sheet change must compare against the order now
    /// in effect.
    pub(crate) fn refresh_author_layer_order(&mut self) {
        let sheets = self.author_sheets();
        self.author_layer_order = self.compute_author_layer_order(&sheets);
    }

    /// Walk the author sheets' layer-declaring rules (see [`LayerWalk`]).
    fn walk_author_layers(
        &self,
        sheets: &[DocumentStyleSheet],
        guard: &style::shared_lock::SharedRwLockReadGuard<'_>,
        f: &mut SheetLayerVisitor<'_>,
    ) {
        use style::stylesheets::{Origin, StylesheetInDocument};
        let empty = style::stylesheets::CustomMediaMap::default();
        let custom_media = self
            .stylist
            .iter_origins()
            .find(|(_, origin)| *origin == Origin::Author)
            .map_or(&empty, |(data, _)| data.custom_media_map());
        let walk = LayerWalk {
            guard,
            device: self.stylist.device(),
            custom_media,
        };
        for sheet in sheets {
            if !sheet.enabled() {
                continue;
            }
            walk.walk(
                sheet.contents(guard).rules(guard),
                &[],
                &mut |path, rule| f(sheet, path, rule),
            );
        }
    }

    /// The author origin's cascade layers in cascade order: as Stylo orders
    /// them (`CascadeData::compute_layer_order`), each where its name first
    /// appears, a layer's sub-layers ahead of the layer itself.
    fn compute_author_layer_order(&self, sheets: &[DocumentStyleSheet]) -> Vec<LayerPath> {
        // The registered layers, each with the indices of its sub-layers in
        // registration order; 0 is the root (the unlayered rules).
        let mut layers: Vec<(LayerPath, Vec<usize>)> = vec![(Vec::new(), Vec::new())];
        let mut index: std::collections::HashMap<LayerPath, usize> =
            std::collections::HashMap::new();
        let guard = self.tree.guard.read();
        self.walk_author_layers(sheets, &guard, &mut |_, path, _| {
            if !index.contains_key(path) {
                let parent = index.get(&path[..path.len() - 1]).copied().unwrap_or(0);
                let id = layers.len();
                layers[parent].1.push(id);
                layers.push((path.to_vec(), Vec::new()));
                index.insert(path.to_vec(), id);
            }
            true
        });
        if layers.len() == 1 {
            return Vec::new();
        }
        fn post_order(
            layers: &mut Vec<(LayerPath, Vec<usize>)>,
            id: usize,
            out: &mut Vec<LayerPath>,
        ) {
            for child in std::mem::take(&mut layers[id].1) {
                post_order(layers, child, out);
            }
            if id != 0 {
                out.push(std::mem::take(&mut layers[id].0));
            }
        }
        let mut order = Vec::with_capacity(layers.len() - 1);
        post_order(&mut layers, 0, &mut order);
        order
    }

    /// A sheet added, removed or edited can change the order of the author
    /// cascade layers: each is ordered by where its name first appears, so a
    /// sheet naming `a` added ahead of one with `@layer b { … } @layer a
    /// { … }` puts `a` before `b` (#2694). Stylo's stylesheet invalidation
    /// covers only the changed sheet's own rules (an `@layer` block is
    /// bucketed by the rules inside it), so the elements the *other* sheets'
    /// layered rules match would keep their old cascade. Here, when the order
    /// changed, the layers that moved — every one outside a longest run that
    /// kept its relative order, so of any two layers that swapped at least one
    /// — have their rules' invalidations collected, in every sheet, as if
    /// those rules had been inserted. Rules in layers that kept their place,
    /// and unlayered rules, are not touched.
    pub(super) fn invalidate_reordered_layers(&mut self) {
        let sheets = self.author_sheets();
        let order = self.compute_author_layer_order(&sheets);
        let old = std::mem::replace(&mut self.author_layer_order, order);
        if old == self.author_layer_order {
            return;
        }
        // The layers in both orders: their old positions, in the new order.
        let old_at: std::collections::HashMap<&LayerPath, usize> =
            old.iter().enumerate().map(|(i, p)| (p, i)).collect();
        let common: Vec<(&LayerPath, usize)> = self
            .author_layer_order
            .iter()
            .filter_map(|p| old_at.get(p).map(|&i| (p, i)))
            .collect();
        let positions: Vec<usize> = common.iter().map(|&(_, i)| i).collect();
        let moved: std::collections::HashSet<LayerPath> = common
            .iter()
            .zip(longest_increasing_run(&positions))
            .filter(|(_, stays)| !stays)
            .map(|((p, _), _)| (*p).clone())
            .collect();
        if moved.is_empty() {
            return;
        }
        let mut changed: Vec<(DocumentStyleSheet, style::stylesheets::CssRule)> = Vec::new();
        {
            let guard = self.tree.guard.read();
            self.walk_author_layers(&sheets, &guard, &mut |sheet, path, rule| match rule {
                Some(rule) if moved.contains(path) => {
                    changed.push((sheet.clone(), rule.clone()));
                    false
                }
                _ => true,
            });
        }
        let guard = self.tree.guard.read();
        for (sheet, rule) in &changed {
            self.stylist.rule_changed(
                sheet,
                rule,
                &guard,
                style::invalidation::stylesheets::RuleChangeKind::Insertion,
                &[],
            );
        }
    }
}

/// Which entries of `seq` belong to one longest strictly increasing
/// subsequence of it: what stays in place when `seq` (old positions, in the
/// new order) is reordered with the fewest moves.
pub(super) fn longest_increasing_run(seq: &[usize]) -> Vec<bool> {
    // `tails[k]`: the index of the smallest last entry of an increasing run
    // of length k + 1; `prev[i]`: the entry before `i` in its run.
    let mut tails: Vec<usize> = Vec::new();
    let mut prev: Vec<Option<usize>> = vec![None; seq.len()];
    for i in 0..seq.len() {
        let k = tails.partition_point(|&t| seq[t] < seq[i]);
        prev[i] = k.checked_sub(1).map(|k| tails[k]);
        if k == tails.len() {
            tails.push(i);
        } else {
            tails[k] = i;
        }
    }
    let mut stays = vec![false; seq.len()];
    let mut at = tails.last().copied();
    while let Some(i) = at {
        stays[i] = true;
        at = prev[i];
    }
    stays
}

#[cfg(test)]
mod tests {
    use super::longest_increasing_run;

    #[test]
    fn longest_increasing_run_keeps_the_most_in_order() {
        assert_eq!(longest_increasing_run(&[]), Vec::<bool>::new());
        assert_eq!(longest_increasing_run(&[0, 1, 2]), vec![true; 3]);
        // One entry moved to the front: only it leaves the run.
        assert_eq!(longest_increasing_run(&[2, 0, 1]), vec![false, true, true]);
        // Moved to the back.
        assert_eq!(longest_increasing_run(&[1, 2, 0]), vec![true, true, false]);
        assert_eq!(
            longest_increasing_run(&[1, 0])
                .iter()
                .filter(|s| **s)
                .count(),
            1
        );
        let run = longest_increasing_run(&[3, 0, 4, 1, 2, 5]);
        assert_eq!(run, vec![false, true, false, true, true, true]);
    }
}
