//! A window adopting the preferred colour scheme (#3277): its document's Stylo
//! Device, and an owned theme that follows the scheme.
//!
//! The scheme is process-wide (`crate::color_scheme`); each window compares
//! its document against it every frame, in both "is there anything to do?"
//! predicates and at the top of `resolve_and_repaint`, as it does the
//! reduced-motion preference.

use super::RinchApp;

impl RinchApp {
    /// Whether the document's preferred colour scheme differs from the
    /// process's: the system's setting or the app's override changed since
    /// the document last took it.
    pub(crate) fn color_scheme_owed(&self) -> bool {
        self.doc.as_ref().is_some_and(|d| {
            d.borrow().prefers_dark_color_scheme() != crate::color_scheme::current().is_dark()
        })
    }

    /// Give the document the process's colour scheme when it is owed
    /// ([`Self::color_scheme_owed`]): its Device answers
    /// `prefers-color-scheme` with it and everything restyles, and an owned
    /// theme that follows the scheme is generated again. Returns whether it
    /// changed.
    pub(crate) fn adopt_color_scheme(&mut self) -> bool {
        if !self.color_scheme_owed() {
            return false;
        }
        let dark = crate::color_scheme::current().is_dark();
        if let Some(doc) = &self.doc {
            doc.borrow_mut().set_prefers_dark_color_scheme(dark);
        }
        #[cfg(feature = "theme")]
        if let Some(props) = &self.owned_theme_following {
            let theme = crate::generate_theme(props);
            self.set_owned_theme(Some(theme));
        }
        self.scene_dirty = true;
        #[cfg(software_shell)]
        self.invalidate_previous_frame(rinch_dom::perf::FullRepaintReason::Invalidated);
        true
    }

    /// Set this document's own theme from `props` (an embed context, a
    /// `TestApp`), and keep the props while it follows the colour scheme, so
    /// a change of scheme generates it again (#3277).
    #[cfg(feature = "theme")]
    #[cfg_attr(not(any(feature = "embed", feature = "testing")), allow(dead_code))]
    pub(crate) fn set_owned_theme_props(
        &mut self,
        props: &rinch_core::element::ThemeProviderProps,
    ) {
        self.owned_theme_following = props.follow_color_scheme.then(|| props.clone());
        self.set_owned_theme(Some(crate::generate_theme(props)));
    }
}
