//! The registration token a menu build holds, and arming a `Menu`'s chords in
//! the registry.

use super::*;

// ── Registration token ──────────────────────────────────────────────────────

/// The ids one menu build registered, released when the build is replaced.
///
/// Nothing used to remove a menu id, ever: the registry only grew, so a menu
/// rebuilt at runtime accumulated a full set of stale callbacks each time, and
/// the ksni tray path — which mints a fresh `ksni-{N}` id for every item on
/// every build — could not even overwrite its own previous entries.
///
/// A scope cleanup cannot close it, which is why there is none. It would reclaim
/// an id when the *scope that built the menu* is disposed — and the in-tree
/// menus are built from `main`, before the event loop, with no scope at all,
/// while a menu built during a render would take the still-live items other
/// components contributed down with it. Something has to own the **build**; this
/// is that thing. Whoever holds a build's token — the
/// [`MENU_BAR_REGISTRATION`] slot for the window menu bar, the `TrayIcon` for a
/// tray — releases the build's ids by replacing or dropping it.
///
/// Release touches thread-local state, so it has to happen on the thread that
/// built the menu — anywhere else it would reclaim nothing and leave that
/// thread's entries stranded. Holding `Rc`s makes the token `!Send`, so the
/// compiler enforces that rather than the docs asking for it.
#[derive(Default)]
pub(crate) struct MenuRegistration {
    /// The callbacks this build installed, held so removal can check
    /// [`Rc::ptr_eq`] rather than trusting the key.
    callbacks: Vec<(String, Rc<MenuCallback>)>,
    shortcuts: Vec<u64>,
    /// Which build this is, for the one holder that can outlive its own
    /// replacement: see [`MenuBarChords`]. `0` — the `Default` — means "no token
    /// names this build", which is every registration but a
    /// [`register_menu_shortcuts`] one.
    build: u64,
    /// The effects that keep a backend's check marks in step with the
    /// checkbox and radio signals of this build ([`Self::watch`]). Created on
    /// the first watch; disposed when this token drops, so a replaced menu stops
    /// pushing state into widgets that are gone.
    watchers: Option<rinch_core::reactive::Scope>,
}

impl MenuRegistration {
    /// Register `cb` under `menu_id` on behalf of `owner`, to run in `frame`
    /// (issue #1032), and record the id so dropping this token takes it back
    /// out.
    pub(crate) fn register_callback(
        &mut self,
        menu_id: &str,
        cb: Rc<dyn Fn()>,
        owner: Option<Owner>,
        frame: CallbackFrame,
    ) {
        let entry = register_callback_owned(menu_id, cb, owner, frame);
        self.callbacks.push((menu_id.to_string(), entry));
    }

    /// Run `sync` now and again whenever a signal it reads changes, for as long
    /// as this token lives (issue #1520).
    ///
    /// This is how a backend follows a checkbox or radio item's signal: the
    /// effect is owned by a scope of this registration's own, not by whatever
    /// happens to be rendering, so it lives exactly as long as the menu it
    /// serves.
    #[cfg_attr(not(feature = "native-menus"), allow(dead_code))]
    pub(crate) fn watch(&mut self, sync: impl FnMut() + 'static) {
        let scope = self
            .watchers
            .get_or_insert_with(rinch_core::reactive::Scope::new);
        scope.run(|| {
            rinch_core::reactive::Effect::new(sync);
        });
    }

    /// Whether this build watches any signal (test introspection).
    #[cfg(test)]
    pub(crate) fn watch_count(&self) -> usize {
        self.watchers
            .as_ref()
            .map_or(0, |s| s.owned_counts().effects)
    }

    /// Register a chord dispatching `menu_id`, recording it for release.
    pub(super) fn register_shortcut(&mut self, shortcut_str: &str, menu_id: &str) {
        if let Some(serial) = register_shortcut(shortcut_str, menu_id) {
            self.shortcuts.push(serial);
        }
    }

    /// As [`Self::register_shortcut`], but tagging the entry `native_bar` —
    /// [`build_muda_item`]'s only caller.
    #[cfg(feature = "native-menus")]
    pub(super) fn register_shortcut_native_bar(
        &mut self,
        shortcut_str: &str,
        menu_id: &str,
        native_bar: bool,
    ) {
        if let Some(serial) = register_shortcut_with_native_bar(shortcut_str, menu_id, native_bar) {
            self.shortcuts.push(serial);
        }
    }
}

impl Drop for MenuRegistration {
    fn drop(&mut self) {
        // `try_with`/`try_borrow_mut`: a token can be dropped from a TLS
        // destructor at thread exit, when the registry may already be gone, or
        // while unwinding, so release degrades to "not reclaimed" rather than
        // panicking. The removed callbacks stay in `self.callbacks` and are
        // dropped when that `Vec` is, after this function returns — they are
        // user code whose `Drop` may re-enter the registry.
        let _ = MENU_CALLBACKS.try_with(|map| {
            let Ok(mut map) = map.try_borrow_mut() else {
                return;
            };
            for (menu_id, entry) in &self.callbacks {
                // Only reclaim what is still ours: a later build may have
                // registered its own callback at this id.
                take_callback_if_ours(&mut map, menu_id, entry);
            }
        });
        // The watchers go with the menu. (Dropped from a `thread_local!` at
        // thread exit, the scope skips disposal itself: see `ScopeInner`'s
        // `Drop` in rinch-core.)
        drop(self.watchers.take());
        // One pass over the chord list, not one per serial: releasing a menu bar
        // drops every chord it registered at once.
        if !self.shortcuts.is_empty() {
            let doomed: HashSet<u64> = self.shortcuts.iter().copied().collect();
            let _ = MENU_SHORTCUTS.try_with(|shortcuts| {
                if let Ok(mut shortcuts) = shortcuts.try_borrow_mut() {
                    shortcuts.retain(|entry| !doomed.contains(&entry.serial));
                }
            });
        }
    }
}

