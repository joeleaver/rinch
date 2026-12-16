//! [`Session`]: checking text off the UI thread, and loading the dictionaries
//! it checks with.

use std::ops::Range;
use std::sync::{Arc, OnceLock};

use crate::{PersonalDictionary, SkipRules, SpellChecker, words};

use super::*;

/// What checks words for this thread's configuration, `None` when there
/// is nothing to do: no configuration, checking off, or dictionaries that
/// turned out to hold nothing (none installed for the locale).
pub fn session() -> Option<Session> {
    ACTIVE.with(|a| {
        let a = a.borrow();
        let a = a.as_ref()?;
        if !a.config.enabled {
            return None;
        }
        if let Some(None) = a.checker.get() {
            return None;
        }
        Some(Session {
            generation: a.generation,
            checker: Arc::clone(&a.checker),
            changes: Arc::clone(&a.changes),
            dictionaries: a.config.dictionaries.clone(),
            backend: a.config.backend,
            add_to_system_dictionary: a.config.add_to_system_dictionary,
            platform: platform_options(&a.config),
            rules: a.config.skip_rules.clone(),
            debounce_ms: a.config.debounce_ms,
            require_interaction: a.config.require_interaction,
            hide_input_marks_on_blur: a.config.hide_input_marks_on_blur,
            slices: Slices {
                budget_ms: a.config.slice_budget_ms,
                max_found: a.config.slice_max_found.max(1),
                chunk_bytes: a.config.slice_chunk_bytes.max(1),
            },
            menu_suggestions: a.config.menu_suggestions,
            menu_add_to_dictionary: a.config.menu_add_to_dictionary,
            menu_no_suggestions_row: a.config.menu_no_suggestions_row,
            menu_suggest_wait_ms: a.config.menu_suggest_wait_ms,
        })
    })
}

/// A snapshot of the configuration that checks text on any thread.
#[derive(Clone)]
pub struct Session {
    generation: u64,
    checker: Arc<OnceLock<Resolved>>,
    changes: Arc<Changes>,
    dictionaries: Dictionaries,
    backend: Backend,
    add_to_system_dictionary: bool,
    platform: crate::platform::PlatformOptions,
    rules: SkipRules,
    debounce_ms: u32,
    require_interaction: bool,
    hide_input_marks_on_blur: bool,
    slices: Slices,
    menu_suggestions: usize,
    menu_add_to_dictionary: bool,
    menu_no_suggestions_row: bool,
    menu_suggest_wait_ms: u32,
}

/// How the web editor slices its checking (a [`Session`]'s copy of the
/// configuration's `slice_*` settings).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Slices {
    /// [`SpellcheckConfig::slice_budget_ms`].
    pub budget_ms: u32,
    /// [`SpellcheckConfig::slice_max_found`], at least 1.
    pub max_found: usize,
    /// [`SpellcheckConfig::slice_chunk_bytes`], at least 1.
    pub chunk_bytes: usize,
}

impl std::fmt::Debug for Session {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Session")
            .field("generation", &self.generation)
            .field("dictionaries", &self.dictionaries)
            .finish()
    }
}

impl Session {
    /// The [`generation`] it was taken at.
    pub fn generation(&self) -> u64 {
        self.generation
    }

    /// The pause after typing before edited words are checked.
    pub fn debounce_ms(&self) -> u32 {
        self.debounce_ms
    }

    /// See [`SpellcheckConfig::require_interaction`].
    pub fn require_interaction(&self) -> bool {
        self.require_interaction
    }

    /// See [`SpellcheckConfig::hide_input_marks_on_blur`].
    pub fn hide_input_marks_on_blur(&self) -> bool {
        self.hide_input_marks_on_blur
    }

    /// The web editor's slicing settings.
    pub fn slices(&self) -> Slices {
        self.slices
    }

    /// See [`SpellcheckConfig::menu_suggestions`].
    pub fn menu_suggestions(&self) -> usize {
        self.menu_suggestions
    }

    /// See [`SpellcheckConfig::menu_add_to_dictionary`].
    pub fn menu_add_to_dictionary(&self) -> bool {
        self.menu_add_to_dictionary
    }

    /// See [`SpellcheckConfig::menu_no_suggestions_row`].
    pub fn menu_no_suggestions_row(&self) -> bool {
        self.menu_no_suggestions_row
    }

    /// See [`SpellcheckConfig::menu_suggest_wait_ms`].
    pub fn menu_suggest_wait_ms(&self) -> u32 {
        self.menu_suggest_wait_ms
    }

    /// The skip rules.
    pub fn skip_rules(&self) -> &SkipRules {
        &self.rules
    }

    /// The checker, loading the system dictionaries on this thread the
    /// first time (slow: call it off the UI thread). `None` when there is
    /// none.
    pub fn checker(&self) -> Option<Arc<dyn SpellChecker>> {
        self.checker
            .get_or_init(|| {
                let loaded = load(
                    &self.dictionaries,
                    self.backend,
                    self.add_to_system_dictionary,
                    self.platform,
                );
                if let (Some(checker), Dictionaries::System { .. }) = (&loaded, &self.dictionaries)
                {
                    self.changes.subscribe(checker);
                }
                loaded
            })
            .clone()
    }

