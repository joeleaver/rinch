//! Component sheets installed on demand (#3315).
//!
//! A theme's component sheets ([`ComponentSheets`]) are not parsed with the
//! theme. Each is parsed and installed the first time an element in the
//! document carries a class of one of its trigger blocks
//! ([`ComponentSheet::triggers`]): until then none of its rules can match, so
//! leaving it out changes no computed style. A sheet, once in, stays in.
//!
//! Every installed sheet sits in its catalog place: after the theme head,
//! after every installed sheet before it in the catalog and before every one
//! after it, and before all of the app's own CSS. So the cascade sees the
//! rules in the order the single concatenated sheet had them.
//!
//! A theme switch replaces only the head: the component sheets read the
//! theme through its custom properties, so they are kept, parsed once.

use std::collections::HashMap;

use rinch_core::{ComponentSheet, ComponentSheets};
use style::stylesheets::DocumentStyleSheet;

use crate::RinchDocument;

/// The component sheets of a document's theme, and which are installed.
pub(crate) struct ComponentSheetState {
    sheets: ComponentSheets,
    /// The parsed sheet of each catalog entry installed so far.
    installed: Vec<Option<DocumentStyleSheet>>,
    /// Trigger block → the included catalog entries it installs.
    by_block: HashMap<&'static str, Vec<usize>>,
    /// Included entries not installed yet: while it is zero, a class write
    /// looks nothing up.
    waiting: usize,
}

impl ComponentSheetState {
    fn new(sheets: ComponentSheets) -> Self {
        let mut by_block: HashMap<&'static str, Vec<usize>> = HashMap::new();
        let mut waiting = 0;
        for (i, sheet) in sheets.catalog.iter().enumerate() {
            if !sheets.includes(i) {
                continue;
            }
            waiting += 1;
            for block in sheet.triggers {
                by_block.entry(block).or_default().push(i);
            }
        }
        Self {
            sheets,
            installed: vec![None; sheets.catalog.len()],
            by_block,
            waiting,
        }
    }

    /// The installed sheets, in cascade order.
    pub(crate) fn installed(&self) -> impl Iterator<Item = &DocumentStyleSheet> {
        self.installed.iter().flatten()
    }

    /// The text catalog entry `index` is parsed from.
    pub(crate) fn sheet_text(&self, index: usize) -> String {
        self.sheets.sheet_text(index)
    }

    /// The included, not yet installed entries `classes` (a `class`
    /// attribute's value) trigger, in catalog order.
    fn triggered_by(&self, classes: &str) -> Vec<usize> {
        let mut out = Vec::new();
        for class in classes.split_ascii_whitespace() {
            let Some(entries) = self.by_block.get(ComponentSheet::block_of(class)) else {
                continue;
            };
            for &i in entries {
                if self.installed[i].is_none() && !out.contains(&i) {
                    out.push(i);
                }
            }
        }
        out.sort_unstable();
        out
    }
}

impl RinchDocument {
    /// Give the document its theme's component sheets, or none (#3315).
    ///
    /// Each sheet is parsed and installed when an element first carries a
    /// class of one of its trigger blocks — at once for the elements already
    /// in the document. Setting the sheets the document already has is a
    /// no-op, which is what a theme switch does: the installed sheets read the
    /// theme through custom properties and stay. Other sheets (another
    /// [`ComponentStyles`](rinch_core::ComponentStyles) mode, or none) replace
    /// every installed one.
    pub fn set_component_sheets(&mut self, sheets: Option<ComponentSheets>) {
        if self.component_sheets.as_ref().map(|s| s.sheets) == sheets {
            return;
        }
        if let Some(old) = self.component_sheets.take() {
            let guard = self.tree.guard.read();
            for sheet in old.installed.into_iter().flatten() {
                self.stylist.remove_stylesheet(sheet, &guard);
            }
            drop(guard);
            self.forget_dead_motion_sheets();
            self.sheet_invalidations_pending = true;
            self.tree.invalidation.styles_dirty = true;
            self.recompute_bare_focus_rules();
        }
        let Some(sheets) = sheets else {
            return;
        };
        self.component_sheets = Some(ComponentSheetState::new(sheets));
        // The elements already here: their classes were written before there
        // were sheets to install.
        let classes: Vec<String> = self
            .tree
            .nodes
            .iter()
            .filter_map(|(_, node)| node.attributes().get("class").map(str::to_owned))
            .collect();
        for value in &classes {
            self.note_component_classes(value);
        }
    }

