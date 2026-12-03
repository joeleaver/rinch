use super::cache::{STACK_CACHE, SYSTEM_MATCH_CACHE};
use super::substitute::{SystemMatcher, installed_family, system_matcher};
#[cfg(doc)]
use super::{alternate_family_name, new_font_context};
use parley::fontique::{Collection, FamilyId, GenericFamily};

pub use rinch_core::font_defaults::FontDefaults;

thread_local! {
    /// This thread's [`FontDefaults`]. Per thread, like the stack cache: the
    /// thread that lays out is the one that reads it (the UI thread, which
    /// `App::run` sets it on).
    pub(super) static FONT_DEFAULTS: std::cell::RefCell<FontDefaults> =
        std::cell::RefCell::new(FontDefaults::default());
}

/// Set this thread's [`FontDefaults`]. `standard` applies to every layout
/// from here on; `serif` and `sans_serif` to the font contexts
/// [`new_font_context`] builds from here on, so set them before the first
/// document (the `App` builder does).
pub fn set_font_defaults(defaults: FontDefaults) {
    FONT_DEFAULTS.with(|d| *d.borrow_mut() = defaults);
    STACK_CACHE.with(|cache| cache.borrow_mut().clear());
    SYSTEM_MATCH_CACHE.with(|cache| cache.borrow_mut().clear());
}

/// This thread's [`FontDefaults`].
pub fn font_defaults() -> FontDefaults {
    FONT_DEFAULTS.with(|d| d.borrow().clone())
}

/// Put `defaults`' `serif` and `sans_serif` families at the head of their
/// slots in `collection`, each only where it is drawn in an installed face
/// (itself, a system substitute (`system_substitute`) or its
/// [alternate](alternate_family_name)); the slot's other families stay
/// behind it. [`new_font_context`] does this on a desktop.
///
/// Why: Chrome's `serif` is its serif *setting*, Times New Roman on Linux,
/// not fontconfig's `serif` alias (Noto Serif or DejaVu Serif): 74 characters
/// at 16px were 501.66px in Chrome and 593px in rinch on one host (#2255).
/// A host without the family keeps the platform's slot, as Chrome then falls
/// back to the platform too. A host with Liberation Serif and no Times New
/// Roman gets Liberation Serif, as in Chrome (#2336).
pub fn apply_generic_defaults(collection: &mut Collection, defaults: &FontDefaults) {
    apply_generic_defaults_with(collection, defaults, &mut system_matcher(defaults));
}

pub(super) fn apply_generic_defaults_with(
    collection: &mut Collection,
    defaults: &FontDefaults,
    system: &mut SystemMatcher<'_>,
) {
    for (generic, name) in [
        (GenericFamily::Serif, &defaults.serif),
        (GenericFamily::SansSerif, &defaults.sans_serif),
    ] {
        let Some(id) = name
            .as_deref()
            .and_then(|n| installed_family(collection, n, system))
        else {
            continue;
        };
        let rest: Vec<FamilyId> = collection
            .generic_families(generic)
            .filter(|f| *f != id)
            .collect();
        collection.set_generic_families(generic, core::iter::once(id).chain(rest));
    }
}
