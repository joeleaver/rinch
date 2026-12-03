//! The faces an app registered, and the one way a face goes onto a font
//! context.
//!
//! Every `parley::FontContext` that draws or measures an app's text — each
//! document's, the app's hit-test context, the context [`inkless_chars`]
//! answers in — gets the app's faces through [`PendingFont::register_on`], so
//! they cannot resolve a stack differently.
//!
//! The process also keeps a [`FontRegistry`] of every face a live app holds
//! and of each live app's [`FontDefaults`], for [`inkless_chars`], which
//! answers with "the app's fonts" without a document: an app's faces join it
//! when the app registers them ([`AppFontList`]) and leave, with its
//! defaults, when the app is dropped, so owned bytes still live no longer than
//! the app that registered them (#2101) and a dropped app's defaults never
//! answer.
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

/// The faces one app registered, in order, and the app's place in a
/// [`FontRegistry`] (the process's, [`REGISTRY`]): made, it records the app's
/// [`FontDefaults`] there; pushing a face here adds it there; dropping the
/// list (with its app) takes both out.
pub(crate) struct AppFontList {
    id: u64,
    fonts: Vec<PendingFont>,
    registry: &'static FontRegistry,
}

impl AppFontList {
    /// An empty list, for an app made on this thread, in the process's
    /// registry. Records this thread's [`FontDefaults`] as the app's: an app
    /// is made after they are set (`App::font_defaults`, or an embedder's
    /// [`set_font_defaults`](super::set_font_defaults)), on the thread that
    /// lays its text out.
    pub(crate) fn new() -> Self {
        Self::new_in(&REGISTRY)
    }

    /// [`new`](Self::new), in `registry`.
    pub(crate) fn new_in(registry: &'static FontRegistry) -> Self {
        static NEXT: AtomicU64 = AtomicU64::new(1);
        let id = NEXT.fetch_add(1, Ordering::Relaxed);
        registry
            .lock()
            .defaults
            .push((id, rinch_dom::fonts::font_defaults()));
        Self {
            id,
            fonts: Vec::new(),
            registry,
        }
    }

    /// Append `font`, here and to the registry.
    pub(crate) fn push(&mut self, font: PendingFont) {
        let mut fonts = self.registry.lock();
        fonts.entries.push((self.id, font.clone()));
        fonts.generation += 1;
        self.fonts.push(font);
    }
}

impl Drop for AppFontList {
    fn drop(&mut self) {
        let had_fonts = !self.fonts.is_empty();
        {
            let mut fonts = self.registry.lock();
            fonts.defaults.retain(|(id, _)| *id != self.id);
            if had_fonts {
                fonts.entries.retain(|(id, _)| *id != self.id);
                fonts.generation += 1;
            }
        }
        // After the registry's lock is released: `inkless_chars` takes the
        // context's lock and then the registry's. The context compares the
        // defaults it was built with on every call, so only faces leaving
        // need it dropped.
        if had_fonts {
            self.registry.forget_context();
        }
        // The glyph atlas holds the font file of every run it drew, for the
        // life of the thread; owned bytes must not outlive the app (#2101).
        // `'static` ones cannot leak, and another app on the thread may still
        // be drawing them, so their masks stay. (Owned bytes another app on
        // the thread also registered are drawn again there, once.)
        for font in self.fonts.iter().filter(|f| !f.font.data.is_static()) {
            rinch_dom::fonts::release_font_bytes(font.font.data.as_bytes());
        }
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

/// Every live app's faces and [`FontDefaults`], and the font context
/// [`inkless_chars`] answers in. The process has one, [`REGISTRY`]; a test
/// makes its own.
///
/// [`inkless_chars`]: super::inkless_chars
pub(crate) struct FontRegistry {
    fonts: Mutex<AppFonts>,
    /// Built from a [`snapshot`](Self::snapshot) of `fonts`. Lock order: this,
    /// then `fonts`.
    pub(super) context: Mutex<Option<super::ink::Cached>>,
}

/// The process's registry: every app's [`AppFontList::new`] joins it.
pub(crate) static REGISTRY: FontRegistry = FontRegistry::new();

/// The faces and defaults of a [`FontRegistry`].
struct AppFonts {
    /// `(app, face)`, in registration order across apps.
    entries: Vec<(u64, PendingFont)>,
    /// `(app, the defaults of the thread it was made on)`, for every live
    /// app, in the order the apps were made.
    defaults: Vec<(u64, FontDefaults)>,
    /// Bumped whenever `entries` changes, so a context built from a snapshot
    /// knows it is stale.
    generation: u64,
}

/// What a font context answering for "the app" is built from: the faces of
/// every live app, each distinct face once (in its first registration's
/// place), and the defaults of the most recently made live app (none when no
/// app is live).
pub(crate) struct AppFontsSnapshot {
    pub(crate) fonts: Vec<PendingFont>,
    pub(crate) defaults: Option<FontDefaults>,
    pub(crate) generation: u64,
}

impl FontRegistry {
    /// An empty registry.
    pub(crate) const fn new() -> Self {
        Self {
            fonts: Mutex::new(AppFonts {
                entries: Vec::new(),
                defaults: Vec::new(),
                generation: 0,
            }),
            context: Mutex::new(None),
        }
    }

    /// The registry as it stands; see [`AppFontsSnapshot`].
    pub(crate) fn snapshot(&self) -> AppFontsSnapshot {
        let state = self.lock();
        let mut fonts: Vec<PendingFont> = Vec::new();
        for (_, font) in &state.entries {
            if !fonts.iter().any(|f| f.is_same(font)) {
                fonts.push(font.clone());
            }
        }
        AppFontsSnapshot {
            fonts,
            defaults: state.defaults.last().map(|(_, d)| d.clone()),
            generation: state.generation,
        }
    }

    /// Drop the context [`inkless_chars`](super::inkless_chars) answers in,
    /// and with it the app faces it holds: called when an app's faces leave,
    /// so owned bytes live no longer than their app (#2101). The next call
    /// builds it again.
    fn forget_context(&self) {
        self.context
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .take();
    }

    /// The faces and defaults, whatever a panic elsewhere left in them: every
    /// write is a single push, retain or increment, so a poisoned lock still
    /// holds whole lists.
    fn lock(&self) -> std::sync::MutexGuard<'_, AppFonts> {
        self.fonts
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }
}
