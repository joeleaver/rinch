//! The app's configuration: [`SpellcheckConfig`], its backends and dictionaries,
//! and the defaults.

use std::sync::Arc;

use crate::{PersonalDictionary, SkipRules, SpellChecker};

use super::*;

/// Chrome's idle delay before a typed word is checked: measured in Chrome
/// 158 (#2862), a word typed with no separator after it is unmarked 0.5 s
/// after the last key and marked at 1 s.
pub const DEFAULT_DEBOUNCE_MS: u32 = 1000;

/// The default [`SpellcheckConfig::main_thread_wait_ms`]:
/// [`crate::platform::MAIN_THREAD_WAIT`].
pub const DEFAULT_MAIN_THREAD_WAIT_MS: u32 = 2000;

/// The default [`SpellcheckConfig::main_thread_slice_ms`]:
/// [`crate::platform::MAIN_THREAD_SLICE`].
pub const DEFAULT_MAIN_THREAD_SLICE_MS: u32 = 3;

/// The web editor's default [`SpellcheckConfig::slice_budget_ms`].
pub const DEFAULT_SLICE_BUDGET_MS: u32 = 3;

/// The web editor's default [`SpellcheckConfig::slice_max_found`].
pub const DEFAULT_SLICE_MAX_FOUND: usize = 100;

/// The web editor's default [`SpellcheckConfig::slice_chunk_bytes`].
pub const DEFAULT_SLICE_CHUNK_BYTES: usize = 512;
/// How many suggestions the text context menu offers: Chrome 158's
/// context menu shows three (measured, #2862), although its engine asks
/// for [`crate::DEFAULT_MAX_SUGGESTIONS`].
pub const DEFAULT_MENU_SUGGESTIONS: usize = 3;

/// How long a right press on a misspelled word waits for its suggestions
/// before the menu opens without them (they fill in when they come).
pub const DEFAULT_MENU_SUGGEST_WAIT_MS: u32 = 100;

/// Which engine checks [`Dictionaries::System`]: the platform's own
/// spellchecker or Hunspell. The app's own checker
/// ([`Dictionaries::Checker`]) is used whatever this says.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Backend {
    /// The platform's spellchecker where there is one (macOS, Windows:
    /// [`crate::PlatformChecker`]), Hunspell with the system's
    /// dictionaries elsewhere (Linux, Android). Chrome's choice; the
    /// default.
    #[default]
    Auto,
    /// Always Hunspell with the system's dictionaries, also on macOS and
    /// Windows (where there are usually none installed: nothing is
    /// marked then unless `$DICPATH` or the app's locales find some).
    Hunspell,
    /// Always the platform's spellchecker; nothing is marked on a target
    /// that has none.
    Platform,
}

/// The engine [`Dictionaries::System`] resolves to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Engine {
    /// [`crate::PlatformChecker`].
    Platform,
    /// [`crate::HunspellChecker`] over the system's dictionaries.
    Hunspell,
    /// Nothing: no word is ever marked.
    Nothing,
}

impl Backend {
    /// What this choice resolves to on a target with (or without) a
    /// platform spellchecker and system Hunspell dictionaries.
    pub fn engine(self, platform: bool, hunspell: bool) -> Engine {
        match self {
            Backend::Auto if platform => Engine::Platform,
            Backend::Platform if platform => Engine::Platform,
            Backend::Auto | Backend::Hunspell if hunspell => Engine::Hunspell,
            _ => Engine::Nothing,
        }
    }

    /// [`engine`](Self::engine) on this build.
    pub fn engine_here(self) -> Engine {
        self.engine(crate::platform::AVAILABLE, SYSTEM_DICTIONARIES)
    }
}

