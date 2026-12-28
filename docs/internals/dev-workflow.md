# Working on rinch: crate map, the MCP loop, visual audits, the performance contract, where docs go

Read this page when your task: needs the crate layout, drives a running app through the rinch MCP tools, does a visual audit, changes a perf counter baseline or benchmark, or adds or changes a feature whose documentation must be updated.

Moved from `CLAUDE.md` on 2026-12-17, when that file was cut to the 8 KB limit (`~/.claude/rules/context-files.md`); a code comment or test that cites one of these CLAUDE.md section names means the section here.

## Architecture

```
crates/
├── rinch/                     # Main facade crate
│   ├── src/
│   │   ├── shell/            # Window management, event loop
│   │   │   └── rinch_runtime.rs         # Event loop, window creation, rendering
│   │   └── menu/             # Native menu support via muda
│   │       └── mod.rs        # Menu, MenuItem builder API
│   └── ...
├── rinch-core/               # Core types
│   ├── src/element.rs        # Element enum (Html, Fragment, Component only), prop types
│   ├── src/context/          # Context API (create_context, use_context)
│   ├── src/reactive/         # Signal, Effect, Memo primitives
│   └── src/dom/              # NodeHandle, RenderScope, DomDocument trait
├── rinch-theme/              # Theme system (optional, enable with `theme` feature)
│   └── src/
│       ├── colors.rs         # Mantine color palettes (10 shades each)
│       ├── spacing.rs        # Spacing scale (xs, sm, md, lg, xl)
│       ├── typography.rs     # Font sizes, line heights, font families
│       ├── radius.rs         # Border radius scale
│       ├── shadows.rs        # Shadow definitions
│       ├── theme.rs          # Theme struct, defaults, builder
│       └── css.rs            # CSS variable generation
├── rinch-components/         # UI components (optional, enable with `components` feature)
│   └── src/
│       ├── button.rs         # Button component
│       ├── text_input.rs     # Text input component
│       ├── text.rs           # Typography component
│       ├── paper.rs          # Card container component
│       ├── stack.rs          # Vertical flex layout
│       ├── group.rs          # Horizontal flex layout
│       ├── badge.rs          # Status indicator
│       ├── icons.rs          # Hand-built chrome glyphs (chevron_up_dom, checkmark_dom, ...)
│       └── styles/           # Per-component CSS generation (one file per component + mod.rs)
├── rinch-tabler-icons/       # ~4,980 Tabler Icons (generated from vendored JSON)
│   ├── build.rs              # Generates the TablerIcon enum from data/ (downloads only as fallback)
│   ├── data/                 # Vendored Tabler JSON, committed — lets the crate build offline
│   └── src/lib.rs            # TablerIcon enum, render_tabler_icon function
├── rinch-editor-core/        # Pure editor model: steps, schema, state, commands, history (wasm-clean)
├── rinch-editor-view/        # Editor view over any DomDocument: EditorHandle, Editor component
├── rinch-editor-collab/      # Optional collab adapter: model <-> yrs (Yjs) CRDT; off by default
├── rinch-editable/           # Single-line <input>/<textarea> engine (not the rich editor)
├── rinch-debug/              # Debug IPC server (optional, enable with `debug` feature)
│   ├── src/lib.rs            # Public API: attach(), CommandSender, CommandReceiver
│   ├── src/protocol.rs       # Wire protocol: length-prefixed JSON, handshake
│   ├── src/server.rs         # TCP listener on background thread (no tokio)
│   └── src/discovery.rs      # ~/.rinch/debug/{pid}.json discovery files
├── rinch-mcp-server/         # Standalone MCP server binary for Claude
│   ├── src/main.rs           # Entry point: MCP on stdio, connects to apps via TCP
│   ├── src/mcp_server.rs     # MCP server + connection tools (list_apps, connect, ...)
│   ├── src/mcp_server/       # The other tools: inspect (screenshot, dom_tree, ...), input, launch
│   ├── src/client.rs         # TCP client for rinch-debug protocol
│   └── src/discovery.rs      # Scans ~/.rinch/debug/*.json, validates PIDs
└── rinch-renderer/           # (placeholder for custom rendering)

examples/
├── ui-zoo/                    # Shared component showcase library
├── ui-zoo-desktop/            # Desktop entry point - primary development target
├── ui-zoo-web/                # WASM browser-native DOM entry point
├── hello_rinch_dom/           # Minimal hello world
└── todo-app/                  # Todo app example
```

