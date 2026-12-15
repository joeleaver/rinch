---
paths:
  - "examples/**/*.rs"
  - "crates/rinch-components/**/*.rs"
  - "crates/rinch/src/**/*.rs"
  - "crates/rinch-core/src/**/*.rs"
  - "crates/rinch-dom/src/**/*.rs"
  - "crates/rinch-macros/src/**/*.rs"
  - "crates/rinch-theme/**/*.rs"
  - "crates/rinch-tabler-icons/**/*.rs"
---

# Rinch Best Practices — Automatically Loaded

When writing or editing rinch UI code, follow these rules. Violations compile fine but cause silent runtime bugs.

## The Core Mental Model

**Rinch is NOT React.** The component function runs **once** to build the DOM. There are no re-renders. All subsequent updates are surgical DOM mutations driven by reactive Effects.

**NEVER write code that re-renders components.** No rebuilding DOM subtrees in Effects, no calling component functions again, no tear-down-and-recreate loops. Use `{|| expr}` closures for reactive updates, `if`/`match`/`for` in rsx for conditional/list content.

## Rules (Ordered by Impact)

### 1. Dynamic values MUST use `{|| expr}` closures

Without the closure, the value is captured once and **silently never updates**.

```rust
// BUG — silently static
p { {count.get().to_string()} }

// CORRECT — reactive
p { {|| count.get().to_string()} }
```

Applies to text, attributes, styles, classes — anything with `.get()` in rsx needs `{|| ...}`.

