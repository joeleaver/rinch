//! The faces an app registered, and the one way a face goes onto a font
//! context.
//!
//! Every `parley::FontContext` that draws or measures an app's text — each
//! document's, the app's hit-test context, the context [`inkless_chars`]
//! answers in — gets the app's faces through [`PendingFont::register_on`], so
//! they cannot resolve a stack differently.
//!
//! The process also keeps a list of every face a live app holds
//! ([`AppFontList`]), for [`inkless_chars`], which answers with "the app's
//! fonts" without a document: an app's list joins it when the app registers a
//! face and leaves it when the app is dropped, so owned bytes still live no
//! longer than the app that registered them (#2101).
//!
//! [`inkless_chars`]: super::inkless_chars

use std::sync::Mutex;
use std::sync::atomic::{AtomicU64, Ordering};

use super::{AppFont, FontData, FontDefaults};

/// A registered font, kept for the next mount: the face, and whether it is
/// data that declared nothing ([`RinchApp::register_font_data`]), which fills
/// only empty generic slots of its own class (#2102).
///
/// [`RinchApp::register_font_data`]: crate::app::RinchApp::register_font_data
#[derive(Clone, Debug)]
pub(crate) struct PendingFont {
    pub(crate) font: AppFont,
    pub(crate) fill_empty_generics: bool,
}

impl PendingFont {
    /// Font data that declares nothing: no claimed generic, every script's
    /// fallback, and the empty slots of its own class.
    pub(crate) fn data(data: impl Into<FontData>) -> Self {
        Self {
            font: AppFont {
                script_fallback: true,
                ..AppFont::from_data(data)
            },
            fill_empty_generics: true,
        }
    }

    /// Whether `other` registers exactly what this does
    /// ([`AppFont::is_same_face`], declaring nothing alike).
    fn is_same(&self, other: &PendingFont) -> bool {
        self.fill_empty_generics == other.fill_empty_generics && self.font.is_same_face(&other.font)
    }

    /// Register this face on `font_cx`: its family names, the generic slots it
    /// claims or (declaring nothing) fills, and every script's fallback when
    /// it asks for that.
    pub(crate) fn register_on(&self, font_cx: &mut parley::FontContext) {
        use parley::fontique::{FallbackKey, Script, ScriptExt};

        let font = &self.font;
        let blob = font.data.to_blob();
        let families = font_cx.collection.register_fonts(blob, None);
        // Registration alone is what makes `font-family: <family name>` find
        // the face; everything below is about the names it did not come with.
        let family_ids: Vec<_> = families.iter().map(|(id, _)| *id).collect();

        // A generic (`monospace`, `serif`, `sans-serif`, `system-ui`) is a slot
        // the platform fills, not a name in any font file, so a bundled face is
        // in one only by declaring it. The claim goes to the *head* of the
        // slot: on Android the #322 repair has already appended a platform
        // family there, and an appended claim would silently lose to it.
        for generic in font.generics {
            rinch_dom::fonts::claim_generic_families(
                &mut font_cx.collection,
                *generic,
                family_ids.iter().copied(),
            );
        }

        // Data that declared nothing fills only the empty slots of its own
        // class, and never displaces what a slot already holds (#2102).
        if self.fill_empty_generics {
            rinch_dom::fonts::fill_empty_generics(
                &mut font_cx.collection,
                font.data.as_bytes(),
                &families,
            );
        }

        // Last-resort fallback, for a platform that has no fonts of its own.
        // See `AppFont::script_fallback` for why this is off by default.
        if font.script_fallback {
            for (script, _) in Script::all_samples() {
                font_cx
                    .collection
                    .append_fallbacks(FallbackKey::new(*script, None), family_ids.iter().copied());
            }
        }
    }
}

/// The faces one app registered, in order, and its place in the process's
/// list of them ([`AppFonts::snapshot`]): pushing a face here adds it there,
/// and dropping the list (with its app) takes the app's faces out.
pub(crate) struct AppFontList {
    id: u64,
    fonts: Vec<PendingFont>,
}

impl AppFontList {
    /// An empty list, for an app made on this thread. Records this thread's
    /// [`FontDefaults`] as the app's: an app is made after they are set
    /// (`App::font_defaults`, or an embedder's
    /// [`set_font_defaults`](super::set_font_defaults)), on the thread that
    /// lays its text out.
    pub(crate) fn new() -> Self {
        static NEXT: AtomicU64 = AtomicU64::new(1);
        let id = NEXT.fetch_add(1, Ordering::Relaxed);
        let mut fonts = lock();
        fonts.defaults = Some(rinch_dom::fonts::font_defaults());
        fonts.generation += 1;
        Self {
            id,
            fonts: Vec::new(),
        }
    }

    /// Append `font`, here and to the process's list.
    pub(crate) fn push(&mut self, font: PendingFont) {
        let mut fonts = lock();
        fonts.entries.push((self.id, font.clone()));
        fonts.generation += 1;
        self.fonts.push(font);
    }
}

impl Drop for AppFontList {
    fn drop(&mut self) {
        if self.fonts.is_empty() {
            return;
        }
        {
            let mut fonts = lock();
            fonts.entries.retain(|(id, _)| *id != self.id);
            fonts.generation += 1;
        }
        // After the list's lock is released: `inkless_chars` takes the
        // context's lock and then the list's.
        super::ink::forget_context();
    }
}

impl std::ops::Deref for AppFontList {
    type Target = [PendingFont];
    fn deref(&self) -> &[PendingFont] {
        &self.fonts
    }
}

impl<'a> IntoIterator for &'a AppFontList {
    type Item = &'a PendingFont;
    type IntoIter = std::slice::Iter<'a, PendingFont>;
    fn into_iter(self) -> Self::IntoIter {
        self.fonts.iter()
    }
}

/// Every face a live app holds, and the defaults its apps were made with.
pub(crate) struct AppFonts {
    /// `(app, face)`, in registration order across apps.
    entries: Vec<(u64, PendingFont)>,
    /// The [`FontDefaults`] of the thread the last app was made on.
    defaults: Option<FontDefaults>,
    /// Bumped on every change, so a context built from a snapshot knows it is
    /// stale.
    generation: u64,
}

/// What a font context answering for "the app" is built from: the faces of
/// every live app, each distinct face once (in its first registration's
/// place), and the defaults.
pub(crate) struct AppFontsSnapshot {
    pub(crate) fonts: Vec<PendingFont>,
    pub(crate) defaults: Option<FontDefaults>,
    pub(crate) generation: u64,
}

impl AppFonts {
    /// The list as it stands; see [`AppFontsSnapshot`].
    pub(crate) fn snapshot() -> AppFontsSnapshot {
        let state = lock();
        let mut fonts: Vec<PendingFont> = Vec::new();
        for (_, font) in &state.entries {
            if !fonts.iter().any(|f| f.is_same(font)) {
                fonts.push(font.clone());
            }
        }
        AppFontsSnapshot {
            fonts,
            defaults: state.defaults.clone(),
            generation: state.generation,
        }
    }
}

static APP_FONTS: Mutex<AppFonts> = Mutex::new(AppFonts {
    entries: Vec::new(),
    defaults: None,
    generation: 0,
});

/// The process's list, whatever a panic elsewhere left in it: every write to
/// it is a single push, retain or assignment, so a poisoned lock still holds
/// a whole list.
fn lock() -> std::sync::MutexGuard<'static, AppFonts> {
    APP_FONTS
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}
