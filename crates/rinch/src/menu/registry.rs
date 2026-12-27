//! The thread-local registry of menu callbacks and shortcut chords, and the
//! dispatch of a menu event to its callback.

use super::*;

// ── Thread-local callback registry ──────────────────────────────────────────

/// One registered menu callback plus the scope that created it.
///
/// Held as an `Rc` so the registry's "still mine" checks can be made by
/// [`Rc::ptr_eq`]. That is the only reliable discriminator here: the ids come
/// from different sources with different shapes — a native item's
/// `rinch-menu-{N}` (`plan::next_native_id`), the ksni backend's monotonic
/// `ksni-{N}` counter, the DOM bar's `menu-bar-{N}` — and they share one map,
/// so nothing about the key itself can be assumed.
pub(super) struct MenuCallback {
    /// See [`MenuItem::callback_owner`]. `None` means app lifetime.
    owner: Option<Owner>,
    /// See [`MenuItem::callback_frame`].
    frame: CallbackFrame,
    cb: Rc<dyn Fn()>,
}

impl MenuCallback {
    /// Whether the component that created this callback is gone.
    ///
    /// `false` for an ownerless registration, which has app lifetime.
    fn is_dead(&self) -> bool {
        self.owner.as_ref().is_some_and(|owner| !owner.is_alive())
    }
}

/// One registered shortcut.
///
/// The `serial` is what a cleanup or a [`MenuRegistration`] removes by. The
/// entry carries no callback — only the id to dispatch — so there is no `Rc`
/// identity to compare, and removing "the entry for this menu id" would take
/// out a later build's entry too.
pub(super) struct ShortcutEntry {
    pub(super) serial: u64,
    pub(super) shortcut: ParsedShortcut,
    pub(super) menu_id: String,
    /// Whether this chord was registered for a **window menu bar** item
    /// (`true` only from `Planned::item`'s `native_bar` parameter — never
    /// from a tray item or the DOM bar). Read by [`skips_rinch_chord`] at
    /// match time, alongside [`native_accelerator_attached`], to decide
    /// whether this entry should fire at all (issue #1170, "B").
    pub(super) native_bar: bool,
}

