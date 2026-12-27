# State, batching and threading

Read this page when your task touches: Signal/Memo/stores, event-handler batches, effect flushing, cross-thread dispatch.

Running the interface on a thread other than the event loop's (#3893) is designed, not built: `docs/design/interface-threads.md`.

Moved verbatim from `CLAUDE.md` on 2026-10-22 (the index there points here). New mechanism notes for this area go on this page, not in `CLAUDE.md`. A code comment that cites a `CLAUDE.md` section by name means a section now on one of these pages: `grep -rn '<name>' docs/internals/`.

## State Management

Component functions run **once** to build the DOM. Reactive closures (`{|| expr}`) in rsx handle all subsequent DOM updates surgically.

### Core Primitives

| Primitive | Purpose |
|-----------|---------|
| `Signal::new(value)` | Reactive state that triggers updates |
| `Memo::new(closure)` | Cached computed values (`T: Clone + PartialEq`; an equal recompute wakes nobody) |
| `batch(closure)` | One transaction: effects flush once at the end. Event handlers already run in one |
| `create_store(value)` | Share a store across components (recommended for shared state) |
| `use_store::<T>()` | Access a shared store (panics if missing) |
| `try_use_store::<T>()` | Try to access a shared store (returns Option<T>) |
| `create_context(value)` | Low-level shared state (used by framework internals) |
| `use_context::<T>()` | Access shared context (panics if missing) |

> **Note:** `Effect` is intentionally excluded from the prelude. Use `{|| expr}` in rsx for reactive DOM updates, and store methods for side effects. For rare advanced cases (syncing to external systems), import explicitly: `use rinch::reactive::Effect;`

### Basic Example

```rust
use rinch::prelude::*;

#[component]
fn app() -> NodeHandle {
    let count = Signal::new(0);

    rsx! {
        div {
            // Closure syntax {|| ...} creates reactive DOM updates
            p { "Count: " {|| count.get().to_string()} }
            button { onclick: move || count.update(|n| *n += 1),
                "Increment"
            }
        }
    }
}

fn main() {
    App::new(app).title("My App").size(800, 600).run();
}
```

> **Important:** The closure syntax `{|| expr}` is required for fine-grained reactive updates. Without it, values are captured once at initial render and never update. See [RSX Syntax - Reactive Expressions](docs/src/guide/rsx-syntax.md#reactive-expressions). The `#[component]` macro injects `__scope` automatically, so the `rsx!` macro works without manually declaring it.

### Store Pattern (Recommended for Shared State)

A store is a struct with `Signal` fields and methods that encapsulate state mutations. Use `create_store()` / `use_store()` to share it across components:

```rust
#[derive(Clone, Copy)]
struct CounterStore {
    count: Signal<i32>,
}

impl CounterStore {
    fn new() -> Self {
        Self { count: Signal::new(0) }
    }
    fn increment(&self) {
        self.count.update(|n| *n += 1);
    }
}

#[component]
fn app() -> NodeHandle {
    create_store(CounterStore::new());
    rsx! { Counter {} }
}

#[component]
fn counter() -> NodeHandle {
    let store = use_store::<CounterStore>();
    rsx! {
        p { {|| store.count.get().to_string()} }
        button { onclick: move || store.increment(), "+" }
    }
}
```

For component-local state, just use `Signal::new()` directly — no store needed.

### Primitive Reference

**`Signal::new()`** - Reactive state:
```rust
let count = Signal::new(0);
count.get();              // Read value
count.set(5);             // Set new value
count.update(|n| *n += 1); // Update with function

// Cross-thread: send() auto-dispatches to the main thread
std::thread::spawn(move || {
    count.send(10);                       // T: Send required
    count.update_send(|n| *n += 1);       // closure must be Send + 'static
});
```

**`Memo::new()`** - Cached computed values:
```rust
let count = Signal::new(0);
let multiplier = Signal::new(2);

// Automatically tracks count and multiplier
let result = Memo::new(move || count.get() * multiplier.get());
```

**A memo has an equality cut-off, and its value type must be `PartialEq`**
(a breaking change; `Clone + PartialEq` is the bound on `Memo::new`/`get`/
`derived`). A recompute that yields an *equal* value wakes none of its
dependents, so `Memo::new(move || selected.get() == id)` per row re-runs two row
effects on a selection change, not every row's. The model is **push-dirty,
pull-value**: `Signal::notify` marks every memo reading the signal `Dirty` and
everything downstream `Check` *synchronously* (`mark_memos_stale`), nothing is
computed until a read; each memo carries a **version** that moves only on an
unequal recompute, every observer records the version it read in its
`DepKey::Memo { seen }`, and `flush_effects` runs an observer woken only through
a memo (a *maybe* — not in `Runtime::definite_effects`) only if one of those
versions moved. A memo's marker effect is never cut off (it cannot know what its
dependents saw) and is **not counted** in `effect_runs`. Skipping never reorders
anything, so the #154 contract holds for whatever runs
(`reactive/memo_cutoff_tests.rs`). A type with no meaningful equality can
implement `PartialEq` as always-`false` to get the old wake-everything behaviour.

