# Shared-memory threads on the web (#3907)

Read this page before making a web worker share the page's wasm memory
(`+atomics`), or adding a lock to code that would run on both.

**Not supported today, and no shipped configuration does it.** `rinch::worker`
and `surface_worker` give each worker a memory of its own, so no lock there is
ever shared with the page. An app that builds with `+atomics` and starts its
own worker on the page's memory meets everything below. Measured 2026-12-29
at 7a3f7c707, in headless Chrome 158 and Firefox 160.

## What a lock does on the page's thread

A worker held each lock for 400 ms; the page took it about 30 ms in.

| On the page | Chrome | Firefox |
|---|---|---|
| std `Mutex`, `RwLock`, `OnceLock`, `LazyLock`, `once_cell::sync`, held by a worker | throws `Atomics.wait cannot be called in this context` | the page stands still until the worker lets go (369 ms), then goes on |
| `Condvar::wait_timeout`, `thread::sleep` | throws | blocks for the time asked |
| `parking_lot::Mutex`, held by a worker | traps (`unreachable`), the worker too; the lock stays unusable | same |
| `mpsc::recv_timeout` | traps on an empty channel | same |
| `try_lock` | answers at once | same |
| any std lock nobody holds | fine | fine |
| the allocator (std's spin lock), a worker allocating beside it | slowest of 200,000: 1.0 ms | slowest: 5.0 ms |

So a test in Firefox alone can miss it: nothing throws there. Short holds don't
help either: beside a worker taking a lock in a loop, the page threw in Chrome
within 200 locks, in two runs of three on the first.

## What rinch does there

A page mounted with `rinch-web`, and a worker on the same memory:

| | Result, both browsers |
|---|---|
| Signals and timers on the page; a timer in the worker | work |
| `SurfaceWriter::submit_frame` on the page | nothing is drawn: `ImageData` refuses shared memory, and `web_blit_surface` drops the error |
| `Signal::send` from the worker | never arrives: nothing drains the page's inbox. It arrives if the page is made an interface thread (`add_host_waker`) and drains by itself; the waker runs on the worker |
| `submit_frame` from the worker | nothing is drawn: the blit runs on the worker, whose surface registry is empty |
| A worker waking a task the page spawned | the task is never polled: the scheduler runs on the waking thread |
| `submit_frame` or `register_rgba` on both at once | Chrome throws, after 8 to 1,114 calls; Firefox waits, up to 5.8 ms while the worker submits 1920x1920 frames |
| Two `RinchContext`s updating at once, already built | worked, 5,000 updates |
| Two `RinchContext`s being built and dropped at once | Chrome throws, Firefox traps, within 10 |

## The locks

What the page and a worker can both reach, by reading. "Web" is a `rinch-web`
page; "embed" adds `rinch-dom` and its dependencies. The answers are proposals:
none is built.

### rinch's own

| Lock | Who takes it | How long | Answer |
|---|---|---|---|
| `SurfaceBuffer` (web) | `submit_frame`; the blit; embed's pixel collection | a whole frame's copy, or `putImageData` | swap: build the frame outside, exchange the finished one |
| `RGBA_IMAGES` (web) | `register_rgba`, every picture lookup | a map insert, which may free a picture | an atomically swapped map, or one owner thread |
| `SCHEME_LOADERS`, `RELOADERS`, `RELEASERS`, `RGBA_LOADER` (web) | registration at start, then each lookup | a clone or a push | same |
| `WARNED` (`dom/site.rs`, web) | a selector that doesn't parse | one log line | try-lock; skip the warning |
| notifications' `URL`, `APP_ID`, `APP_NAME` (web) | set at start, read per notification | a string's clone | set once |
| spellcheck: `WAKE`, `checker`, `subscription`, `words`, listeners, `scripts` (web) | the editor; an app adding words | brief; loading a dictionary is long | one owner thread |
| `OnceLock`/`Once` constants: window controls, word regexes, `video_sink` factory, `task.rs` `SAID` (web) | first use | up to a regex's compile | set them before the worker starts |
| `SHARED_IMAGES`, `PENDING_IMAGES`, `QUEUED_LOADS`, `LIVE_DOCUMENTS`, `PENDING_RELOADS`, `RELEASE_REQUESTED` (embed) | every document, some on every frame | brief; a reload scans the documents | per document, or one owner thread |
| `DecodedImage`'s `premultiplied`, `blob`; image color `TRANSFORMS` (embed) | the first paint of a picture | a whole picture's conversion | convert before publishing |
| `fonts/system.rs` `TEMPLATE`, `REFRESH`; the shared font source cache (embed) | a document's start, text shaping | the font scan (empty on the web) | per thread |
| `intern_local_name`, `REPORTED` (embed) | an uncommon tag or value | a map lookup | per thread |
| `OnceLock`/`LazyLock` constants in `rinch-dom` and embed | first use | short | set them before the worker starts |

Can't be contended, because one thread owns the document or the handle:
`RenderSurfaceHandle`'s `layout_size` and `layout_position`, the collaborative
editor's per-document mutexes, and in `rinch-dom` `FontMetricsCache`,
`EmMetrics`, `NodeTree::cell_hints`, `RestoreContext` and `DeferredWork`.

Already free of locks: the signals' inbox (`main_thread/inbox.rs`), the
dispatcher, timer and task-scheduler slots (`FnSlot`), and the web timers.

### Forks and dependencies (listed only)

| Lock | Who takes it | How long |
|---|---|---|
| std's allocator (spin) | every allocation | one allocation; it never throws |
| tracing-core: callsite and subscriber lists | a log line's first use | short |
| string_cache `DYNAMIC_SET` (embed, `parking_lot`) | every uncommon atom made or freed: class names, ids | short, very often |
| stylo `UA_CASCADE_DATA_CACHE` (embed) | a document's first style pass | the browser stylesheet's build |
| stylo `LazyLock` constants (embed) | first use | short |
| fontique's shared `Collection`, `SystemFonts`, `SourceCache` (embed) | text shaping, only where documents share them | a font's load |
| regex, skrifa, harfrust, read-fonts, ammonia, css-inline caches (embed) | text and HTML cleaning | short |
| wgpu's own mutexes (`parking_lot` by default) | buffer maps, submits | short; its objects can't leave their thread on the web |

## What has to be designed first

Swapping the locks alone doesn't make this work, so none were changed:

1. **Reaching the page.** A send, a frame and a task's wake each need a way to
   run code on the page's thread. Today each runs on the worker.
2. **Who holds documents.** The style engine's locks aren't ours. Two threads
   with a `rinch-dom` document on one memory can't be made safe without
   changing string_cache and stylo. One such thread beside a `rinch-web` page,
   which has no `rinch-dom`, avoids them and leaves only rinch's own "web" rows
   (by reading, not tried).
3. **The toolchain.** std with atomics needs `-Z build-std`, which stable Rust
   doesn't offer, so CI can't test any of it.

A worker with its own memory has none of these problems: prefer it until
something needs shared memory.

## Building it, for an experiment

```bash
RUSTFLAGS="-C target-feature=+atomics,+bulk-memory,+mutable-globals \
  -C link-arg=--shared-memory -C link-arg=--import-memory \
  -C link-arg=--max-memory=1073741824 \
  -C link-arg=--export=__wasm_init_tls -C link-arg=--export=__tls_size \
  -C link-arg=--export=__tls_align -C link-arg=--export=__tls_base" \
cargo +nightly-2026-08-15 build --release -Z build-std=std,panic_abort \
  --target wasm32-unknown-unknown
wasm-bindgen --target web --out-dir pkg <the .wasm>
```

Serve the page cross-origin isolated (`Cross-Origin-Opener-Policy: same-origin`,
`Cross-Origin-Embedder-Policy: require-corp`), and post the module and its
memory to the worker, which calls `init({ module_or_path, memory })`.