thread_local! {
    /// Map from menu id string → callback. Thread-local because callbacks
    /// capture `Signal` (which is `!Send`) and must run on the main thread.
    pub(super) static MENU_CALLBACKS: RefCell<HashMap<String, Rc<MenuCallback>>> = RefCell::new(HashMap::new());

    /// Registered keyboard shortcuts mapped to their menu ID strings.
    pub(super) static MENU_SHORTCUTS: RefCell<Vec<ShortcutEntry>> = const { RefCell::new(Vec::new()) };

    /// Source of [`ShortcutEntry::serial`].
    pub(super) static NEXT_SHORTCUT_SERIAL: Cell<u64> = const { Cell::new(0) };

    /// Source of the ids [`register_menu_shortcuts`] registers under.
    pub(super) static NEXT_MENU_ID: Cell<u64> = const { Cell::new(0) };

    /// Source of [`MenuRegistration::build`].
    ///
    /// Starts at **1**, so the `0` a `MenuRegistration::default()` carries — the
    /// native bar's build, a tray's — is a number no [`MenuBarChords`] can ever
    /// name. A token releases the slot only when the slot is still its own
    /// build, and a build nobody holds a token for must never be mistaken for
    /// one.
    pub(super) static NEXT_MENU_BAR_BUILD: Cell<u64> = const { Cell::new(1) };

    /// The registration held by the most recently built menu bar, native
    /// (`build_native_menu_bar`) or DOM ([`register_menu_shortcuts`]).
    ///
    /// The bar is a process-wide singleton owned by the runtime rather than by
    /// any caller, so its token lives here: building a new bar replaces this,
    /// dropping the previous build's ids. This is what keeps either builder from
    /// growing the registry on every rebuild. One slot serves both because no
    /// app has two menu bars: a desktop build arms its chords through muda, a
    /// web build through `register_menu_shortcuts`, and neither runs twice over
    /// one window.
    ///
    /// *Replacing* is the whole of the story on the desktop, where the bar has
    /// the app's lifetime. A web island does not: it can be **unmounted**, and
    /// then nothing would ever replace its build — so the chords would go on
    /// firing and go on calling `preventDefault` on somebody else's page. That
    /// is what [`MenuBarChords`] closes, and why the slot has to be able to say
    /// *which* build it is holding.
    pub(super) static MENU_BAR_REGISTRATION: RefCell<Option<MenuRegistration>> = const { RefCell::new(None) };

    /// Whether a window menu bar's native accelerator table has actually
    /// attached to a window — set by [`mark_native_accelerator_attached`],
    /// read by [`native_accelerator_attached`] (issue #1170, "B", review
    /// finding 2). Not a `target_os` guess: `attach_menu_to_window` sets this
    /// only on the success path it already has — Windows only inside the
    /// `Ok(Win32(..))` branch, after `init_for_hwnd` itself returns `Ok`; a
    /// non-Win32 handle, a failed `init_for_hwnd`, or a target with no window
    /// (a headless host, a borderless window whose chrome is the DOM bar
    /// instead) leaves this `false`, and a `false`-marked window-bar item's
    /// chord keeps matching through rinch's own registry rather than going
    /// silently unreachable. Reset on Windows when the bar leaves its window
    /// (`detach_menu_from_window`, at `hide_current_window`, which destroys
    /// the HWND) and set again only if the re-created window's attach
    /// succeeds (#1533).
    pub(super) static NATIVE_ACCELERATOR_ATTACHED: Cell<bool> = const { Cell::new(false) };

    /// Whether the window's menu bar is drawn in its document rather than
    /// attached to the window (Windows: a borderless window, which has no
    /// frame for a Win32 bar). Set once at startup by
    /// [`set_menu_bar_in_document`]; `attach_menu_to_window` then attaches
    /// nothing, so the bar's chords match through rinch's own registry.
    #[cfg(all(feature = "native-menus", target_os = "windows"))]
    pub(super) static MENU_BAR_IN_DOCUMENT: Cell<bool> = const { Cell::new(false) };
}

/// The window's menu bar is drawn in its document: never attach the native
/// one to the window (see [`MENU_BAR_IN_DOCUMENT`]).
#[cfg(all(feature = "native-menus", target_os = "windows"))]
pub(crate) fn set_menu_bar_in_document() {
    MENU_BAR_IN_DOCUMENT.with(|f| f.set(true));
}

/// See [`NATIVE_ACCELERATOR_ATTACHED`].
///
/// Only `attach_menu_to_window`'s macOS and Windows arms call this in
/// production, so a normal (non-test) Linux build never reaches it — the
/// `#[allow]` is for that, not because it is genuinely unused: this crate's
/// own test suite calls it from every platform to exercise
/// `skips_rinch_chord`'s fact-based half without needing a macOS or Windows
/// host (review of #1304).
#[cfg(feature = "native-menus")]
#[allow(dead_code)]
pub(crate) fn mark_native_accelerator_attached() {
    NATIVE_ACCELERATOR_ATTACHED.with(|f| f.set(true));
}

/// See [`NATIVE_ACCELERATOR_ATTACHED`]: the window it was attached to is gone.
#[cfg(all(feature = "native-menus", target_os = "windows"))]
pub(super) fn clear_native_accelerator_attached() {
    NATIVE_ACCELERATOR_ATTACHED.with(|f| f.set(false));
}

/// Whether this thread's window menu bar actually has a native accelerator
/// attached. `false` on every non-desktop build and on Linux (where
/// `attach_menu_to_window` is a no-op) — which is exactly the set of cases
/// where nothing but rinch's own chord registry can ever fire the item, so
/// [`skips_rinch_chord`] must answer `false` for them.
pub(super) fn native_accelerator_attached() -> bool {
    NATIVE_ACCELERATOR_ATTACHED.with(Cell::get)
}