**Event handlers are `batch()`es** — `events::dispatch_event`/`_input_`/
`_scroll_`/`_file_drop_`, the keyboard and paste interceptors, the dismiss
stack, `Drag` `on_move`/`on_end`/`on_cancel`, menu callbacks, focus-registry
callbacks, each drained main-thread callback (one batch **per callback**), each
timer, and web `rinch-http`/`rinch-ws` completions — on desktop, web and embed
alike. The guide lists what is **not** batched (`run_on_main_thread` on the main
thread, selection / configuration-change / child-observer callbacks, surface
events, `on_change`); keep that list exact. An outermost batch that wrote
no signal and finds nothing queued at its exit runs no flush and calls no
signal-change callback (#234: a no-op click posted a desktop `ReRender` and
dirtied every embed context); one that wrote notifies once even if its
effects ran mid-batch, and one that wrote nothing still flushes effects a
caught-panic batch left queued. The write test is the thread's
`SIGNAL_NOTIFIES` counter plus a host-change-owed flag, so every signal write
must keep bumping the counter, and **state outside the signal graph that a host
reads only when a signal-change callback tells it to** must call
`rinch_core::note_host_change()` when it changes — `set_current_theme_css`
(`rinch::update_theme`) does, or a no-write handler's theme change never
reached desktop or the web's theme `<style>` (PR #1134 review). The change is
*owed* until the next notification, so one made outside any batch is delivered
by the next handler of any kind. A theme change is also polled since #1144:
`RinchApp::theme_change_owed` (`theme_key` against `last_theme_key`) is folded
into `has_dirty_nodes` and `has_pending_layout`, so the Android loop, which
resolves only when `has_pending_layout` says so, applies a theme-only change
(it never did), and desktop's `AboutToWait` and an embed `update` apply one
with no notification (`theme_only_change_1144_tests.rs`). State a host polls itself (dirty nodes, focus requests,
the editor's owed overlay pass, image decodes, a queued
`NodeHandle::scroll_into_view` / `scroll_to_fraction` — #1145, which used to
wait for an unrelated layout) does not need it. Thread-local save/restore guards go through
`reactive::restore` (`RestoreCell<K: Slot>` over a `restore_slot!`, and
`with_runtime_on_drop`) — a new one should too; the slots dispatch statically
because a `fn`-pointer selector cost the effect-run path +2.4% instructions. A handler's
writes flush effects once, when it returns — **except that every `NodeHandle` operation from handler
code first runs the effects queued so far** (`NodeHandle::accessed_doc` →
`rinch_core::flush_pending_effects`), the analogue of a browser's forced style
flush. That keeps program order: `open.set(true); field.focus()` focuses after
the overlay effect's own `focus_into`, so the handler's request wins
(`app/tests/batched_handler_focus_tests.rs`), and a reveal/insert-then-read or
-scroll sees the new DOM (`rinch-core/src/batch_dom_order_tests.rs`). The flush
lowers the batch flag while it runs (a normal flush) and raises it after; it is
a no-op outside a batch and inside any effect body or memo computation
(`REACTIVE_DEPTH`), whose queue is the running flush's own — except that an
**outermost** `batch()` (a handler dispatched from inside an effect) sets that
depth aside and is its own flush context — and under
`rinch_core::suppress_effect_flush()`. **Library code that touches the DOM while
holding a `RefCell` borrow of its own must hold that guard with the borrow** (and
call `flush_pending_effects()` just before borrowing, for program order), or a
user effect run by its own `NodeHandle` call re-enters it: `BorrowMutError`. The
editor routes every borrow of its core through `EditorHandle::core`/`core_mut`
(`CoreGuard`) for exactly this — only the mutable ones flush at entry, since a
query does no DOM work and must not run a user effect under the caller's own
borrows; a leaked guard trips a `debug_assert` at the outermost batch's exit; the PR #882 audit of every other such site is in
that PR. Memos are current
inside a batch (the eager marking above). A freed memo dependency counts as
*changed*. Guide: `docs/src/guide/reactivity.md#event-handlers-run-as-batches`.
On desktop the resulting signal-change callback queues at most **one** pending
`ReRender` (`shell::rinch_runtime::NativeEventQueue`, cleared under the queue
lock by the drain), and `resolve_and_repaint` detects a theme change from a
generation counter (`rinch_core::current_theme_css_generation`,
`RinchApp::theme_key`) instead of cloning and comparing the theme CSS string.

**`create_store` / `use_store`** - Shared state across components:
```rust
#[derive(Clone, Copy)]
struct AppStore {
    dark_mode: Signal<bool>,
    user_name: Signal<String>,
}

#[component]
fn app() -> NodeHandle {
    create_store(AppStore {
        dark_mode: Signal::new(false),
        user_name: Signal::new("Guest".into()),
    });
    // ...
}

#[component]
fn child_component() -> NodeHandle {
    let store = use_store::<AppStore>();
    // For optional access: let store = try_use_store::<AppStore>(); // returns Option<T>
    // ...
}
```

**`create_context` / `use_context`** - Low-level shared state (still works, appropriate for framework internals):
```rust
#[derive(Clone)]
struct Theme { color: String }

#[component]
fn app() -> NodeHandle {
    create_context(Theme { color: "#007bff".into() });
    // ...
}

#[component]
fn child_component() -> NodeHandle {
    let theme = use_context::<Theme>();
    // ...
}
```

### One current observer: each run is its own tracking frame (#3047)

`Runtime::observer` (`crates/rinch-core/src/reactive/tracking.rs`) is the one
observer a signal or memo read subscribes: the effect run or memo recompute in
progress, or none. `ObserverGuard` makes an id current for a run and puts back
the one it displaced; `untracked`, `untracked_handler` and `suspend_tracking`
hide it (`SuspendObservers`) and put it back. The rule: **an observer depends on
exactly what was read while it was current**.

