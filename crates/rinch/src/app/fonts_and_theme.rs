//! App fonts, system font and reduced-motion refreshes, and the theme CSS a
//! document shows.

use super::*;

/// Identifies which theme CSS a document is showing without holding the CSS:
/// the thread-global slot at a [generation](rinch_core::current_theme_css_generation),
/// or the document's own CSS at [`RinchApp::owned_theme_generation`].
#[cfg(feature = "theme")]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ThemeKey {
    Global(u64),
    Owned(u64),
}

impl RinchApp {
    /// Register an app-bundled font, and the CSS names it answers to.
    ///
    /// Call this **before** [`mount_component`](Self::mount_component): the
    /// first layout pass measures against whatever is registered when it runs,
    /// and a face that arrives afterwards can only reflow what has already been
    /// drawn. Registering late is still honoured — it reaches the live
    /// document as well as the next mount — it is simply a frame behind.
    /// [`App::fonts`](crate::App::fonts) is the way to have no ordering to get
    /// wrong at all.
    ///
    /// See [`AppFont`] for what a face is reachable *as*: registering it is
    /// enough for `font-family: <its own name>`, and nothing else. A generic
    /// like `monospace` is a slot, not a name, and is only answered by a face
    /// that asked to fill it.
    ///
    /// The bytes may be owned ([`AppFont::from_data`]); the app keeps them for
    /// as long as it lives and drops them with it (#2101).
    pub fn register_app_font(&mut self, font: AppFont) {
        self.register_pending(PendingFont {
            font,
            fill_empty_generics: false,
        });
    }

    /// Register every face a build bundled, in order.
    ///
    /// The one statement both shells use, so "the Android path forgot to
    /// register them" cannot be a *different* shape of code from the desktop
    /// path — it is the same call or it is missing. Order matters: two faces
    /// claiming one generic resolve in registration order.
    pub fn register_app_fonts(&mut self, fonts: &[AppFont]) {
        for font in fonts {
            self.register_app_font(font.clone());
        }
    }

    /// Register font data for text rendering, wasm-style: a face that says
    /// nothing about what it is for.
    ///
    /// The face answers its own family name, joins the last-resort fallback
    /// chain for every script (what a platform with **no** system fonts needs,
    /// and why this is the shape the wasm and embed paths have always used),
    /// and fills the generic slots of its own class — `sans-serif` and
    /// `system-ui` for a sans-serif face, `serif` for a serif, `monospace` for
    /// a fixed-pitch one, none for a script or symbol face — **only where the
    /// slot is empty** ([`rinch_dom::fonts::fill_empty_generics`]). So on wasm
    /// the default theme's stack, which ends in `sans-serif`, has a face to
    /// render with, and on a desktop, where the platform fills every slot,
    /// registering data changes no generic at all (#2102). A later face never
    /// replaces an earlier one in a slot. To put a face in a slot the platform
    /// already fills, claim it: [`register_app_font`](Self::register_app_font)
    /// with [`AppFont::sans_serif`] or [`AppFont::with_generics`].
    ///
    /// On a platform that does have system fonts, prefer `register_app_font`:
    /// see [`AppFont::script_fallback`] for what claiming every script's
    /// fallback costs there.
    ///
    /// The data should be a TrueType (.ttf) or OpenType (.otf) font file:
    /// `&'static` bytes, or owned ones ([`FontData`]), which the app drops
    /// when it is dropped (#2101).
    pub fn register_font_data(&mut self, data: impl Into<FontData>) {
        self.register_pending(PendingFont::data(data));
    }