## Iterative Development with MCP (IMPORTANT)

**Always use the rinch MCP tools to test and iterate on rinch applications.** The MCP server provides direct access to screenshots (viewable inline), DOM inspection with computed styles, and input simulation — no Python scripts or intermediate files needed.

### Workflow: Launch → Test → Close → Edit → Repeat

**Step 1: Launch the app**

Use the MCP `launch_app` tool — it builds, launches, waits for debug registration, and auto-connects:

```
launch_app(package: "ui-zoo-desktop")
```

In headless environments, ensure Xvfb is running: `Xvfb :99 -screen 0 1280x720x24 &`. The `launch_app` tool forwards `DISPLAY` automatically.

**Step 2: Inspect and interact**

Use MCP tools directly — screenshots render inline, DOM queries return computed styles:

```
screenshot()                              → inline PNG image (directly viewable)
dom_tree()                                → DOM tree with layout (add verbose: true for computed styles)
query_selector(selector: ".my-class")     → find nodes by tag, .class, [attr], [attr=value]
get_node(id: 42)                          → detailed node info with computed styles + display mode
get_computed_styles(id: 42)               → just the CSS properties for a node
click(x: 100, y: 200)                     → simulate mouse click
wait_frame()                              → wait for next render
type_text(text: "hello")                  → simulate keyboard input
get_text_content(id: 42)                  → get text in subtree
```

**Node geometry — `layout` vs `absolute`.** `dom_tree`/`query_selector`/`get_node` report each
node's box twice: `layout` is **parent-relative** (exactly the node's own `layout`, for checking a
child's offset within its container) and `absolute` is the **on-screen** box. **Pass `absolute.x`/
`absolute.y` (e.g. its center) to `click()`/`mouse_*`** — the `layout` x/y are NOT screen
coordinates. `absolute` is the box paint draws *up to the DPI scale*, so a CSS transform on the
node or any ancestor moves *and resizes* it, and a `position: fixed` node reports its viewport
box. That is also why width/height can differ between the two: `layout` is the size Taffy gave
the box, `absolute` is the size it covers on screen (they are equal wherever nothing scales it).