/// Where the words come from.
#[derive(Clone)]
pub enum Dictionaries {
    /// The system's spellchecking: the platform's spellchecker on macOS
    /// and Windows, the system's Hunspell dictionaries
    /// (`/usr/share/hunspell`, …) elsewhere, as
    /// [`SpellcheckConfig::backend`] chooses. `locales` are the languages
    /// to check, or the user's when `None` (the platform's own language
    /// settings; for Hunspell, [`crate::system::user_locales`]). Loaded
    /// on the checking thread the first time a word is checked. Nothing
    /// found marks nothing.
    System {
        /// The locales to load (`en_US`, `de`); `None` is the user's.
        locales: Option<Vec<String>>,
        /// The personal dictionary to share with the checker; `None`
        /// gives it an empty one of its own.
        personal: Option<Arc<PersonalDictionary>>,
    },
    /// The app's own checker (bundled dictionaries, a platform engine).
    Checker(Arc<dyn SpellChecker>),
    /// Nothing to check against: nothing is ever marked.
    None,
}

impl std::fmt::Debug for Dictionaries {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Dictionaries::System { locales, personal } => f
                .debug_struct("System")
                .field("locales", locales)
                .field("personal", &personal.as_ref().map(|p| p.len()))
                .finish(),
            Dictionaries::Checker(c) => f.debug_tuple("Checker").field(&c.languages()).finish(),
            Dictionaries::None => f.write_str("None"),
        }
    }
}

/// The app's spellcheck settings. [`Default`] is Chrome's: on, the
/// system's spellchecking for the user's languages (the platform's
/// checker on macOS and Windows, Hunspell dictionaries elsewhere:
/// [`Backend::Auto`]), [`SkipRules::default`] (which
/// skips URLs, emails, words with digits and all-caps words, a deliberate
/// exception to Chrome), and a [`DEFAULT_DEBOUNCE_MS`] pause after typing.
/// `SpellcheckConfig::from(false)` turns it off.
#[derive(Clone, Debug)]
pub struct SpellcheckConfig {
    /// The app-wide switch. Off, no field and no editor is checked, and
    /// no marks are kept.
    pub enabled: bool,
    /// Where the words come from.
    pub dictionaries: Dictionaries,
    /// What is never checked.
    pub skip_rules: SkipRules,
    /// How long typing must pause before the edited words are checked.
    pub debounce_ms: u32,
    /// Check a field only once the user has interacted with it (pressed
    /// in it, tabbed onto it, typed in it), as Chrome does. Off, every
    /// checked field on screen is checked as soon as it is laid out, and
    /// a value the app writes is checked after the debounce, at the cost
    /// of a walk over the document's controls on each frame that changed
    /// something.
    pub require_interaction: bool,
    /// Hide a single-line `<input>`'s marks while it does not have the
    /// keyboard, as Chrome does (a `<textarea>` and the editor keep
    /// theirs). Off, an `<input>` shows its marks blurred too.
    pub hide_input_marks_on_blur: bool,
    /// The web editor only (a browser page has no checking thread): how
    /// long one slice of checking may take, applying its marks included,
    /// before it lets the page run. Default [`DEFAULT_SLICE_BUDGET_MS`].
    pub slice_budget_ms: u32,
    /// The web editor only: the most misspellings one slice marks
    /// (each new mark is a `<span>` the browser builds). Default
    /// [`DEFAULT_SLICE_MAX_FOUND`].
    pub slice_max_found: usize,
    /// The web editor only: a dirty range is cut at white space into
    /// pieces of about this many bytes, the unit a slice checks between
    /// two looks at the clock. Default [`DEFAULT_SLICE_CHUNK_BYTES`].
    pub slice_chunk_bytes: usize,
    /// How many suggestions the text context menu shows above its edit
    /// rows for a misspelled word ([`DEFAULT_MENU_SUGGESTIONS`], Chrome's
    /// three). `0` shows none and never asks the engine for any.
    pub menu_suggestions: usize,
    /// Whether the text context menu offers "Add to dictionary" for a
    /// misspelled word (default `true`, as Chrome does).
    pub menu_add_to_dictionary: bool,
    /// Which engine checks [`Dictionaries::System`] (default
    /// [`Backend::Auto`]: the platform's spellchecker on macOS and
    /// Windows, Hunspell elsewhere).
    pub backend: Backend,
    /// With the platform's spellchecker, whether a word added to the
    /// personal dictionary also goes to the system's user dictionary
    /// (and a removed one leaves it), so other apps accept it too.
    /// Default `true`, as Chrome does. Hunspell has no system dictionary
    /// to write to; this does nothing there.
    pub add_to_system_dictionary: bool,
    /// macOS's platform checker: how long a check made off the main
    /// thread waits for it (the words then count as correct). Default
    /// [`DEFAULT_MAIN_THREAD_WAIT_MS`].
    pub main_thread_wait_ms: u32,
    /// macOS's platform checker: about how long one slice of a check
    /// holds the main thread (at least one word). Default
    /// [`DEFAULT_MAIN_THREAD_SLICE_MS`].
    pub main_thread_slice_ms: u32,
    /// Whether the text context menu shows a disabled "No spelling
    /// suggestions" row for a misspelled word the engine has no
    /// suggestion for. Default `false`: Chrome 158 shows no row then
    /// (measured, #2862), only "Add to dictionary".
    pub menu_no_suggestions_row: bool,
    /// How long the press that opens the text context menu waits for a
    /// misspelled word's suggestions ([`DEFAULT_MENU_SUGGEST_WAIT_MS`]).
    /// Past it the menu opens without them and fills them in when they
    /// arrive. `0` never waits.
    pub menu_suggest_wait_ms: u32,
}