Runs nest all the time. Outside a batch a write flushes the effects it wakes on
the spot, inside the writer's run, and that includes every write an effect makes
while a batch's exit flush runs it (the flag is lowered for the flush). A memo
recomputes inside the read that wants it. Until #3047 the slot was a stack: a
nested run was pushed over the writer, and `untracked` popped one frame, so an
`untracked` read inside the nested run subscribed the **writer**. `if let` and
`match` render a new branch under `untracked`, re-reading the scrutinee to bind
its names, so an effect that set a result signal to "loading" was subscribed to
that signal by the branch swap its own write caused. When the answer arrived it
ran again (re-ofscp's admin console sent every request twice). Earlier fixes had
patched the same leak per site: #491/#1190 put exactly one `untracked` at every
render boundary so the stack stayed balanced, and #932 made the app-callback
sites suspend the whole stack. With one slot there is no frame below to expose,
so `untracked` and `untracked_handler` now do the same thing. They keep separate
names because they record different decisions.

Suspensions are counted per run (`Suspensions`), not saved and restored, so
they end in any order: the run's observer stays hidden until the last
suspension taken in that run ends. Each suspension remembers the run it was
taken in. Released in that run, it lowers the count; released after that run
finished (a `suspend_tracking` guard kept past it), it does nothing, so a
finished run's observer never comes back as current; released inside a run
nested in its own (the guard moved there), it is recorded and taken off the
count when the outer run is current again. An observer that runs inside an
`untracked` region starts with no suspensions and tracks normally. Pinned by
the `suspension` and `guard` tests in `tracking.rs`. Pinned by `crates/rinch-core/tests/it/effect_own_reads_3047.rs` (nested
flush, batch exit flush, memo, effect created in a run) and
`crates/rinch-macros/tests/it/rsx_effect_own_reads_3047.rs` (the issue's `match`
and `if let` screens). The path is the same on desktop and rinch-web: nothing
in it is backend code, and `spawn_local` never polls inline (the first poll is
scheduled).

### Intervals and polled signals off the native frame loop (#1773)

`set_interval` (`rinch-core/src/timer/mod.rs`) is a chain of `set_timeout` ticks,
so it needs no backend of its own: a thread-local `INTERVALS` map holds each
interval's pending `TimeoutHandle` (the handle the app keeps is a stable id),
each tick re-arms from its own deadline (fixed rate; more than a period late it
re-arms from now), and `on_cleanup` drops the entry when the arming component
unmounts. `poll_signal` is drained by the native hosts once per frame; the web
has no frame loop, so `poll_signal` calls a waker hook
(`reactive::set_poll_waker`) after each registration and `rinch/src/web_runtime/polls.rs`
keeps one drain scheduled (rAF while `polls_want_every_frame()`, else
`setTimeout(next_poll_due())`, nothing when the registry is empty), each drain
inside a `batch`. Pins: `timer::tests` (`an_interval_*`, the two rate tests),
`poll::waker_tests`, `rinch-web/tests/it/document/poll_signal_1773.rs`.

### One clock for timers and `rinch::time::now()` (#2839)

`rinch_core::timer::now()` (re-exported as `rinch::time::now`, with the
`Instant` type: `web_time::Instant`, which is `std::time::Instant` natively) is
`virtual_time::now()` when the thread has a virtual clock, else
`Instant::now()`. The virtual clock's instant is `start + elapsed`, `start`
being the wall instant of the first `install` on the thread. `set_interval`
arms each tick from it, and `virtual_time::schedule` queues a timeout at
`elapsed + delay`, while `take_due` moves `elapsed` to each deadline before the
fire: so inside a timer's callback `now()` is its deadline, and a timeout armed
for `d` fires exactly when `now()` has moved by `d`. Natively the scheduler
thread reads `std::time::Instant::now()`, the same clock `now()` reads without
a harness. The clock is thread-local and installs nest, so two `TestApp`s on
one thread share one; another thread (with or without a harness) has its own.
Pins: `timer::tests::now_*`, `rinch/tests/it/testing_harness.rs` `*_2839`.

### UI timing on `now()` (#2842)

Every rinch behaviour that judges elapsed time reads `now()`, so under
`TestApp` the virtual clock decides it: transitions and animations
(`RinchDocument::animation_now_ms`, mapped onto epoch ms, see
`reactive-rendering.md`), multi-click (`pointer_press.rs`, with
`last_click_time` initialised from it), the `title` tooltip's move and tick,
`tick_drag_auto_scroll`, `<select>` type-ahead (`select_widget.rs`) and the
`Select` component's (`rinch-components/src/select.rs`), the editor's caret
blink anchor and tick (`rinch-editor-view/src/blink.rs`) and history clock
(`clock.rs`, whose thread origin is taken from `now()` and read saturating),
`poll_signal`'s `Hz`/`Millis` due times (`reactive/poll.rs`; still drained
only by a painted frame), and the graph canvas's wheel gesture when no test
clock is set. In an app `now()` is `Instant::now()`, so the shell's
`WaitUntil` deadlines (`title_tooltip_deadline`, blink) are unchanged. Kept on
the wall clock on purpose: touch and long-press timing (shell, Android), WM
and OS drag waits, host wake scheduling, and perf timings. Pins:
`rinch/tests/it/ui_clock_2842.rs`, `blink::tests::the_phase_follows_the_virtual_clock_2842`,
`rinch-editor-view/tests/it/history_time_940.rs`, `rinch-components/tests/it/select_keyboard_434.rs`,
`canvas::wheel::wheel_tests::the_gesture_clock_follows_the_virtual_clock_2842`.

### A cleared timer wakes nothing (#2832)