/// The chords one [`register_menu_shortcuts`] call armed, released when this is
/// dropped.
///
/// `MENU_BAR_REGISTRATION` holds the build itself; this names it. Dropping the
/// token releases that build **only while the slot still holds it** — the
/// `take_callback_if_ours` discipline one level up — so:
///
/// * the island that armed the chords gives them back when it unmounts, instead
///   of leaving a removed widget eating a key combination from its host page for
///   the rest of the session;
/// * an island that armed them and was then *replaced* by a later bar releases
///   nothing, because the chords live are no longer its own. "One page, one set
///   of chords" is a last-writer-wins rule, and un-arming has to obey it or the
///   first island's unmount would silently disarm the second island.
///
/// The desktop needs no token: its bar has the app's lifetime and is only ever
/// replaced, never taken away, so `build_native_menu_bar` leaves the build at
/// `0` and nothing can name it.
///
/// `!Send` like `MenuRegistration`, and for the same reason: release touches
/// thread-local state, so it has to happen on the thread that armed the chords.
/// The token holds no `Rc` of its own, so the marker says it explicitly.
#[must_use = "dropping the token immediately releases the chords it just armed; \
              hold it for as long as the menu bar is mounted"]
pub struct MenuBarChords {
    build: u64,
    _not_send: PhantomData<Rc<()>>,
}

impl Drop for MenuBarChords {
    fn drop(&mut self) {
        let build = self.build;
        // Bound outside the borrow, like every other release here: the reclaimed
        // registration holds user callbacks whose `Drop` may re-enter the
        // registry. `try_with`/`try_borrow_mut` for the thread-exit and
        // unwinding cases — release degrades to "not reclaimed" rather than
        // panicking.
        let _reclaimed = MENU_BAR_REGISTRATION.try_with(|slot| {
            let mut slot = slot.try_borrow_mut().ok()?;
            if slot.as_ref().is_some_and(|held| held.build == build) {
                slot.take()
            } else {
                None
            }
        });
    }
}

// ── Build functions (Menu → the registry, Menu → muda types) ────────────────

/// Arm the keyboard shortcuts every item in `menus` declares, and release
/// whatever the previous call armed.
///
/// The DOM menu bar ([`render_with_menu_bar`]) invokes an item straight from its
/// `Rc<dyn Fn()>`, so a *click* needs nothing registered. A **chord** does: it
/// arrives as a bare keystroke with no menu in sight, and the registry is what
/// turns it back into a callback. On the desktop `build_native_menu_bar`
/// happens to do both jobs at once — Linux builds the native bar it never
/// attaches purely for this side effect — but there is no muda on the web, so
/// this is the same registration with the toolkit half left out.
///
/// Only items with **both** a shortcut and a callback are registered: an item
/// with a chord and no `on_click` would otherwise swallow that key combination
/// (see [`match_shortcut_code`]), and an item with neither has nothing a chord
/// could reach.
///
/// The build's ids are held in `MENU_BAR_REGISTRATION`, the same slot the
/// native bar uses, so re-arming a rebuilt menu bar releases the previous
/// build's ids instead of growing the registry forever.
///
/// The returned [`MenuBarChords`] is what takes the chords back **down** again:
/// hold it for as long as the bar is mounted and drop it when it is not. A web
/// island can be unmounted, and nothing else would ever reclaim its build.
pub fn register_menu_shortcuts(menus: &[(&str, &Menu)]) -> MenuBarChords {
    let mut registration = MenuRegistration::default();
    let build = next_menu_bar_build();
    registration.build = build;
    for (_, menu) in menus {
        register_menu_shortcuts_into(menu, &mut registration);
    }
    // Bound outside the borrow: dropping the displaced token drops user
    // callbacks, whose `Drop` may re-enter the registry.
    let _previous = MENU_BAR_REGISTRATION.with(|slot| slot.borrow_mut().replace(registration));
    MenuBarChords {
        build,
        _not_send: PhantomData,
    }
}

/// Walk one menu (and its submenus), registering each chord-bearing item.
pub(super) fn register_menu_shortcuts_into(menu: &Menu, registration: &mut MenuRegistration) {
    for entry in &menu.entries {
        match entry {
            MenuEntryInner::Item(item) => {
                // A disabled item fires nothing, so its chord must not either —
                // the same rule `build_muda_item` applies, for the same reason.
                if !item.enabled {
                    continue;
                }
                let (Some(cb), Some(shortcut)) = (item.activation(), item.shortcut.as_deref())
                else {
                    continue;
                };
                let menu_id = next_menu_id();
                registration.register_callback(
                    &menu_id,
                    cb,
                    item.callback_owner.clone(),
                    item.callback_frame,
                );
                registration.register_shortcut(shortcut, &menu_id);
            }
            MenuEntryInner::Separator => {}
            MenuEntryInner::Submenu { menu, .. } => {
                register_menu_shortcuts_into(menu, registration);
            }
        }
    }
}

/// A registry id no other build has used.
///
/// Monotonic rather than derived from the item, the way the ksni backend's
/// `ksni-{N}` is: two items may carry the same label in the same menu, and an id
/// collision between builds would let an earlier release reclaim a later
/// registration (see [`take_callback_if_ours`]).
pub(super) fn next_menu_id() -> String {
    NEXT_MENU_ID.with(|next| {
        let id = next.get();
        next.set(id + 1);
        format!("menu-bar-{id}")
    })
}