    /// Install the component sheets a `class` value just written triggers.
    pub(crate) fn note_component_classes(&mut self, classes: &str) {
        let triggered = match &self.component_sheets {
            Some(state) if state.waiting > 0 => state.triggered_by(classes),
            _ => return,
        };
        for index in triggered {
            self.install_component_sheet(index);
        }
    }

    /// The names of the component sheets installed so far, in cascade order:
    /// for tests and the memory probe.
    pub fn installed_component_sheets(&self) -> Vec<&'static str> {
        let Some(state) = &self.component_sheets else {
            return Vec::new();
        };
        (0..state.installed.len())
            .filter(|&i| state.installed[i].is_some())
            .map(|i| state.sheets.catalog[i].name)
            .collect()
    }

    /// The first installed component sheet, which the theme head goes
    /// before.
    pub(crate) fn first_component_sheet(&self) -> Option<DocumentStyleSheet> {
        self.component_sheets
            .as_ref()
            .and_then(|s| s.installed().next().cloned())
    }

    /// The first of the app's own sheets, which every theme sheet goes
    /// before.
    pub(crate) fn first_app_sheet(&self) -> Option<DocumentStyleSheet> {
        self.author_stylesheets
            .first()
            .cloned()
            .or_else(|| self.first_style_element_sheet())
    }

    fn install_component_sheet(&mut self, index: usize) {
        let Some(state) = &self.component_sheets else {
            return;
        };
        let text = state.sheet_text(index);
        // The next installed sheet in the catalog, else the app's first.
        let before = state.installed[index + 1..]
            .iter()
            .flatten()
            .next()
            .cloned()
            .or_else(|| self.first_app_sheet());
        let source = crate::style_resolution::SheetSource::Component(state.sheets, index);
        let sheet = self.parse_author_stylesheet_from(&text, source);

        let guard = self.tree.guard.read();
        match before {
            Some(before) => self
                .stylist
                .insert_stylesheet_before(sheet.clone(), before, &guard),
            None => self.stylist.append_stylesheet(sheet.clone(), &guard),
        }
        drop(guard);

        let state = self.component_sheets.as_mut().expect("checked at the top");
        state.installed[index] = Some(sheet);
        state.waiting -= 1;

        // Like any added sheet (#884): the Stylist records which elements
        // the new rules can reach, and the next resolve restyles those.
        self.sheet_invalidations_pending = true;
        self.tree.invalidation.styles_dirty = true;
        self.recompute_bare_focus_rules();
    }
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;

    use rinch_core::dom::{DomContent, DomTree};
    use rinch_core::{ComponentSheet, ComponentSheets, ComponentStyles};

    use crate::RinchDocument;

    thread_local! {
        /// How often each test sheet's text was generated, on this test's
        /// thread.
        static MADE: [Cell<u32>; 4] = const { [const { Cell::new(0) }; 4] };
    }

    fn made(i: usize) -> u32 {
        MADE.with(|m| m[i].get())
    }

    fn make(i: usize, css: &str) -> String {
        MADE.with(|m| m[i].set(m[i].get() + 1));
        css.to_string()
    }

    fn a() -> String {
        make(0, ".sa { width: 10px; } .sa--tall { height: 40px; }")
    }
    fn b() -> String {
        make(1, ".sb { width: 20px; height: 3px; }")
    }
    fn unused() -> String {
        make(2, ".never { width: 1px; }")
    }
    fn motion() -> String {
        make(
            3,
            ".sm { width: 5px; } \
             @media (prefers-reduced-motion: reduce) { .sm { width: 6px; } }",
        )
    }

    static CATALOG: [ComponentSheet; 4] = [
        ComponentSheet {
            name: "a",
            css: a,
            triggers: &["sa"],
            chrome: false,
        },
        ComponentSheet {
            name: "b",
            css: b,
            triggers: &["sb"],
            chrome: true,
        },
        ComponentSheet {
            name: "unused",
            css: unused,
            triggers: &["never"],
            chrome: false,
        },
        ComponentSheet {
            name: "motion",
            css: motion,
            triggers: &["sm"],
            chrome: false,
        },
    ];

    fn sheets(mode: ComponentStyles) -> ComponentSheets {
        ComponentSheets {
            catalog: &CATALOG,
            mode,
            layer: None,
        }
    }

    fn element(doc: &mut RinchDocument, class: &str) -> rinch_core::dom::NodeId {
        let body = doc.body();
        let el = doc.create_element("div");
        doc.append_child(body, el);
        doc.set_attribute(el, "class", class);
        el
    }

    fn size(doc: &mut RinchDocument, el: rinch_core::dom::NodeId) -> (f32, f32) {
        doc.resolve_layout(800.0, 600.0);
        let l = doc.tree.nodes[el.0].layout;
        (l.width, l.height)
    }

    /// A sheet no element can use is never generated, let alone parsed; one
    /// is installed when its class first appears, its modifier included.
    #[test]
    fn a_sheet_is_made_only_when_a_class_of_its_block_appears() {
        let mut doc = RinchDocument::new();
        doc.set_component_sheets(Some(sheets(ComponentStyles::Unlayered)));
        assert!(doc.installed_component_sheets().is_empty());
        let el = element(&mut doc, "plain");
        assert_eq!(size(&mut doc, el).0, 800.0);
        assert_eq!((made(0), made(1), made(2)), (0, 0, 0));

        doc.set_attribute(el, "class", "plain sa--tall");
        assert_eq!(size(&mut doc, el), (800.0, 40.0));
        assert_eq!(doc.installed_component_sheets(), ["a"]);
        doc.set_attribute(el, "class", "sa");
        assert_eq!(size(&mut doc, el), (10.0, 0.0));
        assert_eq!(
            (made(0), made(2)),
            (1, 0),
            "installed once, never the unused"
        );
    }

    /// Sheets keep their catalog order whatever order they come in, after the
    /// theme head and before the app's CSS, even the head replaced later.
    #[test]
    fn a_late_sheet_takes_its_catalog_place() {
        let mut doc = RinchDocument::new();
        doc.set_theme_css(".sb { width: 99px; height: 99px; }");
        doc.set_component_sheets(Some(sheets(ComponentStyles::Unlayered)));
        doc.load_stylo_css(".sb { height: 7px; }");
        // `b` comes first, `a` (before it in the catalog) later.
        let el = element(&mut doc, "sb");
        assert_eq!(size(&mut doc, el), (20.0, 7.0));
        doc.set_attribute(el, "class", "sb sa");
        assert_eq!(doc.installed_component_sheets(), ["a", "b"]);
        assert_eq!(size(&mut doc, el), (20.0, 7.0), "b still wins over a");
        doc.set_theme_css(".sa { width: 98px; } .sb { width: 97px; }");
        assert_eq!(size(&mut doc, el), (20.0, 7.0), "the head stays first");
    }

    /// The same sheets again (a theme switch) keep the installed ones; other
    /// sheets replace them, and install what the elements already use.
    #[test]
    fn the_same_sheets_are_kept_and_other_ones_replace_them() {
        let mut doc = RinchDocument::new();
        let el = element(&mut doc, "sa sb");
        doc.set_component_sheets(Some(sheets(ComponentStyles::Unlayered)));
        assert_eq!(
            doc.installed_component_sheets(),
            ["a", "b"],
            "existing elements"
        );
        doc.set_theme_css(":root { --x: 1; }");
        doc.set_component_sheets(Some(sheets(ComponentStyles::Unlayered)));
        assert_eq!((made(0), made(1)), (1, 1), "nothing made again");

        doc.set_component_sheets(Some(sheets(ComponentStyles::Off)));
        assert_eq!(
            doc.installed_component_sheets(),
            ["b"],
            "Off keeps the chrome"
        );
        assert_eq!(size(&mut doc, el), (20.0, 3.0));
        doc.set_component_sheets(None);
        assert!(doc.installed_component_sheets().is_empty());
        assert_eq!(size(&mut doc, el), (800.0, 0.0));
    }

    /// A component sheet that names `prefers-reduced-motion` is re-made from
    /// its catalog when the preference changes: the document keeps no copy.
    #[test]
    fn a_motion_sheet_is_made_again_for_a_preference_change() {
        let mut doc = RinchDocument::new();
        doc.set_component_sheets(Some(sheets(ComponentStyles::Unlayered)));
        let el = element(&mut doc, "sm");
        let before = doc.prefers_reduced_motion();
        doc.set_prefers_reduced_motion(false);
        assert_eq!(size(&mut doc, el).0, 5.0);
        doc.set_prefers_reduced_motion(true);
        assert_eq!(size(&mut doc, el).0, 6.0);
        assert!(made(3) >= 2, "made again for the re-parse");
        doc.set_prefers_reduced_motion(before);
    }
}
