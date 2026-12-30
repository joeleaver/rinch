# Native menus and shortcuts

Read this page when your task touches: Menu/MenuItem, chords, DOM menu bar, built-in shortcuts.

Moved verbatim from `CLAUDE.md` on 2026-10-22 (the index there points here). New mechanism notes for this area go on this page, not in `CLAUDE.md`. A code comment that cites a `CLAUDE.md` section by name means a section now on one of these pages: `grep -rn '<name>' docs/internals/`.

## Native Menus

Native menus use a unified `Menu`/`MenuItem` builder API shared between window menu bars and tray context menus. Add a menu bar with `App::menu`:

```rust
use rinch::prelude::*;
use rinch::menu::{Menu, MenuItem};

#[component]
fn app() -> NodeHandle {
    rsx! {
        div { "Application content" }
    }
}

fn main() {
    let file_menu = Menu::new()
        .item(MenuItem::new("New").shortcut("Ctrl+N").on_click(|| println!("New!")))
        .separator()
        .item(MenuItem::new("Exit").on_click(|| std::process::exit(0)));

    let edit_menu = Menu::new()
        .item(MenuItem::new("Undo").shortcut("Ctrl+Z"));

    App::new(app)
        .title("My App")
        .size(800, 600)
        .menu(vec![("File", file_menu), ("Edit", edit_menu)])
        .run();
}
```

Menu callbacks are `impl Fn() + 'static` — no `Send`/`Sync` required. They always run on the main thread, so Signal is safe to capture (Signal is Copy, no clone needed):

```rust
let count = Signal::new(0);

MenuItem::new("Reset Counter").on_click(move || count.set(0))
```

**Checkbox and radio items (#1520).** `MenuItem::checkbox(label, Signal<bool>)`
and `MenuItem::radio(label, Signal<T>, value)`: the signal is the state both
ways. Activation (`MenuItem::activation`, used by every backend and by chords)
flips/selects it *before* `on_click`; a write from anywhere moves the mark
through a **watcher** — an `Effect` in a `Scope` owned by the build's
`MenuRegistration` (`MenuRegistration::watch`), so it dies with the menu, not
with whatever was rendering. muda builds a `CheckMenuItem` (no radio item; the
watcher re-asserts the mark muda flips itself on click), ksni a `Checkmark` or a
`RadioGroup` per run of adjacent options of one group (the ksni thread never
touches a `Signal`: clicks dispatch to the main thread, marks arrive through
`KsniUpdater`), the DOM bar a `rinch-app-menu-entry__check` mark with
`aria-checked`. **Any `Scope` dropped from a `thread_local!` at thread exit**
after the reactive runtime's own locals (a `TrayIcon` in one, holding its
watchers) skips disposal: `ScopeInner`'s `Drop` asks `disposal_available()` and
marks itself disposed, because disposing then panicked inside a TLS destructor
and aborted the process (`rinch-core/tests/it/review_1527_scope_tls.rs`).

