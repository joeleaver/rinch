//! The shared source cache (`shared_source_cache`): a font file loaded from
//! disk keeps its blob, and so its id, across parley's prunes and across font
//! contexts, for as long as something holds it.

use super::new_font_context;
use parley::fontique::{Blob, GenericFamily, QueryFamily, QueryStatus, SourceCache};

/// The blob of the first face the context's `sans-serif` resolves to: a
/// system face, loaded from a file.
fn sans(cx: &mut parley::FontContext) -> Blob<u8> {
    let mut query = cx.collection.query(&mut cx.source_cache);
    query.set_families([QueryFamily::Generic(GenericFamily::SansSerif)]);
    let mut blob = None;
    query.matches_with(|font| {
        blob = Some(font.blob.clone());
        QueryStatus::Stop
    });
    blob.expect("the host has a sans-serif system face")
}

/// What every context did before: its own cache, pruned (as parley prunes it
/// on every layout it starts), loads the file again as a new blob, even while
/// the old one is still held. This is what the shared cache is for, and the
/// control that the face below really comes from a file (a font in memory
/// never reloads, and would pass the next test for nothing).
#[test]
fn a_private_cache_pruned_reloads_a_file_under_a_new_id() {
    let mut cx = new_font_context();
    cx.source_cache = SourceCache::default();
    let held = sans(&mut cx);
    cx.source_cache.prune(0, false);
    assert_ne!(sans(&mut cx).id(), held.id());
}

/// Through the shared cache the pruned file comes back as the blob still
/// held, and another context gets the same one.
#[test]
fn a_held_font_file_keeps_its_blob_across_prunes_and_contexts() {
    let mut cx = new_font_context();
    let held = sans(&mut cx);
    cx.source_cache.prune(0, false);
    assert_eq!(sans(&mut cx).id(), held.id(), "after the prune");
    assert_eq!(
        sans(&mut new_font_context()).id(),
        held.id(),
        "in another context"
    );
}
