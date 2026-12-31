# CI: develop, landing and promotion

Read this page when your task touches: GitHub Actions workflows, which checks a pull request gets, merging, a red `develop`, promoting to `main`, an urgent fix, retargeting a stacked PR, adding an integration test (one program per crate).

## The model

Work lands on **`develop`**; **`main`** only ever moves to a `develop` commit that passed the
full suite. Three tiers of checks:

| Tier | Runs on | Checks (exact names) |
|---|---|---|
| **Per-PR** (`ci.yml`, `docs.yml`) | every pull request into `develop` | `fmt`, `clippy`, `clippy-wasm`, `clippy-android`, `check-android`, `check-macos`, `check-freebsd`, `check-windows`, `test-changed (unit)`, `test-changed (integration-1)`, `test-changed (integration-2)`, `test-changed (feature-gated)`, `test-changed (feature-gated-2)`, `docs (rustdoc)` |
| **Landing** (`landing.yml`) | every push to `develop` (a merged PR); a pull request into `main` | `test (unit)`, `test (integration-1)`, `test (integration-2)`, `test (feature-gated)`, `test (feature-gated-2)`, `test-wasm`, `docs (full)`, and the lints again: `fmt`, `clippy`, `clippy-wasm`, `clippy-android`, `check-android`, `check-macos`, `check-freebsd`, `check-windows` |
| **Release** (`release.yml`, `perf.yml`) | every push to `main` (a promotion), nightly on `develop`, by hand; `test-gpu` and `vp8-bindings` also on a pull request into `main` | `test-gpu (lavapipe)`, `vp8-bindings (newest libclang)`, `instruction-counts` (and its `comment`) |

The landing run also runs the per-PR lints again, on the merged commit, so that one run holds
every check `main` requires ("One landing run" below); it is what writes their caches. Perf's `instruction-counts` is an opt-in on a pull request into
`develop`: the `perf` label runs it against the current `develop` tip ("Perf" below). The
visual tests (`visual-tests.yml`) are dispatch-only. The docs deploy runs on a push to `main`.

**Required checks.**

- **`develop`** requires the per-PR tier: `fmt`, `clippy`, `clippy-wasm`, `clippy-android`,
  `check-android`, `check-macos`, `check-freebsd`, `check-windows`, `test-changed (unit)`,
  `test-changed (integration-1)`, `test-changed (integration-2)`,
  `test-changed (feature-gated)`, `test-changed (feature-gated-2)`, `docs (rustdoc)`.
- **`main`** requires the landing tier and the lints: `test (unit)`, `test (integration-1)`,
  `test (integration-2)`, `test (feature-gated)`, `test (feature-gated-2)`, `test-wasm`,
  `docs (full)`, `fmt`, `clippy`, `clippy-wasm`, `clippy-android`, `check-android`,
  `check-macos`, `check-freebsd`, `check-windows`. All of them are jobs of the one `landing.yml` run on the push to `develop`
  and attach to that commit, so the promotion push of that commit satisfies them (next section).
  `main` must not require a pull request, or the promotion push is refused.
- The release tier is not required: it runs *after* promotion. A release is cut only from a
  `main` commit whose Release checks and Perf run passed.

A new or renamed required job is added to the branch's list in the same change
(`gh api repos/joeleaver/rinch/branches/<branch>/protection/required_status_checks`), or a PR
merges with it red.

**No required check may be skipped by anything a PR controls.** GitHub counts a skipped check
as passing, and a check that a trigger's path or branch filter kept from running never reports,
so a branch requiring it waits for ever. So every per-PR job runs on every pull request, with
no job-level `if` but one on the event or the base branch. `test-changed` decides *inside* the
job what to test and, when a PR changes no Rust, says so and passes. The `test (…)` shards and
`test-wasm` have no `if` at all, nor has any other job of `landing.yml`; `docs.yml`'s
`docs (full)` skips a pull request (an `if` on the event; `docs.yml` runs only for pull
requests into `develop`, which does not require it).