/// A build number no previous [`register_menu_shortcuts`] call has used.
pub(super) fn next_menu_bar_build() -> u64 {
    NEXT_MENU_BAR_BUILD.with(|next| {
        let build = next.get();
        next.set(build + 1);
        build
    })
}

/// Register `cb` under `menu_id` as belonging to `owner`, returning the entry so
/// a [`MenuRegistration`] can hold it for the `Rc::ptr_eq` check on release.
///
/// Nothing here is tied to the scope that is currently rendering. `owner` is the
/// scope that *created* the callback and it gates **invocation** (see
/// [`dispatch_menu_event`]); **removal** belongs to the returned entry's
/// [`MenuRegistration`]. The two questions are answered separately because a
/// component routinely contributes an item to a menu somebody else assembles —
/// see the [module docs](self).
pub(super) fn register_callback_owned(
    menu_id: &str,
    cb: Rc<dyn Fn()>,
    owner: Option<Owner>,
    frame: CallbackFrame,
) -> Rc<MenuCallback> {
    let entry = Rc::new(MenuCallback { owner, frame, cb });
    // Bound outside the borrow: a displaced entry is user code whose `Drop` may
    // re-enter the registry.
    let _previous =
        MENU_CALLBACKS.with(|map| map.borrow_mut().insert(menu_id.to_string(), entry.clone()));
    entry
}

/// Register `shortcut_str` as dispatching `menu_id`, returning the serial that
/// identifies this registration (`None` if the string does not parse).
///
/// Removal belongs to the [`MenuRegistration`] that recorded the serial, not to
/// any scope. A chord outliving its callback does not swallow the key in the
/// meantime: [`match_shortcut`] answers `true` only when a callback actually
/// ran, and [`dispatch_menu_event`] takes a dead item's chords out with it.
pub(super) fn register_shortcut(shortcut_str: &str, menu_id: &str) -> Option<u64> {
    register_shortcut_with_native_bar(shortcut_str, menu_id, false)
}

/// As [`register_shortcut`], but also records whether this chord belongs to
/// a **window menu bar** item (`native_bar`) — the one extra fact
/// [`skips_rinch_chord`] needs at match time. Every caller but
/// `Planned::item` passes `false`, so [`register_shortcut`] is the
/// shorthand every other registration path (the DOM bar, the registry's own
/// tests) keeps using unchanged.
pub(super) fn register_shortcut_with_native_bar(
    shortcut_str: &str,
    menu_id: &str,
    native_bar: bool,
) -> Option<u64> {
    let parsed = parse_shortcut_or_warn(shortcut_str)?;
    let serial = NEXT_SHORTCUT_SERIAL.with(|next| {
        let serial = next.get();
        next.set(serial + 1);
        serial
    });
    MENU_SHORTCUTS.with(|shortcuts| {
        shortcuts.borrow_mut().push(ShortcutEntry {
            serial,
            shortcut: parsed,
            menu_id: menu_id.to_string(),
            native_bar,
        });
    });
    Some(serial)
}

/// Invoke `cb` on behalf of the scope that created it, returning whether it ran.
///
/// The one place the lifetime rule is applied, so every path that can fire a
/// menu item obeys it: the registry ([`dispatch_menu_event`]) *and* the DOM
/// menu bar, which renders items straight from the [`Menu`] and holds the
/// `Rc<dyn Fn()>` itself rather than a registry id.
///
/// A live callback runs inside its owner, so a `Signal` it creates belongs to
/// the menu's component. An ownerless one runs [`unowned`] for the mirror-image
/// reason: it has app lifetime, and what it allocates must not be handed to
/// whatever scope the dispatch happened to be nested inside. A callback whose
/// owner is gone is not run at all — its captured signals are freed, and reading
/// one panics. Either way it runs under the document and in the context root
/// `frame` names — the ones current where the item was made (issue #1032) —
/// not the ones current where it happens to be fired.
pub(crate) fn invoke_menu_callback(
    cb: &Rc<dyn Fn()>,
    owner: Option<&Owner>,
    frame: CallbackFrame,
) -> bool {
    if owner.is_some_and(|owner| !owner.is_alive()) {
        return false;
    }
    let _frame = frame.enter();
    match owner {
        // One transaction per callback, like every event handler
        // (`rinch_core::reactive::batch`).
        Some(owner) => {
            rinch_core::reactive::batch(|| owner.run(|| cb()));
            true
        }
        None => {
            rinch_core::reactive::batch(|| unowned(|| cb()));
            true
        }
    }
}