**A native menu is a plan** (#3893, stage E3 of `docs/design/interface-threads.md`).
muda's objects belong to the event thread, a `Menu`'s callbacks and signals to
the interface thread, so nothing muda holds captures either:

- `menu/plan.rs`: `Planned::bar` / `Planned::tray` turn a `Menu` into a
  `Send` `MenuPlan` (id, label, enabled, accelerator, mark) and register its
  callbacks and chords under the same ids in a `MenuRegistration`. Ids are
  `rinch-menu-{N}` from one process-wide counter and never reused, so a click
  still on its way when its item is removed finds nothing in the registry.
- `menu/host.rs`, the event thread's half: builds the plan, and keeps the
  `muda::Menu` and its check items in a thread-local table by `MenuKey`. No call
  into muda is made with the table borrowed.
  The table is never dropped with its thread: a Quit item's
  `std::process::exit` runs thread-local destructors on Windows, and dropping
  an attached bar there sends the window messages whose handlers' own
  thread-locals are gone. The tray's table is the same.
- `menu/native.rs`, the interface's: `NativeMenu` is a key whose drop posts the
  removal. `send` has a watcher per check item; a signal's write posts one
  `host::set_checked` per item, an unchanged mark included, because muda has
  flipped it on the click. The watcher's own first run posts nothing.
- Clicks come back as an id through `install_menu_event_handler` and
  `run_on_main_thread`. An app's own `muda::Menu`
  (`run_rinch_with_window_props_and_menu`) is put in the table as it is
  (`NativeMenu::adopt`).

With one thread each command runs in place, so the order of calls is what it was.
Pins: `menu/tests/native_menu_tests.rs`, on real muda objects behind a second
thread (`TestHost`).

**Callback lifetime (#183).** A callback belongs to the component that *created*
it — the scope rendering when `on_click` was called, where the closure captured
its signals — and stops firing once that component unmounts, rather than reading
freed state. Ownership is per **item**, not per menu build, so one `Menu` may
collect items from several components and each stops on its own. A live callback
runs *inside* its owner, so a `Signal` it creates belongs to the menu's
component; an ownerless one runs `unowned`. Either way it runs under the
document and in the context root current where the item was made (#1032),
not where it is fired — so an item built in `main` and clicked in an embedded
context's DOM bar resolves the thread-global store namespace, not that
context's. Built outside any render — from
`main`, before the event loop, which is what every example does — there is no
owner and the callback keeps **app lifetime**, unchanged. Every activation path
goes through one `invoke_menu_callback`, so the rule holds for a muda click, a
tray click, the DOM menu bar — on Linux *and* in the browser, which fires the
`Rc` straight out of the `Menu`, not through the registry — and the keyboard
shortcut alike.

**`rinch::menu` needs no windowing at all.** The declaration types and the DOM
bar (`render_with_menu_bar`) build with `default-features = false`; only the
`winit` half is `#[cfg(feature = "windowing")]` and the `muda` half
`#[cfg(feature = "native-menus")]`. That is what lets
`rinch_web::mount_with_menu_bar` render the *same* bar from the *same* `Menu`
values a desktop build hands `App::menu` — see `docs/src/guide/wasm.md`. CI's
`cargo test -p rinch --no-default-features --features components,theme` is the
decoupling gate; the tests it runs also run under `--workspace`.

**Linux and the BSDs** (#3716): muda's backend on both is GTK 3 (muda
0.17.2 added the BSDs; rinch was on 0.15 and its default features did not
build there). A window on either wears the DOM bar, the native bar being
built only to fill the registry, so every cfg that says "the DOM bar, not
a native one" names the `freedesktop` alias (`crates/rinch/build.rs`:
Linux, FreeBSD, DragonFly, NetBSD, OpenBSD), never `target_os = "linux"`.
CI's `check-freebsd` lints the default features for FreeBSD; no BSD
runs them.

**Without `native-menus`** (#2435; `windowing` alone, no muda, so on Linux and
the BSDs no GTK 3): every window's `Menu` takes the in-document path,
`app_builder::with_menu_bar_in_document`, which every Linux window and a
borderless Windows window take with them too. With `native-menus` that path
still builds the native bar it never shows (`build_native_menu_bar`), because
building it is what fills the registry, before the event loop starts; without
them the wrapped root component calls `register_menu_shortcuts` as it mounts
and holds the `MenuBarChords` in a `scope.on_cleanup`, as `rinch-web` does, so
the chords leave with the window's document instead of having the app's
lifetime. Everything else is shared: `match_shortcut`/`match_shortcut_code`,
the registry, `dispatch_menu_event`, the DOM bar. The shell's
`Option<NativeMenuBar>` is `Option<NativeMenu>` with the feature and an
uninhabited enum without it, so `attach_menu_to_window` and
`detach_menu_from_window` there are `match *menu {}` and the compiler, not a
runtime check, says they cannot run; the muda event handler is not installed,
and `run_rinch_with_window_props_and_menu` (which takes a `muda::Menu`) does
not exist. On Windows and macOS such a window wears the DOM bar and says so
once at `debug` level. Pins: `rinch/src/app_builder/menu_bar_2435_tests.rs`,
run under both builds (CI's `feature-gated` shard runs the lib tests with
`--no-default-features --features windowing`).

**A shortcut string names a key, never a character** (#1160). Chords match the
physical key — winit's `KeyCode` on the desktop, `KeyboardEvent.code` in the
browser — plus modifiers, so punctuation is spelled by its unshifted US-layout
character or code name (`"Ctrl+/"`, `"Ctrl+Comma"`) and a shifted character by its
key and Shift (`"Ctrl+Shift+/"`; Chrome 153 reports that keystroke as `key: "?"`,
`code: "Slash"`). `"Ctrl+?"` names no key: it arms nothing and
`parse_shortcut_or_warn` logs one `tracing::warn!` per distinct string. The muda
accelerator is built from the same `ParsedShortcut`, not from muda's own string
parser, so a native label appears exactly when a chord is armed. Every Ctrl/Cmd
spelling muda and Electron accept (`Command`, `Super`, `CommandOrControl`, …) is the
one `ctrl_or_cmd` modifier, and anything after the key — a second key, a late
modifier, an unknown modifier read as a key (`Hyper+N`) — makes the string
unparseable (`Hyper+N` used to arm a bare N). The forward
table (`parse_shortcut_for_matching`) and `key_code_name` must name the same codes;
`the_two_key_tables_name_the_same_codes` reads both out of the source.

**A letter chord matches the layout's character, not only the physical key
(#1170).** `"Ctrl+Z"` fires from whichever key is *labelled* Z, wherever a
QWERTZ or AZERTY layout put it, not just the US physical `KeyZ`
(`chord_key_matches`): desktop reads winit's `key_without_modifiers` (ignores
Shift/Caps), the web reads `KeyboardEvent.key` lowercased
(`web_typed_letter`/`menu_bar.rs`), and either feeds `match_shortcut_code`'s
new `typed_letter: Option<char>` parameter. A chord falls back to the
physical key — the pre-#1170 rule — in two cases: the layout types no single
Latin letter for the pressed key at all (Cyrillic, Thai, Armenian — the
GTK/GNOME/Firefox bug class the issue's recon found, where `Ctrl+C` is
otherwise unreachable), or `ShortcutMatching::Physical` is set
(`App::shortcut_matching` / `rinch_web::set_shortcut_matching`, off by
default — the escape hatch VS Code's `keyboard.dispatch` and JetBrains'
national-layout toggle both ship). Digit and punctuation chords are untouched
by any of this; `letter_from_code` is the one gate that decides whether a
chord's key counts as a letter at all. **On macOS and Windows, a window
menu bar's item stops going through rinch's own chord matching once its
native accelerator has actually attached — "B".** `attach_menu_to_window`
wires the bar into the OS there (`NSMenu`/an accelerator table), which then
resolves and matches the `Accelerator` muda built for the item ahead of rinch
ever seeing the key; matching it a second time would risk firing the callback
twice. `Planned::item`'s `native_bar` parameter (`true` only from
`Planned::bar`, never from `Planned::tray`'s items, whose
accelerator is shown only while the menu is open rather than OS-wide) tags
every window-bar `ShortcutEntry` and is **always registered** — the skip is
decided at *match* time, not registration time, by
`skips_rinch_chord(entry.native_bar, native_accelerator_attached())`. The
second fact is a recorded success, not a `target_os` guess (review of PR
#1304): `attach_menu_to_window` calls `mark_native_accelerator_attached()`
only on its own success path — Windows when the event thread, which it asks and
waits for, answers that the window has an HWND and `init_for_hwnd` returned
`Ok`; macOS unconditionally, since `init_for_nsapp` reports no failure (it is
posted). A window whose handle was never
`Win32`, whose `init_for_hwnd` failed, or that never calls
`attach_menu_to_window` at all (a headless host, a borderless window using
the DOM bar instead) never marks it, so that window's chord keeps firing
through rinch's own registry rather than going unreachable by *either* path.
`skips_rinch_chord`'s own two-bool rule is what this crate's test suite can
exercise on a Linux host; the attach call's actual success path still needs
a human check on a real macOS or Windows host that an item's native
accelerator fires its callback exactly once. `ShortcutMatching::Physical` has
no effect on such an item once attached: the OS decides what counts as "the
Z key" for it, by its own (already character-based) per-layout resolution.
Linux's window bar (never attaches), every tray item (`native_bar: false` —
never attached to a window at all), and the DOM menu bar are unaffected by B
and keep matching through the registry as before. A window-bar item whose
chord a focused control could keep gets **no** native accelerator and is
registered with `native_bar: false`, so the registry (and its yield check)
keeps it after the bar attaches (#1284, below).

A **shortcut consumes the keystroke only when a callback actually runs.** A chord
whose item is disabled, has no `on_click`, or belongs to an unmounted component
falls through to the app rather than being swallowed, and every chord matching
the key is tried in registration order — so a dead duplicate cannot shadow a live
one. On the desktop the shell `return`s on a match, so no input target sees the
key; the web says the same thing with a **`window`**-capture `keydown` listener
whose `preventDefault` + `stopPropagation` stop the event before it reaches
`document` — where `editor_input`'s keymap and the bubble delegate sit. `document`
capture was not enough: `stopPropagation` aborts the walk to the *next* node and
leaves same-node listeners running, so a focused editor acted on `Ctrl+Z` twice
(issue #806). The pointer-gesture observer is on `window` for the other half of
that reason — it must go on seeing a consumed chord.

**A keystroke the focused control acts on yields to it** (#1169, #1290,
#934/#1291): `rinch::menu::chord_yields_to(KeyOwner, ctrl, meta, alt, code,
alt_graph_text)`, asked by both backends before matching. `KeyOwner::Text`
keeps letters, digits, punctuation, Space, Enter, Backspace, Delete,
Home/End, PageUp/PageDown and the arrows (Shift does not matter; not Escape,
Tab or F-keys) — `chord_yields_to_text_input` is that set alone;
`KeyOwner::Select` (a closed `<select>`) the arrows, paging keys, letters,
digits, Space and Enter; `KeyOwner::Activator` (a button, checkbox, link,
`tabindex` node) Space and Enter; `KeyOwner::AllKeys` (a `RenderSurface`, an
open select popup; a `<canvas>` on the web) every bare key. A press holding
Ctrl/Cmd/Alt yields only when it is AltGr text into a `Text` owner:
`rinch_platform::is_alt_graph_text` — **only where AltGr arrives as Ctrl+Alt
(Windows; the `alt_graph_is_ctrl_alt` argument, `rinch_platform::alt_graph_is_ctrl_alt()`
at runtime)**: Ctrl+Alt without Cmd, printable text that is not the key's own
unmodified character, case folded (a real Ctrl+Alt+C reports `"c"`). Off
Windows it is always false: Linux xkb and AppKit report a Shift-held Ctrl+Alt
press's *shifted* text against the unshifted key (Ctrl+Alt+Shift+1: `"!"`
against `"1"`), which must stay a chord, as in Chrome on Linux. The setting
`ChordYield::TextOnly` (`set_chord_yield`, `App::chord_yield`) folds every
non-text owner into `None` — the escape hatch to #1169's rule. Desktop
classifies through `RinchApp::key_owner` (the arbiter's `FocusTarget`) in
`RinchApp::try_menu_shortcut`, which the shell calls with winit's `text`; the
web through `menu_bar::key_target_owner` on the keydown's
`composedPath()[0]` — not `activeElement`, the host of a shadow-root field —
and `key_layout::web_alt_graph_text`, which asks the same `is_alt_graph_text`
with `getModifierState("AltGraph")` as the platform fact and, for what the key
types without AltGr (which a browser does not report), the page's
`key_layout::KeyLayout`. **At the press's Shift level**: a browser's `key` for
an AltGr press that types nothing falls back to the key's own character with
Shift applied (German AltGr+Shift+1 reports `"!"`), and desktop, whose `text` is
then empty, reads that press as the chord, so the web compares `"!"` with the
key's Shift character, not with `"1"`. The table is learned per `code` from
the layout's own presses (`key_layout::note_press`, called by both keydown
listeners, and noted once per keydown however many listeners see it: plain
presses for the plain level, Shift-only ones for the Shift level). Three kinds
of press teach nothing, because their `key` is not what the key types: a
composing press (the input method's); the press after a dead key (its `key` is
the composed character: on Windows US-International `'` then `a` reports
`"á"` for `KeyA`, which AltGr+A types too, so learning it would turn that
AltGr text into the Mod-Alt-A chord; `^` then `2` reports `"²"` and would drop
the digit fallback), while modifier keydowns in between keep the dead key
pending; and any press with CapsLock on (French AZERTY's CapsLock makes the
digit row type digits, over the seeded `&`, and inverts the Shift level). The
table is seeded from `navigator.keyboard.getLayoutMap()` where it exists
(Chromium) — asked at the first mount (`install_before_build`), so the map is
in before the page's first key — and a seed never replaces a learned entry.
The map has **only the plain level**, so the Shift level is learned from
Shift-only presses alone, and until then it is the US fallback: German
AltGr+Shift+2 types nothing and Chrome reports the key's Shift character
`"`, which differs from the US fallback `@`, so before a Shift+2 press has
taught the page that press is text and the app's Mod-Alt-Shift-2 chord is
missed — the safe direction (below). `__forget_key_layout` (tests) also
advances the table's generation, so a layout map asked before the forget that
resolves after it seeds nothing. Else the US
character of a `KeyX` / `DigitN` code (Shift+`DigitN`: `!@#…`), except that
the digit fallback is dropped once any plain digit-row press typed a
non-digit (Lithuanian `ą č ę …`, French `& é " …`). **Which way an unknown key
errs:** before a key's first plain press, Firefox and Safari (no layout map)
judge it by the fallback, so on a layout where AltGr+N types N itself
(Lithuanian digits) an app's Mod-Alt-N chord takes that press and the
character is swallowed, until the user has typed on the digit row once (any
digit key then drops the fallback for the row) or pressed that key plainly.
With no fallback the error is the other way, a missed chord, and that is the
safer one: the command still has its menu entry or button, the swallowed
character has no other way in. The fallback is kept for the case that needs
it (review of #3074: German and Polish right-Alt+1 report AltGraph with `key`
`"1"` and are the chord). Pins: `rinch-web/tests/it/components/menu_bar_bare_chord.rs`,
`rinch-web/tests/it/editor/editor_mod_key_3062.rs`, `rinch-web/tests/it/focus/key_layout_map_3062.rs`,
`rinch-web/src/key_layout_tests.rs`. The `<input>` type list is one function,
`rinch::menu::input_type_takes_text`.

**AltGr text reaches the field as text** (#934, Windows): the shell keeps `text` on a
Ctrl+Alt press only when `is_alt_graph_text` says AltGr typed it
(`rinch_platform::alt_graph_filtered_text`; the debug channel does the same),
so the runtime reads "Ctrl+Alt and text" as typing: the input fallback's `_`
arm inserts it and its Ctrl+A/C/V/X/Z/Y arms refuse Alt; the editor inserts it
ahead of its clipboard chords and keymap.

**Native accelerators withheld** (#1284, #1291): `Planned::item` gives a
window-bar item no muda `Accelerator` when `native_accelerator_allowed` says a
focused control could keep its chord — any bare chord some `KeyOwner` keeps
under the active `ChordYield`, and on Windows a Ctrl+Alt chord on a
letter/digit/punctuation/Space key (AltGr is Ctrl+Alt to `TranslateAccelerator`)
— and registers it `native_bar: false`, so rinch matches it after the bar
attaches. On Windows the label gets `"\t<shortcut>"` (the Win32 accelerator
column); macOS shows no key. Unmeasured on real macOS/Windows: whether AppKit
offers bare key equivalents ahead of `keyDown:` (assumed yes), and the Windows
label rendering. Pins: `app/tests/menu_chord_text_focus_1169_tests.rs`,
`app/tests/menu_chord_owner_tests.rs`, `menu/tests/modifier_spelling_tests.rs`'s
`each_owner_keeps_its_own_bare_keys_…` and
`native_accelerators_are_withheld_…`, `rinch-web/tests/it/components/menu_bar_bare_chord.rs`.

**The chords a web bar arms come back down when its root unmounts** (issue #805).
`register_menu_shortcuts` returns a `MenuBarChords` token that
`rinch-web`'s `menu_bar::wrap` holds through `scope.on_cleanup`; dropping it
releases the build **only while `MENU_BAR_REGISTRATION` still holds that build**,
because two islands on one page share one chord registry and the later one to arm
wins. Nothing else ever took a build out — only a *replacement* did — which is
fine for a desktop bar with the app's lifetime and was a page-global leak for an
island: measured in Chrome 153, an unmounted root's `Ctrl+K` still ran its item
and still came back `defaultPrevented`.

**The DOM bar's dismiss overlay is `position: fixed`**, a full-window
box at `z-index: 199` under the bar's `201`. Fixed is what makes it independent
of its parent: the three menu-bar layouts put it in three different containing
blocks, one of which (`render_menu_bar_standalone`'s container) starts
`top_offset` px down the window. **`build_overlay` therefore takes no offset,
and must not grow one back** — an offset on a viewport-anchored box lands it off
the top of the window, which
`the_below_titlebar_overlay_covers_the_whole_window` fails on. In a browser the
same `100vw`/`100vh` box covers the whole **page**, not an app window, which is
one more reason an island's bar is the page's business and not only its own.

That deviation is **gone** (#324 stage B): `overflow` creates no stacking
context. Two things had to be true for the `fixed` spelling to order correctly
again, and stage B was only the first. The second is #545: the overlay is a
child of `.rinch-app-menu-bar__inline-layer`, which is `position: absolute;
z-index: 200` and therefore a stacking context of its own — so a `fixed` overlay
hoisted all the way to the **body** would sit at 199 in the body's sequence while
the row sat at 201 inside the layer, and the two still would not meet. (What
would have ordered them is 199 against the *layer's* 200 — same outcome, so the
mistake was invisible.) With #545 the overlay is hoisted no further than the
layer, and 199 and 201 land in one sequence for real — measured, not reasoned.

It was `position: absolute` between #527 and #324's stage C, which is worth
knowing because the reason was not geometry: `z-index` orders boxes only
*within* one stacking context, `BorderlessWindow`'s container carries
`overflow: hidden`, and rinch used to make a stacking context of every clipping
box. The menus stayed trapped inside it at that container's own `z == 0` while a
fixed overlay escaped to `199` above them, so it covered its own menus and every
item click merely dismissed the menu — and every *hover* with it, so
hover-to-switch and submenu flyouts were dead too. Stage B removed the cause,
#545 made the ordering mean what the comments say, and stage C took the
workaround out; `menu::app_menu_bar`'s tests cover all three layouts and were
green at every step — which is why the mistake #545 corrected could hide in them.

The non-borderless layout (`render_with_menu_bar`) was never broken — its
wrapper carries no `overflow`, so nothing between the bar and the body formed a
context.

The registry also shrinks now. It used to only ever grow: building a new native
menu bar releases the previous bar's ids, and dropping a `TrayIcon` releases that
tray's (the ksni path mints a fresh `ksni-{N}` id per item per build, so it could
never even overwrite). Keep the `TrayIcon` alive for as long as you want the tray:
dropping it also removes the icon (#377, below). A callback may also rebuild the menu it was dispatched from — that used
to be a `BorrowMutError`.


## Rendered menus: submenus, keys and Escape (#2214, #2169, #2170)

`DropdownMenuSub` (`rinch-components/src/dropdown_menu_sub.rs`) and the menus'
keyboard (`menu_nav.rs`) are component code only — one implementation for the
desktop and rinch-web. Defaults are Chromium's views menus, read from
`ui/views/controls/menu/menu_config.h` (`show_delay = 400`,
`submenu_horizontal_overlap = 3`, `arrow_key_selection_wraps = true`) and
`menu_controller.cc` (the sibling switch on the show timer in
`CommitPendingSelection`, "keeps the submenu open" when the pointer leaves every
menu in `HandleMouseLocation`, `SelectByChar`, ArrowRight/Left/Return/Escape in
`OnKeyPressed`, no safe triangle).

**The flyout stays in the DOM** under its row (`div.rinch-dropdown-menu__sub` →
row button, offset probe, `div.rinch-dropdown-menu__sub-dropdown`). So the CSS
cascade reaches it per menu, and an item in it closes the whole menu by the
ordinary `find_menu_close_signal` walk: a submenu stamps **no**
`MENU_CLOSE_ID_ATTR`, so the walk passes through it to the root menu (the nested
`DropdownMenu` rule, `nested_menu_closes_the_nearest_one`, is untouched). The
root menu's close cascades down: `DropdownMenu`'s `opened_fn` falling edge and its
item-close watcher, and `ContextMenu`'s hide branch, call
`close_subs_within(root)`.

**Placement.** The flyout is `position: fixed` — no ancestor overflow clips it,
on desktop (a fixed box carries no ancestor clip chain) or in a browser — and is
placed in viewport px on each open by `arm_placement`, the `floating/`
pattern: write `left: 0; top: 0`, measure after the layout (desktop: a
`bounds_signal` effect, settled before paint; web: the same task), write the
result. The measurement at 0/0 *is* the containing block's origin, so a
transformed ancestor (which a browser makes a fixed box's containing block) is
subtracted out. The horizontal offset is the CSS custom property
`--rinch-dropdown-menu-sub-offset`, read through a zero-size probe
(`left: var(…)` in the `position: relative` submenu): rinch has no
computed-style read on `NodeHandle`. `decide` (pure, unit-tested) puts it
right of the parent panel, flips it left when it does not fit, shifts it inside
by `EDGE_MARGIN` (4px), and caps one taller than the window. While open it
follows its row (the row's `bounds_signal`). No width is pinned — placed where
it fits, a fixed box's shrink-to-fit width is its content's — and the size it was
placed at is kept: a different size later is its content changing, and it is
measured and placed again (`remeasure`). A window resize is seen through a
viewport-sized, hidden `position: fixed` sentinel shown while open (no viewport
signal on `NodeHandle`); it closes the submenu (Chrome closes menus on a bounds change) or,
with `close_on_resize: false`, re-places it. On desktop the resize is the
runtime's `resize_layout` path, which refreshes the bounds signals. The size compared is the sentinel's own box (`100vw` x `100vh`, the window), not
`viewport_size()`: on the web that is `clientWidth`, which shrinks when a page
scrollbar appears, and a scrollbar closed open submenus (second review of #2216).
A display scale change closes it too, whatever the logical size does (Chrome
closes its menus on any display change), or with `close_on_resize: false`
re-places it: `RinchApp::set_device_pixel_ratio`, every route a new scale takes,
calls `rinch_core::events::notify_display_scale_changed(doc_key)` when the scale
differs, and the placement effect reads `display_scale_changes(doc_key)` (a
per-document counter signal) against the generation it was placed at. rinch-web
has no such event; a browser zoom changes the window's CSS size, which the
sentinel sees.

**Pointer.** Hover-open is a `data-onenter` on the row (arm the open timer); the row's
`data-onleave` clears `on_row`, and a pending open fires only while it is set, so
a row merely crossed — into a flyout whose own panel hears the pointer, or out of
the menu, where no panel hears it — opens nothing (Chrome drops the pending
selection). Moving within the row fires nothing, on either backend (enter
and leave are the DOM's `mouseenter`/`mouseleave`: on desktop since #2648,
before which every hit-node change inside the row fired a leave and an enter,
setting it false and true in one event; on the web since #2671). Every
other decision is geometric, from one `data-onmousemove` the first submenu row
the pointer enters (or the first open) installs on its **parent panel**
(`PANEL_MARK`; only panels holding a submenu get one, so no other app's
nearest-handler `data-onmousemove` changes). It records the pointer
(`LAST_POINTER`), cancels a pending open when the pointer leaves the row, and
arms a close when the pointer is on the panel outside an open submenu's region
(row, flyout, open descendants' flyouts). The close timer checks
`LAST_POINTER` against the region again when it fires, because a pointer that
went on into a *deeper* flyout is heard by that flyout's panel handler, not this
one, and cancelled nothing. Leaving every menu produces no move on any panel, so
nothing closes — Chrome's behaviour. Both backends fire enter and leave as the
DOM does (#2671; before, the web fired them when the nearest element carrying a
handler changed), and the mouse leaving the window leaves the row (#2672), which
drops a pending open; otherwise nothing here relies on leave.

**Keys.** A submenu root carries an element `onkeydown`: on its row
ArrowRight/Enter/Space open and focus the first row; with the focus in its own
flyout (nearest panel), ArrowLeft/Escape close it and refocus the row. Element
handlers run before everything below, nearest first, so a nested submenu
answers before its parent. Escape with the focus anywhere goes to a dismiss
entry each submenu pushes **at open** (LIFO: innermost first). The menus
themselves (`arm_menu_keys`) push their Escape entry at open too (the
`arm_close_on_escape_while_open` policy, since `opened_fn` has an edge), and hold
an **open popup's key entry** (`push_popup_key_handler`, step 4 of the key
order) while open for Up/Down/Home/End and type-ahead, so the app's
`on_app_key` listeners hear only what the menu leaves, whenever they were
registered (#3090; until then the menu was itself an app listener, behind any
the app had registered at startup). It is not a `push_key_handler` entry because
that one is focus-scoped, and a right-click-opened `ContextMenu` has no
focused element inside it (a keyboard-opened one focuses its first item, #2170).
The entry is anchored at the panel, not at `DropdownMenu`'s root, which holds
the target too. `OPEN_MENUS` makes the most recently opened menu the only one
whose items the keys walk.

**Whoever has the keyboard inside the panel comes before the menu** (#3090). One
that answers keys itself (a registered widget's `FocusEntry::on_key`, a render
surface's `set_key_handler`) is offered the key by the backend when the scan
reaches the menu's entry (`offer_popup_key`'s `holder`), and the menu gets what
it declines. For one whose keys are a default action (a text field, a rich-text
editor) the menu declines, and the default runs. A widget, surface or editor
outside the panel does not keep the menu from its keys; a text field does,
wherever it is. Escape stays the dismiss stack's in every case. Keys are also
declined with Ctrl/Alt/Meta, and while the holder is in a `data-trap-focus`
overlay opened over the menu, whatever kind it is (one that held the keyboard
when the menu opened is not over it).

**One question decides all of it: `NodeHandle::keyboard_holder`,** asked when the
menu opens and at each key. It names a focused render surface's element, which
`active_element` does not on desktop (the arbiter mirrors its claim into
`Interaction::keyboard_surface`), and on the web a node in whichever root of the
page has the focus. So the rule is the same across roots: a menu open in root A
has the arrows and type-ahead while a button in root B has the focus, and leaves
them to a text field or a dialog there. Escape is offered to the focused root's
dismiss stack only, so it does not close a menu of another root.
The arrows walk the panel the focus is in (`nearest_panel`), so
one entry serves the root panel and every flyout.

**Enter, Space and Tab** with the focus inside the menu (a `DropdownMenu`'s
target included) are claimed with `PopupKeyAnswer::KeepForDefault`: no app
listener hears them and the backend's default runs, so activation keeps its
own rules (Space on the release, no repeat of a held Enter, the browser's native
click). **The shortcut that opened the menu, still held,** repeats into it:
`PopupKeyPress::held_since_open` (from `note_fresh_key_press`) leaves those to
the app, or a held letter would activate an item by type-ahead. The arrows,
Home and End do walk on a repeat.

Every panel, a flyout's included, has `tabindex="-1"` (`menu_nav::hold_press_focus`,
#3996): a press on a label, a divider, a disabled row or the padding focuses the
panel, so the menu stays open and its keys go on in the panel pressed. Without it
the press blurs to nothing, and `DropdownMenu` closed.

On close the focus returns to the element focused at open when it was
left inside the panel. `DropdownMenu` also closes when the focus leaves its
root or the window loses the keyboard (#799: a no-key `push_key_handler` entry
whose `on_focus_leave` closes, `MenuKeyOptions::close_on_focus_leave`), so Tab
past its last item closes it and goes on, as the WAI-ARIA menu button does;
`ContextMenu` does not ask. Item rows are recognised by `tag_name()`, not
`node_type()`, which rinch-web does not implement.

**`on_key` and Escape (#3442).** The hook (`MenuKeyHook`) is called first in
`answer_press`, so the key entry offers it every key it gets but Escape, which
belongs to the dismiss stack: the menu's dismiss entry asks the hook itself:
`rinch_core::dismiss_key()` is the Escape press the dismiss scan is answering
(set by `offer_popup_key` around `dispatch_dismiss`, modifiers included), and
the entry consumes without closing when the hook returns `true`. A direct
`dispatch_dismiss` (a gesture that is not a key) has no key, even when a
handler makes one from inside an Escape's scan, and the menu closes without
asking the hook. Asking from inside the entry, rather than
moving the hook ahead of the dismiss stack, keeps the stack's order: an overlay
in front of the menu, or an open submenu, still takes Escape before the menu's
hook is offered it. With `close_on_escape: false` the entry is there for the
hook alone and never closes, and it declines an Escape an input method is
composing with (`dismiss_key_composing`). The submenu's own keys
(an element `onkeydown`, step 3) are never offered to the hook. Pins:
`rinch/tests/it/context_menu_escape_hook_3442.rs`, rinch-core's
`a_dismiss_handler_reads_the_escape_press_it_answers` and
`a_dismiss_made_inside_an_escape_scan_answers_no_key`.

**`ContextMenu` (#2170)** is a directory module,
`rinch-components/src/context_menu/`: `mod.rs` (props), `render.rs` (the DOM,
open/close requests), `placement.rs`, `handle.rs` (`ContextMenuHandle`).

- *Open and close requests.* Every open (the target's `data-oncontextmenu`, the
  handle, the overlay re-delivering a press) goes through `request_open(x, y,
  vw, vh)`: refused when `disabled`, then `on_open` (untracked, `false` cancels),
  then the point is recorded and, uncontrolled, `opened` set. Every close goes
  through `request_close`, a no-op when closed, which sets `opened` false
  (uncontrolled) and calls `on_close`. Items close the menu through a
  `close_req` signal registered in the menu-close registry, which a watcher
  turns into a `request_close`, so controlled menus hear item closes too.
- *Keyboard source.* `rinch_core::events::context_menu_from_keyboard()` is true
  while the runtime dispatches a `contextmenu` from the menu key or Shift+F10
  (desktop: `keyboard_context_menu.rs`; web: no button held, and Chrome's
  `button` -1 or the key's press just before the event, #3386, #3491,
  `focus-and-keyboard.md` "The context-menu keys"). The menu then focuses its first item;
  `open_on_menu_key: false` makes the target's handler ignore it (the key is
  still consumed: the handler exists).
- *Re-open on a right press outside.* The overlay's own `data-oncontextmenu`
  closes the menu and calls `rinch_core::events::repeat_press()`. The desktop
  runtime (`RinchApp::handle_event`) then lays the document out without the
  overlay (`lay_out_for_repeated_press`, dropping the hit memo) and delivers the
  whole press again, once, so it reaches what was under it; rinch-web runs the
  overlay's handler on the press's `pointerdown`, delivers that press and its
  `mousedown` again to what is under the point (focus and caret moved as the
  browser would), and lets the browser's own `contextmenu` land there
  (`focus-and-keyboard.md`, "A right press delivered again past an overlay",
  #3488). A keyboard `contextmenu` repeats nothing. A left
  press on the overlay is the backdrop `data-rid` and is consumed (#1093).
- *Placement* (`arm_placement`, `dropdown_placement`). On open it writes the
  forward placement (start at the point), then measures the dropdown — at once
  when layout is clean, else through its `bounds_signal` — and writes the
  measured flip: right/below when it fits, left/above when only that fits, else
  toward the larger room, where the flex frame's spacers shift it back inside.
  It writes only on a change, so the open settles in one more layout at most.
- *Stylesheet variables.* `--rinch-context-menu-z-index` (400),
  `--rinch-context-menu-min-width` (180px) and
  `--rinch-context-menu-collision-padding` (4px) are read by the component
  sheet; the props write them inline on the portal. `display: none` stays
  inline, so an app without the component sheet gets no viewport overlay.

Pins: `rinch/tests/it/context_menu_2170.rs` (each behaviour, `TestApp`),
`rinch/src/app/tests/context_menu_viewport_1761_tests.rs`, `context_menu::placement`
unit tests.

Pins: `rinch/src/app/tests/menu_sub_2214_tests.rs` (desktop, real layout, manual timer
backend), `rinch-web/tests/it/components/menu_sub_2214.rs` and its modules (Chrome and Firefox),
`dropdown_menu_sub::tests` (`decide`).

## Keyboard Shortcuts (built-in)

- `F12` - Toggle DevTools window (debug builds by default; `App::devtools`, `RINCH_DEVTOOLS`). The only app-level shortcut rinch claims for itself; inspect mode is the DevTools window's Inspect button (`Alt + I` was removed in #3062)

Every other key rinch handles itself (field and editor keys, popups,
components, the web backend), with its precedence against an app's handlers,
is inventoried in `docs/design/keyboard-shortcuts-audit.md` (2026-11-24).