**Units: `absolute` and every input tool are in logical (CSS) pixels; `screenshot()` is in
physical pixels.** They coincide at scale factor 1 (display scale times the app's zoom, `rinch::window::set_zoom`), which is every ordinary development display at zoom 1.
On a HiDPI display (or under `WINIT_X11_SCALE_FACTOR`) they do not: to find a node in a
screenshot, multiply its `absolute` box by the scale factor. Do **not** feed a coordinate read
off a screenshot back into `click()` there — divide it first. `click()` and the pointer path a
real mouse takes are the same logical space on every host (#299).

**Step 3: Close the app**

```
close_app()
```

**Step 4: Edit code and repeat**

Make changes, rebuild, launch again. The full cycle:
1. `screenshot()` → view inline → identify issues
2. `dom_tree()` or `get_node()` → check layout and computed styles
3. `click()` → `wait_frame()` → `screenshot()` to verify reactive updates
4. `close_app()` → edit code → rebuild → `launch_app()` → repeat

### What to Check

| Check | How |
|-------|-----|
| Text renders correctly | `screenshot()` — no garbled glyphs, correct wrapping |
| Layout is correct | `dom_tree()` — verify x, y, width, height values |
| Styles applied correctly | `get_computed_styles(id)` — inspect resolved CSS properties |
| Colors/backgrounds | `screenshot()` — visual inspection |
| Click handlers work | `click()` → `wait_frame()` → `screenshot()` to see state change |
| Text content | `get_text_content(id)` to verify reactive values update |
| CSS class matching | `query_selector(selector: ".className")` to find styled elements |


## Development Notes

- **ui-zoo-desktop** is the primary way to iterate on the framework
- The shell layer handles window management and event loop integration
- Menu callbacks are fully implemented and trigger re-renders automatically
- RSX macro provides helpful error messages with typo suggestions
- Transparent windows use an intermediate render texture (swapchain textures don't support STORAGE_BINDING)

## Performance regressions

**The exact counter baselines are the performance contract.** Four files assert
**whole frames** (every non-timing counter exact, every unlisted counter `0`):
`crates/rinch-dom/tests/it/perf_counter_baselines/` (#877),
`crates/rinch-dom/tests/it/perf_regression_scenarios.rs` (one document per counter
increment site, #879), `crates/rinch/src/app/tests/perf_regression_tests/` and
`crates/rinch/src/app/tests/perf_regression_editor_tests.rs` (shell scenarios driven
the way the desktop loop drives them, through `app/tests/perf_expect.rs`).
`crates/rinch/src/app/tests/perf_stats_tests/` is exact on the counters it names,
not on the whole frame.

- **A PR that changes a baseline says why in its body**, for each moved
  counter, old → new: a fix, or a cost it accepts
  (`.github/pull_request_template.md`). A fall to `0` is a fix or an increment
  that stopped counting — say which. A pinned **finding** names its issue, and
  a fix must *lower* that number.
- **Never loosen an assertion to make it pass.**
- **Fonts:** declared line boxes pin only the vertical axis. Any horizontal
  text geometry needs the bundled Inter (`perf_expect::new_app`, text set in
  `sans-serif`), or the number moves with the host's fonts (CI is DejaVu).
- Updating, reading `RINCH_PERF` / `perf_stats`, and the rest:
  `docs/src/guide/performance.md#the-baselines-are-the-contract`.

**The baselines say which work a frame did; CI's `Perf` workflow says what it
cost** (`.github/workflows/perf.yml`, benchmarks in `crates/rinch-bench`).
It records Callgrind instruction counts (Gungraun) for every benchmark in the crate, on
each **push to `main`** (a promotion) and on the commit `main` was on before it,
so each promotion's range is measured once; a pull request into `develop` skips
it unless it carries the `perf` label, which measures its merge commit against
the current `develop` tip before merging (see CI below). The report
is a table in the job summary and, on a PR, one PR comment. The job fails past +3%
(`vars.PERF_REGRESSION_THRESHOLD`), or when a base that has the benchmarks
cannot run them. The base runs the head's benchmark sources, and its own when
those do not build there — a new bench calling a new API (#1036) — so the rest
are still compared and the new one shows as `new`; the report names what was
not compared, and fails unlabelled if the head's copy also edits an existing
scenario rather than only adding. The `perf-regression-accepted` label (on a `perf`-labelled PR; a push to
`main` has none) turns either failure into a warning, and the PR then explains the cost the same way a baseline change
does. Inside the measured operation the bench binary bump-allocates
(`rinch_bench::alloc`): glibc's malloc cost depends on heap history and moved
one count 7% between identical runs, and with the bump allocator runs agree to
about 0.03%. Counts are comparable only between runs on one machine.
`docs/src/guide/performance.md#ci-regression-job`.

## Documentation Requirements

**Always update user-facing documentation when adding or changing features:**

1. **User Guide** (`docs/src/guide/`): Update relevant guide pages when adding new user-facing features, APIs, or changing behavior
2. **API docs**: Ensure doc comments are added/updated for public APIs
3. **Internals** (`docs/internals/`): record how a mechanism works, and what changed, on the page for its area (see **Where the detail lives**). `CLAUDE.md` itself changes only for something every task needs, such as a new internals page in the index

Documentation locations:
- `docs/src/guide/hooks.md` - State management guide
- `docs/src/guide/menus.md` - Menu and shortcut guide
- `docs/src/guide/windows.md` - Window management
- `docs/src/guide/reactivity.md` - Signals, effects, memos
- `docs/src/guide/rsx-syntax.md` - RSX macro syntax
- `docs/src/guide/platform.md` - File dialogs, clipboard, system tray, notifications
- `docs/src/guide/game-engine.md` - Game engine integration (embed API)
- `docs/src/guide/video.md` - Video playback, loading libmpv, untrusted players
- `docs/src/guide/theming.md` - Theme system and CSS variables
- `docs/src/guide/components.md` - Component library
- `docs/src/guide/contenteditable.md` - Using the rich-text editor (Editor component, EditorHandle, commands)
- `docs/src/guide/editor.md` - Rich-text editor internals (model, schema, steps, plugins, view)
- `docs/src/guide/performance.md` - Performance counters, `RINCH_PERF`, the `perf_stats` MCP tool
- `docs/src/SUMMARY.md` - Table of contents (update when adding new pages)

Architecture documentation:
- `docs/src/architecture/overview.md` - System architecture and crate structure
- `docs/src/architecture/fine-grained.md` - Fine-grained reactive rendering
- `docs/src/architecture/render-scope.md` - RenderScope and NodeHandle API

Source code documentation:
- `crates/rinch-core/src/dom/` - NodeHandle, RenderScope, DomDocument trait
- `crates/rinch-dom/src/lib.rs` - RinchDocument implementation (Taffy + Parley + Vello)
- `crates/rinch-macros/src/dom_codegen/` - rsx! macro DOM code generation

## Visual Audit Workflow

Use the rinch MCP tools to systematically compare rinch rendering against expected browser rendering.

**Quick start:**
```
launch_app(package: "ui-zoo-desktop")   # Start app
screenshot()                        # View inline
query_selector(selector: ".class")  # Find elements
get_computed_styles(id: 123)        # Check CSS values
close_app()                         # Done
```

**Full workflow documented at:** `.claude/skills/visual-audit.md`

**Common issues and fixes:**

| Issue | Check | Fix Location |
|-------|-------|--------------|
| Borders appearing unexpectedly | `border_*_width` should be 0 for `border: none` | `computed_style/` - check `border-style` |
| SVG icons 0x0 | Missing inline width/height styles | Add `style="width: Xpx; height: Xpx"` |
| SVG `fill`/`stroke` or a shape's `cx`/`r`/`d`… not applying | They are cascaded (#3308): attribute < rule < `style`; an attribute that does not parse as the property is dropped; an absent `fill` is black. Check `computed_style.svg` and `svg_geometry` | `svg_hints.rs`, `computed_style/from_stylo/svg.rs`, `paint/svg/` |
| currentColor not resolving | An SVG paint keeps `currentcolor` symbolic (`SvgPaintValue::CurrentColor`) and resolves it against the shape's own `color` | `computed_style/svg.rs`, `paint/svg/mod.rs` |
| Reactive state not updating | Need `{|| expr}` closure syntax | Component render method |
| Menu active state stale | Missing reactive effect | Add `create_effect()` for class updates |

## rinch-web's browser tests: engine answers and clipboard events

Browser tests that pin what the browser itself answers state each engine's
answer (`crates/rinch-web/tests/it/support/engine.rs`), and build clipboard events
with `tests/it/support/clipboard.rs` (Firefox drops a synthetic event's
`clipboardData`). Setup and the known engine differences:
`docs/src/guide/wasm.md#browsers-and-running-the-browser-tests`.

## History of CLAUDE.md's size

This file is loaded into every session and every subagent, so its size is paid on every turn. It holds the orientation, the build and CI rules, and an index. **The detail lives in `docs/internals/`**, one page per area, read on demand. When you learn or change how something works, write it on the matching internals page (or a new one, added to the index below). Add to this file only something every task needs. Until 2026-10-22 everything was appended here, and the file reached 695 KB (about 175k tokens).

On 2026-12-17 it was 41,155 bytes, with `.claude/rules/rinch-best-practices.md` (8,922 bytes, loaded for UI paths) beside it, and was cut to under 8 KB for the two together, as `~/.claude/rules/context-files.md` requires. The best-practices rules were folded into the `rinch:rinch` skill (`claude-plugin/skills/rinch/SKILL.md`), which held most of them already; the rest of CLAUDE.md moved to this page, `component-model.md`, `ci.md` (the toolchain pin, the tier summary), `dependencies.md` (the pins at a glance) and `state-and-threading.md` (untracked app callbacks).