    /// The checker if it is loaded already, without loading it (cheap,
    /// for the UI thread). A word is only ever marked by a loaded one.
    pub fn loaded_checker(&self) -> Option<Arc<dyn SpellChecker>> {
        self.checker.get().cloned().flatten()
    }

    /// The misspelled words of `text` inside `ranges` (byte ranges on
    /// char boundaries; each is segmented on its own, so it should start
    /// and end at white space, as [`super::edit_region`] gives it), as
    /// byte ranges of `text`, sorted.
    pub fn check_ranges(&self, text: &str, ranges: &[Range<usize>]) -> Vec<Range<usize>> {
        let Some(checker) = self.checker() else {
            return Vec::new();
        };
        // One batch for the checker: a platform engine answers many
        // words per hop to the thread it lives on.
        let mut found: Vec<Range<usize>> = Vec::new();
        for range in ranges {
            let Some(part) = text.get(range.clone()) else {
                continue;
            };
            found.extend(
                words(part, &self.rules).map(|w| w.start + range.start..w.end + range.start),
            );
        }
        let batch: Vec<&str> = found.iter().map(|r| &text[r.clone()]).collect();
        let ok = checker.check_batch(&batch);
        let mut out: Vec<Range<usize>> = found
            .into_iter()
            .zip(ok)
            .filter(|(_, ok)| !ok)
            .map(|(r, _)| r)
            .collect();
        out.sort_by_key(|r| r.start);
        out
    }
}

/// The platform checker's tuning from `config`.
pub(crate) fn platform_options(config: &SpellcheckConfig) -> crate::platform::PlatformOptions {
    crate::platform::PlatformOptions {
        main_thread_wait: std::time::Duration::from_millis(u64::from(config.main_thread_wait_ms)),
        main_thread_slice: std::time::Duration::from_millis(u64::from(config.main_thread_slice_ms)),
    }
}

fn load(
    dictionaries: &Dictionaries,
    backend: Backend,
    to_system: bool,
    options: crate::platform::PlatformOptions,
) -> Resolved {
    match dictionaries {
        Dictionaries::Checker(c) => Some(Arc::clone(c)),
        Dictionaries::None => None,
        Dictionaries::System { locales, personal } => match backend.engine_here() {
            Engine::Platform => {
                let platform =
                    crate::PlatformChecker::with_options(locales.clone(), options).map(|c| {
                        let c = c.add_to_system_dictionary(to_system);
                        match personal {
                            Some(p) => c.with_personal_dictionary(Arc::clone(p)),
                            None => c,
                        }
                    });
                platform_or_fallback(backend, platform, || {
                    load_system(locales.as_deref(), personal)
                })
            }
            Engine::Hunspell => load_system(locales.as_deref(), personal),
            Engine::Nothing => None,
        },
    }
}

/// `platform` as the checker, or, under [`Backend::Auto`], `hunspell()`
/// when the platform checker did not start or checks no language (none
/// of the app's languages installed, or the user's have no
/// spellchecker): Chrome checks with Hunspell what Windows cannot. A
/// platform that could not name its languages yet (macOS, the main
/// thread busy) is kept.
pub(crate) fn platform_or_fallback(
    backend: Backend,
    platform: Option<crate::PlatformChecker>,
    hunspell: impl FnOnce() -> Resolved,
) -> Resolved {
    let falls_back = match &platform {
        None => true,
        Some(p) => p.platform_languages().is_some_and(|l| l.is_empty()),
    };
    if backend == Backend::Auto && falls_back {
        return hunspell();
    }
    platform.map(|p| Arc::new(p) as Arc<dyn SpellChecker>)
}

#[cfg(all(feature = "system-dictionaries", not(target_family = "wasm")))]
fn load_system(locales: Option<&[String]>, personal: &Option<Arc<PersonalDictionary>>) -> Resolved {
    let locales = match locales {
        Some(l) => l.to_vec(),
        None => crate::system::user_locales(),
    };
    let mut checker = crate::HunspellChecker::new();
    let mut loaded: Vec<String> = Vec::new();
    for locale in &locales {
        if let Some(files) = crate::system::find(locale)
            && !loaded.contains(&files.name)
            && let Ok(dictionary) = files.load()
        {
            loaded.push(files.name.clone());
            checker.add_dictionary(dictionary);
        }
    }
    if loaded.is_empty() {
        return None;
    }
    if let Some(personal) = personal {
        checker = checker.with_personal_dictionary(Arc::clone(personal));
    }
    Some(Arc::new(checker))
}

#[cfg(not(all(feature = "system-dictionaries", not(target_family = "wasm"))))]
fn load_system(_: Option<&[String]>, _: &Option<Arc<PersonalDictionary>>) -> Resolved {
    None
}
