# Async Tasks

rinch's asynchronous APIs call you back on the UI thread: `set_timeout`,
`rinch_http::fetch`, `rinch_ws` and `rinch_rtc` callbacks. When the logic is sequential — sign
in, then list projects, then open one; retry with a back-off; debounce — the
same calls can be awaited instead, in a **task** that runs on the UI thread on
every platform (desktop, Android, embed and the web):

```rust
use rinch::prelude::*;
use rinch_http::{Request, fetch_async};
use std::time::Duration;

#[component]
fn projects() -> NodeHandle {
    let status = Signal::new(String::from("signing in…"));
    spawn_local(async move {
        let login = fetch_async(Request::post("/api/login")).await;
        if login.is_err() {
            status.set("offline".into());
            return;
        }
        sleep(Duration::from_millis(250)).await;
        match fetch_async(Request::get("/api/projects")).await {
            Ok(list) => status.set(list.text()),
            Err(e) => status.set(format!("{e}")),
        }
    });
    rsx! { p { {|| status.get()} } }
}
```

- **`spawn_local(future) -> TaskHandle`** runs a future that need not be `Send`:
  it stays on the UI thread, so it may capture `Rc`s and set signals directly,
  as a callback does. The future is not polled inside `spawn_local`; it starts
  once the caller returns. Each poll is one `batch`, so the signals a task sets
  between two `.await`s update the DOM once.
- **`sleep(duration)`** is the awaitable `set_timeout` (rounded up to whole
  milliseconds).
- **`rinch_http::fetch_async(request)`** resolves to what `fetch` would have
  passed its callback. The request starts when the future is first polled.
  Dropping the future discards the result; it does not cancel the request.
