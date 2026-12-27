use super::cache::{STACK_CACHE, SYSTEM_MATCH_CACHE};
use super::substitute::{SystemMatcher, installed_family, system_matcher};
#[cfg(doc)]
use super::{alternate_family_name, new_font_context};
use parley::fontique::{Collection, FamilyId, GenericFamily};
use std::sync::atomic::{AtomicPtr, Ordering};

pub use rinch_core::font_defaults::FontDefaults;

/// What a thread that sets no [`FontDefaults`] starts from
/// ([`set_process_font_defaults`]); null until one is set.
///
/// A pointer that is never freed rather than a lock: the browser's main thread
/// may not wait for one. A process sets its defaults once or a few times.
static PROCESS_DEFAULTS: AtomicPtr<FontDefaults> = AtomicPtr::new(std::ptr::null_mut());

fn process_defaults() -> Option<&'static FontDefaults> {
    // SAFETY: null, or a leaked box nothing writes to after it is published.
    unsafe { PROCESS_DEFAULTS.load(Ordering::Acquire).as_ref() }
}

thread_local! {
    /// This thread's [`FontDefaults`]. Per thread, like the stack cache: the
    /// thread that lays out is the one that reads it. The process's when the
    /// thread first looks, and its own from then on, as the caches made from
    /// them are.
    pub(super) static FONT_DEFAULTS: std::cell::RefCell<FontDefaults> =
        std::cell::RefCell::new(process_defaults().cloned().unwrap_or_default());
}

/// [`set_font_defaults`], also for every thread that first lays out after this
/// and sets none of its own (#3895): an app sets its fonts once, whichever
/// threads its interfaces run on. The last call counts for those threads.
pub fn set_process_font_defaults(defaults: FontDefaults) {
    // Not leaked again for the same value (a context made per document, say).
    if process_defaults() != Some(&defaults) {
        let shared = Box::into_raw(Box::new(defaults.clone()));
        PROCESS_DEFAULTS.store(shared, Ordering::Release);
    }
    set_font_defaults(defaults);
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
