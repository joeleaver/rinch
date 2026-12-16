//! The configuration held per UI thread, its listeners, and the changes the
//! checker reports.

use std::cell::RefCell;
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, OnceLock};

use crate::{ListenerId, PersonalDictionaryChange, SpellChange, SpellChecker};

use super::*;

pub(crate) type Resolved = Option<Arc<dyn SpellChecker>>;

/// Whether [`Dictionaries::System`] can find anything on this target.
pub(super) const SYSTEM_DICTIONARIES: bool = cfg!(all(
    feature = "system-dictionaries",
    not(target_family = "wasm")
));

pub(super) struct Active {
    pub(super) config: SpellcheckConfig,
    pub(super) generation: u64,
    pub(super) checker: Arc<OnceLock<Resolved>>,
    pub(super) changes: Arc<Changes>,
}

type ChangeListener = Rc<dyn Fn()>;

/// What the checker reported changing in the words it accepts beyond its
/// dictionaries, since [`deliver_changes`] last looked. Its listener runs
/// on whatever thread made the change; the flags carry it to the UI
/// thread.
#[derive(Default)]
pub(super) struct Changes {
    /// A word was added to the personal dictionary or ignored: some marks
    /// may now be correct.
    accepted: AtomicBool,
    /// A word was removed, or the ignores forgotten: a correct word may
    /// now be misspelled, so everything is checked again.
    rejected: AtomicBool,
    /// The checker listened to, and the listener's id.
    subscription: Mutex<Option<(Arc<dyn SpellChecker>, ListenerId)>>,
}

impl Changes {
    pub(super) fn subscribe(self: &Arc<Self>, checker: &Arc<dyn SpellChecker>) {
        let weak = Arc::downgrade(self);
        let id = checker.add_change_listener(Box::new(move |change| {
            let Some(changes) = weak.upgrade() else {
                return;
            };
            let flag = match change {
                SpellChange::Personal(PersonalDictionaryChange::Added(_))
                | SpellChange::Ignored(_) => &changes.accepted,
                SpellChange::Personal(PersonalDictionaryChange::Removed(_))
                | SpellChange::IgnoresCleared => &changes.rejected,
            };
            flag.store(true, Ordering::Release);
            wake();
        }));
        if let Some(id) = id {
            *self.subscription.lock().unwrap_or_else(|e| e.into_inner()) =
                Some((Arc::clone(checker), id));
        }
    }

    fn unsubscribe(&self) {
        let taken = self
            .subscription
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .take();
        if let Some((checker, id)) = taken {
            checker.remove_change_listener(id);
        }
    }
}

type Wake = Arc<dyn Fn() + Send + Sync>;

static WAKE: Mutex<Option<Wake>> = Mutex::new(None);

fn wake() {
    let wake = WAKE.lock().unwrap_or_else(|e| e.into_inner()).clone();
    if let Some(wake) = wake {
        wake();
    }
}

/// Sets what is called, on any thread, when the checker reports a change
/// to the words it accepts (a word added to the personal dictionary,
/// ignored, removed). The host makes it run [`deliver_changes`] on its UI
/// thread; rinch's runtime installs one at the first interaction with a
/// checked field.
pub fn set_change_wake(wake: impl Fn() + Send + Sync + 'static) {
    *WAKE.lock().unwrap_or_else(|e| e.into_inner()) = Some(Arc::new(wake));
}

thread_local! {
    pub(super) static ACTIVE: RefCell<Option<Active>> = const { RefCell::new(None) };
    static GENERATION: std::cell::Cell<u64> = const { std::cell::Cell::new(0) };
    static LISTENERS: RefCell<Vec<(u64, ChangeListener)>> = const { RefCell::new(Vec::new()) };
    static NEXT_LISTENER: std::cell::Cell<u64> = const { std::cell::Cell::new(0) };
    static WORD_LISTENERS: RefCell<Vec<(u64, ChangeListener)>> = const { RefCell::new(Vec::new()) };
}

/// Installs `config` for this (UI) thread and tells every
/// [`on_config_change`] listener, which drop their marks and check again
/// (also on the first one: an editor made before the app configured
/// anything is waiting for it).
pub fn set_config(config: impl Into<SpellcheckConfig>) {
    let config = config.into();
    let checker = Arc::new(OnceLock::new());
    let changes = Arc::new(Changes::default());
    match &config.dictionaries {
        Dictionaries::Checker(c) => {
            changes.subscribe(c);
            let _ = checker.set(Some(Arc::clone(c)));
        }
        Dictionaries::None => {
            let _ = checker.set(None);
        }
        // Nothing to discover in a browser (`system` is compiled out on
        // wasm32, and there is no platform checker): settled now, so
        // [`session`] answers `None` and an app that supplied no
        // dictionaries does no spellcheck work at all.
        Dictionaries::System { .. } if config.backend.engine_here() == Engine::Nothing => {
            let _ = checker.set(None);
        }
        Dictionaries::System { .. } => {}
    }
    let generation = GENERATION.with(|g| {
        g.set(g.get() + 1);
        g.get()
    });
    let old = ACTIVE.with(|a| {
        a.borrow_mut().replace(Active {
            config,
            generation,
            checker,
            changes,
        })
    });
    if let Some(old) = old {
        old.changes.unsubscribe();
    }
    notify();
}

