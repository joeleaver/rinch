//! How much of the document's Stylo style is shared between elements:
//! [`RinchDocument::stylo_style_sharing`], a memory diagnostic.

use rustc_hash::FxHashSet;

use crate::RinchDocument;

/// How much of a document's Stylo computed style (`ComputedValues` and the
/// style structs it points at) is shared between its elements:
/// [`RinchDocument::stylo_style_sharing`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct StyloStyleSharing {
    /// Elements holding a primary style.
    pub elements: usize,
    /// Distinct `ComputedValues` allocations they hold between them.
    pub computed_values: usize,
    /// Distinct style structs (font, box, border, …) those point at.
    pub style_structs: usize,
    /// The bytes of those distinct allocations, shallow: each
    /// `ComputedValues` and each struct counted once, not what a struct's
    /// own lists hold.
    pub bytes: usize,
}

impl RinchDocument {
    /// How many distinct Stylo `ComputedValues` and style structs the
    /// document's elements hold, and their shallow size. Elements whose
    /// cascade had the same inputs share one `ComputedValues`
    /// (`cascade_sharing`), and a style struct no rule changed is the
    /// parent's (or the initial) one. For memory diagnostics and tests.
    pub fn stylo_style_sharing(&self) -> StyloStyleSharing {
        let mut values = FxHashSet::default();
        let mut structs = FxHashSet::default();
        let mut out = StyloStyleSharing::default();
        for (_, node) in self.tree.nodes.iter() {
            let Some(data) = node.stylo_element_data.borrow() else {
                continue;
            };
            let Some(style) = data.styles.primary.as_ref() else {
                continue;
            };
            out.elements += 1;
            if !values.insert(&**style as *const _ as usize) {
                continue;
            }
            out.bytes += std::mem::size_of_val(&**style);
            macro_rules! count {
                ($($get:ident),* $(,)?) => {$(
                    let s = style.$get();
                    if structs.insert(s as *const _ as usize) {
                        out.bytes += std::mem::size_of_val(s);
                    }
                )*};
            }
            count!(
                get_background,
                get_border,
                get_box,
                get_column,
                get_counters,
                get_effects,
                get_font,
                get_inherited_box,
                get_inherited_table,
                get_inherited_text,
                get_inherited_ui,
                get_list,
                get_margin,
                get_outline,
                get_padding,
                get_position,
                get_svg,
                get_inherited_svg,
                get_table,
                get_text,
                get_ui,
            );
        }
        out.computed_values = values.len();
        out.style_structs = structs.len();
        out
    }
}
