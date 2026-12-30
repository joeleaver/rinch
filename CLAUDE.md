# CLAUDE.md

Guidance for Claude Code in this repository.

## Keep this file short

It is loaded into every session and subagent and paid on every call, so it and anything it imports (plus `.claude/rules/`) stay **under 8 KB together** (`wc -c`; `~/.claude/rules/context-files.md`). It holds what nearly every task needs; detail lives in `docs/internals/`, one page per area. Learned how something works? Write it on that page, not here. A code comment citing "CLAUDE.md" and a section name means a section now in `docs/internals/`: `grep -rn '<name>' docs/internals/`.

## What rinch is

A lightweight cross-platform Rust GUI library on rinch-dom (an HTML/CSS DOM on Stylo, Taffy for layout, Parley for text), rendered by Vello on wgpu (`gpu`/`gpu-renderer` feature) or tiny-skia (software, always on desktop); winit (pinned fork), softbuffer or wgpu presentation, muda menus. `rinch-web` drives the browser's own DOM through web_sys.

**Declarative UI, fine-grained reactivity:** a component function runs **once**; `rsx!` generates DOM construction code and `{|| expr}` closures become Effects that update single nodes. No re-renders.

**Before writing or editing rinch UI code** (`rsx!`, `Signal`, `#[component]`, components, examples), load the `rinch:rinch` skill (source: `claude-plugin/skills/rinch/SKILL.md`). Most violations compile and fail silently.

Dependencies are rev-pinned forks under `joeleaver/` (taffy, parley, vello, stylo, winit, yrs, tiny-skia, webrtc-rs; wgpu 30 from crates.io): each a dependency, not a `[patch]` (the one `[patch.crates-io]` entry is stylo-fork's `selectors`, for css-inline). Read `docs/internals/dependencies.md` "The pins at a glance" before touching any `Cargo.toml` dependency line.

## Read before you touch (`docs/internals/`)

- `dependencies.md`: pins, line breaking, white space, tabs, NBSP, justify, text-overflow
- `component-model.md`: `Element`, `#[component]`, `Component` trait, prop wrapping, reactive rsx
- `components.md`: Tabler icons, container defaults, child observers, `Slider`
- `app-and-windows.md`: `App` builder, app-bundled fonts, Wayland `app_id`, resize handles, activation tokens, windows, borderless/overlay/layer shell, winit and Vello forks
- `state-and-threading.md`: signals, memos, stores, batches, effects, `note_host_change`, cross-thread `send`, the main-callback queue, untracked callbacks
- `web-shared-memory.md`: a web worker on the page's memory (`+atomics`): what locks do, the list
- `menus.md`: menus, checkbox/radio items, shortcut parsing, DOM menu bar
- `editor.md`: the rich-text editor: model, steps, history, embeds, paste, links, input rules, collab (yrs)
- `pointer-drag-tooltips.md`: DOM drag attributes, `Drag`, touch, auto-scroll, file drop, `title` tooltips, button rules
- `focus-and-keyboard.md`: focus arbiter, key handlers, selection, Tab order, dismiss stack and key entries, `trap_focus`, `lock_scroll`, `data-nofocus`, key auto-repeat
- `paint-and-damage.md`: renderer choice, named damage, GPU partial frames, dirty regions, scrollbars, viewport holes
- `layout-and-style-invalidation.md`: layout/style invalidation, re-measure, text caches
- `positioning.md`: absolute/fixed, containing blocks, static position
- `clipping-stacking-hit-testing.md`: clipping, stacking, transforms, hit testing
- `platform.md`: images, DevTools, debug/MCP server, dialogs, clipboard, tray, theme, fonts
- `game-engine.md`: `RenderSurface`, GPU sharing, the embed API
- `reactive-rendering.md`: `remove`/`discard`, scope ownership, transitions, animations
- `rsx-control-flow-and-props.md`: `if`/`for`/`match`, keyed rows, `_fn` props, rsx prop rules
- `common-issues.md`: a rendering surprise (UA defaults, tables, selectors, sizing)
- `rtc.md`, `video.md`, `spellcheck.md`, `html-cleaning.md`, `accessibility.md`: those crates
- `memory.md`, `memory-gpu.md`: memory and VRAM, the probe, bounded caches
- `ci.md`: workflows, tiers, required checks, promotion, red `develop`, shards, the toolchain pin
- `dev-workflow.md`: crate map, the rinch MCP loop (`launch_app`, `screenshot`, …), visual audits, perf baselines, which docs to update

Guides: `docs/src/guide/`; architecture: `docs/src/architecture/`; designs: `docs/design/`.

## Build, test, run

```bash
cargo build                                  # all crates
cargo run -p ui-zoo-desktop                  # primary dev target (component zoo, editor)
cargo clippy --workspace --all-targets -- -D warnings   # CI's lint set
cargo fmt
RINCH_TREE_CHECK=1 cargo test -p <crate>     # layout-tree invariants after every layout, debug builds; a violation fails the test (#584); CI sets it
```

rinch-web's browser tests run in Chrome and Firefox (CI runs both; test a web change in both): `CARGO_TARGET_WASM32_UNKNOWN_UNKNOWN_RUNNER=wasm-bindgen-test-runner CHROMEDRIVER=… cargo test -p rinch-web --target wasm32-unknown-unknown` (or `GECKODRIVER=…`); see `docs/src/guide/wasm.md`.

`rust-toolchain.toml` pins one exact Rust (1.99.0) for local and CI: never write `cargo +stable`/`+<version>`. After pulling a bump, `cargo clean`. Bumping it is its own PR (`ci.md`, "The Rust toolchain pin").

Verify UI changes in the running app with the rinch MCP tools (`launch_app`, `screenshot`, `dom_tree`, `click`, `close_app`); `absolute` boxes and input tools are logical pixels, screenshots physical (`dev-workflow.md`).

## CI: develop and promotion

Branch from `develop` and open every PR into it (`git switch -c <branch> origin/develop`, `gh pr create --base develop`).
- **Per PR:** `fmt`, the `clippy` jobs, `check-android`/`-macos`/`-freebsd`/`-windows`, `docs (rustdoc)`, `test-changed (…)` (tests of touched packages and dependents).
- **Per landing** (push to `develop`, `landing.yml`): every `test (…)` shard, `test-wasm`, `docs (full)`, the lints.
- **Promotion:** fast-forward `main` to a `develop` commit whose landing run passed (`git push origin <sha>:main`, at least daily).
- **Per release** (each promotion and nightly): `test-gpu (lavapipe)`, Perf (Callgrind, fails past +3%; a PR opts in with the `perf` label).

A red `develop` comes first: revert the culprit's merge (`git revert -m 1 <merge>`) and send the failure to its author. An urgent fix to `main` is a PR into `main`, then merged back into `develop`. "No checks" is never a pass. Traps (retargets, stacked PRs, conflicts): `ci.md`.

## Rules for most work

- **Perf counter baselines are the contract** (`perf_counter_baselines/`, `perf_regression_scenarios.rs`, `perf_regression_*tests`). Never loosen one to pass; a PR moving one says why per counter, old → new, in its body. Detail: `dev-workflow.md`.
- **Update docs with every feature change:** the guide page in `docs/src/guide/` (and `SUMMARY.md`), doc comments on public APIs, and the area's `docs/internals/` page. This file changes only for something every task needs.