impl Default for SpellcheckConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            dictionaries: Dictionaries::System {
                locales: None,
                personal: None,
            },
            skip_rules: SkipRules::default(),
            debounce_ms: DEFAULT_DEBOUNCE_MS,
            require_interaction: true,
            hide_input_marks_on_blur: true,
            slice_budget_ms: DEFAULT_SLICE_BUDGET_MS,
            slice_max_found: DEFAULT_SLICE_MAX_FOUND,
            slice_chunk_bytes: DEFAULT_SLICE_CHUNK_BYTES,
            menu_suggestions: DEFAULT_MENU_SUGGESTIONS,
            menu_add_to_dictionary: true,
            backend: Backend::Auto,
            add_to_system_dictionary: true,
            main_thread_wait_ms: DEFAULT_MAIN_THREAD_WAIT_MS,
            main_thread_slice_ms: DEFAULT_MAIN_THREAD_SLICE_MS,
            menu_no_suggestions_row: false,
            menu_suggest_wait_ms: DEFAULT_MENU_SUGGEST_WAIT_MS,
        }
    }
}

impl From<bool> for SpellcheckConfig {
    fn from(enabled: bool) -> Self {
        Self {
            enabled,
            ..Self::default()
        }
    }
}

impl SpellcheckConfig {
    /// The default (on, the system's spellchecking).
    pub fn new() -> Self {
        Self::default()
    }

    /// Turns checking on or off.
    pub fn enabled(mut self, enabled: bool) -> Self {
        self.enabled = enabled;
        self
    }

    /// The system's spellchecking for these languages instead of the
    /// user's (the platform checker's, or the Hunspell dictionaries).
    pub fn languages<I, S>(mut self, locales: I) -> Self
    where
        I: IntoIterator<Item = S>,
        S: Into<String>,
    {
        let locales = Some(locales.into_iter().map(Into::into).collect());
        self.dictionaries = match self.dictionaries {
            Dictionaries::System { personal, .. } => Dictionaries::System { locales, personal },
            _ => Dictionaries::System {
                locales,
                personal: None,
            },
        };
        self
    }

    /// Shares `personal` with the system-dictionary checker (the app loads
    /// and saves it).
    pub fn personal_dictionary(mut self, personal: Arc<PersonalDictionary>) -> Self {
        self.dictionaries = match self.dictionaries {
            Dictionaries::System { locales, .. } => Dictionaries::System {
                locales,
                personal: Some(personal),
            },
            _ => Dictionaries::System {
                locales: None,
                personal: Some(personal),
            },
        };
        self
    }