/// Turns checking on or off, keeping the rest of the configuration.
pub fn set_enabled(enabled: bool) {
    let mut config = config().unwrap_or_default();
    config.enabled = enabled;
    set_config(config);
}

/// Forgets this thread's configuration: no field is checked after it.
pub fn clear_config() {
    let old = ACTIVE.with(|a| a.borrow_mut().take());
    if let Some(old) = old {
        old.changes.unsubscribe();
        GENERATION.with(|g| g.set(g.get() + 1));
        notify();
    }
}

/// Calls `listener` (on this thread, from [`deliver_changes`]) after the
/// checker accepted more words: a word added to the personal dictionary
/// or ignored. A UI drops the marks that are now correct. Answers an id
/// for [`remove_words_listener`]. (A word removed calls the
/// [`on_config_change`] listeners instead: everything is checked again.)
pub fn on_words_accepted(listener: impl Fn() + 'static) -> u64 {
    let id = NEXT_LISTENER.with(|n| {
        n.set(n.get() + 1);
        n.get()
    });
    WORD_LISTENERS.with(|l| l.borrow_mut().push((id, Rc::new(listener))));
    id
}

/// Removes an [`on_words_accepted`] listener.
pub fn remove_words_listener(id: u64) {
    WORD_LISTENERS.with(|l| l.borrow_mut().retain(|(i, _)| *i != id));
}

/// Hands what the checker reported since the last call to this thread's
/// listeners: a word accepted calls the [`on_words_accepted`] listeners,
/// a word removed (or the ignores cleared) starts a new [`generation`]
/// and calls the [`on_config_change`] listeners, which check everything
/// again. Call on the UI thread; [`set_change_wake`] says when.
pub fn deliver_changes() {
    let Some(changes) = ACTIVE.with(|a| a.borrow().as_ref().map(|a| Arc::clone(&a.changes))) else {
        return;
    };
    let rejected = changes.rejected.swap(false, Ordering::AcqRel);
    let accepted = changes.accepted.swap(false, Ordering::AcqRel);
    if rejected {
        let generation = GENERATION.with(|g| {
            g.set(g.get() + 1);
            g.get()
        });
        ACTIVE.with(|a| {
            if let Some(a) = a.borrow_mut().as_mut() {
                a.generation = generation;
            }
        });
        notify();
    } else if accepted {
        let listeners: Vec<ChangeListener> =
            WORD_LISTENERS.with(|l| l.borrow().iter().map(|(_, f)| Rc::clone(f)).collect());
        for f in listeners {
            f();
        }
    }
}

/// Adds `word` to the checker's personal dictionary (which tells the
/// app's [`PersonalDictionary`](crate::PersonalDictionary) listeners, so it
/// can save it) and drops
/// every mark of it at once, in every field and editor of this thread.
/// What the text context menu's "Add to dictionary" runs. Call on the UI
/// thread. `false` (nothing done) when no checker is loaded: spellcheck
/// off, or nothing checked yet.
pub fn add_to_dictionary(word: &str) -> bool {
    let Some((checker, changes)) = ACTIVE.with(|a| {
        let a = a.borrow();
        let a = a.as_ref()?;
        let checker = a.checker.get()?.clone()?;
        Some((checker, Arc::clone(&a.changes)))
    }) else {
        return false;
    };
    checker.add_to_dictionary(word);
    // Also for a checker that reports no changes (no listener).
    changes.accepted.store(true, Ordering::Release);
    deliver_changes();
    true
}

fn notify() {
    let listeners: Vec<ChangeListener> =
        LISTENERS.with(|l| l.borrow().iter().map(|(_, f)| Rc::clone(f)).collect());
    for f in listeners {
        f();
    }
}

/// This thread's configuration, `None` before [`set_config`].
pub fn config() -> Option<SpellcheckConfig> {
    ACTIVE.with(|a| a.borrow().as_ref().map(|a| a.config.clone()))
}

/// Counts [`set_config`] and [`clear_config`] calls: marks made under an
/// older generation are stale.
pub fn generation() -> u64 {
    GENERATION.with(|g| g.get())
}

/// Calls `listener` after each [`set_config`] and each [`clear_config`]
/// that removed one. Answers an id for
/// [`remove_config_listener`].
pub fn on_config_change(listener: impl Fn() + 'static) -> u64 {
    let id = NEXT_LISTENER.with(|n| {
        n.set(n.get() + 1);
        n.get()
    });
    LISTENERS.with(|l| l.borrow_mut().push((id, Rc::new(listener))));
    id
}

/// Removes a [`on_config_change`] listener.
pub fn remove_config_listener(id: u64) {
    LISTENERS.with(|l| l.borrow_mut().retain(|(i, _)| *i != id));
}

/// Whether [`session`] would answer `Some`, without building one: the
/// cheap test a hot path asks first.
pub fn is_active() -> bool {
    ACTIVE.with(|a| {
        a.borrow()
            .as_ref()
            .is_some_and(|a| a.config.enabled && !matches!(a.checker.get(), Some(None)))
    })
}