    /// Register `font` on every font context the app has, and keep it for the
    /// next mount.
    pub(super) fn register_pending(&mut self, font: PendingFont) {
        // The hit-test context is a second, independent `FontContext` used to
        // re-measure text for caret placement. It has to agree with the render
        // one glyph for glyph or a tap lands on the wrong character (issue
        // #492), so every registration goes to both.
        font.register_on(&mut self.hit_test_font_cx);
        // A font registered after the mount still belongs to the document that
        // is already on screen; without this it would reach only the *next*
        // one, which for a shell app is never.
        if let Some(doc) = &self.doc {
            let mut doc = doc.borrow_mut();
            font.register_on(&mut doc.font_cx);
            // A text control is sized from its font's metrics, cached against
            // the font properties; a new face can change which face that is
            // (#1177).
            doc.note_fonts_registered();
        }
        self.pending_fonts.push(font);
    }

    /// Whether the document answers `prefers-reduced-motion` other than the
    /// process's preference says (#2209): the OS's setting or the app's
    /// override changed since it was parsed.
    pub(crate) fn reduced_motion_owed(&self) -> bool {
        self.doc.as_ref().is_some_and(|d| {
            d.borrow().prefers_reduced_motion()
                != rinch_dom::reduced_motion::prefers_reduced_motion()
        })
    }

    /// Re-answer `prefers-reduced-motion` in the document when it is owed
    /// ([`Self::reduced_motion_owed`]): its sheets that name the feature are
    /// re-parsed and everything restyles. Returns whether it changed.
    pub(crate) fn adopt_reduced_motion(&mut self) -> bool {
        if !self.reduced_motion_owed() {
            return false;
        }
        if let Some(doc) = &self.doc {
            doc.borrow_mut()
                .set_prefers_reduced_motion(rinch_dom::reduced_motion::prefers_reduced_motion());
        }
        self.scene_dirty = true;
        #[cfg(software_shell)]
        self.invalidate_previous_frame(rinch_dom::perf::FullRepaintReason::Invalidated);
        true
    }

    /// Whether the shared system-font scan was refreshed
    /// ([`rinch_dom::fonts::refresh_system_fonts`]) since this app's font
    /// contexts were built (#2486).
    pub(crate) fn system_fonts_owed(&self) -> bool {
        self.system_fonts_generation != rinch_dom::fonts::system_fonts_generation()
    }

    /// Rebuild both font contexts over a refreshed system-font scan, register
    /// the app's fonts on them again, and invalidate everything measured or
    /// shaped against the old fonts (#2486). A no-op, one atomic load, when
    /// nothing was refreshed. Returns whether it rebuilt.
    ///
    /// The contexts are rebuilt, not patched: a fontique collection's system
    /// part cannot be replaced, and a rescan gives every system family a new
    /// id, so the generic slots (the #322 repair, the `FontDefaults`, a face's
    /// claim) are made again from the new ids, as a start-up makes them.
    pub(crate) fn adopt_refreshed_system_fonts(&mut self) -> bool {
        if !self.system_fonts_owed() {
            return false;
        }
        self.system_fonts_generation = rinch_dom::fonts::system_fonts_generation();
        rinch_dom::fonts::rebuild_font_context(&mut self.hit_test_font_cx);
        for font in &self.pending_fonts {
            font.register_on(&mut self.hit_test_font_cx);
        }
        if let Some(doc) = &self.doc {
            let mut doc = doc.borrow_mut();
            rinch_dom::fonts::rebuild_font_context(&mut doc.font_cx);
            for font in &self.pending_fonts {
                font.register_on(&mut doc.font_cx);
            }
            // The same invalidation a late registration needs: font-metric
            // units (the #2439 cache), text controls (#1177), shaped text and
            // every text measure.
            doc.note_fonts_registered();
        }
        // A face can change with no box moving; repaint everything.
        self.scene_dirty = true;
        #[cfg(software_shell)]
        self.invalidate_previous_frame(rinch_dom::perf::FullRepaintReason::Invalidated);
        true
    }