- **`rinch_http::fetch_stream(request)`** resolves once the status and headers
  are in, with the body still to come, and **can be cancelled**
  ([below](#streamed-bodies-and-cancelling)).
- **`rinch_ws::connect(url)?.into_stream()`** reads a socket by awaiting its
  events: `stream.next().await` yields a `WsEvent` (`Open`, `Message`, `Close`,
  `Error`) and `None` once the stream has ended — after the close, or after an
  error that came before the connection opened. `send_text`, `send_bytes` and
  `close` are on the stream too. The stream takes the handle's four callback
  slots, and dropping it closes the connection. To offer subprotocols, start
  from `WsRequest` instead of `connect` (below).

`spawn_local`, `sleep` and `TaskHandle` are in the prelude and in `rinch::task`.

### Streamed bodies and cancelling

```rust
use rinch_http::{Request, fetch_stream};

let mut answer = fetch_stream(Request::get("/export.csv")).await?;
while let Some(bytes) = answer.chunk().await? {
    received.update(|n| *n += bytes.len());
}
```

`chunk()` yields the pieces as they arrive (where one ends means nothing: a
character may be split between two) and `None` once the whole body has been
read. A body that breaks off is an `Err`, never a `None`. For a whole response
that can still be cancelled, `answer.into_response().await` collects the rest.

Dropping the future or the `StreamingResponse` cancels the request, so aborting
the task that holds it, or unmounting its component, does too. In the browser the
request is aborted at once. Natively a thread reads the body a few pieces ahead,
and the connection is closed at once, except while it is connecting: that goes
on for up to 30 seconds, or until the request's own `timeout` (below), or until
the system gives the address up (about two minutes on Linux). On Windows a request
whose body the server has stopped taking goes on until the server takes more or
answers, or the request fails for its `timeout` or for silence (below).

### Time and size without limits

A request that sets no limit may take any time and its body may have any size,
in a browser and natively alike: a slow download, upload or stream goes on to its
end as long as something moves. The time an app takes between two `chunk()`s does
not count. Natively a request fails when nothing happens:

| Natively | Time | Error |
|---|---|---|
| Looking a name up | 30 seconds | `Network` |
| Connecting, TLS included | 30 seconds | `Network` |
| Nothing arrives, and nothing can be sent | 300 seconds | `Network` before the status and headers are in, `Body` after |

An upload that stops is noticed up to about a minute after its 300 seconds. What
the system has taken to send counts as sent, up to about 4 MB on Linux: on an
uplink slower than some 14 KB a second the end of an upload can still be on its
way when the 300 seconds for the answer are over, and the request fails. Give
such an upload a `timeout`, which replaces them.

`fetch`, `fetch_async` and `fetch_blocking` hold the whole body in memory, and a
request of theirs goes on when nobody waits for it any more. Read a large body
with `fetch_stream`, and give a request to a server you do not trust a `timeout`
and `max_response_bytes`: one that sends a byte now and then, or without end, is
otherwise never cut off.

### Bodies and redirects

Every method but `GET` can carry a body, `DELETE` too. A body on a `GET` is not
sent natively, and in a browser makes the request an `InvalidRequest` error.

A redirect is followed by the platform's own rules, which differ for a method
other than `GET`:

| Answer | Natively | In a browser (the Fetch standard) |
|---|---|---|
| 301, 302 | `GET` without the body | `POST`: `GET` without the body. `PUT`, `PATCH`, `DELETE`: the same method and body |
| 303 | `GET` without the body | the same |
| 307, 308 | not followed: a `Network` error | the same method and body |

Natively the next request leaves out an `Authorization` or `Cookie` header the
app set (the shared cookies are the right ones for each address), the headers
that describe a body it no longer has, and a `Host` meant for another server.

### Limits on a request

An app that sends a request for content it did not write (a plug-in, a script,
an address someone typed) can say what it may do. All four are off by default
and hold for `fetch`, `fetch_async`, `fetch_blocking` and `fetch_stream`:

```rust
use rinch_http::{Credentials, HttpError, Redirects, Request, fetch_async};

let request = Request::get(url)
    .credentials(Credentials::Omit)
    .redirects(Redirects::Refuse)
    .timeout(Duration::from_secs(10))
    .max_response_bytes(64 * 1024)
    .public_addresses_only();
match fetch_async(request).await {
    Err(HttpError::Redirected) => { /* nothing was sent to the second address */ }
    Err(HttpError::TimedOut) => {}
    Err(HttpError::TooLarge) => {}
    Err(HttpError::AddressNotAllowed) => {}
    // `Ok`, and the errors any request can have.
    other => {}
}
```

| Limit | What it covers | Good to know |
|---|---|---|
| `redirects(Redirects::Refuse)` | The first redirect is the error `Redirected`. | In a browser, a redirect from another origin that CORS does not let the page read is a `Network` error. It is not followed either. |
| `timeout(limit)` | Everything from the name lookup to the last byte of the body, redirects included. For a stream also the time between two `chunk()`s. | Replaces the native 30 and 300 seconds above, also with a longer time. Natively the request does not reuse a connection, and fails if the environment names a SOCKS proxy. |
| `max_response_bytes(limit)` | The body as the app gets it, after decompression; exactly `limit` bytes pass. A stream hands over the first `limit` bytes, then the error. | Without it there is no limit. |
| `public_addresses_only()` | Natively: every address connected to, checked right before connecting, for each redirect too. Nothing is sent to loopback, private, link-local (the clouds' metadata service), shared, multicast or reserved addresses. | Natively the request goes through no proxy. See below. |

**`public_addresses_only` is not a protection in a browser.** A page is not told
which address a name leads to, so only an address written out in the URL and
`localhost` names are refused there. A name for a machine on the user's network
is requested like any other.

Natively it also refuses this machine's own public address, and public IPv6
addresses in the network the machine is in (the same first 64 bits). It reduces
what a request can reach and **is not a firewall**: it does not recognize the
router's public address, devices in another IPv6 network of the home, IPv4
neighbours on a network that hands out public addresses, or what a VPN or
another interface leads to.

On some networks it refuses ordinary sites, because their addresses look private
there: a NAT64 gateway that uses `64:ff9b:1::/48` or a unique-local prefix (one
with the usual `64:ff9b::/96` is fine), and a VPN or proxy tool that answers
every name with an address from `198.18.0.0/15`.

The error says more than untrusted content should know: `AddressNotAllowed` for
a name that exists on the user's network, `Network` for one that does not. Give
such content one error for both.

Cookies are not part of this: natively a request without `Credentials::Omit`
sends and keeps the cookies all of the app's requests share.

### WebSocket subprotocols and headers

`connect(url)` offers no subprotocol. To offer some — a server that
authenticates through `Sec-WebSocket-Protocol`, say — build a `WsRequest`:

```rust
use rinch_ws::{WsEvent, WsRequest};

let mut feed = WsRequest::new("wss://example.com/feed")
    .protocol("feed.v2")                // in order of preference
    .protocol(format!("token.{token}"))
    .connect()?
    .into_stream();
if let Some(WsEvent::Open) = feed.next().await {
    // The one the server chose, or "" when it chose none.
    status.set(feed.protocol());
}
```

`WsHandle::protocol()` / `WsStream::protocol()` answer what a browser's
`WebSocket.protocol` does: `""` before the open, then the server's choice; it
is set before the open is delivered, so `on_open` can read it (hold the handle
in an `Rc` and give the callback a `Weak`). Each subprotocol must be a non-empty
HTTP token offered once, or `connect()` fails with `WsError::InvalidUrl` on both
targets, as the browser's constructor does.

`WsRequest::header(name, value)` adds a handshake header, **on native only**: a
browser `WebSocket` cannot send headers, so the method does not exist on
`wasm32` and code that uses it needs a `#[cfg(not(target_arch = "wasm32"))]`.
Use a subprotocol, a cookie or the URL for what must work on the web. A name
given twice is sent twice; the handshake's own headers (`Host`, `Upgrade`,
`Connection`, `Sec-WebSocket-*`) are refused. A redirect answer is not
followed, as in a browser: the connect fails rather than carry the headers to
another host. On native a URL the `http` crate cannot parse (`ws://` with no
host) is refused by `connect()` itself.

One difference remains: on native, offering subprotocols to a server that
chooses none of them fails the connect (`on_error` with `WsError::Connect`,
from tungstenite's handshake check), where a browser opens the connection with
`protocol() == ""`.

### TLS

On native, `https://` and `wss://` use `rustls` with the `ring` crypto provider and
the root certificates of Mozilla that are built in. An app that needs another
provider, for post-quantum key exchange or a certified one, installs it for its
process before the first request, and both crates use it (here with `rustls` 0.23
and its feature `aws_lc_rs` as a dependency of the app):

```rust
rustls::crypto::aws_lc_rs::default_provider().install_default().unwrap();
```

rinch installs none itself, so it never stands in the way of a library that does.

## Lifetime

A task spawned **while a component renders** belongs to that component. When the
component unmounts, the task's future is dropped on the spot, without being
polled again — and with it whatever it holds: a pending `sleep` clears its
timer, a `WsStream` closes its socket. That is the rule `set_timeout` follows,
for the same reason: the future captured the component's signals, which are
freed with it.

For work that must finish anyway (saving on close), spawn it outside any render
or opt out explicitly:

```rust
rinch::reactive::unowned(|| spawn_local(async move { save().await }));
```

A task spawned inside an effect or a reactive closure belongs to the
component, not to that run of the effect, so it is **not** cancelled when the
effect re-runs. For a fetch per query change, keep the previous `TaskHandle`
and `abort()` it before spawning the next:

```rust
let current: Rc<Cell<Option<TaskHandle>>> = Rc::default();
Effect::new(move || {
    let q = query.get();
    if let Some(previous) = current.take() {
        previous.abort();
    }
    current.set(Some(spawn_local(async move { results.set(search(q).await) })));
});
```

A task spawned from an **event handler** belongs to the component that wrote
the handler. A handler passed to a component as a prop is the caller's, even
when that component re-renders: in

```rust
Button {
    loading: {|| busy.get()},
    onclick: move || {
        busy.set(true);
        spawn_local(async move { send().await; busy.set(false) });
    },
    "Send"
}
```

the click's `busy.set(true)` rebuilds the `Button`, and the task runs on; it is
dropped when the component containing this `rsx!` unmounts, or when the `for`
row, `if` branch or `match` arm it is written in goes. The same holds for a
handler written among the **children** of a component that re-renders — an
element's `onclick`, or another component's `on*` prop:

```rust
Paper {
    shadow: {|| if busy.get() { "md".into() } else { "sm".into() }},
    button {
        onclick: move || {
            busy.set(true);
            spawn_local(async move { send().await; busy.set(false) });
        },
        "Send"
    }
}
```

Every callback (`Callback`, `ValueCallback`, …) runs under the owner it was
created under, so the same holds for a timer it sets or a signal it creates.

One exception keeps a task from outliving what it reads: a handler whose own
expression creates something, such as `onclick: { let n = Signal::new(0); move
|| … }` on a component that re-renders, is rebuilt with a fresh `n` by every
render, and the next render frees the old one. Such a handler belongs to that
render, so a task it spawns ends at the re-render. Create the signal outside
the re-rendering component (above the `rsx!`) to keep both.

Two more cases keep the render's lifetime. A handler written in a `for` row,
`if` branch or `match` arm *inside* a re-rendering component's children
belongs to that row, branch or arm, and the re-render rebuilds it. So in
`Paper { shadow: {|| …busy…}, if show.get() { button { onclick: … } } }` the
task ends when `busy` changes. The same happens with a handler in a helper
function called among those children (`{row(__scope)}`), because that helper
has its own `rsx!`. To keep the task, put the `if` (or the helper's call)
outside the re-rendering component, or start the task from a handler that is
not inside one.

`TaskHandle::abort()` stops a task early; `is_finished()` says whether it has
completed, been aborted, panicked, or been dropped with its component. Dropping
the handle does not stop the task. Call both on the UI thread: the handle is
`Send`, but `abort()` from another thread finds no task and does nothing.

## How tasks are driven

Only a task's id crosses threads. A wake from any thread — a request finishing
on a worker, the timer thread — asks for one poll on the UI thread: on the web
in a microtask, elsewhere through the same main-thread queue `Signal::send`
uses, which the desktop and Android loops wake for and an embedded
`RinchContext` drains at the top of `update()`. No thread is started for it.
The web's microtask scheduler comes with a `rinch-web` mount, with a
`RinchContext` created on wasm32, or, on a page with neither, from
`rinch_web::install_runtime()` (see
[Running on WASM](wasm.md#a-page-with-no-rinch-root)); without one, a task on
the web is never polled.

A task polls under the document and the context root it was spawned in, as a
timer fires in them, so `use_store` inside a task spawned by an embedded
context finds that context's stores.

For work that would block the UI thread, on the web as well as the desktop,
see [Background Workers](./workers.md): a worker's replies can be awaited in a
task with `worker.next().await`. A worker's handler can spawn tasks and set
timers of its own, which run on the worker.

Not provided: tasks with a return value (send the result through a `Signal`),
a `Stream` trait, and `Send` futures on a thread pool — run a tokio runtime on
a background thread for that (see [Cross-Thread Dispatch](./signals.md#cross-thread-dispatch)) and hand results
back with `Signal::send`.
