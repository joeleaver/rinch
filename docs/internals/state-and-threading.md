# State, batching and threading

Read this page when your task touches: Signal/Memo/stores, event-handler batches, effect flushing, cross-thread dispatch.

Running the interface on a thread other than the event loop's (#3893): `app-and-windows.md`, "The interface thread"; design: `docs/design/interface-threads.md`.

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
`rinch_core::suppress_effect_flush()`. An embed host's `RinchContext::update()` steps
out of the open batch altogether (`outside_batch`, #3962; `game-engine.md` "Embed API"). **Library code that touches the DOM while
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
pending `setTimeout` handle and `clearTimeout`s it. A backend installed
with plain `set_timer_backend` (the tests' manual backends, a WASI guest's) has
no cancel, so its wake still comes and no-ops. The test harness's virtual clock
drops a cleared timer too. Not covered: a timeout that is never cleared but
whose component unmounted still wakes at its deadline, where the resume drops
it. Pins: `timer::tests::cleared_timers_2832` (a private scheduler per test,
counting the thread's deadline wakes and its posts to the main thread).

### The web runtime without a root (#1956)

The browser's three scheduling halves live in `rinch/src/web_runtime/`
(wasm32 only): the `setTimeout` timer backend (`set_timer_backend_with_cancel`),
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

**None of them names `window`** (#3896): `web_runtime/global.rs` binds the
browser's functions with no object, so JavaScript finds them on the global scope
the code runs in, a page's or a web worker's. A shared or service worker has no
`requestAnimationFrame`, so an every-frame poll drains there on a 16 ms timeout. A
fourth caller, `install_worker_scheduling`, is under "Background workers".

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
desktop shell, the Android loop and embed all use one mechanism; each interface
thread has a queue of its own in it (below). **Only an interface thread drains**
(#2637): a drain on any other thread — an embedded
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

### Interface threads (#2778, #3201, #3895)

An **interface thread** (in the code also "host thread", `mark_host_thread`) is
one that lays out interfaces and drains its own queue: the desktop or Android
loop's thread, the thread of a `RinchContext`, a `TestApp`'s test thread. A
process may have several, and each has its own signals, queue, timers, wakes and
answers. Nothing requires one to be the event loop's thread. One of them is the
**main** interface thread, which gets the work that names no thread.

**What `run_on_main_thread` means, and why.** Called on an interface thread it
runs its closure there (`rinch::run_on_main_thread` queues it there); called on
any other thread it goes to the main one. A queued closure's thread is settled
when it is queued, never by who drains first:

| Queued by | For |
|---|---|
| `Signal::send` / `update_send`, from anywhere | the interface thread that made the signal |
| `HostThread::run`, from anywhere | the thread the `HostThread` was taken on |
| a closure queued on an interface thread | that thread |
| a closure queued by a native `rinch::worker` (its handler, tasks, timers), unless its thread is an interface thread too | the interface thread that made the worker (#3908) |
| a closure queued on any other thread | the main interface thread |

The alternative was to have a worker remember the interface thread that started
it. Nothing can do that in general: a `std::thread::spawn`, a tokio pool or a
library's callback thread does not say who started it, and a pool thread serves
several. A guess that is right for `spawn` and wrong for a pool is worse than a
fixed answer (a `rinch::worker` is the exception: rinch started its thread and knows
who made it), so a worker that answers another thread names it, with a
`HostThread` or a signal. With one interface thread the two readings are the
same, so such an app behaves as it did.

- **Who is main.** The app's own runtime takes the role whatever came before
  (`claim_main_thread`: `App::run`, Android). A `RinchContext` takes it only if
  nobody has it (`register_main_thread`), so a context made first on its own
  thread hands it to the window that starts later, and keeps its own work: that
  was addressed to the thread, not to the role. A main thread that ends gives the
  role up, before its queue closes; what names no thread then waits (`UNOWNED`)
  for the next main one, or for any interface thread's drain while there is none.
  A thread is an interface thread from its host's start: what `main()` queues (a
  timer, a `spawn_local`) before `App::run` names no thread, so it goes to a
  context that already runs elsewhere. Do that work in the root component.
- **A signal belongs to the thread that made it.** Each thread takes a tag at its
  first signal (`TAG_POOL`) and every id in its store is `tag << 24 | slot`
  (`SignalStore::tag_bits`, `signal_owner`), so two threads' ids never alias. The
  generation keeps its 32 bits (`tests/it/stale_handle_wrap_2780.rs`), and a tag
  is reused with the ended thread's generation counter. One thread holds at most
  2^24 live signals. Past 255 live tagged threads a thread goes untagged and
  cannot be an interface thread (an error is logged). Memos carry the same tag.
- **Wrong-thread use panics.** `set`, `update` and `set_if_changed` on another
  live interface thread's signal panic and name `send`/`update_send`; until #3895
  they warned and dropped the write. A read panics, saying the signal was made on
  another thread. A write to the signal of a thread that has ended, or that is no
  interface thread, is still dropped with a warning (#2889): there is no thread
  the write could have gone to, and teardown order must not decide a panic.
- **Queues** (`reactive/main_thread/inbox.rs`). One lock-free stack per tag: a
  push is a compare-and-swap, a drain takes the whole list. So a thread that is
  held delays no other, and nothing blocks where the browser's main thread may
  not (the dispatcher and timer-backend slots are lock-free too, `fn_slot.rs`).
  An entry has a process-wide order number, so the main thread runs what named it
  and what named nobody in the order they were queued.
- **Wakes** (`host_wake.rs`). The cross-thread dispatcher is the main thread's
  alone: only what is for that thread goes through it, so a busy context never
  wakes the window's loop. Another interface thread is woken by the wakers it
  added (`add_host_waker`, `RinchContext::set_waker`). A waker is called at most
  once until the thread looks in its queue again (`drain_main_callbacks`, or
  `main_callbacks_pending`, which `needs_update` asks); that arms it *before*
  looking, so a closure queued meanwhile is either seen or wakes again. Frames of a
  `RenderSurface` call the wakers without queueing (`HostThread::call_wakers`).
- **When an interface thread ends** (`end_host`, from its signal store's drop):
  it gives up the main role, then its queue closes in one swap. What was queued
  is dropped unrun on the ending thread, outside any lock (#3394); what is sent
  later is refused and dropped with a warning (#3201, #3421). Its parked callbacks
  and timers are thread-local and go with it, and a scheduled timer that comes due
  finds the thread gone and is skipped. A load, a request or a worker still
  running finishes; its answer is dropped, unless another document waits for the
  same picture. Each interface thread has a serial no other shares, checked with
  the tag, so a thread that takes a reused tag never gets the ended one's work.
- **`HostThread`** (`reactive/host_thread.rs`) is `Copy + Send`. rinch's own
  answers use one taken where the work started: timers, `spawn_local` wakes,
  `rinch_http`, `rinch_ws`, `rinch::worker`, clipboard reads, dropped files, file
  dialogs, spellcheck, picture loads. **New code that answers from a worker does
  the same**; `run_on_main_thread` there is a bug on a context's thread.
  `rinch_http` and `rinch-rtc`'s peers, tracks and device events take a `Home`
  instead, which names a worker's loop as well (`rtc.md`, "Which thread answers").
- **Process-wide changes** (the system's colour scheme, reduced motion, newly
  installed fonts, a word added to the dictionary) go to every interface thread:
  `HostThread::run_on_all`, or `run_on_others` where the calling thread applied
  it at once (the event loop's `ThemeChanged`).
- **Registries.** The thread-local ones keyed by bare node id cannot collide
  *between* threads, having a copy per thread; between contexts on one thread they
  are keyed by `doc_key` as before (#134). The process-wide ones are keyed by
  numbers from process-wide counters: `doc_key` (picture loads, reloads), surface
  ids, timer ids. A picture's load is shared by every document that names it, and
  each document's own thread is woken (`LiveDocument::home`).
- **Font defaults** are the thread's own, taken from the process's when a thread
  first lays out. `App::font_defaults` and `rinch::font::set_font_defaults` set
  both (`set_process_font_defaults`); a `TestApp` or `rinch_dom`'s
  `set_font_defaults` sets the thread's only.

**What stays on the main interface thread:** the window's own services, whose
callbacks are kept there: menus, the tray, hotkeys, notifications, activation
tokens, and `post_remote_delta`. Use them from that thread.

**For an interface in a web worker** (not built; the browser services it needs,
timers, tasks, HTTP and storage, work there since #3896): the context's `update`
is one step that returns, timers there fire on the thread that armed them, and
nothing above waits. The picture store, a surface's frame and the image-scheme
table still use mutexes, never contended while a page has one thread or its
workers have memory of their own. With shared memory a contended one throws on
Chrome's page and stalls Firefox's, and a worker's sends and frames don't reach
the page: `web-shared-memory.md`.

What an app with one interface thread pays: a `send` reads two atomics more and
allocates one queue entry; a surface's frame tries an empty waker slot. Pins:
`rinch-core/tests/interface_threads_3895.rs` (routing, wakes, thread exit, the
single-thread order), `rinch/tests/interface_threads_3895.rs` (a window's thread
and a context's, end to end), `rinch-core/tests/it/host_threads_2778.rs`,
`main_thread::ended_host_tests`, `rinch/tests/it/testing_host_thread_3201.rs`,
`rinch/tests/testing_parallel_send_registered_2778.rs`.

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
own refused; the worker follows no redirect, where tungstenite's `connect` follows up to 3
and copies every header to the `Location` target (`wss` to `ws` included),
which a browser never does. tungstenite fails a handshake whose server chose none of
the offered protocols, where a browser opens; pinned in
`rinch-ws/tests/it/subprotocols_1773.rs`. Web pins: `web_subprotocols_1773.rs`,
whose live half runs only when built with `RINCH_WS_TEST_URL` (CI sets none).

The native connection is made in `rinch-ws/src/native/net.rs`, not by
tungstenite's `connect`: TLS names its crypto provider there (#3940,
`dependencies.md`, "TLS and its crypto provider"), and the TCP stream is wrapped
in `Steady`, which makes a read or write that a signal interrupted again
(#3884). Such a read used to end the connection as a protocol error. It takes no
signal handler: on Linux a socket read with a time limit, which the worker's
50 ms polls are, is interrupted whenever the process is stopped and goes on
(Ctrl+Z, a debugger, a frozen container). While it polls, a read that has lasted its 50
ms already returns as if nothing had come, so that signals without end do not
keep queued sends waiting. Pins: `rinch-ws/src/native/tests.rs`,
`rinch-ws/tests/it/interrupted_3884.rs` (a child process, stopped and let go on).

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
re-runs in every instance and would otherwise spawn itself recursively.
A startup failure on the web is reported from a `queueMicrotask`, not a rinch
task: before the web runtime is installed (the first mount, a
`RinchContext`, or `install_web_runtime`) no task scheduler is installed. Ending unlists the id first, so a reply already on its way is
dropped on the UI side whatever the backend does.

**Desktop**: one thread per worker (`rinch-worker-<id>`) running a `WorkerLoop`
(`rinch-core/src/worker_loop.rs`): one mutex-guarded queue in, the maker's
callback queue out (`HostThread::run`), so replies arrive where `Signal::send`'s
do, in order. The loop runs under `catch_unwind`; a panic posts `Failed` and ends
the thread. `terminate` closes the loop, which drops what is queued and silences
replies (`Replies::is_terminated`), and joins nothing: cooperative, the running
handler is not interrupted. Messages go through bytes here too (Joe's decision,
recorded on #1772), so a lossy codec fails on both backends.

**Tasks and timers on the desktop (#3908).** They use the task table, the parked
callbacks and the `rinch-timer` thread every other thread uses. Only where a poll
or a due timer is *sent* differs: a `Home` is a `HostThread` or a `WorkerLoop`,
taken where the task or timer starts. The rules:

- **The thread is not an interface thread.** That would make `run_on_main_thread`
  run on the worker, and cost every worker a thread tag and a signal store.
  Instead `queue::Target::of` asks `worker_loop::maker()` for a closure that names
  no thread, and `run_on_main_thread` never runs inline there, even with no main
  thread registered (a `TestApp`).
- **No polling, no deadlines in the loop.** It waits on its condition variable
  alone; the timer thread posts to it. A worker with no timer or task sleeps until
  the next message, and one that never sets a timer starts no timer thread.
- **Order.** Messages and due timers share one FIFO, so neither starves the other;
  woken tasks are polled before the next of either, as a browser's microtasks
  are. A task that wakes itself without end therefore holds up both, as on the web.
  `close` is looked at before each step, so even that one can be ended.
- **The end.** `drop_pending` aborts the tasks and withdraws the timers on the
  worker's thread, after the loop has closed and before thread-local teardown (where
  the task table forgets its futures). What a drop starts is dropped too, for a
  bounded number of rounds.
- **An installed timer, yield or task backend is the main thread's**, and is passed
  over on a worker's thread.
- **Requests** (`rinch_http::fetch`, `fetch_async`) park their callback with
  `park_answer`, which takes a `Home`: the loop resumes it as a turn
  (`Work::Answer`). `rinch-rtc` sends its events to a `Home` too, so a peer made in
  a handler lives there. `HostThread` was not made to name a worker: it is public, and
  one taken in a handler means "the interface thread" to those who use it so.
- **What answers through a `HostThread`** taken in the handler (`rinch_ws`, a
  caller's own `park_main_callback`) therefore does not come back to a worker.
  `park_main_callback` says so (`report_unanswered_in_worker`): a panic in a debug
  build, one logged error in a release build, which must not end a worker over a
  lost callback. What answers through a task's waker alone (`fetch_stream`,
  `rinch_storage`) works. A surface worker's thread has no such loop: it refuses
  tasks and timers (`refuse_undriven`), and reports a `fetch` the same way.
- **Blocking on a `sleep`** in a handler would wait for good, as the loop cannot
  fire its timer. A `sleep` first polled on a worker by no task panics
  (`refuse_blocked_sleep`). A `block_on` of one inside a task, or of a
  `fetch_async`, is not noticed.
- **A `RinchContext` made in a handler** makes the thread an interface thread too.
  `Home::current` then tells the two apart by where the work is started. Under a
  `CallbackFrame` (a context root or a document is current), or inside `update()` or
  `scene()` (`InContext`: a closure another thread sent, a poll's source and a
  render callback have no frame), it is the context's: it goes to the inbox and runs in an `update()` alone. Anything else
  is the handler's: it goes to the loop and runs between messages alone. It must not
  run in an `update()` as well, for the sake of a handler that never returns: the
  caller holds the context there, so a timer that borrows it (`HUD.with_borrow_mut(..)`)
  would panic and end the worker, now and then, by timing. `maker()` is `None` on
  such a thread, so `rinch_core::run_on_main_thread` runs inline there, as on any
  interface thread (the desktop's `rinch::run_on_main_thread` queues for the next
  `update()`). The thread stays an interface thread once the context is dropped:
  the loop's work goes on, but its inbox waits for an `update()` of another context,
  and is dropped with the thread.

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
`Failed` too. The loader listens to its own `error` event as well, for a panic in
a timer or task a handler left (below): it closes the worker there and then, so
nothing more runs in the trapped instance while the page hears of it. `terminate`
is `Worker.terminate()`: Firefox stops a busy worker at once, Chrome after its
~2 s forcible-termination delay (measured: a 1.5 s busy loop runs to its end, a
5 s one does not). Pins:
`crates/rinch/tests/main_thread/worker_1772.rs` and `worker_tasks_3908.rs` (desktop), `crates/rinch-web/tests/it/document/worker_1772.rs`
(Chrome 155 and Firefox 155; a `BroadcastChannel` shows whether a terminated
handler reached its end), `crates/rinch-web/tests/it/document/worker_start_failure_1772.rs`
(a failed start before any mount). CI runs the desktop files through their own
line in the feature-gated step (`[[test]] required-features = ["worker"]`).

**Browser services in a web worker (#3896).** `__rinch_worker_run` calls
`install_worker_scheduling` before the first message: the timer, yield and task
backends, not the poll drain (an app that polls signals there calls
`install_web_runtime`). It installs the scheduler with
`task::set_scheduler_for_new_tasks`, which leaves waiting tasks waiting: the
app's start function has run in the instance, its mount returned early, and a task
it spawned for the page must not run once more in every worker. For the same
reason `install_web_runtime` does nothing in an instance before its first message
(`starting_a_worker`, which reads the loader's mark, below): a page with no root
calls it in its start function, and the timers armed there are the page's.
`rinch-http` and `rinch-storage` read the mark too and answer with an error until
then, since `fetch` runs on wasm-bindgen's own task queue: a POST in the start
function would otherwise be sent again by every worker.

That queue is microtasks, and so is what follows the loader's `await init`: a
message already waiting could run, and set `started`, before a request the start
function had made was looked at. So the loader waits for a browser task
(`setTimeout`) between `init` and the first message. Every microtask has run by
then, so an `async` start function has got as far as its first wait for the
browser. After such a wait (a timer, a response) its code may resume when messages
are being handled, and nothing tells it from what a handler left behind: it is not
refused, and an app leaves it out with `is_worker()`.

- **HTTP** (`rinch-http/src/wasm.rs`) takes `fetch` from the global scope. The
  loader leaves `self.__rinchWorkerScope = { base, started }`: the page's
  `document.baseURI`, and whether a message has come (`mark_started`).
  `absolute_url` resolves against `base`: the worker's own is its `blob:` URL,
  against which no relative URL resolves. The loader, `rinch-http`,
  `rinch-storage` and `web_runtime` agree on that name; the crates share no code.
- **`fetch_stream`** is in `rinch-http/src/stream.rs`, a backend per target.
  Web: a `ReadableStreamDefaultReader`, and an `AbortController` aborted by a
  drop. The pending read lives in the body, not in `chunk`'s future, so a dropped
  `chunk` loses nothing. Native: a thread per request and a queue of four pieces
  of 64 KiB; the thread waits for room, never the reader's thread, and the waker
  is called outside the lock. The end is told by a drop guard, so a panic there is
  an error and not a wait for ever. What a drop does to the connection: the table
  at the end of this section.
- **A request's limits** (#3937: `redirects`, `timeout`, `max_response_bytes`,
  `public_addresses_only`). Natively every request takes
  the same path, with limits or without. `public_addresses_only` is a security
  boundary: read `rinch-http/src/address.rs` and `src/native/dial.rs` whole
  before changing either, and `ureq`'s changes before raising the end of its
  version range (both rest on `ureq::unversioned`). Run the crate's tests with
  the first and the last version of the range (`cargo update -p ureq --precise
  …`). TLS names its crypto provider: `dependencies.md`, "TLS and its crypto
  provider".
  - *Native*, `src/native/exchange.rs`: redirects are followed there, one `ureq`
    request per step (the agents have `max_redirects(0)`), on the same agents,
    so the cookies are shared (a jar cannot be copied: it does not tell a
    cookie's host). Each address is parsed first, because `ureq`'s jar panics on
    one that `url` refuses (`http://1.2.3.256/`, #3941). Left to `ureq`, a
    `Location` could not be: it reads the next address's cookies before it calls
    our resolver or connector, and its middleware runs once, not per redirect.
    A `Location` may hold raw bytes: those outside ASCII are percent-encoded,
    UTF-8 or not, as Chrome does. An empty one, or only a fragment, is the same
    address again (the Fetch standard; Chrome takes an empty one for an answer).
    What is wrong with it is `Network`, never `InvalidRequest`.
    The body of a redirect is read if it is short (16 KiB and half a second at
    most, `dial::until`), so that its connection is used again. A request gets settings of its own only if it needs them: one
    that has them does not keep its TLS session for the next.
  - *What a request without `timeout` has* (#3889, `Patience` in `times.rs`): 30
    seconds to look a name up, 30 to connect, 300 for each wait after that, and
    no total; no size limit either (#3885: `Body::read_to_vec` stops at 10 MB,
    `into_reader` does not). `ureq` gets no time limit of its own. Its
    `timeout_per_read` is missing in 3.2 to 3.4, and setting it per request
    makes the request "request level", which `dial.rs` took for lost limits. TLS
    counts as connecting: `Connected`, outside the TLS layer, ends that time
    with the first thing sent, because `ureq` 3.2 begins the handshake only
    then. The errors are `Network` before the head and `Body` after, never
    `TimedOut`. "Sent" is what the system has taken: the last of an upload may
    still be on its way when the wait for the answer begins.
  - *An upload that stops.* A Unix `write` with `SO_SNDTIMEO` takes what there is
    room for, waits its whole limit for the rest, and answers with the part it
    took; the next one does the same once more, since a waiting writer is
    woken only when a third of the buffer is free. Taking such an answer for
    progress made 300 seconds 900. So a write waits a twentieth of the silence
    (`LOOKS`) and the silence is counted in `OwnStream`. `poll` would not do: it
    too reports room only from a third on, and so would end an upload that still
    moves. On Windows a send waits for all of it and its connection is of no use
    after a timeout, so there it has the whole silence at once. A silence is
    remembered (`silent`): `rustls` tries a failed write again and tells
    nobody of the first.
  - `dial.rs` is the agent's resolver and connector. A thread-local says how the
    request running on this thread connects (`Agent::run` resolves and connects
    on its caller's thread); a request without it fails, since its limits were
    lost. Every TCP connection is our own (`OwnTcp`, `OwnStream`). With a time
    limit each read and write waits until an absolute deadline, where `ureq`
    passes a span that TLS starts anew for every read. For public addresses
    only, the check stands right before the connect, on the address connected
    to. With either, the connection never enters the pool, nor is one taken from
    it (`max_idle_age(0)`, `is_open() == false`; `ureq` drops the idle
    connections to that host it passes over, so the next ordinary request makes
    a new one).
  - A public address of this machine, or in its own IPv6 /64, is refused as
    well (`is_nearby`): connecting a UDP socket, which sends nothing, tells the
    source address the system would use. No answer means no connection. An IPv4
    address inside the IPv6 one (`ipv4_inside`) is asked about as well; there
    "no route" means yes, since a machine has a way to its own addresses.
  - The name lookup runs on a helper thread, left behind at the deadline.
  - Dropping a stream ends any request's wait (`interrupt.rs`): the
    lookup's by a message, and on the connection, TLS included, by
    `shutdown`. A connect in progress cannot be ended: it stops after its 30
    seconds, at the deadline, or when the system gives up (about two minutes on
    Linux), and the thread with it. A pooled connection serves one request after
    another, so `Socket` counts its users: a stream that is over and dropped
    late must not shut down the request that has the connection now.
  - `test_net.rs` gives the unit tests names and public addresses. It is
    `cfg(test)` of this crate, so no app's build can have it.
  - *Web*, `src/wasm/limits.rs`: any limit takes the streaming path. Redirects
    use `redirect: "manual"`, whose answer has the type `opaqueredirect`;
    `"error"` fails like any network error. The time limit is a `setTimeout`
    that aborts and leaves a flag, so its `AbortError` is not taken for another; the
    clock is asked too whenever a piece arrives, since a page in the background
    has its timers held back.
- **Storage** stays IndexedDB. It is the only storage a worker has that the page
  shares, a transaction is atomic across both, and a failed write is an error;
  `localStorage` is missing in workers and blocks the page. The `Settle` future
  detaches its event handlers on drop: an event reaching a dropped closure
  throws, and an uncaught error ends a worker.
- **The end.** `Worker.terminate()` and `close()` discard the instance's timers,
  microtasks and requests, so rinch keeps no list. No destructor runs.
- **Shared memory** (`+atomics`): each thread has its own tables, timers and
  scheduler (thread-locals), and none of this takes a lock. Not covered: a task
  woken from *another* wasm thread runs the waking thread's scheduler, which
  looks for the task in the wrong table (#3907).

Pins: `rinch-web/tests/it/document/worker_services_3896.rs` and
`worker_start_tasks_3896.rs` (the real loader, on glue given an `async` start
function), `rinch-storage/tests/idb_worker.rs`,
`rinch-http/tests/it/stream_3896.rs`; the limits in
`rinch-http/tests/it/limits_3937.rs`, `src/native/tests.rs`, what a request
without them has in `src/native/tests/defaults.rs` (short waits through
`test_net::set_patience`),
`src/address/tests.rs` and `rinch-web/tests/it/document/http_limits_3937.rs`.

**Dropping a native `fetch_stream`** (`rinch-http/src/native/socket.rs`, #3969) has
to end the thread's wait, tell a server that waits for room, and leave what was
already sent on its way. A close tells the server if something is unread (it is
then a reset, which also discards what is on its way) or if the server knows of
the room there is. Once the receiving half is shut down, Linux announces no room
that a read makes. macOS and the BSDs discard the input and shrink the buffer to
nothing, so they announce none, except that macOS may let the buffer grow again, by
16 segments. Windows does announce it, but there input that meets a receiving half
shut down resets the connection at once. So nothing is read after that, and that
half is shut down only when there is nothing to read.

| The thread is | The socket holds | A drop |
|---|---|---|
| looking up a name | (none yet) | ends the wait |
| connecting | (none yet) | the connect goes on until its time is up, then closes with nothing sent |
| sending | anything | shuts down sending: the wait ends |
| waiting for input | nothing | shuts down both halves: the wait ends, and what comes later is answered with a reset |
| waiting for input | input, or its end | shuts down sending; the thread wakes by itself and takes nothing |
| between two reads, or at a full queue | anything | shuts down sending; the next read is refused |
| done with it (pooled, or serving another request) | anything | does nothing |

Where only the sending half was shut down, the close first reads what came, up to
512 KiB, without waiting; past that it is a reset (on FreeBSD the system discards
it and announces the room).

On Windows no shutdown ends a wait by itself, neither to send nor for input:
`CancelIoEx` does, right after it (`end_wait`, #3977). The order matters. Nothing can
begin to wait after the shutdown, and the cancel finds what began before. The socket
stays open through both, so its handle cannot be another's by then. An upload cut
by that was still being sent, so it was unfinished either way.

Run on Linux, macOS 15 and Windows Server 2025 (#3972, #3977; no CI runs these
tests on the last two). On Windows both halves were once shut down at any time,
with no cancel. That cut up to a quarter of the HTTP uploads whose answer was dropped
at its head, and a request to a server that neither read nor answered went on
until the server moved. The Unix rule without the cancel is worse: with both sides
waiting to send, a drop took the whole 300 seconds of silence. The BSDs have not been
run: the flush, the
window and the close of FreeBSD, and the first two of NetBSD and OpenBSD, are as
described in their sources. macOS shows the fault only with a server that asks for
room without sending a byte, as Linux does; one on the same Mac hears at once with
either rule, so no test there can fail for it. With such a server, blocked, and both
halves shut down, 2100 drops took up to 60 s, and 40 of 40 took 60 s where the
buffer may not grow (`net.inet.tcp.doautorcvbuf=0`); with the rule above, 740 took
at most 0.6 s, and those 40 at most 1.3 s.

Nothing guarantees that an upload arrives after a drop: whatever the server sends
once the connection is closed is answered with a reset, which discards the rest of
it.

## After a panic on the web (#4004)

On wasm32 a panic is a trap: the frames go without a destructor, and the page's next event
runs in the same instance with everything still held: the open batch, the running effect's
borrow, the owner stack, a button's "in flight" mark.

**The rule: once no JavaScript is on the stack no rinch frame is alive, so whatever is still
held is a leftover, and all of it goes back to its ground state.** `rinch_core::leftovers`
installs a panic hook (in front of the one there) and listeners for the page's `error` and
`unhandledrejection`; each queues one microtask, which the browser runs exactly when the
stack is empty and before the next event. Consequences:

- An app's handler that dispatches an event itself is on the stack, so nothing of it is
  reset, even when a listener inside panicked. A check at each entry could not tell the two
  apart; `attempt` around each entry could, and would cost every event a trip through
  JavaScript. This costs nothing until something fails.
- Until the stack is empty the leftovers are there: code that goes on in the same turn
  (after a nested dispatch) and needs the state right uses `attempt`.
- After the reset an empty batch runs the effects left queued, so what a handler wrote
  before it panicked shows. If one of those panics, the next reset does not flush: the
  rest wait for the next event, as on the desktop, and it cannot go round for ever.
- **Memory safety comes before recovery.** A `sort_by` cut in its comparison leaves an
  element in the slice twice, and using *or dropping* that frees it twice, from safe code.
  Two rules, sound by construction:
  1. *Only what was lent by `&` is handed out again*, as `&` changes something only through
     a cell, which its own cut borrow keeps shut. So: a value that was being read, a closure
     known to be `Fn`. What was lent by `&mut` (`update`, an `FnMut`) stays shut.
  2. *Nothing that was in use is ever dropped or freed*: `StackEmpty::release` leaks the
     `Rc` that owns the cell, and what replaces the value asks its `Scar` and forgets the
     old one.
- **`Fn` is found by type**, with the public API still taking any `FnMut`:
  `rinch_core::__holds!(F: Fn())` (`leftovers/probe.rs`) asks through `Iterator::fuse`,
  whose contract makes a wrong "yes" impossible; a standard library that stopped
  specialising it would only answer "no", and a native and a browser test would fail.
  A closure *literal* passed to a parameter bounded by `FnMut` gets that kind from the
  bound and is never `Fn`; one passed through an unbounded function, or bound with `let`,
  has the kind of its body. So `rsx!` wraps its closures in `leftovers::own_kind`, and
  rinch's own effects use `leftovers::runs_again`, which requires `Fn`: write
  `Effect::new(runs_again(move || …))` in rinch's crates, never the bare literal.
  "Owns nothing to drop" is not a rule: an array of `&'static mut T` needs no drop, and
  half sorted it holds one of them twice.
- **What `rsx!` generates must stay `Fn`** when the user's expression is: state it keeps
  between runs (`StyleProp`, the last classes) lies in a `RefCell`, borrowed only while no
  app code runs. The same for a component's own effects: a `Cell`, not a `let mut`.
- What recovers: the effects of `rsx!` and of rinch's components, an app's effects, polls
  and render/resize callbacks that were bound with `let` and are `Fn`, memos, event
  handlers, read signals. What has ended: an app's closure literals and every `FnMut`
  (logged once), signals cut in `update`. A signal cut in a read refuses `update` until it is `set`, unless its type
  is `RefUnwindSafe`; the one hole left is an app's `Mutex` cut while it was locked inside
  such a value (a trap does not poison it).
- **A list holds no borrow and no half-made state across a row's view.** `for_each_dom`
  marks the pass (`placing`) and rebuilds every row after a cut one; `virtual_list` takes
  its state out for the pass, so a cut one has none and starts anew.
- A flag that is up during a call and has no reset of its own can hold `leftovers::resets()`
  instead of `true` (the colour picker's `Window`).
- An `error` event that shows it did not come through wasm (a "ResizeObserver loop" report,
  a stack without a wasm frame) starts no reset. A reset step that is itself cut is passed
  over, and the reset goes on in the next microtask.
- The rule needs wasm stacks that are never suspended: JavaScript Promise Integration would
  leave frames alive with nothing on the stack.
- An editor has its own condition: `editor.md`, "usable again only if it was planning".

**New state held for the length of a call into app code** (a thread-local mark, a depth, a
borrow) gets a line in its module's `reset_leftovers`: listed in `leftovers::CORE` in
rinch-core, registered with `leftovers::on_reset` in other crates (rinch: the render
surfaces and the polls; rinch-web: the gesture, the root being built; rinch-editor-view: the
editors). A reset calls no app code, a `Drop` included.

Not covered: a `rinch::worker` instance (a panic ends it), an app's own `RefCell`s, memory
the cut frames owned, and the wasm shadow stack, which a trap leaves where it was (each
panic costs the depth of its call, out of 1 MB). So a surface whose render callback panicked
is not asked again on every frame. Native builds unwind and install nothing. Pins: rinch-web's
`document/panic_leftovers_4004.rs`, `panic_memory_4004.rs` (nothing twice, in every cut of a
sort) and `panic_page_4004.rs`.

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
nothing. The collaboration `outbound` sink runs after the guard's borrow is released
(#3999) and is wrapped in `untracked_handler` itself (#948). Deliberately **not** untracked: the
`EditorHandle::update` `build` closure, the caller's own code — `dispatch_inner`
lifts the suspension for that closure alone, so plugin code *it* calls
(`update(|s| { s.apply(..); … })`) is tracked as the caller's. The guard type
`TrackingSuspended` is `!Send`/`!Sync`: the tracking state it releases is thread-local.