/// Dispatch a menu event by looking up and invoking the callback.
///
/// Returns whether a callback actually ran, which is what tells
/// [`match_shortcut`] whether the keystroke was really consumed.
///
/// The callback is cloned **out** of the registry before it is called, so a
/// callback may rebuild the menu it was dispatched from — registering, and so
/// mutably borrowing, the very map being read — without a double-borrow panic.
///
/// A callback whose component has since unmounted is not called, and the entry
/// is pruned. This check is the *only* thing that makes a dead callback inert —
/// no scope cleanup removes one — so it has to happen here, on every dispatch,
/// and must not be traded for a removal hook.
pub(crate) fn dispatch_menu_event(menu_id: &str) -> bool {
    let Some(entry) = MENU_CALLBACKS.with(|map| map.borrow().get(menu_id).cloned()) else {
        return false;
    };

    if entry.is_dead() {
        prune_callback(menu_id, &entry);
        return false;
    }

    invoke_menu_callback(&entry.cb, entry.owner.as_ref(), entry.frame)
}

/// Take `menu_id` out of `map` if it is still `entry`.
///
/// The one copy of "only reclaim what is still yours", shared by
/// [`prune_callback`] and [`MenuRegistration::drop`]. Menu ids come from
/// several sources (`rinch-menu-{N}`, the ksni backend's `ksni-{N}`) into one map,
/// so identity — not the key — is the discriminator: without it
/// an earlier release would clobber a later registration.
pub(super) fn take_callback_if_ours(
    map: &mut HashMap<String, Rc<MenuCallback>>,
    menu_id: &str,
    entry: &Rc<MenuCallback>,
) -> Option<Rc<MenuCallback>> {
    if map
        .get(menu_id)
        .is_some_and(|installed| Rc::ptr_eq(installed, entry))
    {
        map.remove(menu_id)
    } else {
        None
    }
}

/// Remove `menu_id` if it still holds `entry`, along with any chords that would
/// dispatch it.
pub(super) fn prune_callback(menu_id: &str, entry: &Rc<MenuCallback>) {
    // Bound outside the borrow: the callback is user code whose `Drop` may
    // re-enter the registry.
    let dead =
        MENU_CALLBACKS.with(|map| take_callback_if_ours(&mut map.borrow_mut(), menu_id, entry));
    // Only if the entry really was ours: a later registration at this id owns
    // both the callback and any chord that reaches it.
    if dead.is_some() {
        MENU_SHORTCUTS.with(|shortcuts| {
            shortcuts.borrow_mut().retain(|e| e.menu_id != menu_id);
        });
    }
}

// ── Test-support accessors ──────────────────────────────────────────────────

/// How many callbacks the registry currently holds.
///
/// The leak this module fixes is invisible to a behavioural assertion — a stale
/// callback is inert, just never removed — so the menu tests assert on the size
/// of the registry directly.
#[cfg(test)]
pub(crate) fn callback_count() -> usize {
    MENU_CALLBACKS.with(|map| map.borrow().len())
}

/// How many shortcuts the registry currently holds. See [`callback_count`].
#[cfg(test)]
pub(super) fn shortcut_count() -> usize {
    MENU_SHORTCUTS.with(|shortcuts| shortcuts.borrow().len())
}
