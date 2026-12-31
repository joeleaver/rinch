# Keyboard focus

Read this page when your task touches: the focus arbiter, Tab order, traps, dismiss stack, key handlers, selection ranges, scroll lock, IME, text context menu. (Rendered menus' keys: `menus.md`.)

Moved verbatim from `CLAUDE.md` on 2026-10-22 (the index there points here). New mechanism notes for this area go on this page, not in `CLAUDE.md`. A code comment that cites a `CLAUDE.md` section by name means a section now on one of these pages: `grep -rn '<name>' docs/internals/`.

## Keyboard Focus

Exactly one widget owns the keyboard at a time — the **focus arbiter**
(`FocusTarget` in `crates/rinch/src/app/focus_target.rs`, design A10): an `<input>`, an
open `<select>`, the rich-text editor, a render surface, or a generic focusable
DOM node (`FocusTarget::Node`). Every transition goes through
`RinchApp::set_focus_target`, which tears the previous owner down first.

**An element's own `onkeydown` / `onkeyup`** (#1678): `Fn(&KeyEventData) ->
bool` (registered with `register_key_handler`, written to `data-onkeydown` /
`data-onkeyup`), `true` consuming the key — `preventDefault` +
`stopPropagation`: no insert, no `onsubmit`, no activation, no Tab, nothing
after it hears the press. Offered to the arbiter's `FocusTarget::Input` /
`Node` node (web: the event target) and its ancestors, nearest first, stopping
at the first that consumes (`dispatch_key_handler_chain`; ids read before any
runs). They come after the interceptor and before the key entries and the
dismiss stack, on both backends: the full order is "The key handler order"
below (#3062; before it the element handlers ran ahead of the interceptor).
`RinchApp::offer_element_key`, `event_delegation::keys::offer_element_key`. Focus requests a handler made are
applied before the key's default, so an unconsumed key lands in the field a
handler focused, as in Chrome. A raw `<input>`/`<textarea>` with only a key
handler gets the desktop text-field shim (it focuses and takes text, as on
the web). Not offered: keys the editor holds,
a focused render surface's, an open native `<select>` list's (desktop), while
the text context menu is open (desktop), or during an IME composition
(desktop: the focused field shows a `data-preedit`; web: `isComposing`,
or `key == "Process"`; known gap: Safari's composition-confirming Enter —
`key: "Enter"`, `keyCode` 229, `isComposing` false — is offered, since
refusing every 229 Enter would refuse an Android soft keyboard's plain
Enter). `onkeyup`'s consumption stops only its ancestors: the
interceptor hears every release. `KeyEventData` and `KeyEventKind` are in the
prelude. The keys offered to element handlers carry `KeyEventData::target` (#2091):
the arbiter's node on desktop, `event.target`'s node on the web — so a
handler on a container can tell a key sent to itself from one typed in a
field inside it (`SortableItem` does). `None` on every other path.
Pins: `app/tests/element_key_1678_tests.rs`,
`rinch-web/tests/it/focus/element_key_1678.rs`.

**App-wide key listeners** (#1784, `rinch_core::events::app_key`):
`on_app_key(Fn(&KeyEventData) -> bool) -> AppKeyListener`, a list separate from
`set_keyboard_interceptor` (whose one slot per document, second call replaces,
stays as it was). Offered every key press the stages above left, in
registration order, the first `true` consuming it (no later listener, no
default; web `preventDefault` + `stopPropagation`). **A release reaches
exactly the listeners that heard its press** (#3062, #3082), answer ignored,
whichever window or document it arrives in. Pairing is per listener: each
`Entry` keeps `held`, the physical codes of the presses it was offered (recorded
before it runs, whatever it answers); a release goes, in registration order, to
the entries holding its code — `doc_matches` is not asked, since the press
already was — and clears them. So a key whose press the interceptor, an
element's `onkeydown`, the editor's `on_key`, a key entry or a focused surface
took, or an input method composed with, is not the listeners' on the way up; a
listener after the one that consumed a press does not hear its release; and a
key held in window A and let go in window B (a click into B, a menu or overlay
window taking its parent's keyboard, #2552, where no blur comes at all)
releases to the `main`-registered listeners and A's own, and to none of B's. The
records live in the entry, so `remove`, scope disposal, a dead owner's pruning
and the document sweep drop them with it; each holds a code once, so it is
bounded by the keyboard. **Stale records** (a release that never comes: the key
let go in another app) are dropped by the next *fresh* press of that key,
wherever it lands: `note_fresh_key_press(code)` clears the code from every
entry, called before anything can consume the press — desktop at the top of
`handle_event` for `KeyRepeat::Fresh`, from the winit shell's menu-chord path
and `dispatch_named_key_down`'s chord path (both bypass `handle_event`);
rinch-web first thing in its `window` capture `keydown` when `event.repeat()`
is false. The listeners the press then reaches record it again. An auto-repeat
is no fresh press: a key held into a field or a surface that consumes its
repeats still releases to the listener that heard it go down. A host answering
`KeyRepeat::Unknown` (embed hosts that leave it unset; every shipped backend
reports it) does not report, as dropping a held key's record on a repeat would
lose that listener's release: there a stale record can let one extra release
through to a listener that heard an earlier press of the key, and only one, and
never blocks a key. **A window blur clears nothing** (it used to clear
thread-wide `PRESSED`/`WITHHELD` sets, round 2 of #3073): a key held across a
blur may come back up in another of the app's windows, where the listener that
heard it must hear it; clearing a `main` listener's records on one window's blur
stuck that key for good (Wayland and macOS send no synthetic focus-in press), clearing a
document listener's records on its own blur stuck it the same way, and a blur
arriving after the next window's press erased that press. The fresh-press rule
covers what the blur clearing was for. A focused surface's claim needs no
record of its own on desktop (the listeners were not offered the press);
rinch-web keeps one (`SURFACE_CLAIMED` in `event_delegation/keys.rs`), set by a
claimed *fresh* press and taken by its release, whose propagation it stops
wherever focus went meanwhile — the page never heard that press — and dropped
by the next fresh press of the key; a key that went down where the page heard
it and was held into the surface releases to the page. The element's own
`onkeyup` is deliberately **not** paired: it hears every release while its
element holds the keyboard, whoever took the press, as a browser's `keyup`
does (a `keydown` handler's `preventDefault` does not cancel the `keyup`).
**Focus changes, per platform** (pinned winit fork; the shell's
`KeyboardInput` arm in `rinch_runtime.rs` ignores `is_synthetic` and hands
every event to `route_key_event` in `winit_input.rs`). On **X11 and Windows**
winit synthesises a *release* of every held key when a window loses the
keyboard (`winit-x11` `xinput2_unfocused` → `handle_pressed_keys(Released)`;
`winit-win32` `WM_KILLFOCUS`) and a *press* of every held key, built with
`repeat: false`, when a window gains it (`xinput2_focused`; `WM_SETFOCUS`).
So with W held in window A and the keyboard moved to B, A's listeners (and
the `main`-registered ones) hear W come up early, at the focus-out, which
closes their records; B then gets a fresh press the user never made
(reported to `note_fresh_key_press` and offered to B's listeners and
`main`'s, which record it unless something ahead of them consumes it), and
the real release pairs with that. The two balance: every press a listener
hears is matched by one release (a `main` listener hears two pairs, the
real press with the focus-out release and the focus-in press with the real
release), and none is left holding the key. On **Wayland**
(`winit-wayland`'s `WlKeyboardEvent::Enter`/`Leave` drop the key repeat and
send no key events; the keys the enter reports held are ignored) and
**macOS** (`winit-appkit` synthesises no key events on a focus change, only
a `ModifiersChanged` reset in `windowDidResignKey`) the real press and
release are all there is: the release arrives in whichever of the app's
windows has the keyboard when the key comes up, and the per-listener records
route it to the listeners that heard the press. So a key let go in another
app leaves a stale record only on Wayland and macOS; on X11 and Windows the
focus-out release closes it. Entries are keyed by
`current_dispatching_doc` at registration (`doc_matches`), carry their owner
(dead owner skipped and pruned, `on_cleanup` removes at disposal), run
untracked inside it; the handle's drop releases nothing (`remove()` does).
Desktop: `RinchApp::offer_app_key`, called from `key_events.rs`'s
`handle_key_down` for `FocusTarget::Input/None/Node` after
`offer_registered_node_key` (the #147 registry's first refusal, moved out of
`handle_unclaimed_key_fallback`) and before the fallback, in the `Surface` arm
for an unclaimed key, in the `Editor` arm before its Tab handling and keymap
(#3062), and on every KeyUp after the element's `onkeyup`; not while an open
`<select>` list or the text context menu has the key, nor while the focused
field shows a `data-preedit` or the focused rich-text editor a preedit
(`EditorHandle::is_composing`). Web: the document bubble keydown delegate (a key
with nothing focused targets `<body>` and bubbles there) after the surface
block and before the Tab trap, skipping `isComposing`/`Process`; for a key on
an editor's capture textarea the editor's own listener asks them, between its
`on_key` and its keymap (`offer_popup_and_app_keys`); the keyup delegate after
the element's `onkeyup`. See "The key handler order". rinch-web offers the key to the listeners as
no root's (it pushes document `0` around `dispatch_app_key`, while the rest of
the key runs as the target's root's, #2811), so a web listener hears every
island's keys and page inputs' outside any root, whichever root registered it;
a desktop one registered from `main` hears the DevTools window's. Pins: `app/tests/app_key_1784_tests.rs`,
`rinch-web/tests/it/focus/app_key_1784.rs`, `rinch-core` `events::app_key::tests`.

**Element focus events** (#2731): `onfocus` / `onblur` / `onfocusin` /
`onfocusout` in `rsx!` are `Fn()` handlers written to `data-onfocus`,
`data-onblur`, `data-onfocusin`, `data-onfocusout`. Desktop fires them from
**one reconciliation**, `RinchApp::fire_focus_events` (`app/focus.rs`), not
from the arbiter: `announced_focus` is the element last sent `focus` and not
`blur` since; the element that should be announced is the document's
`active_element()` (connected) while `window_focused`, else `None`; when they
differ it fires the old element's `blur`, `focusout` up its current ancestors,
the new one's `focus`, `focusin` up its ancestors (every id read first). It
runs after every event in `handle_event`'s outer wrapper, and in the
`WindowFocus` arm **before** `publish_window_state`, so a reader of
`window_focused()` sees the element's `focus`/`blur` done. Every focus route —
press, Tab, parked `focus()`/release, `focus_into`/`restore_focus`, the
self-heals, a removal — is one diff; a route outside `handle_event` is
announced at the next event (the desktop loop's `AboutToWait`, every turn).
Chrome's rules, measured in a Chrome 157 twin: blur → focusout → focus →
focusin; `blur`+`focusout` on removing the focused element (rinch announces
after the removal, so `focusout` reaches only the ancestors it still has);
nothing while the window lacks the keyboard, `blur` when it loses it and
`focus` again when it regains it (the claim is kept either way). `ShellWindow::hide_window` runs the app's `WindowFocus(false)` arm
itself (the system's `Focused(false)` for a window rinch destroys never
arrives), so the hide fires `blur` before `window_focused()` turns false and
the next show's keyboard enter fires `focus`; a registered target's
`on_focus_gained` / `on_focus_lost` are likewise left to the window arms while
the window lacks the keyboard (`notify_node_focus_gained` and the teardown
skip them), so a node focused at mount hears one gain, at the enter. **A shell
window starts unfocused** (`ShellWindow::new` sets `window_focused = false`;
a bare `RinchApp`, an embed host's, still starts `true`): before #2731 the app
believed a window focused before the system's keyboard enter, while
`window_focused()` (#1770) already said it was not — so the IME and the caret
blink also wait for the enter now. Web: four capture listeners on the document
(`dispatch_focus_attr`, `event_delegation/attr_dispatch.rs`) run the target's
`data-onfocus`/`data-onblur` and the target's and ancestors'
`data-onfocusin`/`data-onfocusout`; the browser decides when. Known gap: the
web editor's keyboard is a capture `<textarea>` under `<body>`, so an editor
container hears none of the four on the web. Pins:
`app/tests/focus_events_2731_tests.rs`, `rinch-web/tests/focus_events_2731.rs`,
`shell/rinch_runtime/bundled_font_tests.rs` `a_shell_window_starts_unfocused_2731`.

**A window focus change repaints nothing a focus change does not alter**
(#2763). The field keeps its claim, its caret and its text across a window
blur, so a `WindowFocus` round trip names no damage (`repaint_none`). The
editor's caret blink stops with the window's keyboard and is caret-sized (280
px in `one_caret_blink_repaints_the_caret`); losing the keyboard leaves the
caret solid, so regaining it changes nothing either. What did repaint was the IME
traffic that comes with the keyboard on Wayland: winit's text input sends
`Ime(Disabled)` at the keyboard's leave, and at its enter `Ime(Enabled)` and
an empty `Preedit` (from an input method's `done` with no preedit, when it
sends one), whether or not a composition was showing. `sync_input_preedit_to_dom` named the focused
`<input>` for each, a repaint of its whole box and text for the same pixels;
since #2731 a hidden window shown again presents before the keyboard enter,
so every show after a hide paid it as a second frame. Now an unchanged
`data-preedit` names nothing and `dispatch_input_ime` answers `false`, so the
event asks for no redraw either (as `Enabled` already did, #2698). Pins:
`perf_regression_tests::idle::a_window_focus_round_trip_repaints_nothing_in_a_focused_input`
(red before: 6656 px each way) and its editor twin in
`perf_regression_editor_tests.rs`.

**A parked focus is applied before the next key** (#2731). `focus()` on
desktop parks a request (`rinch_core::request_focus`); `focus_into` /
`restore_focus` park one that needs a fresh layout. Three points apply them
before anything can be typed past them: (1) **the mount** —
`mount_component` drains (`layout_is_fresh: false`) after the initial layout,
so a `focus()` made while the component is built holds before the first frame
(the issue's labwc case: a window shown at start, keyboard enter delivered
before the turn's `AboutToWait`, `window_focused()` true with no active
element for ~20 ms); (2) **before a `KeyDown`, an `Ime` or a
`WindowFocus(true)`** — `drain_focus_before_input`, which lays out first
(`resolve_and_repaint`, then `drain_focus_requests(true)`) when the parked
request needs a layout (`rinch_core::pending_focus_request_needs_layout`) or
`autofocus` is owed, and is the old `drain_focus_requests(false)` otherwise; a
`MouseDown` keeps the old drain; (3) the loop's `AboutToWait` / `ReRender`, as
before. Before this, a key arriving in the turn an overlay opened went nowhere:
the key's drain left the `Into` parked. **`autofocus` at mount**: the first
`autofocus` element in tree order (`focus_into_subtree(<body>,
AutofocusOnly)`, so a hidden or disabled one is passed over) is focused by the
first drain with a fresh layout, only while nothing holds the focus (an app's
own `focus()` wins, as in Chrome); `autofocus_pending` is set at mount only
when the tree has an `autofocus` attribute, so other documents do no extra
work. Mount-time only, as the issue asked (Chrome also honours an `autofocus`
element inserted later, until the first one is applied). The web's browser
applies `autofocus` natively.

**`NodeHandle::selection_range()` / `caret_rect()` / `caret_rect_at(offset)`**
(#1678), the read half of the paragraph below: `(start, end,
SelectionDirection)` in UTF-16 units, `start <= end`
(`DomFocus::text_selection_range`; web: the element's properties; desktop:
a posted request (`peek_pending_text_selection_request`), else the focused
field's `data-selection-start`/`data-cursor-pos` bytes, else
`Interaction::text_selections` — written at blur by `clear_input_focus_attrs` and
when a request is stashed, set to the end by a `set_attribute("value")`
that changes an unfocused control's value (a browser's value setter; a
parsed `value` does not), dropped in `remove_subtree` — else `(0, 0,
Forward)`, Chrome 155's answer for a parsed or default value; a `None`
direction reads `Forward` (Chrome on Linux/Windows; macOS unmeasured); a
programmatic or Tab focus shows exactly this selection (`try_focus_input`);
a posted request is cancelled by such a value write; `None` for a non-text control and, as Chrome, for
`email`/`number`/date types). The caret rect (`DomFocus::text_caret_rect`,
`None` unless rendered) is width 0 in logical window px on desktop
(`form_control::painted_caret_rect`, shaped by the builder paint draws with,
`form_control::field_text_layout`, at the origin paint uses,
`form_control::field_text_origin`, through the field's scroll, #827; caret
height the primary font's content area, its ascent and descent rounded,
`form_control::field_caret_height`, #3731, its top that font's ascent above the
baseline, `form_control::field_caret_position`, #3755, on the line its byte and
affinity name, `form_control::field_caret_on_line`, #3854; paint draws that 1x rect
scaled, #3784) and client px on the web (a hidden mirror
`<div>` with the control's computed text styles at `clientWidth` less padding,
its in-box offset scaled by painted/layout size for a transform; pinned
against `caretPositionFromPoint`; height is the font's content area).

**`NodeHandle::select()` / `set_selection_range(start, end, direction)`**
(issue #552) are `focus()`'s selection counterparts — for a rename box that
opens with its name filled in **and selected**, so the first keystroke
replaces it. `set_selection_range` matches `HTMLInputElement
.setSelectionRange(start, end, direction)` exactly, **UTF-16 code units
included**, so one offset pair means the same thing on desktop and on
`rinch-web`; `select()` is `set_selection_range(0, <UTF-16 length>, Forward)`.
Applied to the control directly if it already holds the keyboard; otherwise
stashed for the next time it gains it, the same thing a browser's own
`setSelectionRange()`/`select()` does on an unfocused control — so
`focus()` and `select()` posted together from one effect do not need to run
in either particular order. Desktop posts both through a channel keyed
**per node** (`DomFocus::set_selection_range`,
`rinch_core::post_text_selection_request`/`take_pending_text_selection_requests`) —
**separate** from `FocusRequest`'s own single slot, since folding the two
together would let a `select()` posted right after a `focus()` silently
discard the focus request, and per-node because two *different* nodes'
`set_selection_range` calls posted in the same tick (no `focus()` between
them — a form restoring two independent selections) must not clobber each
other the way `FocusRequest`'s slot correctly does for focus itself (only
one node can hold the keyboard; any node can hold a pending selection) —
review of #1325, finding 2. Drained in full by every focus drain
(`RinchApp::drain_focus_requests` ends with `drain_pending_text_selection`),
so a selection a key handler sets is in place before the next key is routed,
including the keys of the same platform batch, and a key the handler lets
through is inserted at it, as a browser's `setSelectionRange` applies at once
(#3347: the drain after an element's `onkeydown` used to apply its `focus()`
alone, and the selection waited for the frame, behind the queued keys, then
moved the caret back). Applied live to `RinchApp::focused_input_state`'s
`EditableState` (converting UTF-16 to the byte offsets it keeps) if the
node is the focused input, or stashed in `RinchApp::pending_text_selection`
for `try_focus_input` to consult the next time that node is focused —
**but only for a node `node_takes_text_focus` would accept**: a checkbox,
a `<select>`, or a generic `tabindex` node never reaches that
stash-consuming branch, so stashing for one would never be consumed and the
request is dropped instead (review of #1325, finding 3 — the desktop
equivalent of a browser's `InvalidStateError` on such a control).
A **mouse-click** focus (`click_handling.rs`'s own `EditableState`
construction, not `try_focus_input`'s) places its own caret and must clear
any stash for that node too, not only consult-and-clear it — otherwise a
stale pre-click stash reappears on the *next* programmatic/Tab focus
(review of #1325, finding 1). A stash entry for a node that is removed
before ever being focused is pruned by connectivity
(`DomTree::is_connected`, not slab presence — `discard()`/`remove()`
are both a detach on desktop today, #723) on every drain, which does not
close the #304 recycled-slab-id hazard for a node-keyed registry: a freed
id handed to an unrelated new node before the next prune would inherit a
stale entry, accepted as the same pre-existing hazard class every other
node-keyed registry here carries. `rinch-web` calls the element's own
`setSelectionRange` directly — already UTF-16 units, so nothing to
convert, and the browser's own refusal on a non-text control (a thrown,
caught `Err`) stands in for desktop's explicit drop.

Focusability on desktop comes from the **tag** or an explicit `tabindex` (or a
`data-oninput` on a custom control), and an explicit `tabindex` always wins —
the browser rule (issue #252). **Which focus a node takes** is a separate
question, `RinchApp::node_takes_text_focus`: the text engine
(`FocusTarget::Input`) takes every `<textarea>` and every `<input>` whose type
takes typed text (absent, unknown, `text`, `search`, `email`, `url`, `tel`,
`password`, `number`, … — `menu::input_type_takes_text`) **by its element**,
whether or not the app listens to it, plus any node carrying `data-oninput`
that is neither a `<select>` (#424) nor an `<input>` of a non-text type
(`node_is_non_text_input`, #3714: an `<input type=range oninput>` was a text
field whose arrows moved a caret). Until #2585 only the attribute counted, so a bare `input { }`
(or one from `set_inner_html`) was not editable on desktop while Chrome and
rinch-web edited it. A field with no handler is focused with
`focused_input_handler_id: None`: typing, selection, undo, IME and paste run
as usual and only the `oninput` dispatch is skipped; its liveness
(`live_focused_input_handler`) is its node's — still a handler-less text
field — where a handled field's is its handler's. `readonly` and `disabled`
gate it as any field, and the non-text types (`checkbox`, `radio`, `range`,
`color`, `file`, `hidden`, `image`, the buttons) still take node focus — from
a press as well as from Tab, since `resolve_click_focus` gives the text engine
only a text field or a `<select>` (`node_takes_text_focus`), and a press on
the others focuses them as Chrome 159's mousedown does (#3730; before, every
`<input>` was left to the text engine, which takes none of these). Such a
press sets no `:focus-visible`, so a ring keyed on it is the keyboard's only:
`Checkbox`, `Radio` and `Switch` ring their visible sibling on
`__input:focus-visible`, not `:focus`, which drew it on every click once a
press focused the hidden input (#3739; Chrome 159 matches `:focus-visible`
after Tab and not after a click on the control or its label; pinned by
`app/tests/component_focus_ring_3739_tests.rs`). A
focused range steps on its arrows, Page Up / Down and Home / End, and a number
field on ArrowUp / ArrowDown, as Chrome's default actions do
(`app/numeric_input.rs`, the numbers in `rinch_dom::form_control::step`).
Both count the step from the `min` attribute, else the **default value**:
the `value` attribute as the app wrote it (`Node::default_value`). The
runtime's own writes of a field's live value (a keystroke's sync, a step) go
through `Node::write_live_value` / `RinchDocument::set_live_value`, which keep
the app's value aside (`FormCaches::authored_value`, so `Node` does not grow) as a browser's typing changes
`.value` and not the attribute; an app's `set_attribute`/`remove_attribute` of
`value` makes the attribute the default again. So a field whose `value` is
bound reactively to the text it shows counts from that text, as in rinch-web,
which writes the attribute there too. Focusable by tag: `<button>`, `<select>`,
`<textarea>`, `<input>`, and `<a>` with a non-empty `href`. A registered
rich-text editor's container (`data-pm-editor`, deliberately not
`contenteditable`) with no `tabindex` is a Tab stop at `0` while the editor is
editable and none while it is read-only, as a Chrome `contenteditable` is
(#3470): `collect_tab_stops_from` asks `RinchApp::implied_editor_tabindex`
(`app/editor_tab_stop.rs`) after `effective_tabindex`, so an explicit
`tabindex` still wins, and the read-only check is made at each Tab. Pins:
`app/tests/editor_tab_stop_3470_tests.rs`. **Not** `<summary>`
(rinch has no `<details>` behaviour) and **not** `data-rid` (the DropdownMenu
backdrop carries one). `tabindex="-1"` is focusable by click and
programmatically but not tabbable. An HTML integer attribute — `tabindex`,
`<textarea rows>`, `<ol start>`, `<li value>` — is read by HTML's rules for
parsing integers (`rinch_core::dom::parse_html_integer` /
`parse_html_non_negative_integer`, #1138/#1153), never by Rust's `parse`:
`" 3"`, `"2.5"` and `"3abc"` are 3, 2 and 3, and a value past `i32` is an error,
as in Chrome 153 (the editor's HTML import, which depends on no rinch crate,
reads `<ol start>`, `colspan` and `rowspan` through a private copy,
`rinch-editor-core/src/serialize/html_integer.rs`, cross-checked against it in a
test — #1164);
`disabled` and `data-disabled` are both honoured (issue #315) as **boolean
attributes**, take no focus by any route, and are re-checked at edit time: a
field that goes disabled *while focused* stops accepting keys **and releases the
keyboard** — with its `data-onchange` commit suppressed, since going disabled is
not the user committing an edit (`release_focus_for_disabled`, the only
transition that suppresses it). `readonly` focuses and selects but refuses every
text-changing command, on a `<textarea>` as well as an `<input>`.

**Presence is the whole value, and `"false"` is not an escape for the HTML
pair** (issue #612). `disabled` and `readonly` are read by presence alone, the
way a browser reads them — `<button disabled="false">` is disabled and
`<input readonly="false">` is read-only, measured in Chrome 150 as both the IDL
property and a `:disabled` / `:read-only` match — so **the value rule** is now
one rule across desktop and `rinch-web`. So is **where `disabled` counts**
(#3874): only on the elements HTML lets be disabled
(`rinch_dom::tag_is_disableable`). A `<div disabled tabindex="0">`, a `<span
disabled>` or an `<a href disabled>` keeps its clicks, its Tab stop and its
accessibility state, measured in Chrome 159 and Firefox 162; the web's Tab trap
(`trap_focusables`) asks the browser's `:disabled` alone. A component whose
control is a `<div>` (`Select`'s trigger, `StepperStep`) writes `aria-disabled`
and leaves off its own `tabindex` and `data-rid`; it writes it where no app
content is inside, since it covers every focusable element there (a step puts
it on its icon and label, not on itself). (rinch has no `:read-only`
pseudo-class at all.) Desktop used to honour a `"false"` escape the
browser has no notion of, which meant one markup and opposite behaviour. To say
*enabled*, **remove** the attribute, which is what a falsey reactive `bool` does
for you (`NodeHandle::write_attribute`, #551).
rinch's **own** `data-disabled`, `data-nofocus`, `data-trap-focus`,
`data-backdrop` (#1093) and `data-scroll-lock-exempt` (#701) keep the escape,
and are the only five that have it — a
rinch convention rather than a desktop quirk, which `data-nofocus`,
`data-trap-focus` and `data-backdrop` are what
show: the web reads them the same way, through
`[data-nofocus]:not([data-nofocus="false" i])`,
`[data-trap-focus]:not([data-trap-focus="false" i])` and `data_attr_is_on`
itself for `data-backdrop`. (`data-disabled` has no web reader; the browser does
not know the attribute. Nor has `data-scroll-lock-exempt`: the web's scroll
lock stops the page and no scroll container inside it.) The rules are one function each —
`rinch_core::dom::data_attr_is_on` for the `data-` family, a bare
`contains_key` for the HTML pair — and `"0"` is the only value that can tell
which one a reader uses, so every desktop reader pins it
(`data-backdrop`'s on both backends).

**What counts as rendered** for Tab, the trap-root search and a parked
focus (`RinchApp::node_is_visible`): not `visibility: hidden`/`collapse`, and
either a non-zero layout box or a place in an inline formatting context
(`Node::is_flowed_inline_element`, #2963). A flowed inline element owns no
Taffy box, its `layout` is a `0x0` ghost, and the box test alone skipped every
`<a href>` in a paragraph and every `<span tabindex="0">`. Its `ifc_root` is
recomputed by each IFC pass and is not kept under a `display: none` ancestor,
inline or block, so membership is the rendered-ness test; width is not
consulted, since Chrome 158 stops Tab on an empty `<a href></a>` (a `0x17`
rect). Pins: `rinch/src/app/tests/inline_tab_stops_2963_tests.rs` (Chrome-measured
order). The `:focus-visible` outline of an inline element is drawn round its
line fragments (#2973; `paint-and-damage.md`, "Outlines of inline elements").

A disabled `<fieldset>` disables the form controls in its subtree
(`<button>`, `<input>`, `<select>`, `<textarea>`, `<option>`, `<optgroup>`,
a nested `<fieldset>`; `rinch_dom::tag_is_disableable`), except those in its
first `<legend>`. A link, a `tabindex` element or a `data-oninput` control
inside one stays a Tab stop and takes a press's focus, as in Chrome 159
(#3771; `disabled_input_tests::fieldset_and_spellings::a_press_on_a_control_inside_a_disabled_fieldset_claims_nothing`).
`data-disabled`, on any tag, removes only the node from the Tab order, not
its subtree. A **mouse press claims
the nearest focusable ancestor** of the element pressed (the inline element
under the pointer in a paragraph's text, #2648), browser-style, so a clicked
`tabindex` div owns Enter/Space immediately — with **any** button
(`RinchApp::claim_press_focus`, issue #452): a right or middle press focuses
before `data-oncontextmenu` or the text menu runs, as a browser's `mousedown`
does, and only `:active` is left to the primary button. A press on an editor
(any button) is the editor's to place, so the claim stays out of it; a press
while a `<select>` popup is open reaches the claim only once it has closed the
popup (below). A press on a draggable moves the focus the same way and at the
same moment, and its release moves none; only a finger's waits for the lift
(`docs/internals/pointer-drag-tooltips.md`, "The press settles the focus"; also
a press on a disabled `<select>` or text field, which goes on to a focusable
around it, and one inside an editor's node view, which is the editor's).
**A press on a scrollbar, with any button, is on its scroller, never on content
the bar is painted over** (`press_focus_at`, Chrome 159, classic and overlay
scrollbars). It focuses the scroller (a `tabindex` box, a `<textarea>` by its own
bar) or the nearest focusable around it. With none it moves no focus: what has the
keyboard keeps it, a text field with its edit uncommitted, where a press on a plain
part of the scroller would blur it. A right press offers the scroller's
`data-oncontextmenu`; no button's press clicks the content, opens its text menu or
makes it `:active`. The caller looks the bar up once per press and passes it on.
A text control that takes the keyboard this way keeps its scroll offset
(`focus_from_press`): the text, and the thumb with it, must not move under the
pointer. Focus by code, Tab or a `<label>` scrolls the caret into view
(`try_focus_input`), and so does the next key that edits or moves the caret: the
reveal belongs to `sync_input_cursor_to_dom`, and `write_input_cursor_to_dom` is
the same caret write without it. Chrome 159 scrolls nothing at such a press either.
With no selection anywhere in the document it does scroll to the caret at the
release or the first move after it; rinch does not copy that.
The bar's mouse events are the scroller's as well: see "A scrollbar's mouse
events" in `pointer-drag-tooltips.md`.

**A press on nothing focusable blurs and gives nothing `:focus`** (#3996, Chrome
159, any button; a disabled control included). `PressFocus::Release` runs
`update_focus(None)`, so `active_element` answers `None`, as on the web, where it
is `<body>`. Two exceptions, which resolve to `Release` and get `:focus` all the
same: a render surface, which takes the keyboard, and the host of a
`contenteditable` that is no rich-text editor (`editing_host_at`). The element pressed is `Interaction::tab_start`, HTML's
sequential focus navigation starting point: with nothing focused Tab starts there
(`unclaimed_tab_start`), and an open overlay's trap is looked for around it. It is
cleared when something takes the keyboard (`set_focus_target_deferred`) and when
the element is freed: Tab then starts at the document's first stop, where Chrome
goes on from the place the element had. A `data-nofocus` press leaves it alone.
**What such a press was on is remembered** while nothing has the focus because of
it: `DomFocus::unfocused_press` / `NodeHandle::unfocused_press` (desktop
`Interaction::unfocused_press`, set in `claim_press_focus`; rinch-web
`event_delegation/unfocused_press.rs`). When the element is redrawn by its own
click, the nearest ancestor still in the document stands for it
(`NodeTree::forget_press_in`), so the popup keeps its keys and hears the next
press outside. It tells a press from a focus that fell
for another reason (a redraw that took the focused element away). A popup's key
entry counts a press inside its owner as still in the popup (below), and a
`Sortable`'s keyboard lift is cancelled by such a press but not by a redraw.
Escape entries (`Modal`) do not ask the focus.

An open native `<select>` keeps CSS `:focus` while its list has the keyboard,
however the list was opened (`open_select_popup`).
The right/middle path
used to run no claim, so a right press on a nested focusable released the
outer claim and nothing took the keyboard.

**On `rinch-web` a press on a `data-rid` element resolves focus the same way**
(#1146). `dispatch_click_at` `preventDefault`s the `pointerdown` of a press
whose handler ran, and that cancels the browser's own focus change, so before
#1146 no such press moved focus: a `Button` took none, the field that had it
was not blurred (its `change` uncommitted), and a text field inside a
clickable (`ColorInput`'s, in its input group) could not be focused by a click
at all. Now (`PressFocus`, `event_delegation/press_focus.rs`): when the nearest focusable
ancestor-or-self (`PRESS_FOCUSABLE_SELECTOR`) is a form control or editable
content the default is not prevented, so the browser focuses it and places
the caret; any other focusable is focused by rinch (`preventScroll`) **before**
the handler runs, so the old field blurs first and a focus move the handler
makes wins (with `focusVisible: false`: the focus the browser's own
`mousedown` default would have moved draws no `:focus-visible` ring, and a
script `focus()` can match `:focus-visible` in Chromium, so every pressed
button showed the keyboard outline; a browser without the option ignores it);
a press already prevented (`data-nofocus`) or with nothing focusable on its
chain moves no focus (desktop releases for the latter). The selector is a superset (a `disabled` button, a `contenteditable="false"`
island match it and refuse `focus()`), so `focus_press_target` asks the
browser and walks on to the next match, as Chrome focuses the `tabindex` row
around a disabled button. A **touch/pen** press holds its focus move until the
owning pointer's `pointerup` (`PendingPressFocus`): a `pointercancel` (Chrome's
pan), a move past the scroll slop or the next primary press drops it, and a
focus move made since the press landed (the handler's own) wins — a pan that
starts on a button used to blur the field and drop a phone's soft keyboard.
(The click itself still fires on contact outside a scroller, #1582.) In a
`data-nofocus` region a press whose nearest focusable is a form control or
editable content strictly inside the region is not prevented (#1579), as on
desktop. Behaviour changes for web apps: an editor toolbar needs
`data-nofocus`, as on desktop; any focused field blurs and commits `onchange`
on a press of a focusable `data-rid`; a `trap_focus` overlay opened from a
`Button` restores focus to that `Button`; a native `<select>`/range inside a
clickable is no longer prevented, so it works natively beside the handler.
Safari and macOS Firefox do not focus a `<button>` on a click; rinch-web does
(Chrome's and desktop's rule). Measured with trusted CDP input in Chrome 155;
pins: `rinch-web/tests/it/focus/press_focus_1146.rs`, `press_focus_1580_review.rs`,
`press_focus_1580_round2.rs`, `press_focus_visible.rs` (no ring).

A focused **`<select>` is closed**, like a browser's — Enter/Space/Alt+Down
opens its popup, which then owns the keyboard (issue #314). A pointer opens and
picks with the primary button only (issue #1111): a right or middle press on the
closed control opens nothing and focuses it, as a browser's mousedown focuses
whatever the button (#452), and one on an open list's option is consumed and
picks nothing. A press of any button outside the list dismisses it, and then
goes on to the page (#3444, #3457), as in Chrome: `WebFrameWidgetImpl::HandleMouseDown`
cancels the page popup, delivers the press to the page, and cancels the popup
again if the press re-opened the same one. So the dismissing press focuses,
presses and clicks what it lands on (a button outside is clicked; a `<label>`
focuses its select), exactly as the same press with no list open.
`handle_open_select_press` runs first in `handle_event` for every `MouseDown`:
a press on the list is consumed there, except a primary press on the list's own
scrollbar, which goes on to the `MouseDown` arm's scrollbar branch with the list
still open (and skips the focus claim, which would put `:focus` on the panel);
one elsewhere closes the popup, lays the
document out again (so the rest of the press hits what was under the backdrop)
and records the control in `select_closed_by_press`. That is Chrome's second
cancel: `handle_click`'s phase 0.5 opens no list for that control on that press
and focuses it instead, so a press on the open `<select>` itself closes it and
leaves it focused. The field is cleared at every press. Pins:
`app/tests/native_select_button_1111_tests.rs`, `app/tests/select_dismiss_press_3457_tests.rs`.
A `<select>` is never handed to the text engine, whatever handlers it carries: branching on `data-oninput`
without a tag guard used to install an `EditableState` over a select's `value`
and make it a typable text field (issue #424). `Select`'s trigger `<div>`
carries `tabindex="0"` + combobox ARIA (issue #251), and its **open** option
list answers the keyboard on both backends (issue #434): ArrowUp/Down (wrapping),
Home/End, Enter to commit (Space too, unless a type-ahead prefix is live, which
it extends), Escape and Tab to close without committing, and type-ahead, with
`aria-activedescendant` naming the highlighted option. The trigger keeps the
focus; Escape arrives through `arm_close_on_escape_while_open`, the other keys
through a **key entry** on the dismiss stack. A closed `Select` consumes no key.

**The dismiss stack holds two kinds of entry.** `push_dismiss_handler(doc_key,
|| bool)` hears Escape only (its handler takes no key, but while the Escape scan
runs `rinch_core::dismiss_key()` is that press, modifiers included, and `None`
for a direct `dispatch_dismiss` such as Android Back, even one made from inside
an Escape's scan; a menu offers it to its `on_key` hook this way, #3442); `push_key_handler(owner: &NodeHandle, on_key:
|&KeyEventData| -> bool, on_focus_leave: || ())` (in `rinch_core` and the
`rinch` prelude, #434) hears **every key press** (never a release), ahead of the
Escape scan, from `offer_popup_key` (step 4 of "The key handler order") —
so both backends, no backend branch; a consumed key is `preventDefault`ed on the web. **Focus is part of the
contract** (the review of #1165, where an open `Select` ate every key in the
document — a field focused by a "/" shortcut got none, Enter there committed the
`Select`, and on the web a page `<input>` outside the mount was prevented): an
entry is offered a key only while `owner.active_element()` is the owner or
inside it, and an unknown focus (`None` — nothing focused, a backend that does
not model focus, or on the web an element outside the mounted root) is inside
nothing. One exception (#3996): when nothing is focused because of a press on
plain content **inside the owner** (a label, padding, a disabled control), the
entry goes on as if the focus were there, and `on_focus_leave` waits for a press
or a focus outside. `push_widget_key_handler` (same arguments) has no such
exception: it is for a widget that is always there and acts on its focused
element, as `Tree` and `Sortable` do. `rinch_core::notify_focus_moved(doc_key)` calls `on_focus_leave` for
each entry whose owner lost the focus: desktop calls it from
`RinchApp::fire_focus_work` after every arbiter transition (callers fire that
work after installing the new owner, so `focused_node` is already the new one),
rinch-web from a document `focusin` and from a `focusout` with no
`relatedTarget` (with key 0, which reaches every island). A window blur moves
no focus — desktop keeps the claim, and on the web the `focusout` it fires has
no `relatedTarget` but `activeElement` is still the trigger while it runs
(measured, Chrome 153) — so it is told apart (#1171):
`rinch_core::notify_window_blurred(doc_key)` calls **every** key entry's
`on_focus_leave` of that document, focus or not, from desktop's
`WindowFocus(false)` arm and from a rinch-web `window` capture `blur` listener
(at-target phase only: element blurs pass through it too). So an open `Select`
list closes on window blur, as a native `<select>` and Mantine's do, and the
trigger keeps the focus; desktop's native `<select>` popup closes there too
(`close_select_popup_returning_focus`). `ColorInput`'s dropdown holds a key
entry too while open (#1572), owned by the input's root, taking no key, whose
`on_focus_leave` closes it — so Tab away, a programmatic focus elsewhere, a
press outside that moves the focus, and a window blur close it, as Mantine's
input `onBlur` does; its panel and preview swatch are `data-nofocus`, so a
press in the picker keeps the keyboard on the field, and opening focuses the
field when it does not already hold it. With `close_on_click_outside: false`
an outside press reaches the page under it and still closes the dropdown by
moving the focus. `DropdownMenu` holds the same no-key entry while open (#799, its `close_on_focus_leave` prop, default on), owned by its root (trigger and panel), so Tab past its last item, a focus move outside and a window blur close it; `ContextMenu`, opened by a right press with no focus inside it, does not (its Escape entry and its focus-free key entry — `docs/internals/menus.md`, "Rendered menus"). Push a key entry at **open** and release it at close
and unmount (`overlay_dismiss::arm_keys_while_open`). `MockDomDocument` now
records `focus_element` and answers it from `active_element`, so a component
test has to focus the owner before its keys reach an entry.

**The DOM orders what it relates, LIFO the rest** (#803). An entry can carry
an anchor — `push_dismiss_handler_within(&root, f)`, and a key entry's owner —
and `scan` reorders its topmost-first snapshot so that an entry whose anchor is
a strict descendant of another's is asked before it (`dom_order`, a DFS over
the snapshot; equal or unrelated anchors keep LIFO). Before it, `Modal {
Popover { … } }` — both registering at mount, the popover first since a
component renders after its children — closed the dialog on the Escape meant
for the popover. `Modal`/`Drawer`/`Popover` (`arm_close_on_escape`),
`arm_close_on_escape_while_open` and the rendered menus anchor at their root;
the runtime popups (text menu, `<select>`) push anchorless, at open, so LIFO
puts them on top. Pins: `dismiss::tests` (`an_entry_anchored_inside_…`,
`dom_order_…`) and `app/tests/overlay_dismiss_tests.rs`
`a_popover_written_inside_a_modal_or_drawer_takes_escape_before_it_803`.

**Light dismiss: an outside press that is not swallowed** (#2168).
`rinch_core::events::push_outside_press_handler(&root, f)` registers an
overlay's root; each backend calls `dispatch_outside_press(doc_key, target)`
once per pointer press of any button, with the node it landed on, **before**
delivering it, and every live entry of that document whose root does not
contain the target runs `f` (batched, untracked, in its owner's scope; a dead
owner's entry is dropped). Nothing is consumed and nothing covers the page, so
the press reaches its target. Desktop calls it at the end of
`event_preamble` (after the `<select>` popup and the text menu, which consume
their own presses), with `shared_target`; when an entry was told it then
drains the parked focus work (`drain_focus_before_input`), so a restore from
the close applies before the press moves the focus, the order a browser's
popover hide and its `mousedown` focus run in. `rinch-web` listens for
`pointerdown` in the capture phase on `window`, ahead of every `document`
listener, once per page, with the nearest `__nid` ancestor (doc key `0`).
"Inside" is the DOM's: an overlay written inside another one's root, with its
own fixed backdrop or not, is inside the outer one. `Popover` uses it by
default (`outside_press_passthrough`); `false` keeps its backdrop. Pins:
`outside_press::tests`, `app/tests/popover_light_dismiss_2168_tests.rs`,
`rinch-web/tests/it/components/popover_light_dismiss_2168.rs`.
`push_inside_press_handler(&root, f)` is the same registry for presses that land
in `root`: it only observes, and no handler in the root can keep a press from
it. The graph canvas's `fit_on_mount` ends on it (#4011).

**The inline popovers are not modal** (#799, decided per row). `ColorInput`,
`Select`'s option list and `DropdownMenu` take Escape at open (the dismiss
stack), close when the focus leaves them (a key entry's `on_focus_leave`:
#1572, #434, and `DropdownMenu` since #799) — so Tab leaves and closes rather
than being contained, as Tab leaves a native `<select>`'s list, the WAI-ARIA
menu button's menu and Mantine's dropdowns — and hold **no `lock_scroll` and no
`data-trap-focus`**. Focus: `Select` and `ColorInput` keep it on their
trigger/field (a combobox's rule); `DropdownMenu` returns it to the opener on
close when it was inside the panel and moves in only on ArrowDown/Up (Chrome's
menus: a mouse-opened menu has no selection). An app that wants a modal menu
wraps its content in a `Popover { trap_focus: true }` or a `Modal`.

**Tab is contained by an open overlay** (`trap_focus`, #474). `Modal`, `Drawer`
and `Popover` stamp **`data-trap-focus`** on their root while open and **remove**
it when closed, and both backends read it: desktop's
`RinchApp::tab_trap_root` starts `collect_focusable_nodes_from` at the trap so
`handle_tab`'s existing wrap becomes a wrap *inside* it, and `rinch-web`'s
keydown listener collects the trap's focusable descendants and calls `focus()`
itself. Which trap: the nearest one the current claim sits inside, else the
**last** visible one in DOM pre-order — so nesting resolves inside-out and no
`z-index` is read, matching the dismiss stack's LIFO. Two guards, and a fixture
each, because a closed `Modal` satisfies both: the attribute is removed (hence
`is_boolean_attribute`, so `write_attribute` removes rather than writing
`"false"`), **and** a trap with no box is skipped. **Only Tab is contained** — a
click or a scripted `focus()` outside still moves focus out, which is a
*non-modal* `<dialog>`'s behaviour; `showModal()` inerts the page and refuses
both, and rinch models neither. On the web the **browser** is the
authority on focusability, not `trap_focusables`' selector: `handle_trapped_tab`
checks `activeElement` after each `focus()` and steps on when the browser
declines, because a filter cannot be closed over `<fieldset disabled>`, a
`tabindex` the browser parsed differently, or `inert`. A trap whose every
control the browser refuses therefore takes the **empty-trap** path — key
consumed, focus unmoved — not an endless retry. `register_focus_target`'s
`on_key` is the obvious-looking route and silently does nothing: the arbiter
offers a key to a registered target only while it holds `FocusTarget::Node`, and
the focused element inside a dialog is normally an `<input>`.
`crates/rinch/src/app/tests/trap_focus_tests.rs` and
`crates/rinch-web/tests/it/focus/trap_focus.rs` are the pins — twins, not shared code,
since the focusable set is a tree walk on one backend and a CSS selector on the
other.

**`trap_focus` also moves focus in and gives it back** (issue #695) — the half
#474 deferred, and the same prop on `Modal` and `Drawer`, because `trap_focus`
is rinch's spelling of "this overlay is modal". `Popover` has both halves on
their own props since #2168 (`initial_focus`, `return_focus`), on by default
with no trap, as a browser's `popover="auto"` focuses an `autofocus` child on
show and returns the focus on hide; it arms `overlay_focus::arm_focus_move`,
the switch-per-half function `arm_overlay_focus` now calls, and moves the
keyboard into its **dropdown** while counting focus anywhere in its root
(trigger included) as inside for the restore. Opening remembers whatever holds the keyboard and
focuses inside: an `autofocus` descendant wherever it sits, else the first
focusable (`Modal`/`Drawer`) or nothing at all (`Popover`, matching the HTML
popover API rather than the dialog). Closing — and unmounting while still open,
which `if show { Modal { … } }` does — hands it back if that element is **still
connected**, and otherwise releases the claim rather than focusing into a
detached subtree; focus the user moved outside the overlay is left alone. The
memory is per-overlay, which is the whole of nesting: the inner remembers what
the outer focused. `rinch-components`' `overlay_focus::arm_overlay_focus` is the
policy and it is the *only* copy; what it rests on is three `DomFocus`
methods — `active_element`, `focus_into`, `restore_focus` — reachable on any
`NodeHandle` and defaulted so `MockDomDocument` keeps compiling. There is no
bare `blur()`: releasing the keyboard is only ever the fallback half of a
restore, and the decision belongs where the facts are. **Desktop resolves both
overlay calls a layout later**, parked as a `rinch_core::FocusRequest` in the
same single slot `request_focus` has always used, because an overlay opening or
closing is a class change in the same effect flush and every node inside it
still carries a zero-size box. `FocusRequest::needs_layout` says which kinds
that applies to, and **a consumer that has not run a layout re-parks them** —
the two synchronous drains after `dispatch_event` (`click_handling` and
`activate_focused_node`) otherwise consumed the slot and lost the move for good,
which is every overlay opened by a click or by Enter. A key, a composition or
the window's keyboard enter does not wait for the loop's turn: it lays out and
applies them first (#2731, "A parked focus is applied before the next key"
above), so a fixture that wants a parked move left unapplied drops it
(`trap_focus_tests::settle`). `rinch-web` answers on the
spot and lets the browser refuse what it should refuse — after `NodeHandle`
has released its document borrow and before the call returns
(`DomFocus::take_after_borrow`), because a browser `focus()`/`blur()` runs
every focus listener synchronously and rinch's own listeners touch the document
(an editor's caret on `blur`, the key entries on `focusin`); under the borrow
they panicked "RefCell already borrowed" inside the listener, which aborted it.
**A `NodeHandle` verb that takes the focused element out of place lets the
focus go first** (#1478): Chrome fires `focusout`/`blur`/`change` inside
`removeChild`, a move, `innerHTML =` and `textContent =` over a focused node,
so `remove`, `discard`, `remove_child`, `replace_with`, `set_inner_html`,
`set_text` and the insertion verbs (for a child that is already somewhere) ask
`DomFocus::release_focus_within(node, children_only)` with no borrow held
(`rinch_core::dom::release_focus_within`, up to `FOCUS_RELEASE_ROUNDS` times,
since a listener may focus something else in there) and `rinch-web` answers a
`blur()` of the focused element inside the part that goes; then the verb
borrows and mutates as before. The last round's blur is made with the
departing node held `inert`, so a listener that refocuses in there every time
(a field that refocuses itself on blur) cannot: run under the removal's borrow
it was aborted with the runtime's flush guard set, and later signal writes
stopped reaching the DOM. The verb does not ask for a mutation the backend
will refuse (`can_take`: a reference that is not the parent's child, a node
into its own subtree), which moves nothing and keeps the focus. The ask is
free while nothing is focused: `FOCUS_MAY_BE_HELD` (`web_document/focus_state.rs`, raised
by `focusin`, lowered by a `focusout` that leaves `activeElement` at `<body>`)
answers with no JS call, and a text write to a text node asks only `nodeType`.
A modified field's `onchange` runs from that blur only while its handler is
alive: a field the hidden branch built has had it freed first (#141 order). The listeners see the node still in place and
not yet retired, the mutation and the document's maps stay one synchronous
step, and Firefox, which fires nothing for a removed node, gets the same
`focusout`. **A move inside the document keeps the focus where the browser has
`Node.moveBefore`** (#1483), as desktop always has (its focus is the arbiter's
own state, keyed by node): `WebDocument::append_child` / `insert_before` /
`insert_child` call it through `insert_or_move` when `moves_in_place` holds
(the method exists, looked up once per page; child and parent both connected,
one document; the parent an element, the child an element or character data),
and the `NodeHandle` insertion verbs ask the same predicate through
`DomFocus::moves_keeping_focus` (default `false`) and release nothing — the
two must stay one predicate, or the old call runs listeners under the borrow.
Measured in Chrome 153, and in CI's Firefox 157: no `blur`/`focusout`,
selection kept, an open `Select`'s list and key entry live, an `<iframe>` not
reloaded; a moved scroller's `scrollTop` is kept in Chrome and reset in
Firefox 157. A browser without the method, a move into or out of a detached subtree,
`replace_with`'s replacement and a refused `moveBefore` take the blur-first
`insertBefore`, where the moved node loses the focus. The looked-up method is
accepted only if it throws for two detached scratch elements
(`refuses_a_disconnected_node`): a page's polyfill over `insertBefore` does
not, and used as a move it fired `blur` under the borrow with nothing
released. Also kept across the move in Chrome 153: a running CSS animation or
transition, and an IME composition. Not kept: a node moved under a parent
where it cannot be focused (`display: none`, `hidden`, `inert`, …) is blurred
by the browser after the call, outside the borrow. Cost: one `isConnected`
read per insertion of a node that is in no document (a mount); a move reads 7
(`isConnected`, `nodeType` and `ownerDocument` twice each, `isSameNode`), and
7 more from the verb's ask when the focus is inside the moved node. Pins: `rinch-web/tests/it/focus/move_keeps_focus_1483.rs` (branches
on the feature, not the engine), `review_1486_polyfill.rs`, and
`review_1486_no_move_before.rs`, which deletes the method before the first
lookup: CI's Chrome and Firefox both have it, so no other file runs the old
path. Chrome also blurs inside three attribute writes on the focused
element itself — `hidden`, and `tabindex` / `contenteditable` removed from an
element focusable only through it (measured in 153; `disabled`, `inert`,
`display: none` and any of them on an ancestor fire nothing inside the write)
— and only the browser knows which write is one, so for those names
(`is_focus_revoking_attribute`) `NodeHandle::set_attribute` /
`remove_attribute` first run `DomFocus::before_attribute_write`, which on
the web is the literal browser write made outside the borrow; the write under
the borrow repeats it and changes nothing. `RootHandle::unmount` releases the
focus itself (`NodeHandle::release_focus_before_detach`). **A direct
`DomDocument` caller gets none of this** (`UpdateBatch::apply` is one), and a
new `WebDocument` method whose browser call can unfocus an element needs one of
the two hooks. Pins: `rinch-web/tests/it/focus/focused_node_displaced_1478.rs`.
"Still there" means
**can still take focus**, not merely attached: a `disabled` opener, or one
inside an outer overlay closed first, releases the keyboard instead. Identity is
not checked, so a recycled node id (issue #304, live on desktop through
`NodeTree::remove_subtree`) would still be focused.
`crates/rinch/src/app/tests/overlay_focus_tests.rs` and
`crates/rinch-web/tests/it/focus/overlay_focus.rs` are the pins, twins like the
containment pair. **A focused rich-text editor is where its container is**
(#1126): the web editor holds the keyboard through the capture
`<textarea data-pm-capture>` in `<body>`, so every rinch-web focus question
reads it through `editor_input::keyboard_editor` / `effective_active_element`
— `WebDocument::active_element` answers the container, `restore_focus`
releases an editor inside the closing overlay (`release_editor`, the
`EditorHandle::blur` path) before restoring, and `release_focus_within`
releases one inside the part that goes. Desktop's arbiter mirrors an
`FocusTarget::Editor` claim into `Interaction::keyboard_editor`
(`RinchApp::sync_keyboard_editor`, at every `focus_target` write), which its
`active_element` answers. So an overlay opened from an editor gives the
keyboard back to it on close, on both backends (`try_focus_input` /
`give_editor_keyboard`). Tab containment never sees a Tab from an editor (its
keymap consumes Tab) and reads the raw `activeElement`. Pins:
`rinch-web/tests/it/focus/overlay_editor_focus_1126.rs`, `overlay_focus_tests.rs`'s
section 7.

**Tab walks the HTML sequential order** (issue #435): positive `tabindex`
ascending, ties in tree order, then every `0` / tag-focusable stop in tree
order — `RinchApp::tab_sequence`, a stable sort over
`collect_tab_stops_from`'s tree-ordered stops, applied inside a trap as well
(rinch-web's `handle_trapped_tab` sorts its ring the same way, by
`tabIndex`). The collection itself (`collect_focusable_nodes_from`) stays in
**tree order**, because `focus_into_subtree` picks a dialog's first control in
tree order, as HTML and Chrome do. A start that is not a stop — a focused
`tabindex="-1"` node (even one nested inside a stop), or a claim whose box just went — resumes at its **tree**
neighbour (next stop after it for Tab, previous for Shift+Tab; with nothing
after it, the first stop at `0`), all measured in Chrome 153 and pinned by
`app/tests/tab_order_tests.rs` and the #435 fixtures in `rinch-web/tests/it/focus/trap_focus.rs`.

**Scroll into view moves every scroll container, the page last** (#842).
Tab focus, the editor's caret and reveal probes, `<select>`'s and `Tree`'s
keyboard highlight and any app all go through `NodeHandle::scroll_into_view`
(and `scroll_to_fraction`); the web answers with the browser's
`scrollIntoView({block: "nearest", inline: "nearest"})`, desktop queues the
request and `RinchApp::apply_scroll_into_view` applies it after the layout
through `app/scroll_into_view.rs`, which does what CSSOM View and Chrome do.
It walks the target's DOM ancestors, and each one that `scrolls_x()` or
`scrolls_y()` (so not a `display: contents` box, #1038, and not
`overflow: hidden` — Chrome does scroll a hidden one, rinch does not, #2013) brings the
target's **painted** box into its scrollport, the **padding** box
(`clientTop`/`clientHeight`), each axis `nearest`: inside or covering it moves
nothing, otherwise the near edge is aligned (the start edge for a box larger
than the scrollport sticking out past the end). Each scroller further out
brings the target *as the inner ones have just placed it*, **clipped to their
scrollports** (Chrome's `ScrollRectToVisible` intersects as it climbs): not
the scroller around it, which can be taller than the window — measured,
Chrome scrolls the page to the target there, not to the scroller's top. The
page scroller is `<body>` (the UA sheet's `overflow-y: auto`). The walk stops
above a `position: fixed` box (`box_position()`): nothing outside it moves it.
A placed request (`scroll_to_fraction`) is placed in the first ancestor that
scrolls vertically and is `nearest` everywhere else, as the web backend's
`request_scroll_to_fraction` does. The placed axis reads neither
`scroll-padding` nor `scroll-margin`, on both backends. The browser's
`scrollIntoView` moves the placed scroller too, so the web no longer calls it on
the target after placing (#3631: under `scroll-margin-top: 20px` a target placed
at 500 went to 480, and a target taller than the scrollport placed `margin`
below the top was aligned to the top). `rinch-web/src/web_document/placed_scroll.rs`
settles the scrollers inside with the target's `nearest` call and then puts the
placed one and every outer one back, and has the outer ones bring in the
target's `scroll-margin` area clipped to the scrollports up to the placed one
through a `scrollIntoView` of the placed scroller, given for that call the
inline `scroll-margin` that makes its margin area that rect. The placement is
measured after that `nearest` call has moved the scrollers inside the placed one
(sideways ones, `overflow-x: auto; overflow-y: hidden`, on desktop; the web
also scrolls and clips to an `overflow: hidden` box, #2013), from the target
clipped to their scrollports, as desktop's walk measures it; with the page as
the placed scroller the same call and clip come first, and the page used to
measure the bare target (#3652: a 300px target in a 100px sideways box placed
at the window's bottom stopped 200px short, and the box was not scrolled to it).
A smooth scroller on the page path (a smooth page, or a smooth sideways box
around the target) is left where it was and glides to the placement, as on the
other path. Pins, one answer on both backends: `app/tests/placed_scroll_3631_tests.rs`,
`placed_scroll_3652_tests.rs`, `placed_scroll_3684_tests.rs` (the smooth page path),
`rinch-web/tests/it/document/placed_scroll_3631.rs`, `placed_scroll_3652.rs`,
`placed_scroll_3684.rs`. A scroller is marked scrolled (paint-dirty,
hit cache) only when its offset changed, and then hears its `onscroll`
(review of #3209): `reveal` queues it with `NodeTree::queue_scroll_event`
for each scroller it moved at once (a smooth one is heard from the
animator), and the frame fires the queue after its layout with layout's own
clamps (`dispatch_scroll_clamp_events`, which reads both offsets off the box
as it fires). A browser fires `scroll` at every box `scrollIntoView` moves;
a windowed `Tree` scrolled to its cursor row by Tab focus drew a blank view
while it did not. `set_scroll_top`/`set_scroll_left`/`scroll_to` (instant),
a caret reveal in a text control and a smooth request landed by
`flush_smooth_scroll_requests` queue the same way; a write that moves
nothing (compared after the clamp to the range and the device snap; with a
layout owed, once that layout has settled it, #3928) queues nothing, so a handler that
writes back the offset it was told cannot loop, and one that scrolls again
is heard on a later drain, not re-entered. Pins:
`app/tests/scroll_into_view_event_tests.rs`, rinch-dom's
`programmatic_scroll_event_tests.rs`. Until #842 desktop moved the nearest
`overflow-y` scroller only, vertically only, from its border-box top against
its content-box height (#1367): a caret in a scroller below the fold of a
scrolling page was scrolled into its scroller and left off screen. Not
modelled: the containing-block chain (an `absolute` box is walked through its
DOM ancestors, so a scroller between it and its containing block is moved
although it cannot move the box), and `overflow: hidden` scrollers (above). A
scroller whose `scroll-behavior` is `smooth` animates its part from the next
frame (#2291; `docs/internals/pointer-drag-tooltips.md`, "Smooth programmatic
scrolls"). Pins: `app/tests/scroll_into_view_nested_842_tests.rs` (Chrome 156,
two and three levels of padded, bordered scrollers in a scrolling page, both
axes, a placed target, a scroller taller than the window, a fixed boundary,
#1367's padded rows), `app/tests/scroll_into_view_tests.rs` (transforms), and
`editor_scroll_gate_tests::nested_scrollers_the_outer_one_follows_too`.

**`data-nofocus` takes the click without the keyboard** (issue #312) — the
`preventDefault()`-on-mousedown mechanism browsers converged on, which an editor
toolbar needs so Bold does not blur the editor it acts on. Same boolean rule as
`data-disabled` — including the `"false"` escape, which the rinch-owned
attributes keep and the HTML pair does not — read **anywhere on the pressed
node's ancestor chain** so a toolbar carries it once; it protects whatever holds
the keyboard (editor, input, surface, node), the `data-rid` click still fires,
and a form control *inside* the
region (any `<input>`, `<textarea>`, `<select>`, editable content — a checkbox
too) still focuses normally (the web since #1579). Both backends — on web it
becomes `preventDefault()` on the `pointerdown`, skipped when the press's
nearest focusable is a form control strictly inside the region.

A custom component that takes keyboard input registers for the lifecycle
(issue #147, `crates/rinch/src/focus_registry.rs`, in the prelude):

```rust
register_focus_target(
    &node,
    FocusEntry::new()
        .on_focus_gained(move || focused.set(true))
        .on_focus_lost(move || focused.set(false))
        .on_key(move |k| k.key == "ArrowDown"), // true = consumed
);
```

- Keyed `(doc_key, node_id)` like the editor registry (#134); **deregistered by
  the ambient scope's `on_cleanup`**, so unmounting is **silent** —
  `on_focus_lost` never fires after disposal (that would read freed signals and
  panic, #141 PR4). The registry is the arbiter's liveness authority for
  registered nodes, which closes the recycled-slot window (#304) for them:
  a node `set_inner_html` frees while the registering scope is alive takes its
  entry with it before the write, so a node minted on that id is not a
  registered target. If the freed target held the claim (whatever callbacks it
  registered), the arbiter releases it at the next `AboutToWait` (or an
  earlier key or IME dispatch), even when the markup re-minted a focusable
  node on the id, and its `on_focus_lost` still fires, deferred —
  unless its component was disposed meanwhile, which stays silent (#1509 — the focus registry registers a
  `rinch_core::dom::FreedNodesListener`, which `set_inner_html` calls with the
  replaced subtree's ids, walked only while some listener holds an entry; a
  new node-keyed registry outside `rinch-core` can do the same). The scope's
  cleanup itself releases by token, so it never drops a later registration on
  a re-issued id (#1490).
- Both focus callbacks run **after** the transition completes (deferred through
  the same `PendingFocusWork` mechanism as a blurred input's `data-onchange`),
  so they may re-enter the runtime freely.
- `on_key` is offered before the runtime's own handling; `true` consumes. It
  gets `k.key` spelled as `KeyboardEvent.key` on every backend — the spacebar is
  `k.key == " "`, `k.code == "Space"`, and `k.is_space()` answers it (#1161;
  desktop said `"Space"` until then, so match `code` or `is_space()`). It
  sees **releases too** (#337): `k.kind`/`k.is_up()` tell the phases apart
  (auto-repeat is a `Down`, and `KeyEventData` still does not tell it from a
  fresh press — the *platform* event does, see **Key auto-repeat** below).
  A press and its release are spelled
  by the same rule from the same fields, so pairing them by `k.key` works by
  construction — a release carries no text and resolves through `logical_key`,
  which `PlatformEvent::KeyUp` now carries for exactly that reason.
  `logical_key` is `Option<String>` holding the full **case-accurate**
  `KeyboardEvent.key` value (`"A"` under Shift, `"!"`, `"Enter"`, `"Dead"`;
  it was a lowercased `Option<char>` letter, which made a shifted release
  disagree with its own press) — lowercase at the comparison site, as
  `editor_key_binding` does, never at the source. A release's
  return value is ignored (nothing downstream to suppress, and the activation
  latch must clear regardless). `KeyEventData` is `#[non_exhaustive]` — build
  one with `KeyEventData::new(key, code)` plus `with_modifiers`/`with_kind`.
  `set_keyboard_interceptor` is unrelated — a document-level capture-phase hook
  dispatched *before* the arbiter and every element handler (#3062). **It is the wrong registry for Escape**
  (#474): it is one slot per document, so a second overlay registering there
  disables the first and its unmount clears the slot rather than restoring what
  it displaced. Escape goes through the **dismiss stack** instead —
  `rinch_core::push_dismiss_handler(doc_key, || bool) -> DismissHandle`,
  LIFO, per document (`doc_matches`: only two differing `Some` keys are
  refused, so a backend that marks none — rinch-web — reaches every handler),
  owner-checked at dispatch, dispatched from inside
  `offer_popup_key` for an Escape *press*, after the interceptor and the
  focused element's handlers (so both backends get it with no edit;
  `dispatch_keyboard_event` is the interceptor then `dispatch_popup_key`). `Modal`/`Drawer`/`Popover`'s
  `close_on_escape` rides it, and so does the **DOM menu bar**, which is the
  stack's first non-component member and registers on both backends from one
  `build_overlay`; a custom overlay should too — **and there are two
  registration policies, not one** (#465). Those three register at *mount* and
  answer `opened_fn` at dispatch, because `render` runs once and a closed
  overlay stays mounted. That is wrong for an overlay **statically nested inside
  another one**: a component renders *after* its children, so
  `Modal { ColorInput { … } }` pushes the input's entry first and the modal's on
  top, and the modal answers Escape while the picker is what is on screen. An
  overlay that owns its open state pushes at *open* time instead and releases on
  close — the `<select>` popup's shape (#671), spelled for components as
  `rinch_components::overlay_dismiss::arm_close_on_escape_while_open` and used by
  `ColorInput`'s dropdown (whose outside-click backdrop is `DropdownMenu`'s,
  `position: fixed` and all). Such a handler has no closed state to decline
  in, since it exists only while the overlay is open, but it declines while its
  root is not rendered (`NodeHandle::is_rendered`: connected, no `display: none`
  on it or an ancestor, not `visibility: hidden`/`collapse`; #802) — a picker
  left open inside a `Modal` the app closed (`display: none`, still mounted)
  used to swallow the next Escape. It is declined, not closed. Desktop answers
  from the last resolve's styles, the web from `getComputedStyle`; the mock
  answers `true`. Its release has to cover unmount-while-open as well as close. It shares the
  *lifetime* rule though (#183):
  registering it during a render releases it on unmount, ownerless registration
  keeps app lifetime, and an earlier unmount never clobbers a later
  registration. Same for `set_paste_interceptor`, `set_selection_callback` and
  `set_selection_sync_callback`; the discipline is
  `rinch_core::reactive::install_doc_scoped_slot` / `clear_doc_scoped_slot`, and
  any new **document-level** callback registry should go through those rather
  than paraphrase them — all four of the callbacks named above do. The
  thread-scoped pair `install_scoped_slot` / `clear_scoped_slot` is the same
  discipline over a plain `RefCell<Option<Rc<T>>>`, for a registry that is
  genuinely per-thread rather than per-document; reaching for it when you wanted
  the doc-scoped one gives two `RinchContext`s on one thread a single shared
  slot, last-registration-wins for both, which is the #134 class of bug.
  A registry written *repeatedly* from a live component (or one that wants the
  callback attributed to its component when it runs) takes the other template
  instead — owner beside the callback, `is_alive()` at dispatch, invoked inside
  `owner.run(...)` — as `main_thread::park_main_callback`, `rinch-ws`'s
  `HANDLERS`, the menu registry and `rinch-android`'s sensor / location /
  lifecycle / activity-result registries all do.
- **Window blur notifies but retains**: `PlatformEvent::WindowFocus(false)`
  fires `on_focus_lost` and keeps the claim (releasing would fire
  `data-onchange` on every alt-tab, #226); refocus re-fires `on_focus_gained`.
  `ime_state()` reports disabled while blurred.
- **IME rides the same claim** (#176): adding `.on_ime(|e: &ImeEvent| …)`
  declares the target a *text* target, so `ime_state()` switches the platform
  input method on for it and every `ImeEvent` is routed to it, exactly like the
  editor and `<input>`. Without `on_ime` a focusable node drives no IME (a card
  must not pop a candidate window). `.caret_rect(|| Some((x, y, w, h)))` places
  the OS candidate box in **logical window pixels** (not physical — the shell
  passes it to winit as a `LogicalPosition`), and is re-polled every event-loop
  iteration so it follows the caret. The runtime fabricates no events: a focus
  change is *not* an `ImeEvent::Disabled`, so clear your preedit in
  `on_focus_lost`. `ImeEvent::DeleteSurrounding` stays inert on desktop
  (`sync_ime` requests only `with_cursor_area()`).
- Not yet: the Android soft keyboard for a registered target (the shell still
  watches for a focused `<input>`/editor). **Tab containment does work** — see
  `data-trap-focus` above — as do *dismissal* (the dismiss stack) and the
  focus move/restore (#695). What remains unmatched is **modality**: a click
  still reaches a control the backdrop does not cover, and a click — or a
  scripted `focus()` — outside an overlay moves focus out of it. That matches a *non-modal* `<dialog>`; a browser's
  `showModal()` inerts the rest of the page and refuses even a scripted focus
  behind it (measured, Chrome 150), which rinch does not model.
- **`lock_scroll` gates the gesture on desktop and the style on web** (#474).
  `Modal`/`Drawer`'s prop reaches
  `DomScroll::set_scroll_locked(locked, root)` through
  `NodeHandle::set_scroll_locked`; it takes the overlay's **root node**, not
  just a bool, because desktop has to know which subtree may still scroll.
  Desktop records the locking roots on `NodeTree` and refuses a container
  outside every one of them (`NodeTree::scroll_locked_out`) at two input sites:
  the **wheel handler** (`on_mouse_wheel` in `wheel_dispatch.rs`) (`hit_testing::wheel_scroll_target`:
  a locked-out container cannot move under `scrollbar::can_scroll_toward`, on
  both the ancestor walk and the geometric fallback — an open overlay is
  exactly the shape that fallback exists for — and a walk that met one does not
  fall back around it) and **`find_scrollbar_hit`**, so the page's #178 thumb
  cannot be dragged either. Nothing is restyled: the page does not reflow and
  keeps its `scroll_offset`. Web sets `overflow: hidden` on the real `<html>`
  (page-global and counted in `web_document/scroll_lock.rs`, previous inline value saved and
  restored), because rinch cannot gate the browser's own wheel. **The
  divergence to know:** web removes the page's *scrollbar* too, so a classic
  (non-overlay) scrollbar there shifts the layout on open; on desktop a locked
  page's bar stays painted and is simply inert. Locks are **counted** in both
  backends, so an inner modal closing over an outer one leaves the page locked,
  and `overlay_scroll_lock::arm_lock_scroll` releases on close *and* in
  `on_cleanup` — an unmount while open would otherwise wedge the page for the
  session. A scrollbar drag already **in flight** when the lock arrives is
  ended rather than left scrolling (the #189 shape, re-checked in `MouseMove`),
  and the native `<select>` popup is **exempt** through a second list,
  `ScrollState::scroll_lock_exempt` — its option panel is a `<body>` portal, so it
  is inside no overlay's root and a long list in a dialog was unscrollable.
  Exempt is a separate list because `scroll_lock_roots` is also the count:
  putting the popup there would freeze the page whenever a `<select>` was open.
  `ContextMenu` is the other body portal: since #1761 its
  `.rinch-context-menu__frame` (the window less a 4px margin, which scrolls a
  menu taller than the window) carries the attribute below. **The portable spelling of the
  exemption is `data-scroll-lock-exempt`** (#701,
  `rinch_core::events::SCROLL_LOCK_EXEMPT_ATTRIBUTE`): `push_scroll_lock_exempt`
  is a `NodeTree` method, reachable from the runtime and not through
  `NodeHandle`, so a scroll container built by a *component* or an app and
  sitting outside the locking overlay carries the attribute instead — on itself
  or on an ancestor, since `scroll_locked_out` reads it on the same ancestor
  walk (and only there, so only while a lock is held). A mark on a node that
  **contains a locking root** — `<body>`, a wrapper around the overlay — is
  ignored (`NodeTree::holds_scroll_lock_root`, one parent walk per root when a
  mark is met), or it would reach the page behind the overlay and switch the
  lock off (review of #1443: the page moved 700). The mark is not checked
  against paint order, so a marked scroller *behind* a modal's backdrop still
  scrolls through the wheel's geometric fallback
  (`a_marked_panel_behind_the_backdrop_still_scrolls` pins it). It goes with its node, so
  there is nothing to release. It is the fifth rinch-owned `data-` boolean
  (`data_attr_is_on`: on unless `"false"`; a falsey reactive `bool` removes it)
  and has no web reader, because the web's lock stops no inner scroller. The DOM
  menu bar stamps it on each dropdown and each submenu flyout (a flyout is the
  dropdown's sibling, not its descendant): they are window chrome, in no
  overlay's root, and paint over an open `Modal` in the wrapped layout (bar 201
  against 200) and in the borderless titlebar layout (both 200, the layer later
  in the document), so a menu past `95vh` could not be scrolled while a
  `lock_scroll` overlay was open. Pins: section 8 of
  `app/tests/overlay_scroll_lock_tests.rs`. The dropdown's scrollbar *thumb* is
  grabbable as well, though it hangs below its 28px bar (#1441: until #2678
  the scrollbar search pruned a subtree at an ancestor's own box). What
  the lock does **not** gate:
  programmatic scrolling (`set_scroll_top`), and keyboard page-scrolling, which
  desktop does not have at all. A touch scroll and the MCP `scroll` tool both arrive as
  `PlatformEvent::MouseWheel`, so they are gated. `RenderScope::body_handle()`
  is the trap the design avoids — on web it is `<div id="rinch-body">`, not the
  page.
- **An open `<select>` popup joins the dismiss stack** (#671). It is handled by
  the arbiter, which is step 2, while the stack is inside step 1 — so once
  `close_on_escape` started working, a `<select>` inside a `Modal` lost Escape
  to the modal. It now pushes its own entry when it opens (`open_select_popup`,
  released at `remove_select_popup_nodes`, the one place `open_select` becomes
  `None`), and since the popup opens *after* the modal mounted, LIFO puts it on
  top with no precedence special case anywhere. A dismiss handler is an
  `Fn() -> bool` and closing the popup needs `&mut RinchApp`, so the handler
  only sets a flag and consumes; `handle_key_down` drains it the moment
  `offer_popup_key` returns — the `PendingFocusWork` shape. On that path
  the flag cannot be left set: only a handler that returns `true` sets it, and
  `true` is exactly when the drain site runs. That holds for the Escape path,
  not for the flag as such — `dispatch_dismiss` is public and a shell calling it
  for another gesture (Android Back) would set the flag with nothing to drain
  it, so a new caller has to drain it the way `handle_event` does.
- **Web has no arbiter** — `register_focus_target` is desktop/Android/embed
  only; use a real `tabindex` and the DOM's own `focus`/`blur` there.

**A right press on a text target opens a built-in Cut / Copy / Paste / Select
all menu** (#813) — an `<input>` of a text-like type, a `<textarea>`, or the
rich-text `Editor`; not a checkbox, a plain focusable node or a render surface.
It is a runtime-built DOM overlay in the `<select>` popup's shape
(`app/text_menu_panel.rs`; the panel itself is `text_menu.rs`, shared with
rinch-web's menu over a misspelled word): body-portal nodes, a dismiss-stack entry pushed at
*open* and released on close, closed by any outside press (swallowed), a wheel,
a window blur, a focus move, or the field leaving the document (checked on
every event). A live `data-oncontextmenu` on the field or an ancestor wins and
the menu stays shut. Each item runs **the chord's code** — `handle_cut` /
`handle_copy` / `handle_paste` / `handle_select_all` for the editable fields,
`editor_cut` / `editor_copy` / `dispatch_editor_paste` / `selectAll` for the
editor — and `text_context_menu_tests` pins item and chord to identical value,
selection and clipboard. Enabled states: Cut = selection && writable &&
not `password`; Copy = selection && not `password`; Paste = writable, **never
decided by reading the clipboard** (#149 — so it stays enabled over an empty
clipboard); Select all = content. **All three clipboard rows — Cut, Copy and
Paste — are greyed when `rinch` is built without the `clipboard` feature**:
there is no clipboard for Copy or Paste to reach, and an enabled Cut would
delete text it never copied — and the Ctrl+X chord and `perform_text_edit`
do nothing on a plain control then too (`handle_input_edit_command`, #823;
the editor's Cut arms were already compiled out). The press applies the native caret rule:
outside the selection it moves the caret, inside it keeps the selection. The
field keeps the keyboard throughout. The platform-neutral half is a seam for a
shell with its own toolbar: `RinchApp::text_edit_state()`,
`perform_text_edit(TextEditAction)`, `prepare_text_context_target(..)`, and
`set_text_context_menu_presentation(Shell)`, under which the gesture emits
`AppAction::ShowTextContextMenu` instead of opening the DOM menu — what the
Android half of #813 builds on.
The menu key and Shift+F10 open it too, at the selection's start caret
(#3342, "The context-menu keys" below).

**A right press on a misspelled word adds spelling rows above the edit rows**
(#2862 stage 3; detail in `spellcheck.md`, "The context menu"). The caret rule
gains one case, Chrome's: a press on a word the spellchecker marked **selects
the word** (unless it landed inside a wider selection, which is kept and gets no
spelling rows). The menu then shows the word's suggestions (up to
`SpellcheckConfig::menu_suggestions`, default 3), a separator, "Add to
dictionary", a separator, and the edit rows. The seam carries them:
`TextEditState::spelling` (no longer `Copy`) and
`TextEditAction::Suggestion(i)` / `AddToDictionary`, which `perform_text_edit`
runs (a suggestion goes in as `EditCommand::InsertText` / `insert_text`, the
typing path). The spelling rows are built at the first menu that needs them, so
a menu over an unmarked word has exactly the panel it had; a row is found by its
node among the open rows (`text_menu_hit`), since the spelling rows shift the
edit rows' places. Pins: `app/tests/spellcheck_menu_tests.rs`.

**An open runtime popup owns the input** (#822, the rule for the text menu and
the native `<select>` popup alike, as a native popup menu holds the pointer and
the keyboard until it closes). Pointer events and `KeyDown` were already
theirs; the rest is decided in `RinchApp::runtime_popup_intercept`
(`text_menu_input.rs`, called just ahead of the text menu's pointer arm) and
beside it:
- **`App::menu` chords do not run** under either popup:
  `RinchApp::try_menu_shortcut` answers `false` while one is open, so the shell
  hands the key on and the popup swallows it, as a native menu's grab does.
- **Composition is the menu's**: `ime_state()` is off while the text menu is
  open, and a `Preedit`/`Commit` already on its way is swallowed (`Enabled`,
  `Disabled` and surrounding-text edits pass, so the field's composition state
  still clears).
- **A resize, or an OS file drag entering or dropping, closes both** popups and
  goes on — Chrome closes its menus and `<select>` popup on a bounds change, and
  a dropped file is not silently lost; the `<select>` hands the keyboard back to
  its control (`close_select_popup_returning_focus`).
- **A right press outside the text menu closes it and goes on**, so it reopens
  the menu at the new point on a field (GTK, Chrome) or opens whatever context
  menu is there; other presses outside are still swallowed.
- **A field disabled under its open menu closes it** (`text_menu_target_is_live`).
- F12, Tab and every other key stay swallowed while a popup is open.
Pins: `app/tests/runtime_popup_822_tests.rs`.

**Key auto-repeat: the press says so** (#463). Enter/Space on a focused
`FocusTarget::Node` activates **once per physical press**, and the OS delivers a
held key as a stream of `KeyDown`s indistinguishable from real ones — so
`PlatformEvent::KeyDown` carries `repeat: KeyRepeat`, three-state
(`Fresh` / `Repeat` / `Unknown`) for the same reason `PrimaryButton` is
(#189): *a backend that cannot see is a real case and must not be made to
guess.* winit fills it on desktop, `KeyEvent::repeat_count()` on Android, the
debug/MCP channel and the `game-embed` host fill it themselves;
`Unknown` is the `Default` and falls back to `RinchApp::node_activation_held`,
the press/release latch rinch has always used.

**The latch alone was the #189 shape**: armed on the way down, cleared only by
the matching `KeyUp` — and a release that never reaches us (alt-tab while held,
a WM grab, a native menu or modal taking the keyboard, an embed host or the MCP
channel that sends no releases at all) stranded it, killing that key on that
node **for the rest of the session**, silently. A `WindowFocus(false)` clear
(landed with #147, pinned by nothing until #463) bounds it, and on Android it was
the *only* clear until #479, since that backend translated no `KeyAction::Up`.
It does now: `shell/android_key.rs` (`KeyTranslator`, host-compiled and
unit-tested, since no host test compiles `android_runtime`) turns `ACTION_UP`
into a `KeyUp` whose `logical_key` is the string **its press was reported
with** — remembered per `(device, key code)`, so Shift+A with Shift released
first comes up as `"A"` and a dead-key `"é"` comes up as `"é"`, where desktop
and the web spell a release from the modifiers held at the release; a release
whose press was never seen is spelled from the key character map. A release
never reads or clears the pending dead-key accent, which waits for the next
*press*. Text the soft keyboard commits goes through `InputConnection`
(`android_ime`) and has no key events; a raw key event an IME sends
(`sendKeyEvent`, typically Backspace and Enter, which
`RinchInputConnection.java` forwards to the activity's input queue) comes
through the same translation as a hardware key, release included — so its
release is now a `KeyUp` too, unmeasured on a device. An auto-repeat is spelled
from what it types, so after a dead key (`"é"` down, `"e"` repeats, `"é"` up)
or a Shift released mid-hold a repeat is a down no release names (#1418):
track held keys by `k.code`. But a second event can be swallowed too; a fact carried **by the
press being judged** cannot. `RinchApp::press_is_fresh` is the one place that
decides, and `Fresh` is authoritative *over* the latch — that is the repair, not
a tie-break.

**What Android is told about each key** (#3062). android-activity asks the
input callback for an `InputStatus` per event, and the shell used to answer
`Handled` for everything, so the system's default for a key never ran: the
volume and media keys did nothing, and Back never left the app. Now
`android_runtime/input.rs` dispatches each key **inside** that callback and
answers from `shell/android_key_status.rs` (`KeyAnswers`, host-compiled and
unit-tested):

- A key the translator drops (no rinch `KeyCode` and no character) and an
  action rinch does not read (`ACTION_MULTIPLE`) are `Unhandled`. A dead key
  is not dropped in that sense: the translator keeps its accent, so it stays
  `Handled`.
- Back reaches the app as Escape, so a dismiss entry, an app key listener or a
  handler takes it first, the way Chrome on Android closes the top popup
  before it goes back. The press is `Unhandled` when
  `RinchApp::key_down_unused` says nothing used it, and the release follows
  its press: the system goes back on the release, and only for a press it saw
  unhandled.
- A function or media key (#3985) is answered as Back is: `Unhandled` when
  unused, so the media session still gets its keys. `android_key_codes` holds
  the tables: `key_code`, `code_name`, and `media_key` for the keys that reach
  the app as `KeyCode::Other` under their W3C name. The volume keys and the
  headset's button are in none, as Chrome on Android keeps them from a page.
- Every other delivered key stays `Handled`, used or not. That includes a
  hardware Escape, because Android's generic key map turns an unhandled
  Escape into a Back.

`RinchApp::key_down_unused` is set only where key handling ends with nothing
done: the unclaimed-key fallback when its default action did nothing, a focused
editor that had no binding or text for the key (or a Tab that neither the
editor nor `handle_tab` used), a `<select>` claim with no popup open, and an
unmounted editor. In the fallback each default action answers whether it acted
(PR #3072's review): `handle_tab` (moved the focus, or a `trap_focus` overlay
kept it; nothing focusable and no trap is unused), `handle_text_key` (extended
the read-only selection, or a live field holds the keyboard and the keymap
gives the key an action), `handle_enter` (fired change or submit, or inserted a
line break in an editable `<textarea>`), a focused node's Enter/Space
(`activate_focused_node` found a live click handler, or a `<select>`; #3075), a
keyboard scroll, and text typed into a field. The clipboard, select-all and undo
chords (#3075) are a focused field's whatever they find; with none, copy and
select-all are used when they acted on a read-only selection and the rest are
unused. Chrome 159, measured with nothing focused or selected: Ctrl+C, X and V
fire their event and change nothing, Ctrl+Y does nothing; Ctrl+A selects the
page, as rinch does (#3985), and Ctrl+Z undoes the last edit made in any field,
which rinch does not. A `Repeat` of a press rinch used is used until the key's release
(`note_key_use` in `app/key_code.rs`), so a host never gives its game the rest
of an Enter that closed a dialog. A key a raw surface keeps for itself is used.
A focused `RenderSurface` uses a key only by claiming it with
`set_key_handler`; an unclaimed one goes through the fallback like any other,
so Back can leave a game. It is reset by every `KeyDown`, and a `KeyUp` leaves
it alone. Tests are in `app/tests/key_down_unused_3062_tests.rs` and
`app/tests/key_down_unused_review_3072_tests.rs`. Not checked on a device.

Not carried to `KeyEventData`, so a registered node's `on_key` still cannot tell
a repeat from a press: the honest field is the same three-state one, and
`rinch-core` depends on neither `rinch-platform` nor the browser, so it needs a
home for the type first (**#797**).

Guide: `docs/src/guide/focus.md`.

**The physical key's name travels beside `KeyCode`** (#3876). `KeyCode` is the
keys rinch acts on, and hosts match it exhaustively, so it stays as it is; a
`KeyDown`/`KeyUp` is wrapped in `PlatformEvent::KeyWithCode` by
`with_code("Comma")`. `RinchApp::handle_event` (`app/key_code.rs`) unwraps it
before anything else, so nothing under it sees the wrapper; `code_of(key)` is
the `code` everything reports, `KeyCode::code_name` for a bare event. Code that
looks at events *before* `handle_event` matches on `event.without_code()`
(`modal::drops`, Android's toolbar). Who names what:

- the desktop shell: winit's `KeyCode` (`RinchRuntime::code_name`), shared by
  the raw input path;
- Android: `shell/android_key_codes.rs`, by `AKEYCODE_*` number, for the keys
  the translator hands on (Back stays `"Escape"`);
- the debug channel and the test harness: `key_name_code`, a US keyboard's
  (`","` and `"<"` are both `"Comma"`), which the menu chords do not read;
- an embed host: its own `with_code`.

`""` means no known key, as in a browser: injected text, the soft keyboard. The
app-wide listeners pair a press with its release by `code`, so keys with `""`
count as one key there. A key with a `code` and no name is offered to the hooks
as `"Unidentified"`; one with neither is not offered.

**Text that no key typed is text, not a key** (#2848). On Windows, `SendInput`
with `KEYEVENTF_UNICODE` (used by dictation tools, on-screen keyboards and
remote-input apps) arrives as a `WM_KEYDOWN` with `VK_PACKET`, and the character
comes in the `WM_CHAR` that follows. winit-win32 reports such a press with these
values:

- `logical_key` is `Key::Unidentified(NativeKey::Windows(VK_PACKET))`.
- `text` holds the character. It is empty under a held Ctrl, because winit
  re-derives Ctrl text from the layout. `text_with_all_modifiers` still holds
  the character then.
- `physical_key` comes from the scan-code field of lParam. On Windows 11
  (build 26200, beardictate's injector) that field is 0, so every packet
  press and release is `Unidentified(Windows(0))`. A nonzero field would name
  the real key that has that scan code.

The desktop shell's `KeyboardInput` arm is `RinchRuntime::route_key_event`
(`shell/rinch_runtime/winit_input.rs`). It recognises a packet by its logical
key, and a key winit could not place by its physical key
(`is_text_only_key`). It sends such a press as the event Android's soft
keyboard sends for committed text: `KeyDown { key: Other, logical_key: None,
text, modifiers: none, repeat: Fresh }`, with control characters dropped. The
text therefore takes the typed-text path into an `<input>` or the editor,
input rules included. No menu chord, built-in key, activation or editor
binding matches it, and a held push-to-talk Ctrl does not suppress the text.
The release is dropped. Before this change, every packet press was dropped,
because the physical key was `Unidentified`. A packet with a nonzero scan code
would have been handled as the key that code names: a menu chord, a button's
Space, or `Mod-b`.

A character outside the BMP (an emoji) comes as two `VK_PACKET` taps, one
per UTF-16 surrogate. Unpatched winit-win32 finalized each press with half a
pair, which is not a valid UTF-16 string, so both had no text (measured) and
the character was lost. The pinned fork (#2850, joeleaver/winit-fork#14)
holds a high surrogate that ends a press's `WM_CHAR` text and puts it in
front of the low surrogate that starts the next press's: the first press has
no text, and the second has the whole character in `text` and
`text_with_all_modifiers`. Any other press, or focus leaving, drops the held
unit; a lone surrogate gives no text. Pins: the fork's `keyboard::tests`, the
`winit_input/text_only_key_translation.rs` tests and
`shell/rinch_runtime/text_only_key_2848_tests.rs`.

**Read-only text selection** (desktop; #2229, #2240). `user-select` comes
through the cascade like any property since #2231: Stylo 0.22's servo build
parses it and its `-webkit-`/`-moz-` aliases (`from_stylo::visual::user_select_from_stylo`),
so UA, component, app and inline declarations all count, with specificity and
`!important`. It is not inherited (`ComputedStyle::user_select` is `Auto` on a
child that declares nothing, where Chrome's `getComputedStyle` reports the
inherited value); `auto` is resolved from the nearest ancestor that is not
`auto` where selection asks (`resolved_user_select`), which gives the same
selection. rinch's UA sheet makes `code, kbd, samp, pre` `text`, and `[draggable="true" i]` `none` as Chrome does (#2247). Before #2231
only the inline `style` attribute was read and the code default was patched on
by tag after the cascade. A press in
`user-select` text starts `RinchApp::text_selection` (`app/text_selection.rs`):
an anchor and a focus, each an IFC root and a byte offset (the gestures; which
roots are selectable and their text are `app/text_selection_roots.rs`, the word,
paragraph and `user-select: all` extents `app/text_selection_units.rs`).
`TextSelection::runs` (`app/text_selection_runs.rs`) gives every selectable root between them with its part, the ends ordered
where they stand (`text_selection_order::before`, as the copy orders them; `app/text_selection_order.rs`):
a root holding an end is covered from (or to) where the root holding that
end stands in it (`box_offset`), and a root in an end root's lines (an
`inline-block` in the paragraph) only when the part reaches past where it
stands, by the end's side at its offset (#2245). Only those roots, and the
roots holding an end, are looked at; the rest between the two ends in root
order are whole, so a drag's move stays linear in the roots it covers. The
roots come from `RootsCache` (`app/text_selection_text.rs`, one build per
hit-cache generation), which marks the roots with text (`has_content`: something
drawn, not only the white space its lines drop; a `<br>` and a no-break space
count, and so does the white space between two atomic inlines). A mail is full of roots holding only the white space between its tables
and columns: runs pass them, the highlight skips them, and `nearest` (the
fallback for a drag over no text) is not drawn to them.
- The copy (`app/text_selection_copy.rs`) is Blink's text iterator, measured as
  Chrome 156's `getSelection().toString()`. It walks the document from the
  selection's first root to its last, and writes text where its node stands:
  each text node (or `<br>`) of a root writes the root's part up to that
  node's end in the root's text, without the white space its lines drop, and
  leaving the root writes the rest. So an `inline-block`, float, inline table
  or positioned box inside a root comes out between the text before it and
  the text after it (#2242). The walk keeps a stack of the roots it is in,
  each with how far its text is written; an anonymous box's root opens at the
  first member of its run and closes after the last.
- The copy takes the selection's two ends, not `TextSelection::runs`, and
  orders them itself (`before`): a root inside another stands where its box
  stands in that root's text. `runs` orders roots with a paragraph before
  the inline-blocks in it, which put a selection from inside an
  inline-block to later text in its paragraph back to front (review of
  #2249). Every root the walk meets between the ends is taken whole,
  and what cannot be selected is left out text by text (`kept_ranges`: the
  nearest `user-select` that is not `auto`, read past the root), so
  `user-select: text` inside a `user-select: none` inline-block is copied.
- What stands in a root's lines is copied when the root's part reaches past
  where it stands: a box before the part's start or after its end is passed.
  What holds the last root is never passed, and leaving it ends the walk.
  A walk that starts inside an `inline-block` writes the rest of each root
  it is inside, up to the selection's end. The highlight (`runs`) covers
  the same roots since #2245. `selectable_roots` descends into an
  anonymous box's run members, so an `inline-block` in a run is a root.
- An offset where a box stands cannot say which side of the box an end is
  on, so each end carries its side (`TextSelection::anchor_side` and
  `focus_side`, an `EndSide`), set where the end is made, as Chrome 156
  decides it: a point past the middle of an in-flow atomic inline hit-tests
  to after it (`side_at`), so a drag past a line's last inline-block takes
  it and one from the padding before a leading inline-block takes that. A
  float or positioned box is on no line, so a press or drag never takes
  one at its end; Select All's ends and a double click's word through one
  do. The anchor keeps its side when a Shift+click or a drag moves the
  focus. A start takes the boxes at its
  offset when it is before them, an end when it is after them. Select All
  ends at the end of the outermost root holding the last selectable one
  (`outermost_root`), not inside an inline-block in the last paragraph.
  `side_at` takes a box's after edge from `inline_box_caret`: its right
  edge left to right, its left on a right-to-left line (#2259).
- **Select All with nothing selected takes the page** (#3985,
  `text_selection_all.rs`; Chrome 159 measured): every selectable root with
  text under the document, or under the `trap_focus` overlay in force, and
  nothing while a popup menu is open (`events::open_popup_roots`; one not
  rendered, or behind that overlay, does not count). Not Ctrl+Shift+A. With a
  selection it keeps to the element that selection is in, where Chrome takes
  the page. `TextSelection::page` marks a page-wide one: a second Ctrl+A takes
  the page again, and **every layout selects the page there is now again**
  (`renew_page_selection`), as Chrome 159 does: text added at either end, a
  virtual list's rows, a route swapped by `set_inner_html`, a frame with
  nothing in between, a dialog opening and closing. Measured by the highlight's
  pixels and the copy; `getSelection()`'s offsets do not show it. A drag's
  selection, or a page-wide one whose end Shift moved, is not renewed: with its
  text replaced nothing is selected, in Chrome too.
- **One selection, and whose it is:** "The selection and the keyboard" below
  (`app/selection_owner.rs`).
- A double click (`word_unit`) selects the word around the press in its
  root's text (an atomic inline adds no character there, so `foo<ib>word`
  is one word already) and runs on into a box touching the word's start or
  end (`line_boxes`: the last box at the start's offset, the first at the
  end's) when it is an `inline-block`, `inline-flex` or float whose drawn
  text touches the word with a word character: to the break inside the box
  (an end in the box's root), or through the whole box (an end in the
  paragraph that takes the boxes and floats there). A picture or an inline
  table ends the word (Chrome 158).
- A triple click (`paragraph_unit`) selects a paragraph of the outermost
  root holding the pressed one (`outermost_root`, not above the selection
  host), so a triple click inside an `inline-block` selects the paragraph
  the box stands in. A paragraph starts after a `<br>` or at a float before
  the press (a float is block-level: a paragraph edge in Chrome), else at
  the root's start, taking the in-flow boxes there. It ends after the next
  `<br>`, at the next float (`te<float>xt` copies `te`), or else at offset
  0 of the next root with text that is not in its lines, as Chrome's
  selection ends at the next paragraph's start: its copy then ends with the
  paragraph's line breaks (`text\n\n` for a `<p>`, `text\n` for a `<div>`).
  The last paragraph of all ends at its own end, taking its edge boxes.
- Each multi-click records its unit (`TextSelection::unit`, a
  `SelectionUnit`). A Shift+click after it extends by that unit: before the
  unit's start, from the unit's end to the start of the clicked word or
  paragraph; else from the unit's start to the clicked unit's end. A later
  Shift+click extends from the same first unit (Chrome 158 on Linux; a
  drag's selection keeps its anchor). A drag after a multi-click still
  extends by characters, where Chrome extends by the unit.
- A press on an `<img>` (without Shift) starts no selection and clears the
  one there is: Chrome starts an image drag from it (#2259).
- The keys extend a selection (`app/text_selection_keys.rs`, #2953), from
  `handle_text_key`: a Shift chord of the text keymap, with no field holding
  the keyboard (`live_focused_input_handler` is `None`; the editor's keys
  never reach it), and only a selection that selects something (a click
  leaves no caret in read-only text: Chrome extends nothing from one). The
  focus moves, the anchor stays, the multi-click unit is dropped.
  Shift+Left/Right step a grapheme, logically by the focus root's
  direction (Left is forward in an RTL root, as Blink's
  `ModifyExtendingLeft` reads the enclosing block); a root's edge to the
  next root (`next_root`/`prev_root`, outermost for a previous paragraph)
  is one step, and an in-flow `inline-block`'s text is stepped through
  (entering and leaving it costs nothing: its edges are the same place as
  the offset it stands at, the focus's side saying which side of it the
  focus is on). The word chord (`text_key_action`'s: Ctrl, Option on
  macOS) goes to `rinch_words::text_word_boundary` in the root's text, a
  root's edge stepping on first; Alt on Windows/Linux extends nothing
  (Chrome 158). Shift+Up/Down go to the line above or below at a window x
  kept across a run (`TextSelection::goal_x`), past margins into the next
  or previous root's nearest line, and from the first or last line of all
  to the text's start or end. Shift+Home/End go to the visual line's
  edges (`visual_line_edge`; a wrapped line's end before its hung space);
  the document keys to the first or last selectable text. Not modelled: a
  word motion through an `inline-block`'s text (it stays in the root's own
  text), and Windows' word-right to the next word's start (rinch's text
  fields do the same).
- Atomic inlines count as drawn for the white space a root's lines drop
  (`InlineLayout::atomic_inline_offsets`): the space between two
  `inline-block` columns, or two pictures, is copied, as Chrome copies it.
- Text placed directly in a flex container is an anonymous item laid out
  as a text leaf (`cached_text_parley`), in no IFC root (a grid
  container's text gets an anonymous box with an IFC). Since #1692 a leaf
  is a root of its own: `selectable_roots` lists it, its text is
  `rinch_dom::text_query::text_leaf_text` (the text node's text with its
  white space processed as the leaf was shaped from it: offsets index
  that), and `text_selection_roots::root_text`/`root_len` answer for either kind.
  A press or hover over the container beside its text is in the leaf
  nearest the point (`leaf_at`, through `RinchApp::selectable_at`); the
  offset is the grapheme under the point in the leaf's own layout. The
  leaf carries its `data-text-sel*` attributes on the text node, and
  `paint_text_leaf` washes it under its glyphs. The copy writes it where
  the walk meets it, as its `white-space` draws it (#2241, `leaf_span`),
  its part when an end is in it, and stops there when it holds the last
  end. A leaf's wash adds nothing to its ink outsets, so a `line-height`
  smaller than its font can leave a sliver of stale wash on a partial frame.
- The highlight of a scrolled root is moved by its `scroll_offset`, as its
  text is (#1707), in paint and in `read_only_selection_outsets`.
- The highlight covers a root's selected text and no inline box between
  it (#3839): an element's padding, border and margin, and every atomic
  inline but an `<img>`, are gaps in it, as Chrome 159 paints them
  (`text_query::selection::Boxes::Text`; the image's column is the line box
  tall, `InlineLayout::image_boxes`). An inline-block's own text is its own
  root's highlight. The editor's selection names the boxes it selected
  (#1120) and leaves edges out too (`Boxes::Selected`). Pins:
  `text_and_fonts/selection_gaps_3839_tests.rs`.
- Generated content (`::before`/`::after`, list markers) is neither copied
  nor highlighted (`left_out` reads `is_pseudo_element`; #2040 pins it,
  `text_selection_leaf_tests.rs`).
- An inline table writes a space before it (unless at a line's start, or
  it cannot be selected) and one after it, besides its rows' line breaks.
- Entering or leaving a block (a block container, table or row, but not a cell,
  inline-level box, float, absolutely positioned box or picture) writes a line
  break, unless the last thing written was one. Leaving a `<p>` with height
  writes one more.
- Each cell but its row's first gets a tab, whatever it holds.
- An `<img>` or `<iframe>` is written as nothing, but counts as written, so its
  block ends with a line break. An `<svg>`, `<canvas>`, `<video>` or hidden
  picture is not written, nor one that cannot be selected (#2256).
- Pins: `app/tests/text_selection_chrome_tests.rs`, `app/tests/text_selection_copy_tests.rs`
  and `app/tests/text_selection_copy_boxes_tests.rs` (each case with Chrome's
  string; the last selects as `setBaseAndExtent(#a, 0, #b, end)` does);
  gestures in `app/tests/text_selection_copy_gesture_tests.rs` and
  `app/tests/text_selection_2256_tests.rs` (Playwright's mouse in Chrome 158; an
  inline span's point is a caret in its text, its painted box being empty).
- Each text's own element gives its `white-space` (a `pre` span in a root
  that collapses keeps its spaces), and a cell that cannot be selected has no
  tab.
- The walk runs only on copy; a drag's move reads `runs` and the roots
  cache, never the walk.

**Mouse selection in a text field** (desktop; #3255). A primary press in an
`<input>` of a text-like type or a `<textarea>` selects as Chrome's does
(`app/field_select.rs`); until #3255 every press only placed the caret.

- The press runs in the click path's input arm (`press_field_selection`,
  from `click_handling.rs`): one press places the caret, two select the word
  (`rinch_words::text_word_range`: the rich editor's double-click segment, a
  run of spaces or one punctuation char included, within the pressed line),
  three select the line of an `<input>` (all of it) or the paragraph of a
  `<textarea>` through its `'\n'`. A password field selects all for a word.
- The press arms a `FieldSelectGesture` (`RinchApp::field_select`): its unit,
  the range it selected (its anchor) and the selection it last made. It holds
  the pointer (`pointer_captured`) until the release; `MouseMove` extends the
  selection to the pointer's unit, the union of the two ranges, backward when
  the pointer is before the anchor.
- **Autoscroll.** A move outside the field lands on the text beyond its edge,
  and the caret sync (`reveal_caret`) scrolls the field to show the head. With
  the pointer held still outside the field's box, each `AboutToWait` extends
  again (`tick_field_select_auto_scroll`), so the field scrolls on toward the
  pointer, as Chrome's autoscroll timer updates a drag-selection each frame.
  The clock stops when the head stops moving (the text's end).
- **Shift+press** in the field already focused keeps the selection's anchor
  and moves its head. While the field still has the selection a gesture made,
  it continues that gesture by its unit (after a double-click, by words). A
  Shift+press that focuses the field is a plain press: a blurred field keeps
  no selection.
- The gesture is released on the button's release and by the missed-release
  heal (`release_press_gestures`), and dropped with the field's focus. A right
  press keeps the text context menu's caret rule above.
- Pins: `app/tests/field_select_3255_tests.rs`, each gesture through the desktop
  event path.

## The selection and the keyboard

(#3985, `app/selection_owner.rs`.) The user sees one selection, and Ctrl+C
copies it. It is a text field's or an editor's own, or read-only text of the
page (`TextSelection`), which belongs to what it **starts in**.

**The rule: a text holder (a field, an editor, a widget with
`FocusEntry::on_ime`) has the keyboard while page text is selected only when
that selection starts inside it.** Both moves follow from it:

- `yield_page_selection_to`, asked by the arbiter for every route the focus
  moves by: a holder that gets the keyboard ends a selection that is not in it.
  One in it stays, so a focus that went to a menu and came back keeps it.
- `settle_selection_owner`, after a press or drag selected something: a holder
  the selection is not in loses the keyboard; one it is in keeps it. Text that
  went away under a drag (a terminal drawing its lines again) says nothing.

Nothing else (a button, a link, a `<select>`, a surface, a plain `tabindex`)
has a selection to compete, so neither moves the other.

An editor has a selection of its own beside the text its node views draw. There
the later wins: selecting text in a view collapses the editor's range to its
caret without scrolling (`EditorHandle::collapse_selection`), and the text's
selection goes when the editor is pressed or its selection is a range again
(`yield_node_view_selection`). A node selection of the very node whose view
draws the text stands beside it. `editor_copy` copies the view's text first.

What Chrome 159 does (headless, trusted input, copy read from the clipboard).
"Own text" is the text the focused thing holds. For the widget, an element with
an `EditContext`; an element with only `tabindex` differs where noted. "Page
text" is selectable text outside it. Each cell is the focus after, then what is
selected and copied. rinch does the same but for the numbered notes.

| Focus | Press page text | Drag or double click page text | Drag or double click own text | Ctrl+A | Drag in a prevented `mousedown` (`data-nofocus`) | Right press on own text |
|---|---|---|---|---|---|---|
| nothing | none; nothing | none; that text | | none; the page | none; nothing (1) | |
| a button | none; nothing | none; that text | | button; the page | button; nothing (1) | |
| a field | none; nothing | none; that text | field; its text | field; its text | field; as it was | field; as it was (2) |
| an `on_ime` widget | none; nothing | none; that text | widget; its text | widget; its text (3) | widget; as it was | widget; the word (2) |
| the editor | none; nothing | none; that text | editor; its text | editor; its text | editor; as it was | editor; as it was (2) |
| the editor, a selection in a node view | none; nothing | none; that text | editor; the view's text (4) | editor; the page (5) | editor; as it was | editor; as it was (2) |
| a `RenderSurface` (`<canvas tabindex>`) | none; nothing | none; that text | | surface; the page | surface; nothing (1) | |

| With page text selected | Tab to it | `focus()` | Press it |
|---|---|---|---|
| a button | button; stays (6) | button; stays | button; stays |
| a field | field; all its text | field; its caret | field; its caret |
| an `on_ime` widget | widget; its caret | widget; its caret | widget; its caret |
| the editor | editor; its caret | editor; its caret | editor; its caret |
| a `RenderSurface` | surface; stays (6) | surface; stays | surface; stays |

| A popup with a field opens | It closes again |
|---|---|
| its field; its caret, the selection before it is gone | what had the focus; a field's own selection is back, the page's is not (7) |

A menu with no field moves the focus to an item, which is a button: the
selection stays while it is open and when the focus comes back. (Chrome puts a
caret in the editor when it comes back to one with a selection in a view; rinch
keeps the selection.) A context menu
moves nothing by itself.

1. rinch selects there while no text holder has the keyboard.
2. The right press itself: Chrome on Linux selects the word under it in some of
   these. rinch leaves a selection it is in.
3. The page for a plain `tabindex` element, in rinch too. A widget whose text is
   not selectable selects nothing, as one typing into a hidden `<textarea>` does.
4. Typing goes on at the editor's caret in rinch. Chrome keeps the editor as
   the active element, but its caret is in the view, and typing does nothing.
5. rinch: the editor's own text, as its keymap has it.
6. By Tab from the start of the page Chrome passes the fields before it, which
   end the page's selection.
7. An editor's own selection is back in rinch; Chrome leaves a caret.

Three more differences: a press on `user-select: none` content other than a
`<button>` ends the page's selection in rinch (Chrome keeps it); a press on
something clickable leaves an editor focused, for its toolbar, until text is
selected from there (Chrome blurs at the press); and a drag out of an `on_ime`
widget goes on into the page's text (Chrome stops at the widget's edge, but not
at a plain `tabindex` element's). The web backend needs none of this: the
browser has the one selection.

## An editor's Tab stop on the web (#3474)

The browser walks the Tab order on the web, so an editor's container is a stop
only if it carries a real `tabindex`: it is not `contenteditable`, and the
capture textarea that holds the editor's keyboard is `tabindex="-1"` at the end
of `<body>`. Desktop computes the stop in its Tab walk (#3470,
`app/editor_tab_stop.rs`); the web writes it
(`rinch-web/src/editor_input/tab_stop.rs`):

- `WebDocument`'s `set_attribute` / `remove_attribute` re-decide the
  container's `tabindex` whenever `data-pm-editor` or `data-pm-readonly`
  changes (the view keeps `data-pm-readonly` in step with
  `EditorHandle::set_read_only` from the first frame): `0` while the editor is
  editable and the app wrote none, nothing while it is read-only.
- The written value is **implied**, marked by an expando property on the
  element (`__rinchImpliedTabindex`). An app's own `tabindex` write clears the
  mark and wins (`-1` out of the order, a positive one ordering it); removing
  it brings the implied one back. `get_attribute("tabindex")` (and so
  `attribute_list`) answers `None` for an implied one, as desktop, which never
  writes it.
- A `focusin` on a registered editor's container (the browser's Tab, rinch's
  trapped Tab, `focus_into`, a script's `focus()`) hands the keyboard to the
  editor (`give_editor_keyboard`, the capture textarea), as desktop's
  `focus_element` does (#3455). This holds for an app's explicit `tabindex`
  too, which used to leave the focus on the container and the keys going
  nowhere.
- So `activeElement` is never the container: the focus-then-verify loops of
  `move_tab`, `focus_into` and the press focus's `focus_press_target` also
  accept the container of the editor that holds the keyboard
  (`keyboard_is_with`, `focus_landed_on`).
- A press on a node view's own content (not the editor's: `editor_owning`
  answers `None`) whose nearest focusable is now the container moves no focus
  when that editor already holds the keyboard (`press_focus_for`), as before
  the container was focusable: focusing it would blur the capture textarea and
  focus it again, and climbing past it to a `tabindex` ancestor (a `Sortable`
  item) took the keyboard away, which happened before #3474 as well.

Pins: `rinch-web/tests/it/editor/editor_tab_stop_3474.rs` (Chrome and
Firefox: the browser's `tabIndex`, explicit values, a focus of the container,
the trapped Tab, a press on a node view's handler) and `tests/editor_node_view_real_tab.rs`'s
`a_real_tab_stops_at_an_editable_editor_with_no_tabindex` (trusted Tab and
Shift+Tab, Chrome only, through `run_real_keys.sh`).

## The key handler order

Issue #3062. The rule is Chrome's: **rinch keeps only what Chrome itself does
with a key, and the app can always take a key first.** Everything rinch does
with a key (a field's editing, Tab, activation, `onsubmit`, the editor's
keymap, the DevTools keys) is a *default action*. It runs only after every app
hook has had the key and left it. The app loses a key only where Chrome beats
the page too: its own shortcuts (here, the app's menu accelerators), Escape
ending a drag, and an open native popup.

**Desktop** (`RinchApp::handle_key_down`, `app/key_events.rs`). A press is
offered in this order, and the first party that consumes it ends the walk:

| Step | Who | Where |
|---|---|---|
| 0 | The raw input handler of the surface with the keyboard (#3893). With `RawKeys::Exclusive` the key ends here, its repeats and release too; with `Shared` it goes on, and the surface's ordinary handler is not given it again. An Escape that ends the lock is not offered. | `RinchApp::route_raw` (`app/raw_host.rs`): the shell's `raw_events.rs` before anything else, else `handle_event`'s start |
| 0a | An Escape while the pointer is locked ends the lock and goes nowhere else, nor do its repeats until its release (#2092). The shell skips the menu chords for it. | `handle_event`'s first step |
| 0b | The menu accelerators. Skipped while an open `<select>` list or the text context menu holds the keyboard. | the shell (`try_menu_shortcut` in `winit_input.rs`), ahead of the `KeyDown` event |
| 1 | Escape ending an element drag (a pending one too), then an open text context menu (#813), then an open `<select>` list. Each of the popups takes every key while open. | `cancel_active_dnd`, `handle_text_menu_key`, `handle_select_key` |
| 2 | The keyboard interceptor (`set_keyboard_interceptor`). | `events::dispatch_key_interceptor` |
| 3 | The target phase: the focused editor's `EditorHandle::on_key`, a node view's `on_key`, or the focused element's `onkeydown` and then its ancestors'. | `offer_key`, `offer_node_view_key`, `offer_element_key` |
| 4 | The open popups' key entries (`push_key_handler`; an open `DropdownMenu` or `ContextMenu`, `push_popup_key_handler`, #3090), then for Escape the dismiss stack. A key a menu keeps for its default (`PopupKeyAnswer::KeepForDefault`: Enter on its focused item) skips the app-wide listeners of step 5 only. **A registered widget or render surface that has the keyboard inside the menu's panel is asked here, before the menu, instead of in step 5** (`key_holder_is_inside`; not for Escape). Who has the keyboard is `NodeHandle::keyboard_holder`: the active element, a focused surface's element, or on the web a node of another root. A text field of the web page around rinch is none of these, so the menu asks `NodeHandle::foreign_text_field_focused` too and leaves it its keys (#3985). | `events::offer_popup_key` |
| 5 | By the focus arbiter. Editor: the app-wide listeners (`on_app_key`), then its Tab handling and keymap (only while the editor still holds the keyboard). Surface: its `set_key_handler` claim, then the app-wide listeners. Input / Node / nothing: a registered widget's `FocusEntry::on_key` (#147), then the app-wide listeners. | `offer_app_key` |
| 6 | Rinch's defaults: the field's editing, Tab, activation, `onsubmit`, the DevTools keys, the context-menu keys (#3342; for the editor, in its step-5 arm, after the app-wide listeners and before its keymap, which binds neither key). | `handle_unclaimed_key_fallback`, `keyboard_context_menu` |

A release goes to the interceptor, then the element's `onkeyup` (whose
consumption stops only its ancestors), then the app-wide listeners — only when
they were offered its press (`dispatch_app_key`'s `PRESSED` record), so a key
an earlier step took, or an input method composed with, is not theirs on the
way up. The element's `onkeyup` is not paired: it hears every release, as a
browser's `keyup` does.

**A key the menu took is not released to the widget or surface that has the
keyboard, unless that one was given a press of it since.** The menu notes a
fresh press it took before the holder heard it; the note goes with the release,
the next fresh press of the key, and any press, auto-repeat included, given to a
holder (`rinch_core::take_popup_key`: `focus_registry::offer_key`,
`offer_key_to_holder`, and rinch-web's `offer_key_to_surface`). So a key held
past the menu's closing repeats into the surface behind it and is released
there, and a key that went down in the holder before the menu opened still
releases to it, whoever took its repeats. Without a note a release goes to
whoever has the keyboard when it comes, as ever: a holder the focus moved to
while the key was down hears it.

Steps 0a, 0b and 1 beat the interceptor deliberately (#3062). An accelerator on
Escape runs before Escape ends a drag because the shell asks the accelerators
before it makes the `KeyDown` event at all, as a browser's own shortcuts run
before the page. The app owns its accelerators, so it can leave Escape unbound.
The popups beat the interceptor as a browser's native popup takes the keyboard
before the page sees a key. Before #3062 an interceptor that took every key
left an open list unable to close. Pins: `app/tests/key_order_3062_tests.rs`, and the
menu-chord suppression in `shell/rinch_runtime/focus.rs`'s tests.

**Web** (`rinch-web/src/event_delegation/keys.rs`). Three listeners carry the
same order. Each backs off a press whose `defaultPrevented` is already set: the
page has taken it, and Chrome runs no default for it.

| Listener | Order |
|---|---|
| `window`, capture (`ensure_window_key_capture`) | The editor's open menu over a misspelled word (`editor_input/spell_menu.rs`, #3067: every key is its, taken and stopped), a surface's raw input handler (`rinch::raw_input::web::route_key`, #3893; an exclusive key is `preventDefault`ed and stopped, its release too), the menu bar's chords (`menu_bar::dispatch_menu_chord`), then Escape ending an element drag (`preventDefault` only, so every later rinch listener backs off), then the interceptor. |
| `document`, capture (`editor_input`, only for a key on the capture textarea) | A node view's `on_key`, the editor's `on_key`, then the key entries, the dismiss stack and the app-wide listeners (`offer_popup_and_app_keys`, which marks the event so they are not asked twice), then the keymap. |
| `document`, bubble (`install_key_delegation`) | The element's `onkeydown` and its ancestors', the key entries (a focused surface inside an open menu's panel just before the menu's) and the dismiss stack, a focused surface not asked yet, the app-wide listeners, then the Tab trap, activation and `onsubmit`. |

An open menu's entry is also offered a key whose target is in another root of the
page (`shares_keyboard` in `dismiss.rs`), and runs as its own root's code. The
other entries and the dismiss stack, so Escape, stay the target's root's.

The web's one step 1 popup is that menu: the browser's own `<select>` list and
context menu take their keys before the page. A page's `window` capture listener added
before the first root mounted runs ahead of rinch's and can `preventDefault` a
key away from all of it, menu chords included. One added later runs after the
interceptor, since listeners on one node run in the order they were added.

Releases are not subject to the `defaultPrevented` check: a release has no
default for rinch to yield, and a held-key tracker must see every one. The
interceptor hears a release from `window`. The bubble delegate gives it to the
element's `onkeyup` and the app-wide listeners, then to a focused surface. Only
the release of a press the surface claimed is `preventDefault`ed and stopped
(W1). Before #3062 every keyup was stopped while a surface held the keyboard,
so the page's own keyup listeners heard nothing.

A read-only editor refuses a typed letter and `preventDefault`s it so that
Space does not scroll the page, but it no longer stops it (E19): the `keydown`
goes on to the page's listeners, as a `readonly` field's does.

Pins: `rinch-web/tests/it/focus/key_order_3062.rs`, `element_key_1678.rs`,
`app_key_1784.rs`.

**Breaking changes in #3062**, for the release notes:
- The interceptor runs before the focused element's `onkeydown` / `onkeyup`
  and before the editor's `on_key`. On the web it is a `window` capture
  listener, so it hears keys that a page element's own listener stopped.
- `on_app_key` listeners hear the rich-text editor's keys, after `on_key` and
  before the keymap, and can take a key from the keymap.
- An open `<select>` list or text context menu takes its keys before the
  interceptor (desktop).
- On the web, a key the page `preventDefault`ed is ignored by every rinch
  listener, menu chords included.
- On the web, keyups are no longer stopped while a surface is focused, unless
  the surface claimed the press.
- On the web, a read-only editor's printable keys propagate to the page.
- `on_app_key` listeners hear a release only when they heard its press: a key
  the interceptor, an element's `onkeydown`, the editor's `on_key`, a key entry
  or a focused surface took, or an input method composed with, no longer
  reaches them on release (both backends). The element's own `onkeyup` still
  hears every release while its element holds the keyboard, whoever took the
  press; pair presses and releases there by tracking your own `onkeydown`.
- On desktop, `on_app_key` is not offered a key while the rich-text editor
  shows an IME composition (it already was not for a composing field).

### Who has the keyboard, for a raw surface (#3893)

The router (`raw_input/route.rs`) keeps its own answer, and the arbiter's follows
or corrects it. A press on a surface with `focus_on_press` (the default) gives it
the keyboard before the press is delivered: `KeyboardGained`, then `Button`. The
interface's dispatch of the same press then sets `FocusTarget::Surface`, and
`settle_raw` publishes that back, finding nothing to change. With `focus_on_press`
off, the router waits for that publish. A press anywhere else, a window blur, the
surface's unmount, an open text menu and a menu window that has the keys
(`Facts::keys_elsewhere`) take it away at once, held keys released first.

- **Repeats** come with `repeat: true`, only for a key whose press the surface
  had. A key held since before it had the keyboard sends it nothing.
- **An exclusive key's release** stays the surface's after the keyboard is gone:
  the interface never saw it go down. The handler heard the made-up release at
  `KeyboardLost`, so not this one. A window blur forgets the key altogether: its
  release may go to another window, and the record must not outlive it. Should it
  come after all, the interface hears a release without its press.
- **A key with no `code`** is told apart by its `key`.
- **IME** is off while a surface has the keyboard, as ever. On the web a
  `keydown` that `isComposing`, or whose `key` is `"Process"`, is not offered.
- **Web:** the keyboard is `focused_surface_id()`, as long as the page's
  `activeElement` is the body or that canvas. The element that had the focus when
  the canvas was pressed does not count until a focus moves (`BEFORE_PRESS`): the
  browser takes the focus off it at `mousedown`, after `pointerdown`. On a Mac a
  browser sends no `keyup` for a key let go while Command is down, so Command's
  own release brings the others up.

Pins: `raw_input/tests/keyboard.rs`, `shell/rinch_runtime/raw_events_tests.rs`,
`rinch-web/tests/it/pointer/raw_input_3893.rs`.

## The context-menu keys (#3342)

`app/keyboard_context_menu.rs`. The menu key (`KeyCode::ContextMenu`, key and
code `"ContextMenu"`) with no modifier, and F10 with Shift alone, send
`contextmenu` to the focused element, as Chrome does. Measured in Chrome 159 on
Linux, and pinned by `keyboard_context_menu_3342_tests`:

- **Only those two chords.** Shift, Ctrl or Alt with the menu key, and Ctrl or
  Alt added to Shift+F10, send nothing.
- **It is the press's default action.** Every party in the key order before
  rinch's defaults is offered the press first, and one that consumes it
  cancels the event (a `keydown` listener's `preventDefault`). So it runs from
  `handle_unclaimed_key_fallback` (step 6), and for the rich-text editor from
  its step-5 arm, after the app-wide listeners (its keymap, which comes
  next, binds neither key).
- **The target** is the document's active element, or `<body>` with nothing
  focused (so a handler inside the page never hears that case).
- **The point**, given to the handler as its click context's `mouse_x` /
  `mouse_y`: the centre of the element's painted box clipped to the viewport
  (a box at 100,50 sized 200x40 gives 200,70; a box half below the window
  gives the centre of the part inside it). In a text control, an `<input>`,
  `<textarea>` or the editor, it is the caret at the selection's **start**,
  whatever the direction: its left edge, halfway down it. With nothing
  focused, `(1, 1)`.
- **No modifiers**, Shift+F10's included (`shiftKey` false). Chrome's `button`
  is -1; rinch's click context has no such value and says `Right`, as for a
  right press.
- **The caret** is the one paint draws: `painted_caret_rect` for a field (an
  empty field's caret where its alignment puts it), the editor's
  `caret_rect` (a blank line's included).

The nearest live `data-oncontextmenu` on the target's chain runs, as for a
right press (`oncontextmenu_handler_at`, `fire_oncontextmenu`), then the focus
requests it made are drained. With none, a focused text control opens the
built-in text menu (#813) at that point, keeping its selection, since no press
moved it; under `TextContextMenuPresentation::Shell` the key emits
`AppAction::ShowTextContextMenu` instead. Anything else leaves the key unused.
`TestApp` sends the key as `press_key("ContextMenu")`.

While the handler runs, `rinch_core::events::context_menu_from_keyboard()` is
true (#2170): a `ContextMenu` opened so focuses its first item, as Chrome
selects it, and one with `open_on_menu_key: false` ignores the key.

**Web** (`rinch-web/src/event_delegation/context_menu.rs`, #3386, #3491). The
browser sends the `contextmenu` itself, so rinch-web has to recognise it. What
the engines send for a key (Chrome 159 measured with trusted input; Firefox's
`KeymapWrapper::MaybeDispatchContextMenuEvent` and WebKit's
`EventHandler::sendContextMenuEventForKey` read): Chrome and Firefox make it a
`PointerEvent` with `pointerType` `"mouse"`, like a right press. Chrome's has
`button` -1, Firefox's `button` 0, WebKit's `button` 2, and none holds a
button (`buttons` 0); a right press where the menu follows the press (Linux,
macOS) has `button` 2 and `buttons` 2. So, in order:

1. **A button held is the pointer's**, whatever the mark below says. A mark can
   stay armed by a chord that sends no menu (Shift+ContextMenu in Chrome,
   Ctrl+Shift+F10 in Firefox); a right-click whose press a page's earlier
   `window` listener hid from rinch would otherwise read as the keyboard's. On
   Windows the menu follows the release, with nothing held, and the mark
   decides.
2. **`button` -1 or an empty `pointerType` is the keyboard's**: Chrome's key,
   and what the Pointer Events spec asks of all (Chrome 159 and Firefox do not
   send the empty `pointerType`; #3386 had assumed Chrome did).
3. **Otherwise the key's press just before it decides.** `window` capture
   listeners keep a mark: a `keydown` of the menu key or of F10 with Shift, or
   the `keyup` of such a press (Windows sends the menu on the release; Shift
   may be up first, so the release is matched by key) when no `contextmenu`
   came since the last `keydown` (Linux and macOS sent it on the press), marks
   the next `contextmenu` as the keyboard's. Other modifiers are not read: if a
   `contextmenu` follows the press, the press sent it. The mark is spent by that
   `contextmenu`, handled or not. It is dropped by any `pointerdown` or
   `mousedown`, and by a `keydown` of any other key. A `keydown` whose
   `defaultPrevented` is set marks nothing, since the browser sends no menu for
   it; its release still marks (whether Windows sends a menu on the release of
   a prevented press is not measured).

There is no timeout or same-task rule. Windows routes Shift+F10 through
`WM_CONTEXTMENU`, so the menu can arrive in a later task than the key. A
pointer's `contextmenu` follows its own press, which drops the mark. A page's
own `window` capture listener added before rinch's can still hide the key by
stopping its propagation, and then only Chrome's signal is left; one that hides
a pointer press on Windows leaves an armed mark for the right-click after it,
which then reads as the keyboard's. So can a script's own `contextmenu` after
such a key.

The editor's capture textarea dispatches an app's `data-oncontextmenu` straight
from the key (`editor_input/keyboard.rs`, #814) and sets the flag around it.

A keyboard `contextmenu` repeats nothing.

### A right press delivered again past an overlay, on the web (#3488)

`rinch-web/src/event_delegation/repeat_press.rs`. The desktop delivers a
repeated press (`events::repeat_press`) whole. The browser hit-tests a press
once for its `pointerdown` and `mousedown`, and again for its `contextmenu`,
whether that follows the press or the release (Chrome 159 and Firefox 162,
measured with trusted input: an overlay hidden during `pointerdown`, or even
`mousedown`, still gets the `mousedown`, and the `contextmenu` goes to what was
under it). So the web takes the press apart:

- **`pointerdown`** (`window` capture): a context press of a mouse or a pen
  (`editor_input::is_context_press`: the right button, a pen's barrel button,
  or a macOS Control-click) whose nearest live
  `data-oncontextmenu` is a backdrop's runs that handler there, on the press,
  as the desktop takes a right press's `contextmenu` first. If it asked for a
  repeat, the overlay is out of the hit test already; the press stops, and a
  copy goes to `elementFromPoint`, through rinch's whole `pointerdown`
  delegation (`data-onmousedown`, `data-nofocus`) and the page's listeners.
- **`mousedown`**: the browser's goes to the overlay; it is stopped and
  prevented (its focus move is the overlay's), and a copy goes to the element
  under the point, where the editor's right-press rule parks its capture
  textarea. Unless that copy was prevented, rinch then does the browser's
  default: the nearest focusable at the point takes the focus
  (`focus_press_target`), or the focused element loses it where there is none,
  and a text field or editable content gets its caret at the point
  (`caretPositionFromPoint`, both engines answer a field's own offset), except
  that a press inside the selection of the field that already had the focus
  keeps it. That is the Linux and Windows behaviour. On macOS Chrome then
  selects the word under the press itself, as the default of the real
  `contextmenu` below when it opens its own menu
  (`ContextMenuController::ShowContextMenu` →
  `UpdateSelectionForContextMenuEvent`, Mac and ChromeOS; by reading, not
  measured on a Mac), so rinch adds nothing for it; Firefox's sources have no
  such step. A `pointerdown` copy that was prevented sends no `mousedown`, as
  the browser sends none then.
- **`contextmenu`**: real, on what was under the overlay: its handler runs, and
  with none the browser opens its own menu for the field, link, image or parked
  textarea there.

With no repeat asked (`reopen_on_context_click: false`) the press only closes,
and the `contextmenu` that follows, now on what was under the overlay, is taken
and does nothing (`take_press_answered`; dropped by the next press or key). A
press rinch never saw still reaches the overlay through `contextmenu`, where the
older repeat runs only the handler under the point. The copies are untrusted
events: a page listener that checks `isTrusted` ignores them.

The other context presses are taken apart the same way (#3509; engine shapes
by reading their sources, not measured on a Mac or with a pen):

- **A macOS Control-click.** Chrome sends a `button` 0 press with `ctrlKey`
  and no `click` after it (`MouseEventManager::DispatchMouseClickIfNeeded`);
  Firefox makes it a right press, `button` 2 with `buttons` 1. Both are
  context presses on a Mac (`is_mac`), and Chrome's runs no `data-rid` either,
  anywhere: before #3509 its `pointerdown` ran the overlay's left-press close
  (so `reopen_on_context_click: false` was not honoured) and a `Button`'s
  `onclick`. Off the Mac a Control-click is a click.
- **A pen's barrel button** (`button` 2, `pointerType` `"pen"`). The browser
  sends its `mousedown` on contact, as for a mouse, so its focus moves on
  contact; rinch's release-time focus for pens is only for taps that may turn
  into a pan.
- **A right press while another button is held.** It sends no `pointerdown`:
  Pointer Events makes it a `pointermove` whose `button` names the button
  (bit set in `buttons`; a release clears it), and that `pointermove` starts
  the take-apart. Only if the bit was clear at the pointer's previous pointer
  event (#3516): `repeat_press` keeps each pointer's `buttons` while it holds
  one, from every `pointerdown`, `pointermove`, `pointerup` and
  `pointercancel`. Chrome and Firefox name a button on a move only when it
  changed, so there this changes nothing; WebKit before its September 2023
  change ("PointerEvent.button should be -1 when mouse buttons are in released
  state", read, not measured) did not send -1 on every plain move, and a left
  drag with Control held over the overlay on a Mac would have read as a
  Control-click on each move. A drag that came in from outside the window
  has no record, so there its first move in still would.

A touch has no context press: its menu is a long press, a `contextmenu` with
no press behind it, which the older fallback repeats.

Pins: `rinch-web/tests/it/pointer/context_menu_keyboard_3386.rs`,
`context_menu_repeat_press_3488.rs`, `context_menu_press_kinds_3509.rs`,
`context_menu_chorded_move_3516.rs` (the fixture is `repeat_press_fixture.rs`)
and the editor's `menu_key.rs` (Chrome and Firefox).

## `:focus-visible` on a script's focus move (#2170)

`app/focus_modality.rs`. Chrome shows the keyboard ring on a script's
`focus()` when the user has pressed a key since the pointer last moved the
focus. `RinchApp::keyboard_modality` records it: a `KeyDown` sets it, and a
pointer press or release clears it only when it moves the keyboard focus
(#3429). Blink clears `HadKeyboardEvent` in `Element::SetFocused` for a focus
change of type `kMouse`: a press that focuses an element, or blurs the focused
one by landing on something that takes no focus. A press on the focused
element, on a plain area with nothing focused, or a prevented `mousedown`
(`data-nofocus` here) leaves it set; measured in Chrome 159. `handle_event`
marks the `FocusTarget` as a `MouseDown`/`MouseUp` dispatch begins
(`pointer_focus_mark`; a `<select>` is one element whether its popup is open,
`Select`, or not, `Node`); a change from it is the pointer's, settled before each
script focus applied inside the dispatch (which then re-marks, so a click
handler's own `focus()` is never taken for the pointer's) and once more as the
dispatch ends.

**The kind of the last user focus counts too** (#3440). Blink's
`SelectorChecker::MatchesFocusVisiblePseudoClass` (`core/css/selector_checker.cc`)
is `!last_focus_from_mouse || had_keyboard_event` (besides text inputs, the
`focusVisible` option and the always-show-focus setting), with
`last_focus_from_mouse` being `Document::LastFocusType() == kMouse`.
`Document::SetFocusedElement` (`core/dom/document.cc`) calls `SetLastFocusType`
only in its branch for an element *gaining* the focus, and skips `kNone` and
`kScript` ("ignoring focus from code"); it starts as `kNone`. So a script focus
is ringed before any user focus move, and after Tab even when a later click only
blurred. `RinchApp::last_user_focus` (`LastUserFocus::{None, Pointer,
Keyboard}`) holds it: `settle_pointer_focus` records `Pointer` when the pointer
moved the `FocusTarget` to something other than `None`, `handle_tab` records
`Keyboard` once the DOM focus is on its target (`note_keyboard_focus`), and a
blur or a script focus records nothing. `script_focus_shows_ring` is the
predicate; `apply_focus_request` (every parked `focus()`, `focus_into`,
restore) sets the ring on the focused node when it holds. The focus moves the
runtime makes for the app's code go through `focus_element_by_script`, which
rings by the same predicate: `focus_into_subtree` (an overlay's `focus_into`,
the mount's `autofocus`) and `restore_onto`. Before #3440 they used Tab's
`focus_element`, which always rings, so a dialog a click opened ringed its
first control; Blink's dialog focusing steps call `Focus()` with no user focus
type and its restore uses `kScript`, so the predicate decides there too. Measured in Chrome
159: no interaction, a click on a plain `<div>` only, and Tab then a blurring
click all ring a script focus; a click on a button then a blurring click does
not. **`App::startup_focus_ring(false)`** (`set_startup_focus_ring_default`, a
thread-local default read when the window's `RinchApp` is made, as
`title_tooltips` is; `RinchApp::set_startup_focus_ring` for an embedder) makes
`LastUserFocus::None` count as the pointer's, so an app's startup `focus()` is
unringed until a key press or the user's first focus move. Pinned by
`tests/it/focus_visible_script_3440.rs` and the unit test
`the_pointer_records_its_focus_only_on_a_gain`.

So the rendered menus' arrow keys and a keyboard-opened `ContextMenu` show
their selection (`.rinch-dropdown-menu__item:focus-visible`), and a click
handler's `focus()` draws no ring. Which key presses count is
Chromium's rule (#3388, `counts_as_keyboard`): Blink's `KeyboardEventManager`
sets `HadKeyboardEvent` on every keydown with no Ctrl, Alt or Meta held, with
no list of ignored keys. So Shift, CapsLock, NumLock, ScrollLock, AltGraph, Fn
and Hyper alone count, and Control, Alt and Meta (Super) alone, or a chord with
one, do not. Measured in Chrome 159 on Linux for all of these but Fn and Hyper,
which follow from the source. Blink's modifier-and-lock list
(`IsDomKeyForModifier`) gates user activation, not the ring. Tab
(`focus_element`) and the pointer path set the ring their own way, as before. rinch-web leaves it to the
browser. Pinned by `tests/it/context_menu_2170.rs`
(`a_script_focus_shows_the_ring_only_after_a_key`) and
`tests/it/focus_modality_click_3429.rs`.

Not mapped yet: Android's `KEYCODE_MENU`.

**The focused element's own ring follows the same live predicate** (#3749,
#3750). Blink evaluates `:focus-visible` on the focused element each time, so
it can turn on without a focus move and turns off only with one. A key that
counts (`counts_as_keyboard`) rings the element the arbiter holds as a
`FocusTarget::Node` or `Select` when it is the DOM's focused node too
(`ring_focus_after_key`, from `note_input_modality`, before the key is
dispatched): a clicked checkbox then toggled with Space shows its ring. Text
targets (`Input`, `Editor`) need nothing: a text field matches on every focus
(below) and the editor's container takes no `:focus`.
A press drops the ring only through `update_focus` moving the focus
(`claim_press_focus` no longer clears it first): a press of any button on the
focused element or inside it, or a `data-nofocus` press, keeps it; a press on
a focused checkbox's label still drops it, since the label press moves the
focus off the input first. Measured in Chrome 159 with trusted input (the
cases are in `app/tests/focus_visible_live_3749_3750_tests.rs`). Because
`has_focused_key_consumer` reads the same flag, a clicked plain button that
then gets a key reaching rinch answers `wants_keyboard()` `true` from then on,
as a Tab-focused one does. #147 decision 2's "a click clears the ring" is
superseded.

**A text field, a `<select>` and editable content match on every focus**
(#3758). Blink's predicate has a third term, `MayTriggerVirtualKeyboard()`,
that matches whatever moved the focus. rinch-dom answers it from the focused
element itself (`node/focus_ring.rs`: `rings_on_any_focus`, and
`matches_focus_visible` = the runtime's `Node::is_focus_visible` flag, or
`is_focused` and that term), read by Stylo's state bits
(`stylo_impl::element_state`, `FOCUSRING`) and by `:focus-visible` matching,
so nothing in the runtime sets a ring for these. The term is: an `<input>`
whose `type` (ASCII case-insensitive, untrimmed) is not `range`, `checkbox`,
`radio`, `button`, `submit`, `reset`, `image`, `color`, `file` or `hidden`;
`<textarea>` and `<select>`; never `<button>`, `<fieldset>` or `<output>`;
any other element when editable: its computed `-webkit-user-modify` is not
`read-only` (#3768; `editable_by_style`, from the nearest styled
ancestor-or-self). The property is a servo-only longhand in the Stylo fork
(`dependencies.md` "Stylo Fork"), inherited; the UA sheet maps
`contenteditable` onto it as Blink does (`""`/`true`: `read-write`,
`plaintext-only`: `read-write-plaintext-only`, `false`: `read-only`), so an
invalid value inherits and an author rule outranks the attribute either way.
Live, as Blink: a focused field whose `type` becomes `checkbox` stops
matching. `type` is a `STATE_ATTRIBUTES` entry, so its write snapshots the
element's state. Editability cannot be: Stylo asks for the element's state
while the element's own style is borrowed for its cascade, so the focused
element's answer is a copy, `Interaction::focused_editable`, set by
`update_focus` and re-read after each resolve (`sync_focused_editable`, in
`resolve_styles`). When it moved and a rule depends on the element's focus
state, the element is snapshotted with the old copy, the copy moves and the
resolve runs once more. Once only: a rule that keys the property on
`:focus-visible` itself would flip it back, and is left as the second pass
computes it (Chrome 159 leaves such a div unringed and `read-only` too),
and with such a rule each later resolve pays the second pass again. Cost
otherwise: nothing in the perf baselines moves (none focuses editable
content), and a `contenteditable` write now re-cascades the subtree, as any
inherited property's change does.
Chrome's `el.matches(':focus-visible')` moves at once on a class change;
its rendered style lags one style update behind (an outline of `0px` after
adding `read-write`, `5px` after removing it). rinch renders the `matches()`
answer. A focus change costs nothing new: the `FOCUS` bit moves on the same
node in the same snapshot. Measured in Chrome 159 with trusted clicks and,
for elements a click does not focus, a script `focus()` after a click on a
button: every text and date/time type, a missing or unknown type, `readonly`
fields, `<textarea>`, `<select>` (`multiple` too), a `contenteditable` root
(`""`, `true`, `TRUE`, `plaintext-only`) and a `tabindex` span, `<img>`,
`<label>`, `<progress>` or link inside one match; `range`, `checkbox`,
`radio`, `button`, `submit`, `reset`, `image`, `color`, `file`, a button or
a checkbox or `<fieldset>` or `<output>` inside a `contenteditable`, a
`contenteditable="false"` island and an element whose only `contenteditable`
is invalid do not. For `-webkit-user-modify`, measured the same way: a
`tabindex` div styled `read-write`, `READ-WRITE` or
`read-write-plaintext-only` matches, and a span inside one; `write-only` does
not parse; a `contenteditable` styled `read-only` (inline or by an author
`[contenteditable]` rule) and a `read-only` span inside one do not match; a
`contenteditable="false"` styled `read-write` does. The text-entry
components keep drawing no outline (their field's `:focus { outline: none }`
outranks the theme's ring); `wants_keyboard()` reads the same predicate, so a
clicked closed `<select>` and a clicked focusable element of editable content
(both `FocusTarget::Node`) answer `true`. The
rich-text editor's container takes no `:focus` (#1126) and so no ring, as on
the web, where Chrome's focus is on the hidden capture `<textarea>`. Pinned by
`rinch-dom/tests/it/style_and_selectors/focus_visible_text_fields_3758_tests.rs`
and `rinch/src/app/tests/focus_visible_text_fields_3758_tests.rs`;
`-webkit-user-modify` by `focus_visible_user_modify_3768_tests.rs` beside the
first.

**`focus_with(FocusOptions)`: HTML's `focusVisible` option** (#3767).
`NodeHandle::focus_with` / `DomFocus::focus_element_with` take a
`FocusOptions` (`rinch-core/src/dom/traits/types.rs`, `#[non_exhaustive]`,
built by `FocusOptions::new().focus_visible(b)`). On desktop the request is
`FocusRequest::NodeWith` (`request_focus_with`; default options post a plain
`Node`), applied like a `Node` request, then `apply_focus_options`
(`app/focus_modality.rs`) forces the answer on the newly focused node with
`RinchDocument::force_focus_visible` (`Interaction::focus_visible_forced`, which
`matches_focus_visible` reads before anything else). Chrome's rules, measured
in Chrome 159 with trusted input: the forced answer holds through a key
press, a click on the element and a `type` change, ends when the element
loses the focus (`update_focus` clears it), and does not touch the modality,
so the next plain focus of any element follows the usual rules; a focus of
the element that already has it changes nothing (`before == Some(node)`);
`{}` or an unset option is a plain focus. `wants_keyboard()` does not follow
the forced answer: it reads `rings_unforced`, the predicate without it, since
the option is about the indicator and a `<select>` focused with
`focusVisible: false` still takes its arrows. On `rinch-web` the options go to
`HTMLElement.focus({focusVisible})` (`web_document/focus.rs`), set only when
the caller set them. Pinned by `rinch/tests/it/focus_visible_option_3767.rs`
and `rinch-web/tests/it/focus/focus_options_3767.rs`.

## Keyboard scrolling (#2977)

`app/keyboard_scroll.rs`. `handle_unclaimed_key_fallback` asks
`keyboard_scroll` first, so after the registered widget's `on_key`, the
element key handlers and the app-wide listeners, and only when no text field
holds the keyboard (`live_focused_input_handler`), the focus is not a
`<select>` (its arrows are its own) and, for Space, the focused node does not
activate (`focused_node_activates`: its own `data-rid`, or a `<button>`,
`<input>`, `<select>`, `<textarea>`, `<summary>` or `<option>`; measured in
Chrome 158, Space on a focused link, `role="button"` box, plain `tabindex` box
or box inside an element with a click handler scrolls the page and fires no
click, so an ancestor's `data-rid` does not count; review of #2987). The rich-text editor's keys
never get here. A key that scrolls asks for a redraw and is consumed; one that
finds nothing to scroll falls through to the text keys as before.

- **Bindings** (`key_scroll`): Standard: bare arrows (vertical and
  horizontal), Page Up / Page Down (Shift allowed), Home / End (Ctrl
  allowed), Space / Shift+Space. macOS: the same, plus Cmd+Up / Cmd+Down to
  the edges and Option+Up / Option+Down by a page. Shift+arrows are left to
  the read-only selection (#2953).
- **Which scroller** (`keyboard_scroller`): from the focused node, else
  `keyboard_scroll_anchor` (the node the last press of any button landed on,
  recorded at the top of `handle_event` before any intercept), else
  `<body>`: the nearest box that overflows on the axis, is not
  `scroll_locked_out`, and can still move that way. "Can move" reads the
  running animation's target (`SmoothWheelState::heading_to`) when one
  runs, so a key pressed while a scroll is headed for the end goes to the
  scroller around it. At a `position: fixed` box the walk goes straight to `<body>`, as Chrome
  hands a fixed header's key to the viewport and rinch's wheel walk does
  (review of #2987: it used to stop there, so nothing scrolled).
- **Amounts**: an arrow 40 px (`kPixelsPerLineStep`), a page 0.875 of the
  scroller's client height (`kMinFractionToStepWhenPaging`), Home / End the
  range's ends.
- **Motion**: with the smooth switch on (`set_smooth_wheel_scroll`, the one
  user-scroll switch), `animate_by` / `animate_to` with `CurveKind::Keyboard`:
  150 ms whatever the distance, `ease-in-out`, a repeat adding to the target.
  Off, one `scroll_vertically_by` / `scroll_horizontally_by` write and its
  `onscroll`. A `lock_scroll` taken mid-scroll stops it (a user scroll, as a
  wheel glide).

Measured in Chrome 158 (headless; a focused 200x300 `tabindex` scroller at
5000 px; `Input.dispatchKeyEvent` over CDP; `scrollTop` every rAF): ArrowDown
40 px, PageDown and Space 262 px, End 24 700 px, each landing about 150 ms
after the key on `ease-in-out` (0.8% RMS of the distance over the four runs).
Not modelled: Chrome's keyboard scroll from a focused `<input>` (Page Up /
Page Down in a single-line field scroll the page there; here the field keeps
every key), and the editor's own Page Up / Page Down (#2020), which still
jumps (its caret placement reads the scrolled offset at once). Pins:
`rinch/tests/it/keyboard_scroll_2977.rs`.

## Ending an editor's composition

`EditorHandle::finish_composition` (`rinch-editor-view/src/handle/ime.rs`) commits the
preedit into the document the editor holds. On the web (a `blur_handler` is registered) it
blurs and refocuses the capture textarea, and the browser's `compositionend` does the work.
On desktop it inserts the text and notes `(doc_key, text)` in the registry
(`take_ended_composition`), as does `load_doc_inner` when it drops one.

Callers in the desktop loop: `RinchApp::end_composition_for`
(`app/editor_composition_end.rs`, part of the event preamble), ahead of a `MouseDown`,
`WindowFocus(false)`, `CloseRequested` and `Ime(Disabled)`; and `fire_focus_work`, for focus leaving the
editor any other way (deferred, because `on_change` is user code). A press inside the
composing text is laid out first and dispatched as far from the pointer as the character
pressed has moved (`composing_press`, `moved_since`), with no drag-select armed if it
moved; any other press is hit-tested on the page as it was pressed, because an app may
hide the very thing pressed when `on_change` runs. Before this (#3878) leaving the
editor on the desktop dropped the text: the preedit
was cleared, and an input method that committed late wrote into whatever the editor held.

The input method is not told by any of that. `take_ime_restart` makes `sync_ime` ask winit
for `Disable` then `Enable`, which resets the composition on every platform;
`RinchContext::take_ime_change` answers them on two calls. Some input methods commit what
they were composing as they are switched off, so `is_ime_echo` ignores **one** commit of
exactly that text within five seconds, unless a key or a new preedit came first. A late commit
of a *different* text (a converted candidate) is not recognised and is inserted.

`rinch::exit()` and closing a window from code ask nobody: an app that saves there calls
`finish_composition` itself. Tests: `app/tests/editor_composition_end_tests.rs`.
