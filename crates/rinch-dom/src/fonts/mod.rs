//! Font-context construction, and the Android generic-family repair (#322).
//!
//! Every `parley::FontContext` in the process is built by [`new_font_context`]
//! so they all answer a font stack the same way. rinch keeps more than one —
//! the document's (layout, IFC, paint), the app's hit-test context, and a
//! throwaway one for input hit testing — and they have to agree glyph for
//! glyph or a tap lands on the wrong character.
//!
//! # The Android repair
//!
//! fontique's Android backend builds its generic-family map from a table of
//! literal family names *before* it reads `/system/etc/fonts.xml`, and the name
//! it uses for `monospace` is the CSS slot label `"monospace"` rather than a
//! family name that `/system/fonts` is actually indexed under (files are
//! indexed by the family name in their own `name` table — `Droid Sans Mono`,
//! `Roboto Mono`, …). The lookup misses, `filter_map` drops it, and the slot is
//! stored **empty**: `font-family: monospace` resolves to no face at all, so
//! every `<code>`, every `<pre>`, and rinch's own
//! `DEFAULT_FONT_FAMILY_MONOSPACE` stack — whose every name dead-ends on
//! Android — comes out proportional. `fonts.xml` cannot rescue it: its
//! `<family name=…>` arm interns the name and attaches nothing (the body is a
//! bare `TODO`), and it runs after the generic map is already built. The `ui-*`
//! and `fangsong` slots are never populated at all. Upstream `main` still
//! carries all of this, so a version bump is not a fix.
//!
//! [`repair_generic_families`] repairs the map afterwards through fontique's
//! public API: for each generic the platform left *empty*, resolve the first
//! candidate family the device actually has and append it. Probing for empty
//! first means a device whose map fontique populated correctly is left alone,
//! and a future upstream fix is not double-registered.

use cache::{STACK_CACHE, SYSTEM_MATCH_CACHE};
#[cfg(not(any(target_os = "android", target_arch = "wasm32")))]
use defaults::FONT_DEFAULTS;
use parley::fontique::SourceCache;
use system::system_collection;

/// Build a [`parley::FontContext`] with this platform's generic-family map
/// repaired, and on a desktop the `serif` and `sans-serif` slots headed by
/// this thread's [`FontDefaults`] (#2255).
///
/// Every context is built over the process's one enumeration of the system
/// fonts ([`system_font_scans`], #2467); what each context does to its
/// collection (registered fonts, the generic slots, its fallback cache) stays
/// its own.
///
/// Construct font contexts through here rather than `FontContext::new()`, so
/// no context can exist that resolves `monospace` differently from its peers,
/// and none scans the system fonts again.
pub fn new_font_context() -> parley::FontContext {
    let mut font_cx = parley::FontContext {
        collection: system_collection(),
        source_cache: shared_source_cache(),
    };
    repair_generic_families(&mut font_cx.collection);
    #[cfg(not(any(target_os = "android", target_arch = "wasm32")))]
    FONT_DEFAULTS
        .with(|defaults| apply_generic_defaults(&mut font_cx.collection, &defaults.borrow()));
    font_cx
}

/// A source cache over the process's one store of loaded font files.
///
/// parley prunes a context's own source cache every time it starts a layout
/// (`SourceCache::prune(128, ..)` in each builder): a font file no layout
/// asked for in the last 128 builds leaves it, and the next layout that needs
/// it loads the file again, as a new [`Blob`](parley::fontique::Blob) with a
/// new id. Everything keyed by a font's blob id then starts over for the same
/// face: the glyph atlas rasterised every mask again in a new run (ui-zoo's
/// sections, built over and over, made about 85 new runs and 1.3 MiB of masks
/// a round, never reused), as did swash's scaler cache and the metrics caches
/// keyed the same way. Every context also loaded its own copy, so two windows
/// (or the document's and the hit-test context) drew one face under two ids.
///
/// fontique's shared mode keeps a weak reference to every blob it loaded,
/// process wide: a file whose blob is still held anywhere (a live layout, the
/// glyph atlas's runs, another context) comes back as that same blob, so its
/// id is stable for as long as anything still uses it. Pruning still drops
/// the context's own strong reference, so a font nothing holds is unmapped.
///
/// What shared mode changes besides (fontique's `source_cache.rs`): a file
/// that fails to load is remembered as failed for the whole process, where a
/// private cache already kept it failed for that context (parley prunes with
/// `prune_failed: false`); the shared map is never pruned, one small entry per
/// font file ever loaded, which the set of installed files bounds; and if its
/// mutex were poisoned, a context would quietly load files privately again, as
/// before this cache.
fn shared_source_cache() -> SourceCache {
    static SHARED: std::sync::LazyLock<SourceCache> =
        std::sync::LazyLock::new(SourceCache::new_shared);
    SHARED.clone()
}

mod cache;
mod defaults;
mod repair;
mod stack;
mod substitute;
mod system;
#[cfg(test)]
mod tests;

pub use defaults::{
    FontDefaults, apply_generic_defaults, font_defaults, set_font_defaults,
    set_process_font_defaults,
};
pub use repair::{
    FaceClass, claim_generic_families, classify_face, fill_empty_generics, repair_generic_families,
};
pub use stack::{
    STACK_FALLBACK_GENERIC, TextFamily, emoji_presentation_ranges, parley_emoji_font_family,
    parley_font_family, parley_text_family,
};
pub(crate) use stack::{quote_family, shorten_family};
pub use substitute::{alternate_family_name, metric_compatible};
pub use system::{
    FontWarmUp, refresh_system_fonts, system_font_paths, system_font_paths_once_scanned,
    system_font_scans, system_fonts_generation, system_render_properties, warm_generic_families,
};

/// Replace `font_cx` with a context built over the current scan, as
/// [`new_font_context`] builds one, and drop this thread's font caches.
///
/// Everything that was registered on the old context, and every generic slot
/// claimed on it, is gone: the caller registers its fonts again. (A rescan
/// gives the system families new ids, so the old context's slots could not be
/// carried over anyway.)
pub fn rebuild_font_context(font_cx: &mut parley::FontContext) {
    *font_cx = new_font_context();
    STACK_CACHE.with(|cache| cache.borrow_mut().clear());
    SYSTEM_MATCH_CACHE.with(|cache| cache.borrow_mut().clear());
}

/// Release every hold rinch-dom's process- and thread-wide caches keep on the
/// font file at `bytes`, for the owner of in-memory font bytes going away (an
/// app dropped with the faces it registered, #2101).
///
/// The glyph atlas is the one such hold: each of its runs keeps its font file
/// so the shared source cache hands a system font back under the same id
/// (see `new_font_context`'s shared source cache). An app's own bytes never reload, so for them
/// that hold buys nothing and would keep them alive past the app. Font
/// contexts are not touched: the owner drops its own. Call it on the thread
/// that painted the text (the thread's atlas is the one released).
pub fn release_font_bytes(bytes: &[u8]) {
    #[cfg(feature = "glyph-atlas")]
    crate::paint::glyph_atlas::forget_thread_font_bytes(bytes);
    #[cfg(not(feature = "glyph-atlas"))]
    let _ = bytes;
}