`clear_timeout` (and so `clear_interval`, and dropping a `sleep`) drops the
parked callback **and** withdraws the timer from its scheduler
(`timer::unschedule`). The native scheduler keeps a `BTreeSet<(deadline, id)>`
plus an id → deadline map, so a cancel removes the entry outright; the
`rinch-timer` thread is notified only when the nearest deadline changes (a set
sooner than it, or a cancel of the nearest), and then re-arms for the next
deadline or sleeps with no timeout when none is left. Before, the cancelled id
stayed in a min-heap: the thread woke at its deadline and posted a
`fire_timeout` that found nothing parked (deskrinch measured 7 wakes against 3
in an idle 10 s). The web backend is installed with
`set_timer_backend_with_cancel`: `rinch/src/web_runtime/mod.rs` keeps each
pending `window.setTimeout` handle and `clearTimeout`s it. A backend installed
with plain `set_timer_backend` (the tests' manual backends, a WASI guest's) has
no cancel, so its wake still comes and no-ops. The test harness's virtual clock
drops a cleared timer too. Not covered: a timeout that is never cleared but
whose component unmounted still wakes at its deadline, where the resume drops
it. Pins: `timer::tests::cleared_timers_2832` (a private scheduler per test,
counting the thread's deadline wakes and its posts to the main thread).

### The web runtime without a root (#1956)

The browser's three scheduling halves live in `rinch/src/web_runtime/`
(wasm32 only): the `window.setTimeout` timer backend (`set_timer_backend_with_cancel`),
the `queueMicrotask` task scheduler (`set_task_scheduler`) and the poll drain
above. They are in `rinch`, not `rinch-web`, because `rinch-web` depends on
`rinch` and an embed-on-web app depends on `rinch` alone. Three callers:

- `rinch::install_web_runtime()` installs all three, idempotently (per-thread
  flags), with no DOM work; `rinch_web::install_runtime()` is the same call.
  Off wasm32 both exist as no-ops (native supplies all three itself), so a
  cross-platform app calls them with no cfg of its own.
- `rinch-web`'s `ensure_global_init` (every `mount*`) calls it, then does the
  mount-only page work: clearing stale handlers and contexts, the theme
  `<style>` hook. One install path for mounts and root-less pages.
- `RinchContext::new` on wasm32 calls `install_web_scheduling()` (timers and
  tasks, not polls) before its mount: `update()` already drains polls once a
  frame, and the rAF drain on top would sample an `EveryFrame` poll twice. Without
  it an embed-only page's timers never fired, and its tasks were polled only by
  the next `update()`'s main-queue drain.

A `set_timeout` armed before any install is lost (the backend-less branch of
`timer::schedule` warns and drops it); a task spawned before is picked up.
Pins: `rinch-web/tests/it/document/install_runtime_1956.rs` (no mount: control, install
twice, no DOM, timers, `sleep`, polls, then a mount). The `RinchContext` call
has no committed browser test: `rinch-web`'s tests build `rinch` without
`embed`, and turning it on there would change every test's `rinch`.

## Threading Model

Rinch **owns the main thread**. `App::run()` calls winit's event loop, which takes over the thread and returns only once the application exits it (`close_current_window`, or an `on_close_requested` answering `true`). All UI state (`Signal`, `Effect`, `NodeHandle`, `RenderScope`) is `!Send` — the reactive system is thread-local.

**Async / tokio:** A tokio runtime can coexist but only on a **separate background thread**. You cannot run `#[tokio::main]` and `App::run()` on the same thread.

```rust
fn main() {
    // Spawn tokio on a background thread
    let rt = tokio::runtime::Runtime::new().unwrap();
    std::thread::spawn(move || {
        rt.block_on(async {
            // networking, file I/O, etc.
        });
    });

    // Main thread — rinch owns it
    App::new(app).title("My App").size(800, 600).run();
}
```

**Sending results back to the UI thread:** Use `Signal::send()` and `Signal::update_send()`, which auto-dispatch to the main thread from any thread. The `T` must be `Send`.

```rust
let data = Signal::new(Vec::new());

std::thread::spawn(move || {
    let result = fetch_data();     // blocking work
    data.send(result);             // dispatches to main thread
    data.update_send(|v| v.sort());// closure runs on main thread
});
```

**Key constraint:** Never call `Signal::set()` or `Signal::update()` from a background thread — they panic. Always use the `_send` variants for cross-thread updates.

**Embed works the same way** (issue #172). A `RinchContext` arms cross-thread
dispatch too, and drains the queued writes at the top of each `update()` —
before that frame's events, so a queued write and an event handler land in one
layout pass. `run_on_main_thread` and everything riding it (`set_timeout`,
`rinch-http`, `rinch-ws`) work in embed for the same reason. The queue itself
lives in `rinch-core` (`queue_main_callback` / `drain_main_callbacks`) so the
desktop shell, the Android loop and embed all share one. **Only the main thread,
or a host thread, drains it** (#2637): a drain on any other thread — an embedded
context updated on a worker beside a desktop window — runs nothing, leaves the
work queued and logs one warning, since a fired timer resumed off the main thread
finds no parked callback and is lost (a `sleep` loop on it stopped for good). A
host thread (`mark_host_thread`, one per `TestApp`, #2778) answers
`is_main_thread` and drains the entries meant for it. The shell's dispatcher
adds the "wake the event loop" side effect that embed has no use for. That wake
is coalesced (one pending `ReRender` at a time, in `NativeEventQueue`, re-armed
by every native drain), so a callback queued between a wake's callback drain
and its native-event drain would fold into the wake being served; the wake
therefore asks `rinch_core::main_callbacks_pending()` after the native drain
and owes itself another (`drain_wake_queues`, issue #988). **A `ReRender` sent
before `GLOBAL_PROXY` exists carries no wake** (#1540) — the mount's
signal-change callback sends one, and so does a worker's early `send` — and it
holds that coalescing flag up, so every later `ReRender` coalesces into it and
wakes nothing. A window that paints drains it at its first frame; a windowless
or hidden app (tray-only, started hidden) never did, and stopped updating.
`install_global_proxy` pays the owed wake right after setting the proxy
(`owe_startup_wake`). Every dispatch also asks for its `ReRender` rather than
only a push onto an *empty* main queue: the queue can be non-empty with no wake
owed for it (a closure pushed past the dispatcher, or queued before the
dispatcher existed), and under the empty-queue rule every later sender asked
for nothing. Hosts install the dispatcher **before** registering the main
thread: in the other order a worker sending in between found a main thread and
no dispatcher, and panicked. **Library code
must not push onto the queue with a bare `queue_main_callback`** where a host
may be waking: that closure gets no wake of its own and waits for the next
sender's (issue #1035 — a video sink dropped off-thread did this; before #1540
the next sender asked for none either).
**A worker that sends before the host registers its main thread** (spawned in
`main()` ahead of `App::run`) has its `send`/`update_send` queued through
`dispatch_main_callback` and applied once the host starts (#1541): with no main
thread registered, a thread whose signal store has never allocated cannot own
the signal (`reactive::unregistered_write_is_local`). It used to take the
main-thread branch (`is_main_thread()` answers `true` while unregistered) and
write its own empty store — dropped. Since #2778 a write to a host thread's
signal is queued for that thread (below), and only its drain runs it; any other
queued write is applied only when drained on the registered main thread, since signal ids alias across thread-local stores and a drain on any
other thread (a second test, a host-less helper) would write a stranger's
signal. A thread writing its own signals applies in place, which is the web's
and a test's main thread; a worker that creates signals of its own before the
host starts still writes its own store. Only an untagged signal pays the store
check.
Use `rinch_core::dispatch_main_callback`, which goes through the registered
dispatcher (or queues plainly when there is none) and, unlike
`run_on_main_thread`, does not panic for a missing dispatcher and never runs
inline — the shape a `Drop` needs. (The queue and the desktop dispatcher it
reaches still `unwrap` their own locks.) A host's own dispatcher is the one place a bare push belongs.

**Each queued closure names the thread it is for** (#2778). The queue is one
per process, but the reactive system is per thread, and `rinch::testing::TestApp`
runs one app per test thread, several at once in a binary. Every thread's drain
used to run every entry, so test B's turn ran test A's `send`, on B's thread,
into B's signal of the same slot id (ids alias across thread-local stores), and
outside A's `tracing` subscriber. Now:

- **A signal names its thread.** Each thread takes a tag (`QueueThread::tag`,
  from `TAG_POOL`) at its first signal, and every id in its store is
  `tag << 24 | slot` (`SignalStore::tag_bits`; `signal_owner(id)` reads it
  back). `Signal` stays `{ id, generation }` and the generation keeps all 32
  bits. The first cut put the tag in the generation instead, which cut the
  counter's period to 2^24 − 1: a stale handle came back to life after
  16 777 215 allocations on one thread (review of #2780,
  `tests/it/stale_handle_wrap_2780.rs`, `--ignored`). `SignalStore::slot_of` masks
  the slot out of an id and answers `None` for an id carrying another thread's
  tag, so two threads' ids never alias: a write run on the wrong thread finds
  nothing where it used to write that thread's signal of the same slot. The
  drop has a warning of its own (#2889, `warn_write_dropped`, which asks
  `SignalStore::is_foreign`): "made on another thread", and either that the
  thread hosts no app (where to make the signal: the main thread, a host
  thread, a `TestApp`) or, for a host thread's signal written directly, to use
  `send`. It used to give the freed-signal warning, naming a disposed scope
  that never existed; a freed slot keeps that one. One thread holds at most 2^24 live signals (`alloc`
  asserts it). A thread that ends gives its tag back (`SignalStore`'s `Drop`)
  with its generation counter, and the next thread to take the tag continues
  that counter, so a stale handle to the ended thread's signal never names the
  new thread's signal in the same slot. Past 255 live tagged threads a thread
  goes untagged (tag 0), and its signals are written as before #2778.
- **A write goes to the signal's host thread.** `send`/`update_send` ask
  `route_write`. Only a signal of a host thread is routed (`HOST_TAGS`, a
  256-bit atomic set that `mark_host_thread` sets and the tag's release
  clears): applied here when this is that thread, otherwise queued for it,
  through the registered dispatcher when this thread is a worker beside a
  registered main thread (so the desktop's `ReRender` wake is unchanged), and
  through `dispatch_main_callback`'s path otherwise. Every other signal (an
  app's, a worker's own) is routed exactly as before #2778, so nothing is ever
  queued for a thread that does not drain; a write to a worker's own signal
  still reaches the main thread's drain (or any host thread's), which now
  drops it (the id's tag is the worker's, the "hosts no app" warning) instead
  of writing the main thread's signal of that slot. The
  tag reaches `queue_main_callback` through `QueueThread::route`, a
  thread-local set around the dispatcher call (`dispatch_routed`), so the
  dispatcher keeps its `fn(Box<dyn FnOnce() + Send>)` shape: every dispatcher
  queues on the calling thread.
- **A host thread drains its own.** `rinch_core::mark_host_thread` (the
  harness calls it at each mount) makes a thread a host for its life:
  `is_main_thread()` and `write_thread()` answer as on the main thread (so
  `set` and effects work beside a registered main thread elsewhere, where
  they used to panic), and any closure it queues (`run_on_main_thread` that
  left it, `dispatch_main_callback`) is for it. `drain_main_callbacks`,
  `main_callbacks_pending` and `clear_main_callbacks` act on the entries for
  this thread's tag and the untargeted ones (`QueuedCallback::is_for`).
- **Untargeted: a worker's own closure.** A closure a thread that is not a
  host queues (a worker's `run_on_main_thread`, a `rinch-http` resume, a
  `Drop` dispatching) names no thread, and the first drain runs it, as before.
  In an app with no host threads every entry is untargeted, so the main thread
  drains everything it did. Among parallel tests, a worker's
  `run_on_main_thread(move || sig.set(..))` run by another test's drain now
  writes nothing (the id names another thread), where it used to write that
  test's signal of the same slot.
- **A host that ends takes its entries with it** (#3394). When a host
  thread's signal store is dropped (the thread is ending), `end_host` clears
  its `HOST_TAGS` bit and host serial and takes every entry targeted at its
  tag off the queue, all under the queue's lock, before the tag goes back to
  `TAG_POOL`; the entries are dropped right after, outside the lock, on the
  ending thread during its thread-local teardown, beside the values of its
  own signals. `queue_main_callback` checks the bit and serial under the same
  lock, so a closure for that host is either queued before and taken, or
  refused (dropped unrun, with the #3201 warning). Entries used to wait until
  a later thread took the tag and drained, holding what they captured until
  then, or for the rest of the process when none did. A `send` that picked
  its route while the host was live and pushes after `end_host` meets the
  cleared bit and is refused (#3421). No thread taking a freed tag ever finds
  an earlier host's entry, so a drain skips none; in debug builds it asserts
  that no entry names its tag with another serial (`is_stale_for`, checked
  before it takes anything and panicking with the lock released, so every
  entry stays queued and nothing is poisoned), which catches a future path
  that queues one past both. Pins: `host_thread::tests::a_closure_queued_for_a_host_is_dropped_when_the_host_ends`,
  `host_threads_2778::a_write_queued_for_an_ended_host_is_dropped_when_it_ends`,
  `main_thread::ended_host_tests` (the race, made deterministic by pushing
  from inside `end_host`'s drop of the host's own entry, while the tag is
  neither a host's nor back in the pool; and the drain's assertion).
- **A worker's closure for a named host: `HostThread`** (#3146, #3201). A
  worker has no tag of its own to give a closure, so the untargeted rule above
  let another test's turn run it: a signal read there panics as freed, a write
  is dropped, a `resume_main_callback` finds nothing parked. `HostThread::current()`
  (`reactive/host_thread.rs`, re-exported as `rinch::HostThread`), taken on the
  thread that starts the work, is `Copy + Send`; its `run(f)` queues `f` for
  that thread through `dispatch_main_callback_to(tag, serial, f)`, which sets
  `QueueThread::route` to `(tag, serial)` around the registered dispatcher. On
  a thread that is not a host (an app's main thread) it is `{0, 0}` and `run`
  is `dispatch_main_callback`. rinch's own workers answer this way:
  `rinch_http::fetch` resumes its parked callback through one, and a
  `spawn_local` task's waker (`task::TaskWaker::home`) polls the task through
  one when no scheduler is installed. rinch-http's own integration tests used
  a private turn mutex and queue to keep tests from running each other's
  resumes; they now just mark their thread a host.
- **A host's serial keeps a reused tag from inheriting its closures.** A tag
  is given back when its thread ends and the next thread to tag takes it, so a
  `HostThread` holding the tag alone would hand an ended test's closures to a
  later test. Each host therefore takes a serial at `mark_host_thread`
  (`claim_host_serial`, from a process-wide counter, kept in `HOST_SERIALS[tag]`
  and `QueueThread::serial`), released with the tag's host bit. An entry
  carries the serial it was sent for (`QueuedCallback::serial`, `0` for every
  other entry): `queue_main_callback` drops a closure whose serial is no longer
  its tag's (warning), checked under the queue's lock, and the host's own
  entries leave the queue when it ends (#3394, above), so a later thread on
  the tag never sees one (a drain used to drop them, `is_stale`). Pins:
  `host_thread::tests` (a closure for an ended host, one queued for a host
  that then ends), `rinch-core/tests/task_wake_host_thread_3201.rs`,
  `rinch/tests/it/testing_host_thread_3201.rs`.

What an app pays: a `send` on the main thread does one relaxed atomic load
more (`HOST_TAGS`); a signal lookup masks the id and compares its tag; a
queued entry carries a `u32` more; a drain is one `extract_if` pass where it
was a `drain(..)`, with the same one allocation. No lock or allocation per send
was added. Pins: `rinch-core/tests/it/host_threads_2778.rs`,
`reactive::tests::a_reused_thread_tag_continues_its_generation_counter`,
`a_signals_id_names_its_thread`, `a_signals_generation_keeps_its_32_bits`,
`rinch/tests/it/testing_parallel_send_2778.rs` (no main thread registered) and
`rinch/tests/testing_parallel_send_registered_2778.rs` (one registered on another
thread, a program of its own).

**A wake asks for a frame only when the document has something to draw**
(#2608). After `proxy_wake_up`'s drain (and `monitors_changed`'s outputs
publish), each window asks `RinchApp::wake_wants_frame`: `scene_dirty` or
`has_pending_layout()` (and the deferred-work case, #328). It used to ask
`rinch_core::signals_changed()`, so any signal a wake wrote — one nothing read,
an effect that wrote nothing, a memo that answered the same value — presented
the cached frame again: about 9.3 M instructions on the software renderer and a
surface acquire and present on the GPU one, per `send`. What a signal changes on
screen it changes through the document, which leaves layout pending or marks the
scene dirty, so those still draw. A redraw the platform asks for is not this
decision: the `RedrawRequested` arm paints and presents unconditionally. On
Wayland winit asks for one after every `xdg_toplevel` configure (a configure
must be committed), and KWin sends one when it activates the window — the
"startup" cached frame #2608 saw under KWin, which carries the `window_focused`
signal's write but is the configure's redraw, and stays.

## Futures on the UI thread (`rinch_core::task`, #1767)

`spawn_local` keeps tasks in a main-thread-local table keyed by id
(`TASKS`); a task's `Waker` is an `Arc` holding the id and a `scheduled` flag,
so it is `Send + Sync` and coalesces wakes into one poll. A wake calls the
installed scheduler (`set_task_scheduler`; on wasm32 a `queueMicrotask` one,
installed by `rinch::web_runtime` — see below) or, with none, queues
`poll_task(id)` through `dispatch_main_callback` — the queue the desktop and
Android loops drain and embed drains in `update()`. Installing a scheduler
re-schedules every task still waiting for a poll, so a task spawned before the
first web mount (or `install_runtime`) is not stranded on a queue a browser
never drains.
`poll_task` takes the task out of the table (a `Slot::Running` marker stays,
which records an abort or a nested drain's poll that arrives during the poll),
polls it in `batch`, under its owner (or `unowned`) and its `CallbackFrame`,
then puts it back or drops it outside every borrow. Lifetime: one
`on_cleanup` per owning scope (`OWNER_TASKS`, keyed by `Owner::key`, the
owner kept beside the ids so the address is not reused), which aborts — drops
— the scope's live tasks at unmount; a finished task leaves its owner's set.
At thread exit the table forgets pending futures instead of dropping them,
because their `Drop` reaches for thread-locals that may already be gone (a
panic in a TLS destructor aborts); `cancel_main_callback` reads its registry
with `try_with` for the same reason. `Sleep` arms `set_timeout` (unowned) on
first poll and clears it on drop. `rinch_http::fetch_async` and
`rinch_ws::WsStream` are thin adapters over the callback APIs (their callbacks
registered `unowned`: the future's holder decides the lifetime). Pins:
`rinch-core/tests/it/task_1767.rs`, `task_default_wake_1767.rs`,
`rinch-http/tests/it/fetch_async_1767.rs`, `rinch-ws/tests/it/stream_1767.rs`,
`rinch-web/tests/it/document/spawn_local_1767.rs` (Chrome 155).

`rinch_ws::WsRequest` (#1773) is what `connect(url)` builds: the subprotocols
are validated by the browser's rule in `lib.rs` (`validate_protocols`) on both
targets, then handed to `WebSocket::new_with_str_sequence` on the web and sent
as one `Sec-WebSocket-Protocol` header joined with a bare `,` on native
(tungstenite reads its own request back by splitting on `,` untrimmed, so `, `
would make it refuse the server's answer). The native worker writes the chosen
protocol into the `Backend`'s `Arc<Mutex<String>>` before it emits `Open`; the
web backend reads `WebSocket.protocol`. Headers exist on native only (a
`#[cfg]`'d method), appended (a repeated name is sent twice), the handshake's
own refused; the worker connects with `connect_with_config(.., 0)` because
tungstenite's `connect` follows up to 3 redirects and copies every header to
the `Location` target (`wss` to `ws` included), which a browser never does. tungstenite fails a handshake whose server chose none of
the offered protocols, where a browser opens; pinned in
`rinch-ws/tests/it/subprotocols_1773.rs`. Web pins: `web_subprotocols_1773.rs`,
whose live half runs only when built with `RINCH_WS_TEST_URL` (CI sets none).

`WsHandle::drop` unregisters the connection's callbacks from the thread-local
`HANDLERS` table with `try_with`, and drops them after the borrow ends (#1952).
A handle kept in an app's own `thread_local!`, or captured by another
connection's callback (which `HANDLERS` itself drops as it is destroyed), is
dropped during thread-local teardown with the table already gone; `with`
panicked there, and a panic in a TLS destructor aborts the process on exit.
Dropping the callbacks inside the borrow made the second shape panic outside
exit too: the captured handle's own drop re-borrowed the table. Pins:
`rinch-ws/tests/it/drop_at_exit_1952.rs` (the app-local shape, the forced
table-teardown shape, and the ordinary nested drop).

## Background workers (`rinch::worker`, #1772)

Feature `worker` (off by default). `crates/rinch/src/worker/`: `mod.rs` is the
platform-neutral half, `native.rs` and `web.rs` the backends. A `Worker` is an
`Rc<Inner>` listed in a UI-thread-local `WORKERS` map (id → type-erased
receiver); a backend hands the UI thread a `Raw` (`Reply` bytes, a recoverable
`Error`, or `Failed`, which ends the worker) and `deliver(id, raw)` finds the
receiver, or drops the event when the worker has ended. The receiver decodes
(`WorkerMessage::from_bytes`) and calls the `on_event` callback — in `batch`,
under the callback's owner (or `unowned`) and `CallbackFrame`, dropped once
its owner is dead — or queues it for `next()` and wakes the waiting task.
`spawn` registers one `on_cleanup` that ends the worker (unmount), and `Drop`
ends it too. A callback found with a dead owner is taken and sets
`discarding`, which drops later events (instead of queueing them for a `next`
nobody may call) until the next `on_event`. `next()` keeps a list of wakers,
all woken per event. `Worker::spawn` inside a worker (`is_worker()`) returns an
already-ended worker holding one `Error`: on the web the app's start function
re-runs in every instance and would otherwise spawn itself recursively. A
worker thread and a worker instance call `rinch_core::task::__enter_worker_context`
(desktop: at thread start; web: in `__rinch_worker_run`), after which
`spawn_local`, `set_timeout` and `set_interval` panic (`refuse_in_worker`) — nothing drives
tasks or timers there (on the desktop the task table and timer queue are the
UI thread's; a web worker instance has no `window`, so even an
`install_web_runtime` the app's start function re-runs there schedules
nothing).
A startup failure on the web is reported from a `queueMicrotask`, not a rinch
task: before the web runtime is installed (the first mount, a
`RinchContext`, or `install_web_runtime`) no task scheduler is installed. Ending unlists the id first, so a reply already on its way is
dropped on the UI side whatever the backend does.

**Desktop**: one thread per worker (`rinch-worker-<id>`), an `mpsc` channel in,
`dispatch_main_callback` out — so replies arrive where `Signal::send`'s do, in
order. The handler runs under `catch_unwind`; a panic posts `Failed` and ends
the thread. `terminate` sets a shared `AtomicBool` (read by
`Replies::is_terminated` and checked before each message and each reply) and
drops the sender: cooperative, the running handler is not interrupted. Messages
go through bytes here too (Joe's decision, recorded on #1772), so a lossy codec
fails on both backends.

**Web**: shared memory is not available — `+atomics` needs `-Z build-std`, i.e.
nightly (measured on 1.99.0: `rust-lld: --shared-memory is disallowed by std …
not compiled with 'atomics'`) — so each worker is a second instance of the app's
own module. The UI creates a module `Worker` from a `blob:` loader (`LOADER`,
one URL per page, never revoked) and posts `{glue, module, shim, handler}`:
`glue` is `import.meta.url` read through a `js_namespace = ["import", "meta"]`
static (so the glue must be an ES module, `--target web`), `module` is
`wasm_bindgen::module()` (the compiled module, structured-cloned), and `shim` /
`handler` are `fn` addresses. The loader `import()`s the glue and instantiates
the module — which runs the app's start function; `rinch_web::mount` and
`mount_with_menu_bar` return when there is no document (`page_document()`) —
and calls the exported `__rinch_worker_run(shim, handler, bytes)` per message,
queuing those that arrive before the instance is up. `__rinch_worker_run` turns
the addresses back into `fn`s (`fn_at`, the one `unsafe`: the instances are the
same module and share one function table) and the monomorphised `run_shim`
decodes and calls the handler. Bytes travel as transferred `ArrayBuffer`s; a
decode failure posts `{rinchError}`, a thrown call (a panic traps the instance)
or a failed start posts `{rinchFailed}` and closes the worker, and the worker's
`error` event (the loader itself refused, e.g. by a CSP without `blob:`) is
`Failed` too. `terminate` is `Worker.terminate()`: Firefox stops a busy
worker at once, Chrome after its ~2 s forcible-termination delay (measured: a
1.5 s busy loop runs to its end, a 5 s one does not). Pins:
`crates/rinch/tests/main_thread/worker_1772.rs` (desktop), `crates/rinch-web/tests/it/document/worker_1772.rs`
(Chrome 155 and Firefox 155; a `BroadcastChannel` shows whether a terminated
handler reached its end), `crates/rinch-web/tests/it/document/worker_start_failure_1772.rs`
(a failed start before any mount). CI runs the desktop file through its own
line in the feature-gated step (`[[test]] required-features = ["worker"]`).

## App callbacks run untracked (#285, #931, #943)

Moved from `CLAUDE.md` on 2026-12-17, when that file was cut to the 8 KB limit (`~/.claude/rules/context-files.md`); a code comment or test that cites one of these CLAUDE.md section names means the section here.

**Every app-callback `invoke` runs untracked** (`Callback`, `ValueCallback`,
`InputCallback`, `FileDropCallback`, `ScrollCallback`; issue #285): called from
inside a component's own effect, the handler's signal reads subscribe no effect
at any nesting depth (`reactive::untracked_handler`; since #3047 plain
`untracked` hides every observer too, as each effect run and memo recompute is
its own tracking frame).
Batching and flushing are unchanged. So `onchange.invoke(v)` in a coordinating
effect needs no hand-written `untracked`. **The other synchronously-run app
callbacks go through the same function** (issue #931): the editor's `Hook::invoke`
(`on_change`/`on_selection_change`/`on_caret_moved`/`on_key`) and its
`on_link_click`/`on_link_hover`; the child observers (`dom::late_child::notify`,
reached from inside every `for`/`if`/component-re-render effect); the selection
and selection-sync callbacks; `dispatch_dismiss`; `Drag::cancel`'s `on_cancel`
(which #942's superseding `Drag::start` also reaches); and the keyboard and paste
interceptors (`dispatch_keyboard_event` / `dispatch_paste_event` are public).
`rinch_core::untracked_handler` is public for any new slot that stores an app's
callback — use it there, not `untracked`. Not wrapped, because nothing reaches
them from inside an effect: the focus-registry callbacks and menu callbacks
(both `pub(crate)`, run by the runtime from events or the deferred focus work),
and Drag's `on_move`/`on_end` (pointer events). **Editor plugin code runs
untracked too** (issue #943), by a different route: `EditorHandle`'s core guards
(`CoreGuard`, `CoreMutGuard`) hold a `rinch_core::reactive::suspend_tracking()`
guard — `untracked_handler` as a value — for as long as the core is borrowed, so
`Plugin::apply`, `init_state`, `decorations` (the view's diff), `handle_paste`, a
plugin's command (`command` and `can_run` alike) and an input rule are untracked
wherever the handle itself runs them, including through `add_plugin`, a load and
`collab_receive`; the two constructors wrap `EditorState::create` and the first
projection in `untracked_handler`. A new internal site under the guard needs
nothing. The collaboration `outbound` sink runs under the same guard and wraps
itself in `untracked_handler` as well (#948). Deliberately **not** untracked: the
`EditorHandle::update` `build` closure, the caller's own code — `dispatch_inner`
lifts the suspension for that closure alone, so plugin code *it* calls
(`update(|s| { s.apply(..); … })`) is tracked as the caller's. The guard type
`TrackingSuspended` is `!Send`/`!Sync`: the tracking state it releases is thread-local.