A PR's push cancels its own previous run, in progress or not. A push's run that has started is
never cancelled, on `develop` or on `main` (#3410). On `develop` it used to be: a landing run
takes 25–30 minutes and merges land every 5–15, so each run was cancelled by the next merge, and
on 2026-12-14 twelve in a row never finished and nothing could be promoted. Now `landing.yml`'s
concurrency group (the one workflow whose `develop` runs produce `main`'s required checks, "One
landing run") lets the running run finish and holds one pending run; a newer
push replaces the pending one, as GitHub does in any concurrency group (the newer commit contains
the older one). So while merges come in quickly each finished run covers several merges, and one
always completes. A re-run of a push's run (`gh run rerun`) is not in that group but in
one of its own ("Recovering a missing check"). On `main`, a `docs.yml` run waiting behind the one before it is replaced the
same way, and the newer run builds and deploys the newer docs. (`docs (full)` on `main` is not what promotion
checks: the promoted commit already passed it on its push to `develop`.) The release tier keys
its `main` runs by commit, so none replaces another.

## Promotion

Promotion moves `main` to a `develop` commit whose landing run passed, at least once a day:

```bash
git fetch origin
sha=$(git rev-parse origin/develop)      # or an older develop commit, see below
gh api "repos/joeleaver/rinch/commits/$sha/check-runs?per_page=100" \
  --jq '.check_runs[] | "\(.conclusion // .status)\t\(.name)"' | sort
git push origin "$sha:main"
```

It is a fast-forward of a tested commit: no merge, no new commit, no `--force`. Branch
protection checks the required checks on `$sha` and refuses the push unless all of them passed.
If the newest `develop` commit's landing run is red or still running, promote the newest one
whose run passed. A landing run that has started always finishes, but one still waiting is
replaced by a newer push's, so a commit merged while a run was in progress may never get checks;
promote the later one, which contains it.

### One landing run

Every check `main` requires is a job of the push run of `landing.yml` (#3446): the `test (…)`
shards, `test-wasm`, the six lints and `docs (full)`. They used to come from three push
workflows, `landing.yml`, `ci.yml` (the lints) and `docs.yml` (`docs (full)`), each with its
own concurrency group. After #3411 each group let its running run finish and replaced its own
pending run, but the three queued independently and finished on different commits: on
0c89adce0 Landing and Documentation passed while its CI run was replaced before it started (0
jobs), so it could not be promoted, and with merges every few minutes few commits ever had all
three. (Before #3411 `docs.yml` cancelled its `develop` runs, and 706dc5f6b could not be promoted
for want of `docs (full)`.) In one workflow the jobs of a run share its commit, so the run that
completes leaves that commit with every required check.

The check names stay exactly what branch protection lists, so the jobs are `landing.yml`'s own,
not called workflows (a called workflow's check is named `caller / job`). Their steps are
composite actions shared with the per-PR workflows: `.github/actions/lint/<job>` for each lint
(run by `ci.yml`'s job of the same name) and `.github/actions/docs-full` (run by `docs.yml`'s
`docs (full)`, which deploys on a push to `main`). Each job body is a checkout and the action,
identical in both files; `test_retarget_checks.py` (in the `fmt` check) fails if one drifts.
`test-wasm`'s steps are a composite action as well, `.github/actions/test-wasm`, though no
per-PR job runs it: it keeps `landing.yml` under the source-size limit (#3448). The job keeps its
name, timeout and environment (the test budget and the echo ports) in `landing.yml`.
The three workflows' `CARGO*` variables are equal too, and checked by the same test:
`Swatinem/rust-cache` hashes them into its key, so a twin with other values would read a cache
entry that only the landing run (on a push to `develop`) writes, under another key.
`feature_gated_lints.py` reads `ci.yml`'s `clippy` job through to the action's steps.

So `ci.yml` runs only for pull requests into `develop` (and a retarget's call, and a dispatch),
and `docs.yml` for pull requests into `develop`, pushes to `main` and a dispatch. The per-PR
tier is unchanged: `docs (rustdoc)` and the `test-changed (…)` jobs run on every pull request
into `develop` as before, and a pull request into `main` (the urgent-fix path) gets `main`'s
checks from `landing.yml` alone.

**Recovering a missing check.** If the commit to promote has a landing push run that was
replaced while it waited (cancelled, 0 jobs) or failed on a flake, re-run that push run:

```bash
run=$(gh run list --workflow landing.yml --event push --commit "$sha" \
  --json databaseId --jq '.[0].databaseId')
gh run rerun "$run"                 # `--failed` re-runs only a red run's failed jobs
gh run view "$run" --json attempt,status   # wait for the new attempt to show, then:
gh run watch "$run" --exit-status
```

(Watched at once, `gh run watch` can still see the previous attempt's result and exit with it.)

A re-run is a new attempt of the same push run, in the same check suite, and branch protection
counts its checks. It runs that commit's workflow file on that commit, whatever `develop` is now.
It is grouped by its own run id (`github.run_attempt` above 1, #3462), so it starts beside a run
in progress, never replaces the newest push's pending run, and the next merge cannot replace it.
In the push group it would do both: on a scratch branch a re-run there cancelled the newest
commit's pending run. Usually there is no need: promote the newest commit whose run passed,
which contains the older one. Re-run when that specific commit is wanted, for example when every
later commit is red.

**Dispatching is not a recovery path** (#3462). Branch protection does not reliably count a
dispatched run's checks. On 686c4fd14 the push runs of Landing and Documentation had been
replaced while waiting; `landing.yml`, `ci.yml` and `docs.yml`, dispatched on that commit, all
passed, so every required name had a successful GitHub Actions check run, and promotion was still
refused, `GH006 ... 6 of 13 required status checks are expected`: the six test checks, which
existed only in the dispatched Landing run. The lints counted from the push CI run, and of the
three dispatched runs only Documentation's `docs (full)` counted. On a scratch branch with the
same kind of rule (each check pinned to app 15368), three dispatched workflows counted for none
of their checks on a commit whose push runs had been replaced, and for one of the three on a
commit with no push runs at all; re-running the replaced push run made its check count. GitHub's
commit rollup (`statusCheckRollup` in GraphQL, the checks box on a PR) leaves dispatched runs out
altogether. So a dispatched run's result may or may not stand in for a check, green or red: do
not dispatch `ci.yml`, `docs.yml` or `landing.yml` on a `develop` commit to change what can be
promoted. A dispatch is still a way to run the suite on a branch and read the result.
"N of M required status checks are expected" names checks with no countable run at all, not
pending or failing ones.

**Why the base cannot move between test and merge on `main`** (audit hole 2). A pull request's
run tests GitHub's merge of its head into the base *of that moment*; if the base moves before
the merge, the merged tree is one no run tested. On `develop` that remains possible, and the
landing run on the push is what catches it. On `main` it cannot happen: the landing run of a
push checks out the pushed commit itself, the promotion pushes that same commit, and a
fast-forward adds nothing beside it. The tree on `main` is exactly the tree that passed, and the
protection rule refuses any commit that did not pass.

**After promotion** the Release checks and Perf run on the push to `main`. A failure there is a
red check like any other: fix it on `develop` (or revert the merge that caused it), and the fix
reaches `main` with the next promotion. `main` is never fixed directly except by the urgent-fix
path below.

## A red `develop`

A red landing run blocks promotion, so it is the top priority. Find the merge that broke it (the
failing test's area, or the landing runs of the merges in between) and revert it at once rather
than fixing forward on `develop`:

```bash
git switch -c revert-<pr> origin/develop
git revert -m 1 <merge-sha>
gh pr create --base develop --title "revert: #<pr> (red develop)" --body "…"
```

The failure goes back to the PR's author, with the failing job's link. The author reopens the
work on a new branch from `develop` (a revert of the revert plus the fix) and it lands through a
new PR.

## The urgent-fix path

When `main` itself needs a fix that cannot wait for a promotion (a broken release, a security
fix), open a pull request into `main` from a branch cut from `main`:

```bash
git switch -c fix/<what> origin/main
gh pr create --base main
```

A pull request into `main` runs the landing tier, which holds every check `main` requires, and
the release tier's `test-gpu` before it merges (not `test-changed` or `docs (rustdoc)`, which
the full suite and `docs (full)` cover). Merge it with a merge commit, then bring `main` back into `develop` at once with a
pull request from a branch of `main` into `develop`. Until that lands, `main` has a commit
`develop` lacks, and a promotion push is not a fast-forward and is refused.

## Branches, worktrees and pull requests

Every branch starts from `develop` and every PR targets it:

```bash
git fetch origin
git switch -c fix/<issue>-<what> origin/develop
gh pr create --base develop
```

`develop` is the default branch, so a new worktree or a PR opened without `--base` gets it. A
stacked PR targets its parent's branch; retarget it to `develop` before the parent's branch is
deleted ("Retargets" below). Merge into `develop` with a merge commit once review passes and the
per-PR checks are green. There are no `batch/` branches any more: each PR lands on its own, and
the landing run of its merge tests it with everything before it.

## Tests of what changed

`test-changed (…)` runs, on a pull request, the tests of the packages its diff touches, in the
landing tier's five shards (`unit`: lib, bin and doc tests and the examples' build;
`integration-1` and `integration-2`: integration tests by package; `feature-gated` and
`feature-gated-2`: the landing shards' own feature-set lines; "The `test` shards" below).
`.github/scripts/changed_crates.py` selects them from GitHub's merge commit against its
first parent (`HEAD^1`, the base tip):

- a changed file belongs to the workspace member whose directory holds it (the deepest one);
- then every package that depends on a selected one, by any kind of path dependency, is
  selected, transitively;
- a changed file is also a change to each package that **declares** it reads it (below): a
  reader whose declaring file is a library source or build script brings its dependents too; a
  reader whose declaring files are only integration tests, benches or examples (under `tests/`,
  `benches/`, `examples/`, and pulled into no library by `#[path]` or `include!`) is selected
  alone, since what they read changes no other package;
- a change to `Cargo.lock`, the workspace `Cargo.toml`, `rust-toolchain.toml`, `.cargo/` or the
  `apt-install`, `deps-opt-level` or `rust-toolchain` action selects the whole workspace
  (`--workspace`, as the landing shards). Those change what every package is built with or
  tested against: the compiler, the dependencies' code, the system libraries and the fonts the
  text tests measure with. A canary would show only that the job still runs;
- a change to `ci.yml`, the selection scripts or any other composite action adds two canary
  packages, `rinch-core` (in `integration-1`) and `rinch-words` (in `integration-2`), so a PR
  that edits how the job runs proves every shard still runs tests. Every `test-changed` job
  checks, on the real `cargo metadata` and whatever the PR changes, that each canary is a member
  with a library and integration tests and that the canaries cover both integration shards
  (`check_canaries`, #3183): a canary that lost its `tests/` would otherwise make its shard
  report "Nothing to run" and pass, a silent zero.

**Reads outside a package are declared.** A source that reads a file outside its own package
(another crate's fixture or font, a shared test table, a ratchet that scans every crate, a test
that parses a workflow) declares it in its package's `Cargo.toml`, per file, with
repository-relative paths (a directory ends in `/`):

```toml
[package.metadata.ci.reads]
"tests/it/data_attr_ratchet.rs" = ["crates/"]
"tests/it/gpu_faux_bold_2296.rs" = ["crates/rinch-dom/assets/fonts/Inter-Regular.ttf"]
```

Before it selects anything, the script audits every member's `.rs` files (sources, tests,
benches, examples, build scripts) and fails the job when a file shows one of these shapes
without an entry: `include!`/`include_str!`/`include_bytes!` or `#[path]` of a path outside the
package; a string literal that climbs (`"../x"`, `"/../x"` after `env!("CARGO_MANIFEST_DIR")`,
`".."`); `.parent()` or `.ancestors()` in a file that starts from `CARGO_MANIFEST_DIR`,
`manifest_dir()`, `crate_root()` or `current_dir()`; a lookup of the repository root (`CARGO_WORKSPACE_DIR`, `--show-toplevel`,
`ls-files`). Where the literal resolves to a tracked file, the entry must cover it. An entry
must name a tracked file of the package and tracked paths outside it, or `target/` or
`.scratch/` for a test that only touches build output or writes review images there (those
select nothing). A literal that is not a path at all (a `".."` key, a `lo..hi` separator, a
library name the loader must refuse) is marked on its line, or the comment line above it, with
`// ci-reads: not a read: <why>`. Comment lines are not searched. The self-test
(`test_changed_crates.py`) proves each shape fails undeclared.

**Builds that do not depend on their folder.** A compiler cache (kache here) shares a compiled
crate between worktrees only when its inputs and output are the same in each. One crate that
writes the build's path into its output is compiled again in every new worktree, and so is
every crate above it. So no source uses `env!("CARGO_MANIFEST_DIR")`: a test asks at run time
(`rinch_core::test_program::manifest_dir()`, which reads the variable cargo sets for the
process), and `include_str!` takes a path relative to the file. The same job refuses the macro
(`Workspace.baked_paths`; it reads the files the audit reads, well under a second). It reads our
sources only, so it cannot see a dependency's macro that expands to one: gungraun's do, and
rinch-bench's benches hold the path. A build script names a generated file by `env!("OUT_DIR")`
in the code it writes, never by its absolute path; the `clippy` job refuses that in any crate,
dependencies included (`.github/scripts/generated_paths.py`, which reads the `OUT_DIR`s cargo
reports). To find a crate that is compiled again in a second folder, build one commit in two
worktrees and run `kache explain <crate>`: it names the input that differs, and "a dependency"
means the cause is further down.

Each shard turns the selection into cargo commands: `test -p … --lib --bins` and `test -p …
--doc` and `build -p … --examples` for `unit`, `test -p … --test '*'` for an integration shard,
naming the selected packages with integration tests that belong to that shard plus every
selected package without any (for their features, as the landing shards keep them), each only
when some selected package has such a target (cargo fails a `--lib` or `--test` that matches
nothing). A selection of the whole workspace runs the landing shards' own commands.

**The feature-gated shards run `landing.yml`'s own lines** (#3402). The target shards build each
package with its default features, so a test behind a feature the defaults leave off never ran
per PR: #3396 changed only rinch-editor-core's Markdown code, `serialize::markdown` is
`#[cfg(feature = "markdown")]`, and its tests (unit and `it`'s `markdown_*`) ran nowhere until
the landing's `cargo test -p rinch-editor-core --features serde,markdown`. Now
`test-changed (feature-gated)` and `test-changed (feature-gated-2)` read the `cargo test` lines of
the landing shard of the same name (`feature_gated_lints.landing_commands`, which the `clippy`
job's lint check reads too) and run, unchanged and in order, each line whose `-p` package is
selected, plus each line the PR adds or changes there (against the base's `landing.yml`), even
for a package it does not otherwise select. There is no second list to keep in step: a new
feature set goes in `landing.yml` and runs per PR from then on. The packages this covers today
are every one the landing gives non-default features: `rinch` (its `--no-default-features`
sets), `rinch-editor-core` (`serde,markdown`), `rinch-editor-view` (`collaboration`),
`rinch-rtc` (`media,media-vp8,media-screen`; libvpx is installed for `feature-gated-2` only, as
on the landing) and `rinch-dom` (`--no-default-features --test it`). `test-wasm`'s feature sets
are browser runs and stay landing-only. The script refuses a feature-gated shard holding
anything but comments and `cargo test` lines (an `export`, a `cd`, a `|| true` would be lost
to the copy), a `VAR=value` prefix that is not plain, a word the shell would expand or treat
as syntax (`$`, a glob, a quote, a redirect, a pipe: the copy re-quotes each word, so it would
reach cargo as a character), a package that is not a member, and a
feature-gated shard other than the two `FEATURE_GATED_SHARDS` (a third needs its job in
`ci.yml`'s matrix, which the self-test checks names every shard). A change to a package that
rinch depends on selects rinch, so its six lines (about a quarter of an hour, as the landing
shard) run beside the other shards, not after them. With nothing to run, the job says so in its summary
and passes, and its setup steps are skipped (steps, never the job). The script's self-test
(`test_changed_crates.py`) runs first, so a PR that breaks the selection is red.

**What it does not catch**, and the landing run does: `test-wasm` and the GPU tests; a
feature-gated line of a package the PR does not select (it is still *compiled* per PR, tests
included, by the `clippy` job's "Lint the landing tier's feature-gated sets" step; see "The
`test` shards"); a test alive only because an unrelated package turns its feature on (with `-p`,
cargo unifies features over the selected packages only); and a read outside the package that
none of the audited shapes shows, such as a path assembled by `format!` from pieces that do not
climb, or taken from an environment variable, or a file that climbs from a directory handed to
it by another file. The audit is a tripwire for the ordinary shapes, not a proof: a test written
in another shape must still be declared, and review checks that it is. Its last line of defence
is the landing run, which tests everything. To run a shard's selection (and the audit) locally:

```bash
python3 .github/scripts/changed_crates.py --base origin/develop --head HEAD --shard unit
python3 .github/scripts/changed_crates.py --base origin/develop --head HEAD --shard feature-gated-2
```

Each output line is a whole shell command (`cargo …`, or a feature-gated line with its
`VAR=value` prefix), which the job `eval`s.

## The cross-platform lints

The runners are Linux, so code under another `target_os` is built only by a job that
cross-checks it: `cargo clippy --target <triple> -- -D warnings`, which type-checks without
linking and so needs the target's standard library and no SDK or sysroot. Each is a per-PR
check (and a landing lint again), with its steps in `.github/actions/lint/<name>`:

| Check | Targets | What it covers |
|---|---|---|
| `check-android`, `clippy-android` | `aarch64-linux-android`, `x86_64-linux-android` | the Android shell and `rinch-android`'s JNI half |
| `check-macos` | `aarch64-apple-darwin`, `x86_64-apple-darwin` | the macOS desktop shell (panel, native menu bar, tray, notifications) |
| `check-freebsd` | `x86_64-unknown-freebsd` | the desktop shell on the BSDs (#3673) |
| `check-windows` | `x86_64-pc-windows-msvc` | the Windows desktop shell (the DirectManipulation touchpad, native menus, tray, notifications, hotkeys, overlays; #3686) |

**`check-freebsd`.** winit's X11 and Wayland backends run on FreeBSD, DragonFly, NetBSD and
OpenBSD, and rinch has code for them under `cfg(any(target_os = "linux", target_os = "freebsd",
…))` or the `freedesktop` alias (`crates/rinch/build.rs`, the same five): the X11 held-buttons
query (`shell/held_buttons`, #3661), rfd's portal runtime, the tray and the DOM menu bar (#3716),
notifications, global hotkeys and the winit X11/Wayland shell (a window's app id, layer shell,
overlays, the colour-scheme portal; #3723), the tokio, ksni and x11rb dependency tables. FreeBSD stands for the four: every BSD cfg in the
tree names them together, and of the two with a prebuilt standard library (OpenBSD's and
DragonFly's are tier 3) one target is enough to catch a Linux-only API. It checks `rinch --lib
--tests` in three feature sets: the default features with every optional one rinch supports
there (`system-tray,components,theme,file-dialogs,clipboard,a11y,video,html,notifications,global-hotkeys,surface-worker`), the bare default
features, and the bare `windowing` (`--no-default-features`), where a helper only an optional
feature calls goes unused. The default `desktop` builds there since muda 0.22 (#3716; muda has
had a GTK 3 backend on the BSDs since 0.17.2). `notifications` and `global-hotkeys` run Linux's
backends there (#3723); before, they reported `Unsupported` and their plumbing failed the check as
dead code under `-D warnings`. Some build scripts ask pkg-config even for a check: fontique's
`yeslogic-fontconfig-sys` and the gtk-rs `-sys` crates under muda. They refuse a cross target
unless `PKG_CONFIG_ALLOW_CROSS=1`; the job installs `libfontconfig-dev` and the GTK 3 development
packages for them to find, and only link flags (unused by a check) come from the host's copies.
No cargo cache ("The cargo caches"). Locally, the job's three lines (with those packages
installed):

```bash
rustup target add x86_64-unknown-freebsd
export PKG_CONFIG_ALLOW_CROSS=1
cargo clippy -p rinch --lib --tests --target x86_64-unknown-freebsd \
  --features system-tray,components,theme,file-dialogs,clipboard,a11y,video,html,notifications,global-hotkeys,surface-worker \
  -- -D warnings
cargo clippy -p rinch --lib --tests --target x86_64-unknown-freebsd -- -D warnings
cargo clippy -p rinch --lib --tests --target x86_64-unknown-freebsd --no-default-features \
  --features windowing -- -D warnings
```

**`check-windows`.** The code under `cfg(target_os = "windows")` (a precision touchpad's scroll
through DirectManipulation, `shell/rinch_runtime/windows_touchpad`, #3658; the native menus and
the menu bar a borderless window draws; the tray, notifications, global hotkeys, overlay windows,
the held-buttons query, reduced motion, text rasterization; the `windows`/`windows-sys`
dependency tables) was built by no job until #3686, so it was compile-checked only by hand. It
checks `rinch --lib --tests` for `x86_64-pc-windows-msvc` in `check-freebsd`'s three feature sets
(every optional feature rinch supports there, the bare defaults, the bare `windowing`). A check
does not link, so no MSVC tools or Windows SDK are needed, and no system package either. No cargo
cache, as for `check-freebsd`. Locally:

```bash
rustup target add x86_64-pc-windows-msvc
cargo clippy -p rinch --lib --tests --target x86_64-pc-windows-msvc \
  --features system-tray,components,theme,file-dialogs,clipboard,a11y,video,html,notifications,global-hotkeys,surface-worker \
  -- -D warnings
cargo clippy -p rinch --lib --tests --target x86_64-pc-windows-msvc -- -D warnings
cargo clippy -p rinch --lib --tests --target x86_64-pc-windows-msvc --no-default-features \
  --features windowing -- -D warnings
```

## Perf

`perf.yml`'s `instruction-counts` measures every push to `main` against the commit `main` was on
before it (`github.event.before`), so a promotion is measured once over everything it promotes.
The report is the job summary. A failure there is a red release check: fix it on `develop`, or
revert the merge that caused it, before the next promotion. To measure a PR before it lands, put
the `perf` label on it (and `perf-regression-accepted` with it if the cost is accepted): it then
runs against the current `develop` tip and posts one PR comment. `workflow_dispatch` measures
any commit against its first parent, or against the `base` input.
`docs/src/guide/performance.md#ci-regression-job`.

## The runner image

Every workflow runs on **`ubuntu-24.04`**, pinned rather than `ubuntu-latest` (#1901). On 2026-10-25
`ubuntu-latest` moved to Ubuntu 26.04 with no change on our side, and main went red: the
transitional `libgdk-pixbuf2.0-dev` was gone, and `libspa` 0.8's bindgen output lost
`spa_pod_builder`'s fields. Moving to a new image is its own PR with a green landing run
(#1902 tracks 26.04). The apt cache key carries `ImageOS`, so a new image starts with a
cold `.deb` cache.

One job is on `ubuntu-26.04` on purpose: the release tier's `vp8-bindings (newest libclang)`
(#3281). rinch-rtc's `media-vp8` generates libvpx's bindings with bindgen at build time,
through the machine's libclang, and env-libvpx-sys's bindgen 0.68 emitted every libvpx
struct empty under libclang 22, which 24.04 (libclang 18) cannot show. The job pins
`LIBCLANG_PATH` to the newest libclang on the image, fails if that is older than 22, and runs
rinch-rtc's VP8 tests (an exact count, 6): `native_codec/vp8.rs` fails the build when a
libvpx struct it uses comes out empty, and its tests read libvpx's own defaults back through
the bindings. It also builds rinch-rtc's `media-screen` there, the build `libspa-sys` 0.8's
bindgen broke under libclang 22 (#3326); screen share now generates no bindings, and the
per-PR `clippy` job fails if the `pipewire`/`libspa` crates come back. It has no cargo cache
(its image is not the others').

### apt packages

**Every apt command in CI goes through `.github/actions/apt-install`** (the `.deb` cache is
under "The cargo caches" below). Before `apt-get update`, the action runs
`drop-unused-sources.sh`, which removes the apt sources the runner image adds that no rinch
job installs from: Microsoft (`packages.microsoft.com`) and Google Chrome (`dl.google.com`;
the Chrome browser stays, only its apt source goes). `apt-get update` exits 100 if any one
source fails, every later step is skipped, and the job goes red without compiling anything. Both
sources have done that: Chrome's CDN served a `Packages.gz` that didn't match its index
(#1792), and Microsoft answered `InRelease` with 403 Forbidden in `check-freebsd` and in
`docs (rustdoc)` (#3753). The script matches a source by the host it points to, not its file
name. It deletes only files under `sources.list.d` that list nothing but unused hosts, and fails
if one of those hosts is still configured afterwards (in the main `sources.list`, which it
doesn't delete, or in a file shared with a needed source) or if no source is left at all. The Ubuntu archive
and any source a job does need are left alone, and their failures stay fatal: no `|| true`, no
retry. A new unused source goes in the script's `unused` pattern, with its reason, not in a
workflow. `.github/scripts/test_apt_sources.py` (run by `fmt`) tests the script on fixture
directories, and fails if a workflow, action or script under `.github` outside `apt-install`
runs `apt`/`apt-get` `update`, `install` or `upgrade` (with or without options before the
subcommand). That's why `test-wasm`'s PulseAudio comes through the action too.

## The cargo caches

Every cargo cache in the workflows is **`Swatinem/rust-cache`, pinned by commit SHA**, and
holds third-party dependency artifacts only. Do not add an `actions/cache` of `target/` (or of
any directory a workspace crate builds into); `actions/cache` remains only for things that are
not cargo build output (`.deb` packages, the `gungraun-runner` binary).

**Why a cached `target/` is wrong.** Cargo decides that a path crate (every workspace member) is
fresh by comparing mtimes: the crate's dep-info file in its fingerprint directory against every
source file that dep-info lists. Its fingerprint hash covers the compiler, flags, features and
dependency fingerprints, but not the source contents. A checkout writes every source file with
the checkout time as its mtime, and `actions/cache` restores `target/` with tar, which keeps the
mtimes of the run that built it. The cache key (`Cargo.lock`, toolchain) says nothing about the
workspace sources. So:

- an entry built **before** this job's checkout has older artifacts than the sources, and every
  workspace crate rebuilds: correct, and the cached workspace artifacts were dead weight;
- an entry built **after** this job's checkout (a `main` run that built and saved it while this
  job was still installing apt packages) has newer artifacts, and cargo takes a workspace crate
  built from **another commit** as fresh. A crate whose own fingerprint changed for another
  reason is rebuilt against the stale one; a crate that did not is not checked at all.

That is what happened to `clippy` on PR #3017 (job 138257410415) and #3018 (job 138257638967) on
2026-11-24. The job checked out at 07:02:01, spent 35 minutes in `apt-install`, and restored the
cache at 07:37:31 through the restore-key prefix. The entry it got, key
`Linux-cargo-clippy-1.99.0-50d96d98…`, had been saved at 07:30:54 by `main`'s run 45311422899
(main `100412bcd`, checked out at 06:46, a cold build from 07:20). The log printed
`Compiling rinch` but no `Checking rinch-core`, and `rinch-components` failed with E0599 on
`NodeHandle::is_retired`, which the PR had added to `rinch-core` and `100412bcd` lacked. The same
mechanism in `docs.yml` was #1836. The failure is a matter of timing, and it can as easily
**pass** a check wrongly: an unchanged-fingerprint crate that the PR broke is never re-checked.

**What rust-cache does.** Before it saves, it deletes from each profile directory of the target
dir (`.fingerprint/`, `build/`, `deps/`, target-triple directories included) every entry not
named for a package whose manifest lies **outside the workspace root** (`cargo metadata
--all-features`): registry and git dependencies stay, workspace members go. Nothing in the entry
describes workspace source, so no timing can make one look fresh. The alternative, keeping
whole `target/` caches and touching every source after the restore so that workspace crates
always rebuild, was rejected: it caches gigabytes that are never used (members rebuild on every
run anyway), it must catch every file any build script or `include_str!` reads, and it leaves
correctness resting on mtimes again.

**Rules that follow.**

- **One target dir per job, registered as the workspace's.** rust-cache keeps packages outside
  the root it is given, so a separate workspace (an excluded example such as
  `examples/menu-bar-web`) registered with its own target dir would keep the rinch crates it
  reaches by `path`, which lie outside *its* root, and cache them stale. `clippy-wasm` therefore
  builds `menu-bar-web` with `--target-dir target`, inside the main workspace's target, where
  the main workspace's pruning removes them.
- **Only a push writes** (`save-if: github.event_name == 'push'`; the landing `test` entry by
  its `unit` shard alone; `visual-tests.yml`, which is dispatch-only, saves on
  `refs/heads/develop`). The lint and test entries are written by pushes to `develop`, the
  default branch, and every PR reads them (a run's cache scope falls back to its base branch
  and to the default branch). A PR never writes its own, which used to put an entry of up to
  1.3 GB per job per PR into the repository's 10 GB budget and evict the base's.
  `test-changed` reads the landing shards' `test-deps-opt1` entry and `docs (rustdoc)` reads
  `docs (full)`'s `docs`.
- **`test-gpu (lavapipe)`'s entry is saved on `develop` only** (the nightly run, or a dispatch
  there), and a push to `main` reads it from there (#3607). Saved from `main` as well, it was a
  second 888 MB copy that only promotions read.
- **A saving job deletes the entry it supersedes, after the save** (#3607, #3610).
  `.github/actions/cargo-cache-prune` is a JavaScript action placed just before the rust-cache
  step, under the same condition as the save. Its main step records this ref's entries of its
  `shared-key`; its post step, which runs after rust-cache's post step has saved (the runner
  runs post steps in the reverse order of their steps), lists them again and, only if an entry
  that was not there before now exists, deletes every entry of the family on the ref but the one
  created last. So the old entries go only once a new one is stored: an exact hit, a failed job,
  a cancelled run or a save that threw keeps them, and there is no moment in which the ref has
  no entry for a pull request to restore. (The first version deleted from the job's last step,
  before the save, which left that gap, and no entry at all when the save then never happened.)
  Keeping only the newest, rather than deleting only what the job recorded, is for two runs on
  one ref that overlap (a re-run beside a new run, two promotions' release runs, #3643): when
  the older one saved after the newer one had pruned, the older one's post step found its
  recorded entries already gone, and both new entries stayed until the next manifest change.
  Which of the two holds the newer commit's dependencies cannot be told (an entry names no
  commit, and rust-cache does not output the key it saved), so the rule is the one a restore
  already follows: a restore-key match takes the entry created last, and deleting the others
  never changes what a fallback restore gets. The cost is at most one exact hit lost: the next
  run with that entry's manifests restores the kept one, rebuilds what differs, and saves again.
  That job needs `actions: write` (the repository's default token is read-only), and so does
  each `base-changed.yml` call of a workflow with such a job. A failed list or delete only
  warns. `test_ci_caches.py` (in the `fmt` check) fails if a saving cache has no prune step, if
  the step is not just before the cache step with the save's condition, or if the job or its
  caller lacks the permission; the same check runs `node --test` on `prune.test.js`, the delete
  decision's tests. Next section: why.
- Each job has its own `shared-key` (`clippy`, `clippy-wasm`, `clippy-android`,
  `test-wasm-deps-opt1`, `android`, `macos`, `test-deps-opt1`, `test-gpu-deps-opt1`, `docs`,
  `perf`, `visual`). `check-freebsd` and `check-windows` have no cargo cache: the 10 GB was already full when the first was
  added (10.8 GB in use on 2026-12-15, `test-gpu-deps-opt1`'s entry evicted), and it builds cold
  well inside the per-PR tier's longest job ("The cross-platform lints"). The key also hashes
  the toolchain, every `Cargo.toml`/`Cargo.lock` and the `CARGO_*`/`RUST*` environment. The
  `-deps-opt1` suffix names the dependencies' opt-level, which rust-cache cannot see (next
  section).

**Cost.** None in the steady state: workspace crates were already rebuilt on every run that got
the cache the ordinary way round, which is every run but the unlucky ones. The first run of each
job after this change is cold (no rust-cache entry exists yet), and so is a PR run whose base
`develop` has not yet saved for the current lockfile. Measured on `main` (2026-11-24): the two
`clippy` steps took about 4.5 minutes cold (run 45311422899, a cache miss) and 1.4–2.2 minutes
warm.

**The 10 GB budget (#3607).** GitHub keeps 10 GB of cache per repository and, once over,
evicts the entries read longest ago. rust-cache's key hashes every `Cargo.toml` and
`Cargo.lock`, so each merge that touches a manifest (47 of 202 `develop` merges in the week to
2026-12-15) gives every job a new key. Before the prune step the old entries stayed beside the
new ones: one set of `develop` entries is about 7.8 GB, so every manifest change pushed the total
past 10 GB, and what went first was what was read least often, `test-gpu (lavapipe)`'s entry,
read only by the release tier. Of the release runs on 2026-12-15, one restored it; the others
found nothing and built from cold (15–17.5 minutes against 8 warm). With the prune a manifest
change replaces each entry in place. The rest of the budget in that state: the ten rust-cache
entries (clippy 1.74 GB, `test-deps-opt1` 1.33, `test-wasm-deps-opt1` 1.01, `test-gpu-deps-opt1`
0.89, `perf` 0.83, `clippy-wasm` 0.68, `macos` 0.66, `docs` 0.64, `android` 0.61,
`clippy-android` 0.30; 8.7 GB), and the `.deb` entries of `.github/actions/apt-install`, which
save only from a push or the nightly (never from a pull request, whose scope no other run
reads: seven open PRs held 116 MB each) and hold only their own step's packages. So every apt
list a pull-request job installs must also be installed by a push or nightly job on its base
branch or on `develop`, or that list is fetched from the mirror on every run. `test_ci_caches.py`
derives both sets of jobs from the workflows (#3609): their triggers, the reusable-workflow calls
(a called workflow runs in its caller's event) and each job's `if:`, read in three-valued logic
by `.github/scripts/workflow_runs.py`. A pull-request job counts if it may run; a saving job only
if it surely runs. A new cargo
cache, or a bigger one, comes out of that margin: check `gh cache list` when adding one.

After this landed, the old `Linux-cargo-*` / `macOS-cargo-*` entries (about 6.7 GB) were deleted
with `gh cache delete`: until they expired they used the 10 GB budget and could evict `main`'s
new entries. A `workflow_dispatch` run of CI never saves, and a runner-image update to its
preinstalled stable toolchain changes the key (rust-cache hashes every installed toolchain)
until `develop` saves again.

## Dependencies at opt-level 1

The jobs that build and run tests (the `test (…)` and `test-changed (…)` shards, `test-gpu (lavapipe)` and `test-wasm`)
compile every **third-party dependency at `opt-level = 1`**; the workspace crates stay at the
profile's 0. The step "Build dependencies at opt-level 1" (`.github/actions/deps-opt-level`)
appends this to `$CARGO_HOME/config.toml`, before the cache restore:

```toml
[profile.dev.package."*"]
opt-level = 1
```

`"*"` means every package outside the workspace (registry and git dependencies, the forks
included). The `test` profile inherits from `dev`, so `cargo test` gets it. An environment
variable cannot set it (`CARGO_PROFILE_DEV_PACKAGE_<name>_…` names one package, never `"*"`),
and `$CARGO_HOME/config.toml` reaches every later `cargo` in the job without a `--config` on each.

**Why.** The tests spend much of their time inside dependencies (Stylo, Taffy, Parley, Vello,
wgpu, yrs). Trial PR #3134 measured the native test jobs, summed over jobs: running the tests
took 2,875 s at opt-level 0, 2,112 s with dependencies at 1 (−27%), and 1,244 s with everything
at 1 (−57%, but every workspace crate then compiles at 1 on every run: 3,980 s of compiling cold
against 1,121 s warm at 0). Dependencies come from the rust-cache entry, so with them alone at 1 a
warm build compiles what it compiled before. `test-wasm` gained less (its browser time is mostly
the browser's: 242 → 215 s over the Chrome binaries both runs finished, 255 → 248 s in Firefox)
and is included because the steady-state cost is the same nothing.

**Not elsewhere.** `clippy*`, `check-*` and `fmt` run no code; `perf.yml` builds in `release`
(and its `seed-cache` job's key is unaffected, as `profile.dev` does not reach `release`); the
docs build (`cargo doc`) runs no code. **Local builds are unchanged**: there is no
`.cargo/config.toml` in the repository and the `Cargo.toml` profiles are untouched. To build or
test the way CI does:

```bash
cargo test --config 'profile.dev.package."*".opt-level=1' --workspace
```

**The cache key.** rust-cache does not see the setting: it hashes the `CARGO*`/`RUST*`
environment and the workspace's `.cargo/config.toml`, `rust-toolchain*`, `Cargo.toml` and
`Cargo.lock` files, never `$CARGO_HOME/config.toml`, and with `shared-key` set it ignores its
`key` input. So the action outputs `cache-key` (`deps-opt1`) and each job puts it into its
`shared-key` (`test-deps-opt1`, `test-gpu-deps-opt1`, `test-wasm-deps-opt1`): an entry built at
one level is never restored into a build at another, and changing the action's level changes
the key by itself. The landing run of the merge that changes it saves the new entries on
`develop`. The action's directory is also in `changed_crates.py`'s `ALL_PATHS`, so the PR that
edits it runs every package's tests in `test-changed`.

## The `test` shards

The five `test (…)` shards together run exactly what the single `test` job ran
before. The three that run `--workspace` tests (`unit`, `integration-1`, `integration-2`) keep
cargo's feature unification as close to `cargo test --workspace`'s as plain cargo allows (a
test alive only because some example turns its feature on stays alive).

**The integration shards split by package, not by program name.** A crate's integration tests
are one program, `tests/it/main.rs` (below), so every crate's program has the same name and a
name glob can no longer split them. Until 2026-12-03 the shards were `integration-a-m` and
`integration-n-z`, by the first letter of the program's name. Now
`.github/scripts/integration_shards.py` names the packages of `integration-1` (`rinch-core`,
`rinch-dom`, `rinch-rtc`); every other package's integration tests run in `integration-2`, so a
new crate lands there by itself. The script fails when the list names a package that is no
longer a member with integration tests. A package "has integration tests" only through a
`[[test]]` target that cargo would run: not `test = false`, and with every `required-features`
entry turned on by the package's default features (`cargo metadata`'s `test`,
`required-features` and `features`; #3537). Cargo skips any other target without a word, so
counting it let a shard, or a `changed_crates.py` canary, pass running nothing. A target that
needs a feature only another package unifies onto it does not count either; such a package is
in neither shard's `--exclude`, so that test runs in both shards rather than in none. Each
landing command is `cargo test --workspace --exclude <the other shard's test packages> --test
'*'`, printed by the script
(`integration_shards.py integration-1`).

*Balance.* Summed per package over landing runs 47182099864, 47190331161 and 47197790609 (the
time from each program's `Running` line to the next): rinch-rtc 263 s, rinch-dom 188 s,
rinch-editor-core 184 s, rinch-editor-view 98 s, rinch-editor-collab 71 s, rinch 32 s, ui-zoo
12 s, everything else under 10 s together. So `integration-1` has about 451 s of tests and
`integration-2` about 406 s; the old shards had about 370 s and 485 s. The three rinch-editor
crates stay in one shard (next paragraph). Rebalance from the same kind of numbers when the
one-program change has landed, since one program runs its tests in parallel where many ran one
after another.

*Feature unification.* `--exclude` keeps every package without integration tests selected in
both shards, so the examples that turn features on in the libraries (`rinch/gpu`,
`rinch/clipboard`, `rinch/debug`, `rinch-rtc/media`, …) still do. What a shard loses is what
the OTHER shard's test packages contribute by being selected: their default features and their
dev-dependencies' features. `cargo tree -e normal,build,dev -f '{p} [{f}]'` of each command
against `--workspace`'s (2026-12-03) differs, among the packages each shard builds, only in:

- `integration-1` (rinch-core, rinch-dom, rinch-rtc and their dependencies): `rinch-words`
  without `cost-counters` (rinch-editor-collab's dev-dependency turns it on; only
  rinch-words' and rinch-editor-core's own code reads it, and both run in `integration-2`),
  `wgpu` without `counters` (rinch's dev-dependency; only rinch reads the internal counters),
  `syn` without `visit-mut`, and `idna`'s `default` marker (its features are all on);
- `integration-2`: `rinch-dom`'s `default` marker (its default features, `software-renderer`
  and `color-management`, are on through rinch) and `rand` without `small_rng` (rinch-rtc's
  dev-dependencies).

None of them gates a test or changes what a test sees. The test lists agree exactly: the two
old commands' `-- --list` and the two new commands' list the same 7,804 tests in 516 programs, as
`(program, test)` pairs (on develop at `aed613d3a`). A new dev-dependency feature that another
package's test relies on by luck is the risk this split adds: a build error, or, silently, a
`cfg`'d test that compiles out (only a `--list` count shows it). Name the combination in a `feature-gated` line, as for any
feature a test needs, or keep the packages in one shard as the rinch-editor crates are
(rinch-editor-collab's dev-dependency turns on the `cost-counters` a rinch-editor-core test
needs).

The `test-changed` jobs use the same assignment: each runs the selected packages of its shard,
with `-p`, and the per-PR feature-gated shards run the landing ones' lines for the selected
packages (see "Tests of what changed").

The explicit feature sets are split in two:
`feature-gated` runs `rinch`'s own sets, which share most of their build, and
`feature-gated-2` runs the other crates' (`rinch-editor-core`, `rinch-editor-view`,
`rinch-rtc` with VP8, `rinch-dom`'s embed build). Until 2026-12-01 they were one
job, the longest at about 36 minutes. Balanced on batch run 46773916939's
per-command times, each now has about 15 minutes of commands. A new
feature-gated combination goes in the shard of its crate, as a plain `cargo test -p <crate>`
line (the per-PR copy runs only those). `landing.yml` has the full reasoning.

**Each of those feature sets is linted per PR** (#3189), in `ci.yml`'s `clippy` job (its steps are `.github/actions/lint/clippy`): `cargo
clippy -p <crate> <features> --all-targets -- -D warnings`, which type-checks the tests as the
shard will build them (doctests aside: `--all-targets` does not compile them), about 15 s a line against a shard's quarter of an hour. Until then the
per-PR tier never compiled them (`--workspace` unifies the default features on, and
`test-changed` built each package with its defaults), so code that compiled only with the
defaults passed every PR check and failed the landing: twice on 2026-12-09 (#3243, #3245), each
time a new `mod x;` inserted between rinch-dom's `#[cfg(feature = "software-renderer")]` and the
`mod` it gated ("One integration-test program per crate"). `.github/scripts/feature_gated_lints.py`
runs first in that step and fails unless every `cargo test` line of the `feature-gated*` shards
has a `cargo clippy ... --all-targets` line in `ci.yml` with the same package and features, so a
new feature-gated line needs its lint in the same PR. A target filter on the test line does not
matter (the lint checks every target). Only lines of the `clippy` job count, outside any step
with an `if:`, and not a lint of another `--target`; a cargo command other than `cargo test` in
those shards fails the script until it learns to read it, and so does any line there that is
not a `cargo test` command. The lint compiles every set on every PR; `test-changed
(feature-gated…)` runs the sets of the packages a PR selects (#3402, "Tests of what changed").

That split also dropped a line, `cargo test -p rinch --no-default-features
--features desktop --lib text_context_menu`. It was there for the text context
menu's no-clipboard pin, and the `--features windowing --lib` line already runs
every one of its 55 tests (`--list` of both, 2026-12-01). The one feature
`desktop` adds, `native-menus`, gates no text-context-menu code.

**Slow single tests hold a shard up.** The harness runs a binary's tests in
parallel, so one long test is the binary's floor. rinch's
`random_documents_hit_identically` (60 seeded documents, about two minutes in a
debug build) is now six tests of ten seeds each
(`hit_test_prune_tests/random.rs`). Each part has its own floor on the hits its
probe grids found, so no part can pass vacuously.

**Disk space.** Every test job ends with a "Disk space at the end" step
(`df -h /`, `if: always()`). The shards and `test-gpu` begin with "Free disk
space", which deletes toolchains we never use and takes 99–196 s. The end-of-job
numbers will show whether a job still needs that headroom. Until they do, the
step stays. `test-wasm` has no such step, and its number is the comparison.

rinch-video's tests need libmpv at run time (nothing needs it to build, #3116): the
shards install `libmpv2` and set `RINCH_REQUIRE_LIBMPV`, which turns their skip into a
failure. libmpv-dev used to bring in the ALSA development package that `rinch-av` builds
against; the jobs now name it themselves. rinch-screen-capture loads libpipewire at run time
the same way (#3325) and needs nothing of it to build: the test jobs install the run-time
`libpipewire-0.3-0t64` and set `RINCH_REQUIRE_LIBPIPEWIRE`, and no job installs
`libpipewire-0.3-dev`.

The D-Bus client tests (notifications, the system tray, the colour-scheme portal, the
file-dialog portal runtime) each start a private `dbus-daemon` through the one shared helper,
`rinch_core::test_dbus::PrivateBus` (`test-util`, #3393). A missing daemon **fails** them,
with no opt-out variable: each crate used to carry its own copy of the helper, every copy
printed `SKIPPED` and passed without the daemon, and an image without it would have run none
of those tests while reporting them green. The runner image ships `dbus-daemon`, and every
job that runs the tests (`test-changed`, the `test` shards) also names the `dbus-daemon`
package in its apt list, so a future image that drops it installs it rather than going red.
`rinch-core`'s own `test_dbus` tests start one too, so the `unit` shard fails first if the
daemon is ever missing.

## The GPU pixel tests (`test-gpu (lavapipe)`)

The `#[ignore]`d fixtures that need a GPU adapter (they render Vello scenes and
the compositor's passes through wgpu and read the pixels back) run in the
`test-gpu (lavapipe)` job, on Mesa's software Vulkan driver, so a runner with no
GPU has an adapter (#1865 D9). It is in the release tier (`release.yml`): after each promotion, nightly, and on
a pull request into `main`. Its cargo cache is saved by the nightly run on `develop` and read by
the promotions ("The cargo caches", #3607). Its check
step finds lavapipe's ICD file, puts it in `VK_ICD_FILENAMES` and fails if
`vulkaninfo` shows no `llvmpipe` device; `WGPU_BACKEND=vulkan` keeps wgpu off
Mesa's GL, which the fixtures honour because they build their instance with
`InstanceDescriptor::from_env_or_default()` (a new GPU fixture should too). With
no lavapipe every fixture then fails on its `.expect("a GPU adapter")`.

Each `run <count> <cargo args> -- <test args>` line of the job states the **exact**
number of tests it passes, and the job fails on any other number: a filter that
matches nothing, or a fixture whose `cfg` went false, prints `0 passed` and exits 0.
Every line runs whatever the ones before it did; each failure and each wrong count is
an `::error::` and a line of the job summary, and the job fails at the end. (It used
to stop at the first: from 2026-12-16 to 12-27 a stale count on the first line, 138
for what was by then 149, kept every line after it from running at all.)

**A PR that adds a GPU fixture to a line, or removes one, changes the count in
`release.yml`, and is red until it does.** `the_release_tier_counts_match` (an ordinary test, in the per-PR and landing
tiers) is in each of the four test programs the job runs: rinch's library, `tests/it` and
`tests/main_thread`, and rinch-dom's `tests/it`. It reads the `run` lines for its own program
and runs itself with each line's arguments and `--list`, so libtest's own filters say how many
tests the line runs. That is exact and needs no adapter. It is
`rinch_core::test_program::assert_release_tier_counts`, which also fails on a `run` line it
cannot parse and on a line for a build no program checks (a new one calls it and is added to
`BUILDS` there). The rinch ones are under `cfg(feature = "gpu-renderer")`, as the fixtures are,
and rinch-dom's under the `--no-default-features` build its fixtures need, so it runs in the
`feature-gated-2` shard. **A GPU fixture gated on any further feature** would make the listing
differ between the job's build (`gpu,video`) and the PR's: gate it on `gpu-renderer` alone.
A GPU test that **no** line selects changes no count, so `the_release_tier_runs_every_gpu_test`,
beside each of those, looks for one (#3899): every `#[ignore]`d test with `gpu` in its path or `GPU`
in its reason (write `#[ignore = "needs a GPU adapter"]`) is run by a line or named in that call's
`left_out` list, for the probes that only print and the tests that need more than an adapter. When
it came, six of rinch-dom's SVG tests ran nowhere. It takes the reasons from a run of the program
that asks for its ignored tests by name without `--ignored`, which runs none of them. An
`#[ignore]`d GPU test with neither mark is not seen.
What a PR cannot see is another PR: two that each add a test and write the same new count
merge cleanly and are one short together. The landing run on `develop` fails on that, before
a promotion.

**`vp8-bindings` has a `run <count>` line too**, checked by the same test in rinch-rtc's library
(`src/release_tier_tests.rs`, in the `feature-gated-2` shard's rinch-rtc line, the one that builds
VP8 per PR). That line builds with `media`, the job with `media-cisco-openh264`: a VP8 test gated on
either would make the listings differ, so gate it on `media-vp8` alone.

**A new `gpu_*` module of `crates/rinch/tests/it/` needs its
own `run` line there**: the job names each module, and nothing else runs an
`#[ignore]`d test, so until #3625 five modules ran nowhere. rinch's
`the_release_tier_runs_every_gpu_module` (an ordinary test too) fails on a module
`release.yml` does not name. To run the job's
tests locally on lavapipe:

```bash
export WGPU_BACKEND=vulkan VK_ICD_FILENAMES=/usr/share/vulkan/icd.d/lvp_icd.json
cargo test -p rinch --features gpu,video --lib -- --ignored gpu_ --skip gpu_hover_probe --test-threads=1
cargo test -p rinch --features gpu,video --test it -- gpu_gradient_mask_1798:: --ignored --test-threads=1
cargo test -p rinch-dom --no-default-features --test it -- --ignored background_tiling_embed_tests::gpu:: --test-threads=1
```

(The ICD file is `lvp_icd.x86_64.json` on some Mesa packages. `gpu_configure_3891_*` also needs
Xvfb, on `PATH` or named by `RINCH_XVFB`.) Leave
`VK_ICD_FILENAMES` out to run them on the host's own GPU. Not in the job:
`gpu_hover_probe`, a timing printout, the other `*_probe*` ones the first line skips, and
`hide_show_geometry::gpu_a_show_after_a_hide_keeps_the_renderer`, which needs an X server.

## One integration-test program per crate

A crate's integration tests are **one program**, `tests/it/main.rs`. Every top-level
`tests/*.rs` (and `tests/<dir>/main.rs`) is a test executable of its own that statically links
the whole dependency tree, 68 to 300 MB each, so one edit to a low-level crate relinked hundreds
of nearly identical programs: tens of GB of build directory per worktree and much of the
machine's CPU.

- **A new test goes in as a module of `tests/it/`**, with a `mod` line in `main.rs` (or in the
  area's `mod.rs`), never as a new top-level file under `tests/`. A file no `mod` line reaches is
  skipped by cargo without a word; the crate's `every_file_is_a_module` guard fails on it.
  Every program's guard is the one walk, `rinch_core::test_program` (rinch-core's `test-util`
  feature, a dev-dependency only, so no build that ships has it):
  `assert_every_file_is_a_module(".", <at least>)` for `tests/it`, and
  `assert_every_file_is_a_module_in(".", "tests/<dir>", <at least>)` for
  another program directory (rinch's `tests/main_thread`, rinch-web-test-macro's
  `tests/rinch_web_programs`). `<at least>` is the positive control: the walk must see that many
  `.rs` files. A crate does not keep a copy of its own; until #3196 a dozen did, and they had
  drifted apart.
- **A separate program only when a test truly needs its own process** (process-wide state it
  cannot scope to a document or a test, environment variables it sets, `std::process::exit`, a
  custom `#[global_allocator]`, a single-instance event loop or GPU singleton,
  `harness = false`). Such a file stays top-level and starts with a header line saying why:
  `//! **A program of its own**: <the reason>`. "CI names it with `--test`" is not a reason: CI
  runs a module with `--test it -- <module path>::`.
- **A test that only needs to be alone in its process** (it measures the whole process, such as
  its resident set, which the other tests' threads move) starts its own test binary again
  instead: `current_exe()` with `<its path> --exact --test-threads=1` and an environment
  variable that tells the child to measure, and asserts the child printed
  `test result: ok. 1 passed` (a filter that matches nothing exits 0 too). No new program is
  linked. `rinch`'s `startup_pages::tests::linux::the_programs_code_is_released_and_still_runs`
  does this (#3401), and so does `mem-probe`'s
  `maps::tests::arenas_against_malloc_info_and_a_merged_mapping` (#3431).
- A feature-gated test module is gated on its `mod` line (`#[cfg(feature = "…")] mod x;`).
  **Add a new `mod` line on a line of its own, never between a `#[cfg]` and the `mod` below it**:
  the `#[cfg]` then gates the new module, and the one it belonged to builds ungated, which
  compiles under the default features and fails without them. The `clippy` job's feature-gated
  step catches it per PR ("The `test` shards"); before it existed, `develop` went red on it twice.
- Modules of one program run in parallel threads of one process: a module may not assume it is
  alone in its process (rinch-dom's section below lists what is shared).

The CI shards do not depend on program names ("The `test` shards").

## rinch-web's test programs

A wasm test program costs a wasm-bindgen pass over its wasm, a WebDriver session and a page load
before its first test, in each browser. Until 2026-12-01 every file of `crates/rinch-web/tests/`
was one. In main run 46594479589 (399 of the 403 program runs, every crate of `test-wasm`):

| | programs | wasm-bindgen | session start | page load | in the tests | teardown |
|---|---|---|---|---|---|---|
| Chrome | 200 | 328 s | 68 s | 44 s | 142 s | 63 s |
| Firefox | 199 | 269 s | 322 s | 146 s | 213 s | 113 s |

So from 2026-12-01 most files were modules of a program per area, and since 2026-12-03 they are
all modules of one program, `tests/it/`: the areas are `tests/it/<area>/mod.rs`
(`components`, `document`, `editor`, `editor_caret`, `focus`, `pointer`), and a few modules sit
beside them (`drag_auto_scroll`, `editor_read_only`, `editor_word_dictionary`,
`render_surface_gpu_1768`, `render_surface_gpu_lost_1768`,
`render_surface_gpu_lost_again_3886`, `review2_1592`,
`review_1449_caret_point`, `rv6_frozen_keys`, `surface_worker_3894`). The shared helpers are `tests/it/support/`; the
non-Rust files the runner serves or runs (`page.html`, `page_frame.js`, `real_keys.mjs`, the
scripts) stay in `tests/support/`, with `real_input.rs`, which only the programs of their own use.
A module that needs a feature is gated on its `mod` line, and CI runs it with that feature by its
module path (`--test it -- rv6_frozen_keys::`, one command a module: wasm-bindgen-test-runner
takes a single filter).

Eight files stay programs of their own, each saying why in its header (`**A program of its
own**`), and each needs the **top-level document**, which an iframe cannot be: the seven run by
`tests/support/run_real_keys.sh` (`clipboard_copy_then`, `editor_node_view_real_tab`,
`pointer_lock_real_2092`, `real_touch_1582_1588`, `real_touch_picker_1771`,
`slider_real_keys_3667`, `popup_press_real_3996`), whose helper sends
trusted input to the page that asks through its title, and `focus_events_2731` (`autofocus`).

**Each module has its own page.** A file could rely on a page and a wasm instance nothing had used:
rinch has dozens of thread-locals not keyed by document, listeners installed once per page, and
answers looked up once. A shared teardown could not be shown to reset all of them. Instead
`#[page_test]` (`crates/rinch-web-test-macro`) runs the test in an **iframe** made for its module
(`tests/it/support/page_frame.rs`, `tests/support/page_frame.js` and `page.html`), with a fresh
document and a fresh instance of the same wasm, under that instance's own
`WasmBindgenTestContext`. What to know:

- The frame is keyed by `module_path!()`, so a submodule (`keyboard_activation::keys`) has its own
  page too.
- A plain `#[wasm_bindgen_test]` in a merged program would run in the page all the frames share. A
  test refuses it (below).
- **What an iframe cannot be is the top-level document.** `autofocus` is processed once, there, and
  not at all once something has the focus (`focus_events_2731`); the trusted-input helper reads
  that page's title. Such a file stays a program.
- The glue also runs in Web Workers (`worker_1772`), so `page_frame.js` may not touch `window`
  while it loads.
- A module's console is its frame's: its log shows when its test fails. Under `--nocapture`,
  `page_frame.js` also passes it to the program's page, so the runner prints it as it comes (the
  DPR step's positive control reads `review2_1592`'s).

**A test that goes wrong hides no other.** A panic is a trap with no unwinding, so the frame is
thrown away and the module's next test gets a new one. A test that waits for ever fails by name
after 60 s, and its frame goes too. A test that blocks the thread for good cannot be interrupted
from inside: the runner kills the program at `WASM_BINDGEN_TEST_TIMEOUT`, and then
`tests/support/wasm_test_runner.sh`, the cargo runner of the two suite steps, runs each module of
that program alone (with the tests the run chose in it, a module skipping another whose name ends
with its own), so the others report and the log names the one that did not. A module with no
result whose tests are all in submodules (an area of `it`) is split the same way, down to the
module that blocked. It sets `WASM_BINDGEN_TEST_TIMEOUT` to 900 s when unset, which is what the
`it` lines set (the job's 180 is for the other crates): `it` took 105 s in Chrome and 261 s in
Firefox on a desktop (2026-12-03).
`--no-fail-fast` does the same between programs.

**No file or test can be forgotten.** `crates/rinch-web-test-macro/tests/rinch_web_programs/` (on
the host, in the `test` shards) reads the `mod` lines and fails for a file under `tests/` no program
reaches, for a plain test in a merged program (inline and `cfg`'d modules included), and for a
program that does not say why it is one. It also reads `test-wasm`'s `cargo test -p rinch-web --target
wasm32-unknown-unknown` lines (in `.github/actions/test-wasm/action.yml`, #3448) and fails for a test that is not `#[ignore]`d and that no line runs in
Chrome and in Firefox: its program, its name against the line's filter and `--skip`s, and every
`cfg` it sits under against the line's features (defaults included). A test behind a feature no
line turns on (`rv6_frozen_keys`, and `editor_scroll_into_view`'s collaboration test, before
#3124) is the bug it exists for. So is a line whose `--test` or filter reaches no test that is
not `#[ignore]`d: it runs nothing and reads as a pass. A line it cannot read fails it too, so
teach `ci_steps.rs` a new form rather than write around it.

## rinch-dom's test programs

Every file at the top of `crates/rinch-dom/tests/` is a test program of its own: one more link of
rinch-dom and its whole dependency graph, one more executable of 68 MB or more, and one more process
that scans the system fonts before its first test. So rinch-dom's integration tests are **one
program**, `tests/it/` (`tests/it/main.rs`; cargo discovers `tests/<dir>/main.rs` without a
`[[test]]` section). Its modules are the 15 areas (`tests/it/<area>/mod.rs`:
`animation_and_transition`, `bidi_caret_and_selection`, `block_flex_and_grid`,
`clip_damage_and_culling`, `dom_lifecycle`, `forms_and_tables`, `images_and_svg`,
`inline_formatting`, `line_breaking`, `paint_and_effects`, `positioning`, `review_fixtures`,
`scroll_and_transforms`, `style_and_selectors`, `text_and_fonts`, of 20 to 44 modules each) and
68 files that fit no area, among them `perf_counter_baselines` and `perf_regression_scenarios`
(perf counters are per document). A new test file is a module of its area, with a `mod` line in
that area's `mod.rs`, or of `main.rs`; it is a program of its own only for one of the reasons
below.

How it got here: `forms_and_tables/` was the trial (39 files), and the rest of the area programs
followed the same day (2026-12-01): 15 programs, with 69 files left as programs of their own. On
2026-12-03 the areas became modules of `tests/it/`, and so did every standalone file whose reason
to stand alone could be removed (below), all but 7. Measured on the 24-core dev box in CI's build
settings (no debug info, GNU ld, no incremental, no compiler cache), building only the
integration-test targets with rinch-dom and its dependencies already built:

| | programs | build `-j4` | build `-j24` | executables | run (`RINCH_TREE_CHECK=1`) |
|---|---|---|---|---|---|
| trial, before | 39 | 17.4 s | 8.6 s | 2.74 GB | 13.8 s |
| trial, after | 1 | 6.6 s | 5.8 s | 0.09 GB | 5.8 s |
| all, before | 446 | 166 s | 77 s | 32.1 GB | 764 s |
| all, after | 84 | 37 s | 19 s | 5.95 GB | 550 s |

The one-program step was measured differently: `cargo test -p rinch-dom --test '*' --no-run` in
the local dev profile (with debug info, so its sizes are not comparable with the rows above),
summing the executables cargo reports:

| | programs | executables |
|---|---|---|
| one program, before (develop at `aed613d3a`) | 90 | 10.56 GB |
| one program, after | 8 | 0.80 GB |

The test names are the same 5,418 before and after (as `<module path>::<test>`, with `it::` in
front of each now), less the 15 areas' `every_file_is_a_module` and plus the one in `main.rs` and
`support::child`'s own test; the 70 `#[ignore]`d tests are the same. The link is most of a small
program's compile (`-Ztime-passes`: 0.78 s of `select_tests`'s 1.0 s); the merged trial linked in
0.97 s of 3.5 s. The cost is the edit loop: changing one module rebuilds the whole program.

**Running part of it.** `cargo test -p rinch-dom --test it -- <module path>::` runs one module
(`background_tiling_embed_tests::`, `line_breaking::soft_hyphen_2614_tests::`); a filter after
`--` is a substring of `<module path>::<test>`. CI runs all of `it` with `--no-default-features` (`landing.yml`'s `feature-gated-2`, for
`background_tiling_embed_tests` and the no-painter answers of `inkless_chars_3148_tests`; the
`gpu::` tests of the first in `release.yml`'s `test-gpu`). Without the software painter
`tests/it/` still builds, and all of it passes (the `clippy` job compiles it per PR): a module that needs the painter has `#[cfg(feature = "software-renderer")]` on its `mod`
line, as every feature a module needs is on its `mod` line rather than an inner `#![cfg]`. A test
whose answer differs without a feature, rather than having nothing to test, states both answers
(`inkless_chars_3148_tests`' `by_painters`, #3189).

**A stack overflow aborts the whole program**, not one test, and the run stops there with no
`test result` line. Run it locally with CI's dependency opt-level ("Dependencies at opt-level 1"
above: `--config 'profile.dev.package."*".opt-level=1'`): with dependencies at opt-level 0,
`positioned_row_cull_1719_tests::content_reaching_back_past_the_budget_is_drawn` (140 nested flex
boxes) overflows libtest's 2 MiB test thread, as it did as a program of its own.

**The integration shards.** Since 2026-12-03 the shards split by package, not by program name
("The `test` shards" above), and rinch-dom is in `integration-1`, so `it` and every exception
run there. Before the area merge, when names decided the shard (`[a-m]*` or `[!a-m]*`),
rinch-dom's programs took about 193 s of `integration-a-m`'s run and 199 s of
`integration-n-z`'s (run 46807209365), whose runs were 559 s and 763 s. One program runs all its
tests on the default test threads rather than program after program, which shortens rinch-dom's
part of the run.

**Support files.** `tests/it/support/` holds what only this program uses (`perf_expect`,
`text_residency`, `style_twin`, `locks`, `child`, `gated_loader`), declared once in `main.rs`
and named with `use crate::support::<it>;`. The support files other crates also include stay in
`tests/support/` (rinch's GPU twins and rinch-web's tests reach them by `#[path]`), and a module
here reaches one with `#[path = "../support/…"]` from `main.rs`'s level (one more `../` from an
area). A support file two modules both use is declared once and named from each with
`use crate::<path> as <name>;`: one file loaded as two modules of a program is clippy's
`duplicate_mod`. Moving a file one level down changes its relative paths:
`include_bytes!("../assets/…")` became `"../../assets/…"`.

**What a module may not assume is that it is alone in its process.** Its tests run beside every
other module's, so state behind a `static` is shared: the one font scan
(`fonts::system_font_scans`), `fonts::refresh_system_fonts`, the image scheme registry
(`register_image_scheme`, `register_rgba`, `reload_image`), colour management's switch
(`image_color::set_color_management`), the process's reduced-motion preference, a
`#[global_allocator]`, environment variables, and any other process-wide setting. What the
standalone files did with such state, and how each now shares the program:

- **Names of its own.** A test registers images and schemes under names no other module uses, so
  the registry is shared without a collision.
- **A lock for a switch.** `support::locks` has a `std::sync::RwLock` per process-wide switch, named
  for the state: a test that changes it takes it alone, a test that depends on it takes it
  shared. `rinch_image_scheme_*` is for a loader registered for the `rinch-image` scheme itself
  (`registered_rgba_same_frame_2857_tests`); `colour_management_*` for turning colour management
  off (`image_icc_2779_tests`), which every test decoding an ICC-tagged picture would see. A new
  module that touches such state takes the same lock.
- **Per document, per thread.** Fonts a test registers go into its own document's collection,
  perf counters are per document, an image loader set on `doc.tree.image_loader` is the
  document's, and thread-local caches are per test (libtest runs each test on a thread of its
  own), so none of those is shared.
- **Child processes.** A test that runs the program again as a child names the child's test by
  its path below the crate (`support::child::test_name(module_path!(), …)`): the
  `tree_check_hook_tests` and `complex_scripts_tests` children.
- **One-way gates are not inputs.** `webkit_box`'s `VAR_REWRITE_SEEN` and `TEXT_PAINT_SEEN` open
  for the whole process the first time any document's sheet carries a `var()` into those
  properties; they only skip work that has nothing to do. Merging the programs found one that did
  not: the `var()` pass gave `<body>` the never-cascaded default `computed_style` of `<html>` as
  its parent's, so with the gate open every element's `text-indent` was `Zero` instead of
  `Length(0.0)`, and a colour transition re-shaped every text node in `perf_counter_baselines`
  whenever another module had opened the gate first. `<html>`'s children now inherit from its
  converted Stylo style (`var_rewrite_family_2870_tests::an_initial_text_indent_is_stylo_s_once_the_var_pass_is_open`
  and `…::body_inherits_from_html_what_its_var_leaves_invalid`). A result that depends on such a
  gate is a bug in the gated code, not in the test.
- **`#[ignore]`d tests and reading environment variables** never needed a program of their own:
  the filter `<module>::` picks them out, and reading a variable shares nothing.

**A program of its own** is left for a test that cannot share a process, and each says why in its
header (`**A program of its own**`): the four memory tests (`animated_cascade_memory_tests`,
`shared_images_memory_2757_tests`, `text_paint_memory_1066_tests`, `text_residency_memory_tests`)
install a `#[global_allocator]` that counts every thread; the two fontconfig tests
(`fontconfig_metric_aliases_2336`, `fontconfig_second_family_name_2294`) set `FONTCONFIG_FILE`
before fontconfig first loads, once per process; and `font_warmup_2552` asserts the process has
made no font scan before its first font context.

**No file can be forgotten.** `every_file_is_a_module` in `main.rs`
(`rinch_core::test_program`, shared by every crate) walks `tests/it/` and every directory under it, and fails
for a `.rs` file no `mod` line of its directory's owner (`main.rs`, `mod.rs`, or the `<dir>.rs`
beside it) reaches, which cargo would otherwise skip without a word, and for a `mod` line naming
no file. A `mod` line under a `#[path]` names a file elsewhere (`tests/support/`), so it is not
counted. The walk must see at least 500 files, so a wrong directory cannot pass.

## rinch's test programs

`crates/rinch/tests/` had 106 test programs, each linking rinch, rinch-dom, wgpu, Vello and winit
again. Since 2026-12-03 almost all of them are modules of two programs, and 17 are programs of
their own, each saying why in its header (`**A program of its own**`). The test names are the
same before and after (as `<file>::<test>`), plus one `every_file_is_a_module` per merged program.

- **`tests/it/`** is the default home of a new test file: a `mod` line in `it/main.rs`, under the
  `cfg` its features need. Its tests run on parallel threads of one process beside `TestApp`s,
  which are host threads of their own (#2778), so **nothing in `it` may register the process's main
  thread**: no `RinchContext::new`, no `rinch_core::register_main_thread`. A registered main thread
  is a different process from the one `testing_parallel_send_2778` pins, and a `TestApp`'s turns
  would run work queued for it. The `gpu_*` pixel tests, the live-compositor tests
  (`activation_token_2501`, `focus_race_2731`, `input_region_2741`, `layer_*`) and the wasm modules
  `embed_web_images_2100` and `embed_web_fonts_2102` are modules of it too, and are run by name:
  `--test it -- --ignored gpu_filter_2719::` (`release.yml`), `--test it -- activation_token_2501::`.
- **`tests/main_thread/`** holds what needs the registered main thread: embedded `RinchContext`s,
  a worker's `run_on_main_thread`, the clipboard's completions. Every test body runs on its one UI
  thread (`ui_thread::on_ui_thread`), registered as the main thread before the first test, so the
  bodies run one at a time. Its modules make no desktop runtime and no `TestApp`, and each drops
  its contexts, surfaces and editors before it returns: the blink clocks, the surface registry and
  the window requests are that thread's, and `embed_caret_blink_clock_leak` and
  `embed_scene_no_surface` count them from zero.
- **A program of its own** is a file that changes process-wide state another test would see (the
  environment, the tracing subscriber, the reduced-motion preference, fontconfig's one
  initialisation, a `OnceLock` it needs unset), needs a process where nothing was made before it
  (`exit_before_run_3015`, `embed_timer_due_during_mount_1032`, `embed_cross_thread`), re-runs
  its own binary (`start_without_display_2761`, `init_logging_1773`), runs a real app
  (`interface_thread_ends_3893`, which does both; `raw_input_stuck_3893`;
  `interface_thread_services_3893`; `a11y_bus_3930`), or whose failure is the
  process's exit (`video_sink_thread_exit`). Being named by `--test` in CI is not a reason.

Shared helpers are modules of the program: `it/support/` (declared once in `it/support/mod.rs`
and named from a module with `use crate::support::<it> as <name>;`, as one file loaded as two
modules is clippy's `duplicate_mod`), and `main_thread/ui_thread.rs`. `tests/support/` keeps the
files a merged program and a program of its own both use (`font_variants.rs`,
`parallel_send.rs`) or several programs do (`private_x.rs`, `a11y_desktop.rs`), reached with `#[path = "../support/…"]`; `fixtures/` stays where it was, so
a module's `include_bytes!("../…")` became `"../../…"`. `every_file_is_a_module` in each
`main.rs` (`rinch_core::test_program`) fails for a file under the program's directory
that no `mod` line reaches, which cargo would otherwise skip without a word.

## `test-wasm`'s echo ports

`test-wasm` runs three rinch-rtc echo peers on loopback: `lite_echo` on 27811, `media_echo` on
27812 and `media_echo_h264` on 27813 (`LITE_ECHO_PORT`, `MEDIA_ECHO_PORT` and
`MEDIA_ECHO_H264_PORT` in the job's `env`). The ports are fixed because the tests bake the URLs in
at build time, so the Firefox step reuses the Chrome step's binaries and peers and rebuilds
nothing. `--port 0` would lose that.

**They must lie below the kernel's ephemeral range** (`net.ipv4.ip_local_port_range`,
32768–60999). Until 2026-12-01 they were 47811–47813, inside it, and main run 46575928386
(attempt 1) failed when `media_echo` could not bind 47812 (`AddrInUse`). Linux gives `connect()`
the even ports of the range first and `bind(0)` the odd ones, so 47812, the one even port, could
go to any client connection. Every wasm test binary opens loopback connections (runner,
chromedriver, browser) before the echo starts. Reproduced in a network namespace: 400 of 400
loopback `connect()`s got an even port, and a listener's bind to such a port fails while the
connection is open and through its TIME_WAIT (60 s, when the client closed first), even with
`SO_REUSEADDR`, which Rust's `TcpListener` sets. The job did not record which process held 47812.
The "Check the echo ports" step prints the range and fails if a port is inside it.

## Asserting a log line in a test

Capture `tracing` events with `rinch_core::log_capture::capture_events` (the `test-util`
feature), never with `tracing::subscriber::with_default` or `set_default`. `tracing` caches each
callsite's interest for the whole process, and while one dispatcher is alive it asks the
registering thread's default: a test thread with no subscriber that reaches the callsite first
caches `never`, and the capturing thread's event is skipped. That lost `rinch-ws`'s prune line on
`develop` (run 47205478751; locally 15 of 9,000 runs, in three runs of 3,000), even with
`rebuild_interest_cache` inside the capture.

`capture_events` relies on one global subscriber per test binary that answers "sometimes" and
keeps each thread's events in a thread-local buffer. **Invoke `rinch_core::install_log_capture!();`
once in every test binary that captures** (at the top of the integration test file, or in the
library's test module). It sets that subscriber in a constructor (the `ctor` crate) **before
`main`**, before any test thread can reach a callsite. Setting it lazily, on the first capture, is
not enough: a registration that computed `never` against the no-op default just before can store
it just after. Without the macro, `capture_events` panics and names it, so a binary that forgets
fails at once rather than flaking. A binary that uses it must not also install a scoped or other
global subscriber; the module docs (`crates/rinch-core/src/log_capture.rs`) say why. Matters more
as test programs merge, since more tests then share a process.

## Retargets and other trigger traps

`ci.yml`, `docs.yml` and `perf.yml` run on `pull_request` events into `develop` (`landing.yml`
and `release.yml` into `main`): opened, `synchronize`,
reopened (and Perf on its `perf` and `perf-regression-accepted` labels).

- **A base change** fires only `edited`, which none of them lists. `base-changed.yml` listens
  for `edited` and, when `github.event.changes.base` is present, calls the new base's tiers as
  reusable workflows: onto `develop`, `ci.yml`, `docs.yml` and `perf.yml`; onto `main`,
  `landing.yml` (every check `main` requires) and `release.yml`. Those checks are named `ci / test-changed (unit)`,
  `docs / docs (rustdoc)`, …, which are not the names a branch requires, so the same run carries
  the results over (`.github/scripts/retarget_checks.py`):
  - `hold`, at once, cancels the head commit's unfinished pull-request runs (they test the old
    base) and posts every required check of the new base ("Required checks" above) on the head
    commit, under its exact name, in progress. Branch protection reads the newest check of a
    name, so what the PR earned against its old base stops counting: a PR moved from `main` to
    `develop` cannot merge on the green `test-changed (…)` it got against `main`, and waits for
    the per-PR tier against `develop`.
  - `report`, when the calls finish, completes each held check with its workflow's result:
    success only if the whole called workflow succeeded, so one red job fails every check that
    workflow stands for (its log is under `ci / …`).

  A retargeted PR therefore needs no push. If this run is cancelled before `report`, the held
  checks stay in progress and the PR cannot merge: push a commit (or close and reopen it).
  `test-changed` also checks that the merge it tests is onto the base: the merge commit's first
  parent is on `github.base_ref` *and* contains the event's `pull_request.base.sha`. The second
  half matters because promotion makes every `main` commit a `develop` commit, so a stale merge
  onto `main` after a retarget to `develop` passes the first half alone. A run on a merge GitHub
  had not yet remade onto the new base fails rather than testing the old one. The check runs
  come from the workflow's `GITHUB_TOKEN`, whose app is GitHub Actions, the source branch
  protection names. A title or body edit shows
  skipped checks named `hold`, `ci`, `docs`, `perf`, `landing`, `release` and `report` and runs
  nothing. Do not "simplify" this into `edited` plus a job-level `if:` inside `ci.yml`: a body
  edit would then start a run whose jobs are skipped under the real checks' names, and the newest
  check of a name is the one the merge box shows, so a red `test-changed` would read as passed
  (#448). Each required list lives in `retarget_checks.py` too, and its self-test (run by `fmt`)
  fails when that, this page and the workflows' job names disagree. `hold` runs the self-test
  first, in a sparse checkout, so the self-test reads only the directories in its `INPUTS`
  (`.github/scripts`, `.github/workflows`, `docs/internals`) and `hold`'s `sparse-checkout`
  must list each of them. The self-test enforces both: it stops at once naming any input
  directory that is absent, refuses to read a file outside `INPUTS`, and fails in `fmt` when a
  job of `base-changed.yml` that runs it checks out less than `INPUTS`. Until #3279 `hold`
  checked out `.github/scripts` alone, and every retarget failed there.
- **Retarget a stacked PR before its base branch is deleted.** Deleting the parent's branch
  closes the child instead of retargeting it, and a PR whose base branch is gone cannot be
  reopened. Change the base first (`gh api -X PATCH repos/OWNER/REPO/pulls/N -f base=develop`),
  then push to it. Check with `gh pr list --base <branch>` before `--delete-branch`.
- **A PR that conflicts with its base gets no run of any workflow**: GitHub has no merge commit
  to run on. Check `gh pr view N --json mergeable,mergeStateStatus`.
- **Re-running a run does not move it to a newer `develop`**; push to the branch (or merge
  `develop` into it) to test against the current base.

"No checks" is never a pass: confirm a run exists for the PR's head commit.

**Feature-gated test files use `#![cfg(feature = "…")]`, never `[[test]] required-features`.** The integration shards select targets with `--test '<glob>'`, and cargo refuses a target named that way whose required features are off (batch #1793 failed on it; `test-changed`'s integration shards select the same way). Name the feature combination in the `feature-gated` shard instead.

## `test-wasm`'s Firefox: classic scrollbars

The runner image's Firefox is whatever version that image ships, and images roll out gradually.
Headless Firefox 161 (image `ubuntu24/20261129.29`) draws overlay scrollbars, which take no
width. Firefox 160.0.1 (image `20261122.23`) draws classic 12 px ones. On 2026-12-01 and 12-02,
every test-wasm job on the new image failed the same rinch-web tests: `menu_sub_2214`'s
scrollbar premise, two `sortable_2091` tests and both `caret_oracle` tests (#3125). Every job on
the old image passed, and so did each re-run that landed on one. So this was not flakiness: the
result depended on which image the job got. `crates/rinch-web/webdriver.json` now sets
`ui.useOverlayScrollbars: 0`, and every Firefox version runs those tests with classic scrollbars,
as Chrome does (`docs/src/guide/wasm.md`). When a Firefox-only failure appears that touches no
code in the PR, compare `firefox --version` and the "Image Release" line in the job log with
those of a passing run before calling it a flake.

## The Rust toolchain pin

Moved from `CLAUDE.md` on 2026-12-17, when that file was cut to the 8 KB limit (`~/.claude/rules/context-files.md`); a code comment or test that cites one of these CLAUDE.md section names means the section here.

`rust-toolchain.toml` pins **one exact Rust version** (`channel = "1.99.0"`), and
it is the compiler everywhere (#736). `cargo` in the repository uses it with no
`+toolchain`; rustup downloads it (with `rustfmt`, `clippy` and the
`wasm32-unknown-unknown` target) the first time. Every workflow installs the
version that file names through `.github/actions/rust-toolchain`, the only place
a workflow gets a toolchain from: it reads the file, fails on anything that is
not `X.Y.Z`, and checks `rustc --version` afterwards. So `cargo clippy
--workspace --all-targets -- -D warnings` run locally is the lint set CI runs.

It used to say `channel = "stable"` beside `dtolnay/rust-toolchain@stable`: the
newest stable in CI and whatever `rustup update` last fetched locally, under one
name. A new stable brings new clippy lints, so a clean local clippy failed after
the push (#729). Do not write `cargo +stable` or `cargo +<version>` in this
repository to "match CI" any more; a `+toolchain` overrides the pin.

- **Bumping it** is its own pull request: change the `channel` line, run the CI
  clippy invocations (`ci.yml`'s `clippy`, `clippy-wasm`, `clippy-android` and
  `check-android` jobs), fix what the new lints report in the same PR, and
  update the version written in this section and in `rust-toolchain.toml`'s
  comment. Nothing bumps it automatically, so new lints arrive only in that PR.
- **Targets.** rustup adds the file's targets to the pinned toolchain only. The
  Android targets are not in the file (CI's Android jobs ask the action for
  them); add them with `rustup target add aarch64-linux-android
  x86_64-linux-android` from inside the repository, which applies to the pinned
  toolchain. `E0463: can't find crate for core` means a missing target, not a
  broken build.
- **After pulling a bump**, `cargo clean`: cargo keeps the old compiler's
  artifacts beside the new ones, and a gated `target/` is 20 GB or more.
- **CI caches** carry the version in their key, so a bump starts
  each job from a cold `target/` once, not from the old compiler's.
- **`perf.yml` compiles base and head with the head's pin** (it exports
  `RUSTUP_TOOLCHAIN`), so a bump PR's table shows no codegen difference and the
  job does not measure what a new compiler costs.


## The CLAUDE.md summary of the tiers

Moved from `CLAUDE.md` on 2026-12-17, when that file was cut to the 8 KB limit (`~/.claude/rules/context-files.md`); a code comment or test that cites one of these CLAUDE.md section names means the section here. The short form kept in `CLAUDE.md` is cut from this.


Branch from `develop` and open every PR into it (`git switch -c <branch>
origin/develop`, `gh pr create --base develop`). A PR runs the **per-PR tier**:
`fmt`, the `clippy` jobs, `check-android`, `check-macos`, `check-freebsd`, `check-windows`, `docs (rustdoc)`
and `test-changed (…)`, the tests of the packages its diff touches and their
dependents, in the landing's five shards (the feature-gated ones run
`landing.yml`'s own lines for those packages). Merged (merge commit) once
reviewed and green, it lands on `develop`, whose push runs the **landing
tier**: every `test (…)` shard, `test-wasm`, `docs (full)` and the lints again, in one
`landing.yml` run, so one commit carries every check `main` requires. **Promotion** fast-forwards `main` to a `develop`
commit whose landing run passed (`git push origin <sha>:main`, at least daily);
`main` requires those checks, so an untested commit cannot get there. The
**release tier** (`test-gpu (lavapipe)`, Perf) runs on each promotion and
nightly. A red `develop` is the top priority: revert the culprit's merge
(`git revert -m 1 <merge>`) and send the failure back to its author. An urgent
fix to `main` is a PR into `main`, then merged back into `develop`. Details,
required checks and the trigger traps (a retarget runs through
`base-changed.yml`; retarget a stacked PR before deleting its base; a
conflicting PR gets no run): the sections above. "No checks" is never a pass.

