//! [`inkless_chars`]: which characters of a text the app's fonts draw with no
//! ink (#3148).

use std::ops::Range;

use super::FontDefaults;
use super::registry::{FontRegistry, REGISTRY};

/// The byte ranges of the characters in `text` that, laid out under the CSS
/// `font_family` stack as an inline formatting context lays it out, are drawn
/// with no ink by some painter of this build: their glyph in the face chosen
/// for their cluster, drawn from the source that painter draws it from (a
/// colour glyph, a bitmap strike, the outline), shows nothing, or nothing
/// past a faint trace (`.notdef` included, when that face's `.notdef` is
/// empty). A character is inked only
/// if every painter that can draw it draws ink: the software painter on every
/// desktop build, and Vello. A character no painter can be judged on (a
/// colour glyph the software painter refuses as too large, a COLR glyph Vello
/// draws apart from the spec) is reported too: a false "inked" would let
/// hidden text through. One range per such character, in text order; empty
/// when every character draws ink.
///
/// The question an app asks before it shows a value for a person to approve
/// (a mail rule an agent proposes, a name, a URL): a value whose characters
/// draw nothing can hide text after a run of blank glyphs, and Unicode
/// categories cannot tell. U+1D159 MUSICAL SYMBOL NULL NOTEHEAD is an
/// ordinary symbol, yet Noto Music and FreeSerif draw it as an empty glyph
/// with an advance.
///
/// ```ignore
/// use rinch::font::inkless_chars;
///
/// // The stack the rule field draws in, read from the field itself.
/// let stack = rule_field.computed_font_family().unwrap_or_default();
/// let blank: Vec<_> = inkless_chars(&proposed, &stack)
///     .into_iter()
///     .filter(|r| &proposed[r.clone()] != " ")
///     .collect();
/// if !blank.is_empty() {
///     // Refuse the proposal, or show where the blank characters are.
/// }
/// ```
///
/// **The fonts are the app's documents' own:** the system fonts, every face
/// the app registered (`App::fonts`,
/// [`register_font`](super::register_font), an embed's
/// `RinchContext::register_app_font`) on a context built the way a document's
/// is ([`rinch_dom::fonts::new_font_context`]), the generic slots they claim,
/// the app's [`FontDefaults`], the stack finishing and emoji stack every text
/// layout takes ([`rinch_dom::fonts::parley_text_family`]), parley's face
/// choice per cluster and fontique's script fallback. Nothing chooses a face
/// apart from that path, so the answer is what a field in that stack draws.
/// The faces of every live app (every window and embed context of the
/// process) answer together, each once; an app's leave with it when it is
/// dropped.
///
/// **Per character, not per cluster:** a blank combining mark after an inked
/// base is reported. Each character is looked up through the cmap of the
/// face its cluster was given, and in a cluster of several characters (a base
/// and its marks, a ligature) every glyph the shaper drew for the cluster
/// must have ink too, or every character of it is reported: a face whose
/// `ccmp` swaps a base for a blank glyph before a mark draws only the mark. A
/// default-ignorable code point (a variation selector, ZWJ, U+200B, a bidi
/// control) is always reported, since the shaper hides it. The glyph the
/// shaper hides one with (the face's space glyph) is set apart by shaping the
/// text again with hidden ignorables removed, not by its id, so a face that
/// blanks a base with that same glyph (a variation selector's cmap14 entry,
/// a ligature with a joiner) has the base reported. Spaces are reported too
/// (U+0020 draws no ink), so an app filters the ones it allows.
/// Ink is a pixel of at least 1/8 opacity; fainter glyphs are reported. The
/// rule in full, and what counts as ink: [`rinch_dom::ink`].
///
/// **Not caught:** a ligature that draws ink, but none for one of its
/// characters (`ab` drawn as a glyph showing only `a`): each character's own
/// glyph has ink, and no table says which strokes stand for which character.
/// The faces are the system's and the app's own, so text typed into a field
/// cannot add such a ligature, and the standard ones (`fi`, `ffl`) draw every
/// letter.
///
/// The text is shaped as given (`white-space: pre`, one line), at the
/// stack's normal weight and style, with no language; a stack that names a
/// face only in bold, or a language whose fallback differs, can choose
/// otherwise.
///
/// **Threads:** callable from any thread. It answers in a font context of its
/// own, built from the process's list of the app's faces and shared by every
/// caller (one at a time), never in a document's. Off the UI thread it
/// adopts the app's [`FontDefaults`] for the call and puts the thread's own
/// back afterwards: those of the most recently made live app, when several
/// with different defaults are live, and the calling thread's own when none
/// is. A face registered or an app dropped since the last call,
/// or a refreshed system-font scan
/// ([`refresh_system_fonts`](super::refresh_system_fonts)), rebuilds that
/// context on the next call (a clone of the shared system-font scan plus the
/// app's faces; no rescan).
///
/// On the web there is no such function: the browser chooses the faces, and
/// its glyphs are not readable from the page.
pub fn inkless_chars(text: &str, font_family: &str) -> Vec<Range<usize>> {
    inkless_chars_in(&REGISTRY, text, font_family)
}

/// [`inkless_chars`] with the faces and defaults of `registry`, in its
/// context.
fn inkless_chars_in(registry: &FontRegistry, text: &str, font_family: &str) -> Vec<Range<usize>> {
    if text.is_empty() {
        return Vec::new();
    }
    let mut cached = registry
        .context
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let snapshot = registry.snapshot();
    let defaults = snapshot
        .defaults
        .clone()
        .unwrap_or_else(rinch_dom::fonts::font_defaults);
    // Building the context and finishing the stack both read the calling
    // thread's defaults.
    let _defaults = AdoptedDefaults::adopt(&defaults);
    let system = rinch_dom::fonts::system_fonts_generation();
    let fresh = cached.as_ref().is_some_and(|c| {
        c.generation == snapshot.generation && c.system == system && c.defaults == defaults
    });
    if !fresh {
        let mut font_cx = rinch_dom::fonts::new_font_context();
        for font in &snapshot.fonts {
            font.register_on(&mut font_cx);
        }
        *cached = Some(Cached {
            generation: snapshot.generation,
            system,
            defaults,
            font_cx,
        });
    }
    let cached = cached.as_mut().expect("built above");
    rinch_dom::ink::inkless_chars(&mut cached.font_cx, text, font_family)
}

/// The context [`inkless_chars`] answers in, and what it was built from
/// (a [`FontRegistry`] holds it).
pub(super) struct Cached {
    generation: u64,
    system: u64,
    defaults: FontDefaults,
    font_cx: parley::FontContext,
}

/// The app's [`FontDefaults`] on this thread for as long as this lives, and
/// the thread's own back afterwards. Nothing changes where they are already
/// the thread's (the UI thread).
struct AdoptedDefaults(Option<FontDefaults>);

impl AdoptedDefaults {
    fn adopt(defaults: &FontDefaults) -> Self {
        let own = rinch_dom::fonts::font_defaults();
        if own == *defaults {
            return Self(None);
        }
        rinch_dom::fonts::set_font_defaults(defaults.clone());
        Self(Some(own))
    }
}

impl Drop for AdoptedDefaults {
    fn drop(&mut self) {
        if let Some(own) = self.0.take() {
            rinch_dom::fonts::set_font_defaults(own);
        }
    }
}

#[cfg(test)]
mod tests;