**Class and style repaint exactly like text.** A reactive `class:`/`style:` closure on a raw element marks the node paint-dirty and triggers a redraw through the same path as reactive text — there is *no* "the attribute updates but the screen doesn't repaint" limitation. Never add manual repaint/refresh workarounds to force a redraw (that's a re-render, see the Core Mental Model). A frozen `class:`/`style:` means a missing `{|| }` wrapper or mutating non-`Signal` state, not a missing repaint.

### 2. Don't manually wrap rsx props

The `rsx!` macro auto-wraps. Manual wrapping double-wraps and causes confusing type errors. The fallback codegen uses `.into()`, so bare values auto-wrap into `Option<T>` fields.

```rust
// WRONG                                    // CORRECT
Button { onclick: Some(Callback::new(..)) } // Button { onclick: move || do_thing() }
Alert { icon: Some(Icon::Check) }           // Alert { icon: Icon::Check }
TextInput { value_fn: Some(Rc::new(..)) }   // TextInput { value_fn: move || text.get() }
Button { variant: Some("filled".into()) }   // Button { variant: "filled" }
```

**Exception:** `Option<Rc<dyn Fn(...)>>` props (e.g., `data_source`, `render_node`) still need `Some(Rc::new(...))` because `.into()` can't trigger Rust's unsizing coercion.

### 3. Signal and Memo are Copy — don't clone

```rust
// WRONG — unnecessary
let c = count.clone();
button { onclick: move || c.update(|n| *n += 1) }

// CORRECT — Signal is Copy
button { onclick: move || count.update(|n| *n += 1) }
```

### 4. Props are String, not Option\<String\>

Component text props use `String` (empty = not set). The macro converts string literals.

### 5. Only `use rinch::prelude::*`

Don't add separate `rinch-components` or `rinch-theme` deps. Prelude re-exports everything. `features = ["desktop"]` must be explicit.

### 6. State architecture

- Local: `Signal::new()` directly
- Shared: `create_store()` / `use_store()`
- `Effect` is intentionally not in prelude — use `{|| ...}` in rsx instead

### 7. Controlled inputs need `value_fn` + `oninput` together

Without `value_fn`, programmatic `signal.set("")` won't visually clear the input.

### 8. For loops need `key:` and items need `Clone + PartialEq + 'static`

A row is kept while its key and its item stay equal; a kept key whose item changed (by `PartialEq`) is **rendered again**: its scope is disposed and a new row built (#2705). So make the item only what the row's structure depends on (an id, not the whole record) and read the rest reactively inside the row (per-item Signals, or a lookup by id in a `{|| …}`). A row that owns a `Window`, a timer or other state it must keep is the case that matters: `for id in output_ids()`, not `for output in outputs()`.

### 9. Raw `<input>` oninput receives `String`

```rust
input { oninput: move |value: String| name.set(value) }
```

### 10. Cross-thread: use `send()` / `update_send()`, not `set()` / `update()`

`set()`/`update()` panic off the main thread.

### 11. Drag handling: pick the right primitive

There are two drag systems. The HTML5-port instinct of `draggable: true` + `ondragstart` + `ondragend` only fires at the endpoints and silently gives a working-but-wrong implementation for continuous tracking.

- **Continuous tracking (sliders, panel dragging, resize handles, timeline scrubbers):** use `Drag::absolute()` or `Drag::percent()` started from inside an `onclick` (rinch dispatches click on mousedown). `.on_move(...)` fires every frame, `.on_end(...)` fires on mouseup.

  ```rust
  div { onclick: move || {
      let ctx = get_click_context();
      Drag::absolute()
          .on_move(move |x, _y| preview.set(x))
          .on_end(move |x, _y| commit(x))
          .start();
  } }
  ```

- **Element-to-element DnD (drag a card into a list):** use the data-attribute drag system. **`data-ondragmove` fires on the source every motion event**; **`data-ondragover` fires on the drop target every motion event** — both are per-frame, not just at endpoints. `data-ondragstart` / `data-ondragend` fire at endpoints; `data-ondragenter` / `data-ondragleave` fire on target boundary crossings.

### 12. An `if let` / `match` branch that binds a value is rebuilt when that value changes

`if let Some(page) = state.page.get() { … {page.title} … }` follows the page: each time the scrutinee's reactive reads change while the pattern still matches, the branch is disposed and built again from the new value (issue #2105). A branch that binds nothing (`Some(_)`, `None`, `0 =>`, `_`, a plain `if`) is built once per selection. Consequences:

- A rebuild drops the branch's local state (focus, scroll, an inner keyed `for`'s rows). **A branch whose own controls write its scrutinee (a form, a panel of sliders) must opt out with `#[once]`**, or every keystroke or slider tick rebuilds it and the control loses focus: `#[once] if let Some(info) = mat.get() { … }`, `#[once] match … { … }`, or `#[once]` on one match arm. `#[once]` keeps today's build-once-per-selection behaviour; the branch keeps the value it bound when it was built, so read live values reactively inside it (`{|| …}`, `value_fn`).
- There is no `PartialEq` check: `Signal::set` of an equal value rebuilds. Put the value behind a `Memo` (its equality cut-off stops the re-run) or write with `set_if_changed`.
- An uppercase bare binding (`Some(N)`) is read as a constant or unit variant, so it is never rebuilt (as if `#[once]`). Name bindings in snake_case.

## Iterating & Debugging: rinch-debug + MCP server

Rinch ships a debug bridge that lets an AI assistant **see and drive a running app** — screenshots, live DOM inspection (layout bounds + computed styles), and input injection. Use it to *visually verify* changes instead of guessing.

Enable it with the `debug` feature: `rinch = { workspace = true, features = ["desktop", "debug"] }`. The embedded `rinch-debug` server starts only when asked: `RINCH_DEBUG=1` (`launch_app` sets it) or `App::debug_interface(true)`. It listens on a random localhost port and writes `~/.rinch/debug/{pid}.json` (0600, with the session token a client must send).

The standalone `rinch-mcp-server` binary bridges Claude to running apps, exposing tools: `launch_app`, `screenshot` (inline PNG), `dom_tree` / `get_node`, `query_selector`, `get_computed_styles`, `click` / `type_text` / `wait_frame`, `close_app`. Recommended loop: `launch_app` → `screenshot` → inspect → `click` → `wait_frame` → `screenshot` → `close_app` → edit → repeat.

**If the `rinch__*` MCP tools aren't available, suggest the user install the server** — it isn't set up automatically. Build with `cargo build -p rinch-mcp-server` (or `cargo install --path crates/rinch-mcp-server`), then add it to `.mcp.json` pointing at the built binary. Headless/CI: run under `Xvfb` with `DISPLAY` set (`launch_app` forwards `DISPLAY`).

## Quick Checklist

Before finishing any rinch code change, verify:
- Every `.get()` in rsx is inside `{|| ...}` (unless intentionally static)
- No `Some()`, `Rc::new()`, `Callback::new()` wrapping in rsx props (except a non-`on*` `Option<Rc<dyn Fn(...)>>` prop, which needs `Some(Rc::new(...))`; an `on*` hook prop such as `on_key` takes the closure itself, argument types written: `on_key: move |k: &KeyEventData| ...`)
- No `.clone()` on Signals/Memos
- String literals for text props, not `Some(String::from(...))`
- Controlled inputs have both `value_fn` and `oninput`
- For loops have `key:` props
- Continuous-drag handlers use `Drag::absolute()` / `Drag::percent()` (not `ondragstart` + `ondragend`)