    /// Which engine checks the system's spellchecking ([`Backend`]).
    pub fn backend(mut self, backend: Backend) -> Self {
        self.backend = backend;
        self
    }

    /// Whether "Add to dictionary" also writes to the system's user
    /// dictionary with the platform's spellchecker (default `true`).
    pub fn add_to_system_dictionary(mut self, on: bool) -> Self {
        self.add_to_system_dictionary = on;
        self
    }

    /// See [`SpellcheckConfig::main_thread_wait_ms`] (macOS).
    pub fn main_thread_wait_ms(mut self, ms: u32) -> Self {
        self.main_thread_wait_ms = ms;
        self
    }

    /// See [`SpellcheckConfig::main_thread_slice_ms`] (macOS).
    pub fn main_thread_slice_ms(mut self, ms: u32) -> Self {
        self.main_thread_slice_ms = ms;
        self
    }

    /// Checks with the app's own checker.
    pub fn checker(mut self, checker: impl SpellChecker + 'static) -> Self {
        self.dictionaries = Dictionaries::Checker(Arc::new(checker));
        self
    }

    /// Checks with a checker the app keeps a handle to.
    pub fn shared_checker(mut self, checker: Arc<dyn SpellChecker>) -> Self {
        self.dictionaries = Dictionaries::Checker(checker);
        self
    }

    /// The skip rules.
    pub fn skip_rules(mut self, rules: SkipRules) -> Self {
        self.skip_rules = rules;
        self
    }

    /// The pause after typing before edited words are checked.
    pub fn debounce_ms(mut self, ms: u32) -> Self {
        self.debounce_ms = ms;
        self
    }

    /// Whether a field waits for the user's interaction before it is
    /// checked (default `true`, Chrome's rule).
    pub fn require_interaction(mut self, on: bool) -> Self {
        self.require_interaction = on;
        self
    }

    /// Whether a blurred `<input>` hides its marks (default `true`, as
    /// Chrome does).
    pub fn hide_input_marks_on_blur(mut self, on: bool) -> Self {
        self.hide_input_marks_on_blur = on;
        self
    }

    /// See [`SpellcheckConfig::slice_budget_ms`] (the web editor).
    pub fn slice_budget_ms(mut self, ms: u32) -> Self {
        self.slice_budget_ms = ms;
        self
    }

    /// See [`SpellcheckConfig::slice_max_found`] (the web editor).
    pub fn slice_max_found(mut self, n: usize) -> Self {
        self.slice_max_found = n.max(1);
        self
    }

    /// See [`SpellcheckConfig::slice_chunk_bytes`] (the web editor).
    pub fn slice_chunk_bytes(mut self, bytes: usize) -> Self {
        self.slice_chunk_bytes = bytes.max(1);
        self
    }

    /// How many suggestions the text context menu shows (default
    /// [`DEFAULT_MENU_SUGGESTIONS`]; `0` for none).
    pub fn menu_suggestions(mut self, count: usize) -> Self {
        self.menu_suggestions = count;
        self
    }

    /// Whether the text context menu offers "Add to dictionary" (default
    /// `true`).
    pub fn menu_add_to_dictionary(mut self, on: bool) -> Self {
        self.menu_add_to_dictionary = on;
        self
    }

    /// Whether the text context menu shows a disabled "No spelling
    /// suggestions" row when there are none (default `false`, Chrome's).
    pub fn menu_no_suggestions_row(mut self, on: bool) -> Self {
        self.menu_no_suggestions_row = on;
        self
    }

    /// How long the menu's press waits for suggestions (default
    /// [`DEFAULT_MENU_SUGGEST_WAIT_MS`]).
    pub fn menu_suggest_wait_ms(mut self, ms: u32) -> Self {
        self.menu_suggest_wait_ms = ms;
        self
    }
}
