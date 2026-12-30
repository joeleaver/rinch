# Background Workers

Work that would freeze the UI — parsing a large file, evaluating a user's
script, a long computation — can run in a **worker**: a handler that runs off
the UI thread and sends its replies back to it. The same code runs on the
desktop (a thread) and on the web (a Web Worker). For drawing off the UI thread see
[surface workers](game-engine.md#a-surface-on-its-own-thread-desktop-and-web-surface_worker).
Enable the `worker` feature:

```toml
rinch = { workspace = true, features = ["desktop", "worker"] }
```

```rust
use rinch::prelude::*;
use rinch::worker::{Replies, Worker, WorkerEvent};

/// Runs in the worker, once per message.
fn count_words(text: String, replies: &Replies<String>) {
    replies.send(text.split_whitespace().count().to_string());
}

#[component]
fn word_count() -> NodeHandle {
    let words = Signal::new(String::new());
    let worker = Worker::<String, String>::spawn(count_words);
    worker.on_event(move |event| match event {
        WorkerEvent::Message(n) => words.set(n),
        WorkerEvent::Error(e) => words.set(format!("failed: {e}")),
        _ => {}
    });
    worker.send(load_document());
    rsx! { p { {|| words.get()} } }
}
```

- **`Worker::<In, Out>::spawn(handler)`** starts a worker. The handler is a
  plain `fn(In, &Replies<Out>)`, not a closure: on the web it runs in another
  instance of the app's module, where nothing a closure captured exists. It is
  called once per message, in the order the messages were sent. State it keeps
  between messages goes in a `thread_local!` — each worker has its own.
- **`worker.send(msg)`** queues a message; **`replies.send(msg)`** in the
  handler sends one back.
- **`worker.on_event(|event| …)`** receives the replies on the UI thread, one
  `batch` each. Registered while a component renders, it stops when the
  component unmounts, and the worker's events are dropped from then on until
  `on_event` is called again. **`worker.next().await`** receives them inside a
  [task](./async.md) instead (events that arrive while a callback is set do
  not reach it); it yields `None` once the worker has ended. Several tasks may
  await `next()` at once: each event goes to one of them, and all see the end.
- **`WorkerEvent::Error`** reports a message that could not be decoded (the
  worker goes on), or a handler (or a task or timer it started) that panicked or a worker that could not start
  (the worker has ended; nothing follows).
- **`worker.terminate()`** stops it (below). A worker spawned while a
  component renders is terminated when the component unmounts, and dropping the
  `Worker` terminates it too.
- **`rinch::worker::is_worker()`** says whether the calling code runs inside a
  worker.

## After the handler returns

A handler runs to completion for each message, and may leave work behind:
`set_timeout`, `set_interval`, `spawn_local`, `sleep`, `rinch_storage` and
`rinch_http`'s `fetch`, `fetch_async` and `fetch_stream` work in
a worker as they do on the UI thread, on the desktop and on the web. There is
nothing to install (on the web only `poll_signal` needs a call to
`rinch::install_web_runtime()` in the handler). `Replies` is `Clone`, so the work
can reply later:

```rust
fn watch(path: String, replies: &Replies<String>) {
    let replies = replies.clone();
    spawn_local(async move {
        loop {
            replies.send(progress_of(&path));
            sleep(Duration::from_millis(500)).await;
        }
    });
}
```

It runs on the worker, between messages, so a later message may be handled while
an earlier one's task is still waiting, and a handler that does not return holds
it up. Messages and timers take turns in the order they came; a task that was
woken is polled before the next of either. So a task that keeps waking itself
without waiting for anything holds up both: let it `sleep`.

So do not block on a future (`block_on`) that waits for the worker itself: a
`sleep`, which panics on the desktop when no task polls it, or a `fetch_async`,
which would wait for good. Await them in a `spawn_local` task.

Three things differ on the desktop:

- **WebSockets.** Open them on the UI thread there. The worker's thread may block,
  so `rinch_http::fetch_blocking` works in it too.
- **`run_on_main_thread`**, called in a handler or in a task or timer it started,
  runs its closure on the interface thread that made the worker, on the desktop.
  On the web a worker shares no memory with the page, so the closure runs in the
  worker. `replies.send` reaches the UI thread on both.
- **A `RinchContext` made in a handler** makes the worker's thread an
  [interface thread](./game-engine.md#rinchcontext).
  - Timers, tasks and requests started by the context's UI, or by anything else that
    runs inside its `update()`, are answered in an `update()`, as anywhere.
  - Those the handler itself starts run between messages only, never inside the
    handler or an `update()`. So a timer may borrow the context and call `update()`
    on it. It also means a handler that loops over `update()` without returning gets
    none of them: return, and drive the context from a `set_interval`.
    An `update()` there does what it does in a loop of your own: effects have run
    when it returns, and a `scene()` taken in the same tick shows them.
    One difference: in a timer or a batch those effects run inside `update()`, so
    if one of them borrows the context, `n.set(1); ctx.borrow_mut().update(&[])`
    panics with `BorrowMutError`. Call `rinch_core::flush_pending_effects()` after
    the writes and before the borrow.
  - `run_on_main_thread` keeps its closure on the worker: `rinch::run_on_main_thread`
    queues it for the next `update()`, `rinch_core::run_on_main_thread` runs it at
    once. What is sent to the thread by name (a `HostThread` taken there,
    `Signal::send`) waits for the next `update()` too.
  - The thread stays an interface thread when the context is dropped. With no other
    context on it to `update()`, what is queued for it then never runs; the handler's
    own timers, tasks and requests still do.

On both, send a reply for each step of progress you want the UI to see.

**When a worker ends** (terminated, dropped, its component unmounted, or a
panic), its pending work ends with it: timers do not fire and tasks are not polled
again. On the desktop they are dropped on the worker's thread, once a handler that
is running has returned; ending a worker waits for none of it. On the web the
browser discards them and cancels requests. A storage `put` still waiting may or
may not have been written, so send the reply that says "saved" after the
`.await`, not before. A panic in a timer or a task ends the worker with a
`WorkerEvent::Error`, as one in the handler does.

A worker cannot spawn workers: `Worker::spawn` inside a worker starts nothing,
and returns a `Worker` that has already ended, whose `next()` yields one
`WorkerEvent::Error` saying why.

## Messages

Messages cross as bytes, through the `WorkerMessage` trait, which `String` and
`Vec<u8>` implement. For structured messages, implement it with the codec you
already use:

```rust
impl WorkerMessage for Query {
    fn into_bytes(self) -> Vec<u8> { serde_json::to_vec(&self).unwrap() }
    fn from_bytes(bytes: Vec<u8>) -> Option<Self> { serde_json::from_slice(&bytes).ok() }
}
```

They go through bytes on the desktop as well, so a codec that loses something
loses it there too, not only in the browser.

## Stopping a worker, with a deadline

```rust
let worker = Rc::new(Worker::<String, String>::spawn(evaluate));
let w = worker.clone();
spawn_local(async move {
    sleep(Duration::from_secs(2)).await;
    w.terminate(); // a `next()` still waiting now yields `None`
});
worker.send(script);
```

After `terminate()` no event arrives, messages not yet handled are dropped, and
a pending `next()` resolves to `None`. What happens to a handler that is
**running** differs:

- **Web**: the Web Worker is stopped. Firefox stops it at once; Chrome lets a
  handler that never yields run for up to about two seconds before stopping it
  (its forcible-termination delay). Its replies are dropped either way.
- **Desktop**: a thread cannot be stopped from outside, so termination is
  **cooperative**: the handler keeps running until it returns. A handler that
  may run long should check `replies.is_terminated()` and return — a script
  interpreter's interrupt hook is the natural place.

## On the web

The worker is a Web Worker running a **second instance of the app's own wasm
module**: no second build, no extra file. What that requires and implies:

- The wasm-bindgen glue must be an ES module: `--target web`, which is what
  trunk and `wasm-bindgen-test-runner` use. `--target no-modules` and
  `--target bundler` are not supported.
- The page's Content-Security-Policy must allow `blob:` workers
  (`worker-src blob:`, or `script-src` with `blob:` when there is no
  `worker-src`): the worker's small loader script is a `blob:` URL.
- The app's start function runs again in every worker. `rinch_web::mount`,
  `mount_with_menu_bar` and the web `App::run` return without mounting there
  (there is no `document`), and `install_web_runtime` installs nothing, so timers
  and tasks the start function begins do not run there. Until a worker's first
  message `rinch_http` and `rinch_storage` answer with an error, so a request the
  start function makes, or a store it opens, is the page's alone. Do not `unwrap`
  that answer there: a panic in the start function ends the worker. A
  `Worker::spawn` in the start function is refused in the worker instances
  (above), so it does not spawn itself in each of them.

  **This does not cover an `async` start function after it has waited for the
  browser** (`.await` on a response, a timer, any promise not already settled). By
  then the worker may be handling messages, rinch cannot tell the two apart, and
  what the start function does next happens in every worker too. Return early
  there, as in any start code that needs the page or must run only once:

  ```rust
  #[wasm_bindgen(start)]
  async fn main() {
      rinch_web::mount(Default::default(), app);
      if rinch::worker::is_worker() {
          return; // the page's work is below
      }
      let config = load_config().await;
      report_visit(config); // sent once, by the page
  }
  ```
- Each worker is a separate instance with its own memory: statics start at
  their initial values, and nothing is shared with the page. Each costs the
  module's initial memory; the compiled module itself is shared.
- A worker has no `window` and no document. What needs the page stays there: the
  DOM, message dialogs and file pickers, the clipboard, notifications, opening
  a URL, the color scheme, render surfaces, sound, camera, screen capture, video
  and WebRTC. HTTP, storage, WebSockets, timers and tasks work in a worker. (On the
  desktop, [`rinch-rtc`](./rtc.md#threads) peers made in a handler work too, and
  their callbacks run between its messages.)
- Storage is the page's own: `open_app_store` opens the same IndexedDB database
  on both, so each reads what the other saved ([Storage](./platform.md#storage)).
- A relative URL given to `rinch_http` (`/api/projects`) is read against the
  page's address, though the worker itself runs from a `blob:` URL. A WebSocket
  needs its whole URL (`wss://…`) there.

On the desktop the worker is a thread and shares the process's statics, so a
handler should not rely on a global it does not own.

Not provided: shared memory between the page and a worker (that needs the
wasm `atomics` feature, which needs a nightly toolchain), closures as handlers,
handlers that are `async fn` (spawn a task, above), and a thread pool.