    /// Diagnostic: test font resolution by building a small Parley layout.
    /// Returns a string like "width=X, height=Y, glyphs=N" or error info.
    pub fn diagnose_fonts(&self, font_stack: &str) -> String {
        if let Some(doc) = &self.doc {
            let mut d = doc.borrow_mut();
            let mut layout_cx: parley::LayoutContext<peniko::Brush> = parley::LayoutContext::new();
            let text = "Test";
            let family = rinch_dom::fonts::parley_text_family(&mut d.font_cx, font_stack, text);
            let mut builder = layout_cx.ranged_builder(&mut d.font_cx, text, 1.0, true);
            builder.push_default(parley::style::StyleProperty::FontSize(16.0));
            family.push_to(&mut builder);
            let mut layout = builder.build(text);
            layout.break_all_lines(None);
            let mut glyph_count = 0;
            for line in layout.lines() {
                for item in line.items() {
                    if let parley::layout::PositionedLayoutItem::GlyphRun(_run) = item {
                        glyph_count += _run.glyphs().count();
                    }
                }
            }
            format!(
                "font_stack='{}' width={:.1} height={:.1} glyphs={}",
                font_stack,
                layout.width(),
                layout.height(),
                glyph_count
            )
        } else {
            "no doc mounted".to_string()
        }
    }

    // ── Component mounting ───────────────────────────────────────────────

    /// Set (or clear) this document's own theme as this CSS alone, with no
    /// component sheets: for tests.
    #[cfg(all(test, feature = "theme"))]
    pub(crate) fn set_owned_theme_css(&mut self, css: Option<String>) {
        self.set_owned_theme(css.map(rinch_core::ThemeCss::from_text));
    }

    /// Set (or clear) this document's own theme, its component sheets
    /// separate from its head (#3315). Embed contexts are the only
    /// production caller.
    #[cfg(feature = "theme")]
    #[cfg_attr(
        not(any(feature = "gpu-renderer", feature = "embed")),
        allow(dead_code)
    )]
    pub(crate) fn set_owned_theme(&mut self, theme: Option<rinch_core::ThemeCss>) {
        if self.owned_theme_css != theme {
            self.owned_theme_css = theme;
            self.owned_theme_generation = self.owned_theme_generation.wrapping_add(1);
        }
    }

    /// Which theme CSS [`Self::effective_theme`] would return, as a cheap
    /// key: it changes exactly when that CSS does. `resolve_and_repaint` asks
    /// this on every pass — every `ReRender` — and used to clone and compare
    /// the whole stylesheet string instead.
    #[cfg(feature = "theme")]
    pub(crate) fn theme_key(&self) -> ThemeKey {
        match self.owned_theme_css {
            Some(_) => ThemeKey::Owned(self.owned_theme_generation),
            None => ThemeKey::Global(rinch_core::current_theme_css_generation()),
        }
    }

    /// Whether the theme CSS moved since this document last applied it
    /// ([`Self::theme_key`] against `last_theme_key`). A theme change dirties
    /// no node, so, like a decoded image, it is folded into both "is there
    /// anything to do?" predicates: the Android loop resolves only when
    /// [`Self::has_pending_layout`] says so, and a dark-mode toggle from a
    /// menu item or a timer used to restyle nothing there (#1144).
    /// `resolve_and_repaint` applies it and records the key. Before a mount
    /// there is no document to restyle, so nothing is owed.
    pub(crate) fn theme_change_owed(&self) -> bool {
        #[cfg(feature = "theme")]
        {
            self.doc.is_some() && self.last_theme_key != Some(self.theme_key())
        }
        #[cfg(not(feature = "theme"))]
        {
            false
        }
    }

    /// The theme this document should be using: the per-document owned theme
    /// when set (embed contexts, issue #138), otherwise the thread-global slot
    /// (the single-root shell/web/android default).
    #[cfg(feature = "theme")]
    pub(crate) fn effective_theme(&self) -> Option<rinch_core::ThemeCss> {
        match &self.owned_theme_css {
            Some(theme) => Some(theme.clone()),
            None => rinch_core::get_current_theme(),
        }
    }
}
