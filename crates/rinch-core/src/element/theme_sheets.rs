//! The theme sheet as a document installs it (#3315): a small head (the
//! theme's custom properties and base styles) and a catalog of component
//! sheets, each parsed only once an element in the document can use it.
//!
//! Every rinch component's CSS used to be one string after the theme's, and
//! every document parsed and kept all of it, about 1.6 MB of Stylo heap,
//! whatever components the app mounted. A [`ThemeCss`] keeps the component
//! part as a [`ComponentSheets`] instead: static data naming each sheet's
//! source and the classes that can make it match. `rinch-dom` installs a
//! sheet the first time an element carries one of those classes; the web
//! backend hands the browser the whole text ([`ThemeCss::full_text`]), whose
//! style engine keeps it outside the app's heap.

use super::ComponentStyles;

/// One component's stylesheet in a catalog ([`ComponentSheets::catalog`]).
#[derive(Clone, Copy)]
pub struct ComponentSheet {
    /// The component the sheet styles, for diagnostics and tests.
    pub name: &'static str,
    /// The sheet's CSS. Static: component CSS reads the theme only through
    /// its custom properties, so a theme switch never changes it.
    pub css: fn() -> String,
    /// The class blocks that make the sheet needed: every selector in it
    /// requires (outside `:not()`, `:is()` and the like) a class of one of
    /// these [blocks](ComponentSheet::block_of), so none of its rules can
    /// match until some element carries one. A test in the `rinch` crate
    /// parses each sheet and holds the list to that.
    pub triggers: &'static [&'static str],
    /// Whether the sheet is rinch's own window chrome, which
    /// [`ComponentStyles::Off`] keeps (#2208).
    pub chrome: bool,
}

impl ComponentSheet {
    /// A class's BEM block, what [`Self::triggers`] name: the class up to its
    /// first `__` (element) or `--` (modifier). `rinch-button--xs` and
    /// `rinch-button__label` are both of the block `rinch-button`.
    pub fn block_of(class: &str) -> &str {
        let end = [class.find("__"), class.find("--")]
            .into_iter()
            .flatten()
            .min()
            .unwrap_or(class.len());
        &class[..end]
    }
}

impl std::fmt::Debug for ComponentSheet {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ComponentSheet")
            .field("name", &self.name)
            .field("chrome", &self.chrome)
            .finish_non_exhaustive()
    }
}

/// The component sheets a theme brings, and how they join the cascade.
///
/// The catalog is in cascade order: an installed sheet always sits after
/// every installed sheet before it in the catalog and before every one after
/// it, all of them between the theme head and the app's own CSS. So which
/// sheets are installed, and when, never changes the order of any two rules.
#[derive(Clone, Copy, Debug)]
pub struct ComponentSheets {
    /// Every component sheet, in cascade order.
    pub catalog: &'static [ComponentSheet],
    /// How the sheets join the cascade.
    pub mode: ComponentStyles,
    /// The cascade layer each sheet is wrapped in, when `mode` is
    /// [`ComponentStyles::Layered`]. The theme head declares the layer order.
    pub layer: Option<&'static str>,
}

impl PartialEq for ComponentSheets {
    fn eq(&self, other: &Self) -> bool {
        std::ptr::eq(self.catalog, other.catalog)
            && self.mode == other.mode
            && self.layer == other.layer
    }
}

impl ComponentSheets {
    /// Whether catalog entry `index` is part of this theme:
    /// [`ComponentStyles::Off`] keeps only the chrome.
    pub fn includes(&self, index: usize) -> bool {
        self.mode != ComponentStyles::Off || self.catalog[index].chrome
    }

    /// Catalog entry `index`'s CSS as it joins the cascade: wrapped in
    /// [`Self::layer`] when there is one.
    pub fn sheet_text(&self, index: usize) -> String {
        let css = (self.catalog[index].css)();
        match self.layer {
            Some(layer) => format!("@layer {layer} {{\n{css}\n}}\n"),
            None => css,
        }
    }

    /// Every included sheet's text, in cascade order.
    pub fn full_text(&self) -> String {
        let mut out = String::new();
        for i in 0..self.catalog.len() {
            if self.includes(i) {
                out.push_str(&self.sheet_text(i));
            }
        }
        out
    }
}

/// A theme's CSS: the head, installed whole, and the component sheets,
/// installed on demand.
#[derive(Clone, Debug, PartialEq)]
pub struct ThemeCss {
    /// The theme's own sheet: custom properties, base styles and, under
    /// [`ComponentStyles::Layered`], the layer order statement.
    pub head: String,
    /// The component sheets, or `None` in a build without components.
    pub components: Option<ComponentSheets>,
}

impl ThemeCss {
    /// A theme that is just this CSS, with no component sheets.
    pub fn from_text(head: String) -> Self {
        Self {
            head,
            components: None,
        }
    }

    /// The head followed by every included component sheet: what a backend
    /// that installs the whole theme at once (the web) installs.
    pub fn full_text(&self) -> String {
        match &self.components {
            Some(sheets) => {
                let mut out = self.head.clone();
                out.push_str(&sheets.full_text());
                out
            }
            None => self.head.clone(),
        }
    }

    /// Whether there is nothing to install.
    pub fn is_empty(&self) -> bool {
        self.head.is_empty()
            && self
                .components
                .is_none_or(|s| (0..s.catalog.len()).all(|i| !s.includes(i)))
    }
}
