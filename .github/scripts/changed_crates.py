#!/usr/bin/env python3
"""Which workspace packages a pull request's tests must cover (`test-changed`).

`ci.yml`'s `test-changed (…)` jobs run on every pull request into `develop`
and test what the PR changed: the workspace packages whose files it touches,
every package that depends on one of those (normal, dev and build
dependencies, transitively), and every package that declares it reads a
changed file (an `include_bytes!` of another crate's fixture, a ratchet that
scans every crate, a test that reads a workflow file). docs/internals/ci.md,
"Tests of what changed", is the reference.

Those reads are declared in the reader's `Cargo.toml`, per source file
(`[package.metadata.ci.reads]`, `Workspace.reads`). Before it selects
anything the script audits every member's `.rs` files for the shapes a read
outside the package takes (`scan`) and fails when one is not declared
(`Workspace.audit`), so a new reader cannot quietly go unselected.

Some paths change what every package builds with, and select the whole
workspace (`ALL_PATHS`). Others are this machinery itself, and add small
canary packages, one in each integration shard, so that a PR changing the job
still runs tests through every shard (`CANARY_PATHS`). Anything else that no
package owns or names (the book, the workflows of other tiers, top-level
Markdown) selects nothing, and the job says so and passes: the full suite still runs on the landing, on `develop`.

Usage:
  changed_crates.py --base REV --head REV --shard SHARD [--metadata FILE]

SHARD is one of the landing tier's five `test (…)` shards, and the matching
`test-changed` job runs that shard's tests of the selection:

  unit, integration-1, integration-2   the selected packages' targets of that
      kind (the integration shards split by package, `integration_shards.py`);
  feature-gated, feature-gated-2       the landing shard's own `cargo test`
      lines, read from `landing.yml`, for each selected package (each line
      names one), and every line this PR adds or changes there. One list for
      both tiers, so a feature set the landing tests (rinch-editor-core's
      `serde,markdown`, rinch's `--no-default-features` sets) is the one a PR
      touching that package runs.

It writes, to `$GITHUB_OUTPUT` when set and to stdout:

  run=true|false        whether there is anything to run
  commands<<EOF ...     one shell command per line, each a `cargo` command
                        (a feature-gated line may start with the `VAR=value`
                        assignments it has in `landing.yml`). The target
                        shards name only target kinds that some selected
                        package has: cargo fails a `--lib`, `--doc` or
                        `--test '*'` that matches no target of any selected
                        package

and explains the selection in `$GITHUB_STEP_SUMMARY` when set.

Exits 1, naming each file, when the audit finds an undeclared read, or a source
that bakes the checkout's path into its compiled output.

Self-test: `.github/scripts/test_changed_crates.py` (the job runs it first).
"""

import argparse
import json
import os
import posixpath
import re
import shlex
import subprocess
import sys

import yaml

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import feature_gated_lints  # noqa: E402
import integration_shards  # noqa: E402

# A change here changes what every package is built with or tested against:
# the lockfile, the workspace manifest (dependency versions, profiles,
# members), the compiler pin, cargo configuration, and the CI actions that
# install the compiler, set the dependencies' opt-level (it changes the code
# they run) and install the system packages (the libraries every GUI crate
# links and the fonts text tests measure with). A canary would show only that
# the job still runs, not that, say, a font package dropped from apt-install
# leaves rinch-dom's text tests green.
ALL_PATHS = (
    "Cargo.lock",
    "Cargo.toml",
    "rust-toolchain.toml",
    ".cargo/",
    ".github/actions/apt-install/",
    ".github/actions/deps-opt-level/",
    ".github/actions/rust-toolchain/",
)

# The job, its script and any other action it runs. A PR that changes them
# gets the canaries' tests too, so the run shows each shard still builds and
# runs tests: rinch-core is in `integration-1` (`integration_shards.py`),
# rinch-words in `integration-2`, and both have unit tests. Each runs in
# about a second. `check_canaries` fails every run, on the real workspace,
# when that stops being true (#3183).
CANARY_PATHS = (
    ".github/workflows/ci.yml",
    ".github/scripts/changed_crates.py",
    ".github/scripts/test_changed_crates.py",
    ".github/scripts/integration_shards.py",
    ".github/scripts/feature_gated_lints.py",
    ".github/actions/",
)
CANARIES = ("rinch-core", "rinch-words")

# The landing shards whose `cargo test` lines `test-changed` runs as they are
# (`feature_gated_commands`). `feature_gated_lines` fails when landing.yml's
# feature-gated shards are not exactly these, so a new one needs its per-PR
# job in ci.yml's matrix (the self-test checks the matrix names every shard).
FEATURE_GATED_SHARDS = ("feature-gated", "feature-gated-2")
SHARDS = ("unit",) + integration_shards.SHARDS + FEATURE_GATED_SHARDS

LANDING = ".github/workflows/landing.yml"
# What a feature-gated line may set before `cargo`: `RINCH_1526_ZBUS_MODE=tokio`.
ASSIGNMENT = re.compile(r"^[A-Za-z_][A-Za-z0-9_]*=[A-Za-z0-9_.,:/+-]*$")
# A word of a feature-gated line that the shell would expand or treat as
# syntax (a `$VAR`, a glob, a redirect, a pipe): the per-PR copy re-quotes the
# words, so it would hand the character to cargo instead. Refused.
SHELL_SYNTAX = re.compile(r"""[$`*?\[\]{}<>|&;()!~"'\\]""")

LIB_KINDS = {"lib", "rlib", "dylib", "cdylib", "staticlib", "proc-macro"}
PACKAGE_NAME = re.compile(r"^[A-Za-z0-9_-]+$")

def matches_prefix(path, prefixes):
    return any(path == p or (p.endswith("/") and path.startswith(p)) for p in prefixes)


def changed_paths(base, head):
    out = subprocess.run(
        ["git", "diff", "--name-only", "--no-renames", base, head],
        check=True, capture_output=True, text=True,
    ).stdout
    return [line for line in out.splitlines() if line]


def load_metadata(path):
    if path:
        with open(path, encoding="utf-8") as f:
            return json.load(f)
    out = subprocess.run(
        ["cargo", "metadata", "--no-deps", "--offline", "--format-version", "1"],
        check=True, capture_output=True, text=True,
    ).stdout
    return json.loads(out)


class Workspace:
    """The workspace members, by repository-relative directory."""

    def __init__(self, metadata):
        root = metadata["workspace_root"].rstrip("/") + "/"
        members = set(metadata["workspace_members"])
        self.root = root
        self.packages = {}  # name -> package
        self.dirs = {}  # name -> repo-relative dir
        for pkg in metadata["packages"]:
            if pkg["id"] not in members:
                continue
            name = pkg["name"]
            if not PACKAGE_NAME.match(name):
                raise ValueError(f"unexpected package name {name!r}")
            self.packages[name] = pkg
            self.dirs[name] = self.rel(posixpath.dirname(pkg["manifest_path"]))
        # name -> {package-relative source file: [repo-relative paths it reads]}
        self.declared = {n: declared_reads(p) for n, p in self.packages.items()}
        by_dir = {d: n for n, d in self.dirs.items()}
        # name -> the members that depend on it (any kind), by path.
        self.dependents = {n: set() for n in self.packages}
        for name, pkg in self.packages.items():
            for dep in pkg["dependencies"]:
                dep_dir = dep.get("path") and self.rel(dep["path"])
                if dep_dir in by_dir and by_dir[dep_dir] != name:
                    self.dependents[by_dir[dep_dir]].add(name)

    def rel(self, path):
        path = posixpath.normpath(path)
        if path + "/" == self.root:
            return ""
        if not path.startswith(self.root):
            return None
        return path[len(self.root):]

    def owner(self, path):
        """The member whose directory holds `path` (the deepest one), or None."""
        best = None
        for name, d in self.dirs.items():
            if d and (path == d or path.startswith(d + "/")):
                if best is None or len(d) > len(self.dirs[best]):
                    best = name
        return best

    def reads(self, sources=None):
        """(name, path, test_only) for every path a member declares it reads
        beyond its directory.

        A package declares them in its `Cargo.toml`, per source file:

            [package.metadata.ci.reads]
            "tests/it/data_attr_ratchet.rs" = ["crates/"]

        The values are repository-relative files or directories (a trailing
        `/` is optional). `audit` checks the declarations against the sources;
        `select` adds a package whose declared path a PR changes.

        `test_only` is true when the declaring file is an integration test,
        bench or example (under `tests/`, `benches/` or `examples/`) that no
        other kind of source pulls in by `#[path]` or `include!`: what it reads
        then changes only this package's own tests, never what its dependents
        build, so `select` does not add the dependents for it."""
        sources = sources or self._sources
        found = set()
        for name, table in self.declared.items():
            if not table:
                continue
            d = self.dirs[name]
            reached = lib_reachable(dict(sources(name, d)), d)
            for key, paths in table.items():
                path = posixpath.join(d, key) if d else key
                test_only = key.split("/", 1)[0] in TEST_DIRS and path not in reached
                for r in paths:
                    if r.rstrip("/") + "/" not in BUILD_OUTPUT:
                        found.add((name, r.rstrip("/"), test_only))
        return found

    def audit(self, tracked, sources=None):
        """Every source that reads outside its package without declaring it.

        A tripwire, not a parser: each `.rs` file of a member (its build
        script, sources, tests, benches and examples) is searched for the
        shapes a read outside the package takes (`scan`), and each file
        that shows one must have an entry in the package's
        `[package.metadata.ci.reads]`. Where the path is a literal the script
        can resolve to a tracked file, the entry must also cover it. The
        entries themselves must name files that exist, and tracked paths
        outside the package. Returns a list of problems, empty when clean."""
        sources = sources or self._sources
        problems = []
        for name, d in sorted(self.dirs.items()):
            table = self.declared[name]
            manifest = posixpath.join(d, "Cargo.toml")
            for key, paths in sorted(table.items()):
                if posixpath.join(d, key) not in tracked:
                    problems.append(f"{manifest}: [package.metadata.ci.reads] names "
                                    f"{key!r}, which is not a tracked file of {name}")
                for r in paths:
                    r0 = r.rstrip("/")
                    if r0 not in tracked and r0 + "/" not in BUILD_OUTPUT:
                        problems.append(f"{manifest}: {key!r} declares {r!r}, which is "
                                        f"not a tracked path")
                    elif d and (r0 == d or r0.startswith(d + "/")):
                        problems.append(f"{manifest}: {key!r} declares {r!r}, which is "
                                        f"inside {name} already")
            for path, text in sources(name, d):
                key = path[len(d) + 1:] if d else path
                declared = table.get(key)
                for line, what, resolved in scan(text, path, d):
                    if declared is None:
                        problems.append(
                            f"{path}:{line}: {what}, outside {name}, and {manifest} "
                            f"does not declare what this file reads "
                            f"([package.metadata.ci.reads] {key!r} = [...])")
                        break
                    if resolved in tracked and not any(
                            covers(r, resolved) for r in declared):
                        problems.append(
                            f"{path}:{line}: reads {resolved}, which {manifest}'s "
                            f"[package.metadata.ci.reads] {key!r} does not cover")
        return problems

    def baked_paths(self, sources=None):
        """Every source that writes the checkout's path into what it compiles to.

        Such a crate, and everything that depends on it, is compiled again in
        each new worktree, since no compiler cache can share it."""
        sources = sources or self._sources
        problems = []
        for name, d in sorted(self.dirs.items()):
            for path, text in sources(name, d):
                lines = text.splitlines()
                # Comment lines emptied, not dropped: a call may span lines,
                # and the line numbers must stay.
                code = "\n".join("" if raw.strip().startswith("//") else raw for raw in lines)
                for at in sorted({code.count("\n", 0, m.start()) for m in BAKED_PATH.finditer(code)}):
                    problems.append(f"{path}:{at + 1}: {lines[at].strip()}")
        return problems

    def _sources(self, name, d):
        base = os.path.join(self.root, d)
        nested = [self.dirs[o] for o in self.dirs if o != name and self.dirs[o].startswith(d + "/")]
        for dirpath, dirnames, filenames in os.walk(base):
            rel = self.rel(dirpath)
            dirnames[:] = sorted(
                x for x in dirnames
                if x != "target" and not x.startswith(".")
                and posixpath.join(rel, x) not in nested
            )
            for f in sorted(filenames):
                if f.endswith(".rs"):
                    with open(os.path.join(dirpath, f), encoding="utf-8", errors="replace") as fh:
                        yield posixpath.join(rel, f), fh.read()


# Untracked directories a source may declare: what it touches there is build
# output or a scratch copy, never something a PR changes, so declaring them
# selects nothing; it records that the file was looked at.
BUILD_OUTPUT = ("target/", ".scratch/")
# Written on a line (or on the comment line above it) whose literal is not a
# path at all: a `".."` key, a `lo..hi` separator, a refused library name.
NOT_A_READ = "ci-reads: not a read"

# A path a macro or attribute resolves against the file's own directory.
FILE_RELATIVE = re.compile(
    r'(?:#\[\s*path\s*=\s*|\binclude(?:_str|_bytes)?!\s*\(\s*)"([^"\\\n]*)"')
# Any other string literal that climbs: `"../x"`, `"/../x"` (appended to
# `env!("CARGO_MANIFEST_DIR")`), or `".."` itself.
CLIMBING_LITERAL = re.compile(r'"(\.\.|(?:\.\./|/\.\./)[^"\\\n]*)"')
# Climbing by method from the package's directory (the run-time working
# directory of a test, `CARGO_MANIFEST_DIR`, or a helper that asks for it).
CLIMBING_CALL = re.compile(r"\.parent\(\)|\.ancestors\(\)")
PACKAGE_DIR = re.compile(r"CARGO_MANIFEST_DIR|current_dir\(\)|\bmanifest_dir\(\)|\bcrate_root\(\)")
# The checkout's path, written into the compiled output. `env!("OUT_DIR")` is
# left out: `include!` needs it, and compiler caches know the variable.
BAKED_PATH = re.compile(
    r'\b(?:option_)?env!\s*[(\[{]\s*(?:r#*)?"(?:CARGO_MANIFEST_(?:DIR|PATH)|PWD)"')
# Asking for the repository's root outright.
REPO_ROOT = re.compile(r'CARGO_WORKSPACE_DIR|"--show-toplevel"|"ls-files"')


def outside(resolved, d):
    """Whether a normalized repo-relative path is outside the package dir `d`."""
    if resolved.startswith("../") or resolved == "..":
        return True
    return bool(d) and not (resolved == d or resolved.startswith(d + "/"))


def scan(text, path, d):
    """(line, what, resolved) for each shape of a read outside the package.

    `resolved` is the repository-relative path a literal names, or None when
    the script cannot tell (a method climb, or a path that leaves the
    repository). Comment lines are skipped, so a doc that quotes a path is
    not a read, and so is a line marked `NOT_A_READ`."""
    file_dir = posixpath.dirname(path)
    lines = text.splitlines()
    code = [not raw.strip().startswith("//") for raw in lines]
    # A file that starts from the package's directory anywhere in its code
    # may climb from it with any `.parent()`: every one is a suspect.
    climbs_from_package = any(c and PACKAGE_DIR.search(raw) for c, raw in zip(code, lines))
    for i, raw in enumerate(lines):
        n = i + 1
        if not code[i] or NOT_A_READ in raw or (
                i > 0 and not code[i - 1] and NOT_A_READ in lines[i - 1]):
            continue
        spans = []
        for m in FILE_RELATIVE.finditer(raw):
            spans.append(m.span(1))
            r = posixpath.normpath(posixpath.join(file_dir, m.group(1)))
            if outside(r, d):
                yield n, f"`{m.group(0)}` names {r}", None if r.startswith("..") else r
        for m in CLIMBING_LITERAL.finditer(raw):
            if any(a <= m.start(1) < b for a, b in spans):
                continue
            r = posixpath.normpath(posixpath.join(d, m.group(1).lstrip("/")))
            if outside(r, d):
                yield n, f'the path literal "{m.group(1)}"', None if r.startswith("..") else r
        if climbs_from_package and CLIMBING_CALL.search(raw):
            yield n, "a climb from the package directory (`.parent()`/`.ancestors()`)", None
        if REPO_ROOT.search(raw):
            yield n, "a lookup of the repository root", None


TEST_DIRS = ("tests", "benches", "examples")


def lib_reachable(files, d):
    """The files a package's library, binaries or build script compile.

    `files` maps each repo-relative `.rs` path of the package to its text.
    The roots are every file outside `tests/`, `benches/` and `examples/`;
    a root pulls in the files it names by `#[path]` or `include!` (with
    `include_str!` and `include_bytes!`), transitively."""
    def top(path):
        rel = path[len(d) + 1:] if d else path
        return rel.split("/", 1)[0]

    reached = {f for f in files if top(f) not in TEST_DIRS}
    queue = list(reached)
    while queue:
        f = queue.pop()
        for m in FILE_RELATIVE.finditer(files[f]):
            r = posixpath.normpath(posixpath.join(posixpath.dirname(f), m.group(1)))
            if r in files and r not in reached:
                reached.add(r)
                queue.append(r)
    return reached


def covers(declared, path):
    """Whether a declared read covers a repo-relative `path`."""
    r = declared.rstrip("/")
    return path == r or path.startswith(r + "/")


def tracked_paths():
    """Every tracked file and every directory that holds one."""
    out = subprocess.run(["git", "ls-files", "-z"], check=True, capture_output=True, text=True).stdout
    paths = set()
    for f in out.split("\0"):
        while f:
            paths.add(f)
            f = posixpath.dirname(f)
    return paths


def declared_reads(pkg):
    """A package's `[package.metadata.ci.reads]`, checked for shape."""
    table = ((pkg.get("metadata") or {}).get("ci") or {}).get("reads") or {}
    if not isinstance(table, dict):
        raise ValueError(f"{pkg['name']}: [package.metadata.ci.reads] must be a table")
    for key, paths in table.items():
        if not (isinstance(paths, list) and paths and all(isinstance(r, str) and r for r in paths)):
            raise ValueError(f"{pkg['name']}: [package.metadata.ci.reads] {key!r} must be "
                             f"a non-empty list of repository paths")
        for r in paths:
            if r.startswith(("/", "./", "../")) or posixpath.normpath(r) != r.rstrip("/"):
                raise ValueError(f"{pkg['name']}: {key!r} declares {r!r}: write a normalized "
                                 f"path relative to the repository root")
    return table


def check_canaries(packages):
    """Fail unless every canary is a workspace member with a library and
    integration tests, and the canaries cover each integration shard.

    A canary's run is the only evidence a CI-only PR has that a shard still
    builds and runs tests. A canary that lost its `tests/` would make its
    shard's job report "Nothing to run" and pass: a silent zero (#3183). Run on
    the real `cargo metadata` in every `test-changed` job, so the PR that
    removes a canary's tests, renames it, or moves it to the other shard goes
    red there."""
    for name in CANARIES:
        if name not in packages:
            raise ValueError(f"changed_crates.CANARIES names {name!r}, which is not a "
                             f"workspace member")
        targets = packages[name]["targets"]
        if not any(LIB_KINDS & set(t["kind"]) for t in targets):
            raise ValueError(f"changed_crates.CANARIES names {name!r}, which has no library "
                             f"(the `unit` shard runs a canary's unit tests)")
        if not integration_shards.has_integration_tests(packages[name]):
            raise ValueError(f"changed_crates.CANARIES names {name!r}, which has no "
                             f"integration tests: its shard would run nothing for a PR that "
                             f"changes only CI files and pass. Restore its tests, or name a package "
                             f"that has them")
    covered = {integration_shards.shard_of(n) for n in CANARIES}
    missing = [s for s in integration_shards.SHARDS if s not in covered]
    if missing:
        raise ValueError(f"no package in changed_crates.CANARIES has its integration tests in "
                         f"{', '.join(missing)} (integration_shards.INTEGRATION_1 decides): a PR "
                         f"that changes only CI files would run nothing there and pass")


def select(paths, ws, readers):
    """The selected members, and a list of reasons for the summary.

    `readers` is `Workspace.reads()`: (name, declared path, test_only)."""
    reasons = []
    hit = [p for p in paths if matches_prefix(p, ALL_PATHS)]
    if hit:
        reasons.append(f"every package: {', '.join(hit)} changes what all of them build with")
        return set(ws.packages), reasons

    direct = set()
    alone = set()  # readers whose tests alone read it: no dependents
    for p in paths:
        owner = ws.owner(p)
        if owner:
            direct.add(owner)
        hits = {(n, t) for n, r, t in readers if n != owner and covers(r, p)}
        lib = {n for n, t in hits if not t}
        tests = {n for n, t in hits if t} - lib
        direct.update(lib)
        alone.update(tests)
        if lib:
            reasons.append(f"{p}: read by the library or build of {', '.join(sorted(lib))}")
        if tests:
            reasons.append(f"{p}: read by the tests of {', '.join(sorted(tests))} "
                           f"(those packages only)")

    selected = set(direct)
    queue = list(direct)
    while queue:
        for dependent in ws.dependents[queue.pop()]:
            if dependent not in selected:
                selected.add(dependent)
                queue.append(dependent)
    if direct:
        reasons.insert(0, f"changed: {', '.join(sorted(direct))}; with every package that "
                          f"depends on them, {len(selected)} package(s)")
    selected |= alone
    if any(matches_prefix(p, CANARY_PATHS) for p in paths):
        for canary in CANARIES:
            if canary not in selected:
                selected.add(canary)
                reasons.append(f"{canary}: a canary, since this PR changes the test-changed "
                               f"job's own files")
    return selected, reasons


def feature_gated_lines(landing):
    """{shard: [(package, command)]}: each `cargo test` line of landing.yml's
    feature-gated shards (a parsed `landing`), as one shell command.

    Refuses a shard list other than `FEATURE_GATED_SHARDS`, a shard with no
    line, and a line whose package name or `VAR=value` prefix is not the
    plain shape the job may `eval`."""
    lines = {}
    for shard, env, args, (package, _, _) in feature_gated_lints.landing_commands(landing):
        if shard not in FEATURE_GATED_SHARDS:
            raise ValueError(f"{LANDING} has a feature-gated shard {shard!r} that "
                             f"changed_crates.FEATURE_GATED_SHARDS and ci.yml's test-changed "
                             f"matrix do not name")
        if not PACKAGE_NAME.match(package):
            raise ValueError(f"unexpected package name {package!r} in {LANDING}'s `{shard}`")
        for word in env:
            if not ASSIGNMENT.match(word):
                raise ValueError(f"{LANDING}'s `{shard}` sets {word!r} before cargo; "
                                 f"write a plain VAR=value")
        for word in args:
            if SHELL_SYNTAX.search(word):
                raise ValueError(f"{LANDING}'s `{shard}` passes {word!r}, which the shell "
                                 f"would expand or quote differently in the per-PR copy; "
                                 f"write plain words")
        command = " ".join(env + ["cargo", "test", shlex.join(args)])
        lines.setdefault(shard, []).append((package, command))
    for shard in FEATURE_GATED_SHARDS:
        if not lines.get(shard):
            raise ValueError(f"{LANDING} has no `cargo test` line in a `{shard}` shard")
    return lines


def landing_at(rev):
    """landing.yml as committed at `rev`, parsed, or None where it is absent."""
    found = subprocess.run(["git", "show", f"{rev}:{LANDING}"], capture_output=True, text=True)
    if found.returncode != 0:
        return None
    return yaml.safe_load(found.stdout)


def changed_lines(head, base):
    """The feature-gated commands of `head` (`feature_gated_lines`) that the
    parsed landing.yml `base` does not run in the same shard: the lines a PR
    adds or changes. `base` None (no landing.yml) makes every line new. A base
    the parser refuses counts as having none of them, so the PR that fixes
    such a base runs every line rather than none."""
    if base is None:
        old = {}
    else:
        try:
            old = feature_gated_lines(base)
        except (ValueError, SystemExit, KeyError, TypeError):
            old = {}
    return {(shard, cmd) for shard, entries in head.items() for _, cmd in entries
            if cmd not in {c for _, c in old.get(shard, [])}}


def feature_gated_commands(selected, lines, shard, changed=frozenset()):
    """The commands of feature-gated `shard` (`feature_gated_lines`) that run:
    each line whose package is selected, and each line in `changed`
    (`changed_lines`), in landing.yml's order. Returns (commands, reasons)."""
    out, reasons = [], []
    for package, command in lines[shard]:
        if package in selected:
            out.append(command)
        elif (shard, command) in changed:
            out.append(command)
            reasons.append(f"`{command}`: {LANDING} adds or changes this line")
    return out, reasons


def commands(selected, ws, shard):
    """The cargo commands for target shard `shard` (`unit` or an integration
    shard), naming only targets that exist."""
    if shard not in ("unit",) + integration_shards.SHARDS:
        raise ValueError(f"{shard!r} is not a target shard; see feature_gated_commands")
    if not selected:
        return []
    names = sorted(selected)
    # The whole workspace is `--workspace`, so that cargo unifies features
    # exactly as the landing tier's shards do.
    if selected == set(ws.packages):
        pkgs = "--workspace"
    else:
        pkgs = " ".join(f"-p {n}" for n in names)
    targets = [t for n in names for t in ws.packages[n]["targets"]]

    def has(pred):
        return any(pred(t) for t in targets)

    if shard == "unit":
        lines = []
        kinds = []
        if has(lambda t: LIB_KINDS & set(t["kind"])):
            kinds.append("--lib")
        if has(lambda t: "bin" in t["kind"]):
            kinds.append("--bins")
        if kinds:
            lines.append(f"cargo test {pkgs} {' '.join(kinds)}")
        if has(lambda t: LIB_KINDS & set(t["kind"]) and t.get("doctest")):
            lines.append(f"cargo test {pkgs} --doc")
        if has(lambda t: "example" in t["kind"]):
            lines.append(f"cargo build {pkgs} --examples")
        return lines
    # By package, not by target name (`integration_shards.py`).
    line = integration_shards.command(ws.packages, shard, selected)
    return [f"cargo {line}"] if line else []


def write_outputs(lines, run):
    text = f"run={'true' if run else 'false'}\ncommands<<EOF\n" + "".join(l + "\n" for l in lines) + "EOF\n"
    out = os.environ.get("GITHUB_OUTPUT")
    if out:
        with open(out, "a", encoding="utf-8") as f:
            f.write(text)
    sys.stdout.write(text)


def main(argv=None):
    ap = argparse.ArgumentParser()
    ap.add_argument("--base", required=True)
    ap.add_argument("--head", required=True)
    ap.add_argument("--shard", required=True, choices=SHARDS)
    ap.add_argument("--metadata")
    ap.add_argument("--landing", default=LANDING,
                    help="the head's landing.yml (the base's is read with git show)")
    args = ap.parse_args(argv)

    paths = changed_paths(args.base, args.head)
    ws = Workspace(load_metadata(args.metadata))
    # Both in every shard, on the real workspace: `integration_shards.command`
    # checks the shard list again for the integration shards, but the unit and
    # feature-gated shards would not see a stale one otherwise.
    integration_shards.check(ws.packages)
    check_canaries(ws.packages)
    tracked = tracked_paths()
    problems = ws.audit(tracked)
    if problems:
        sys.stderr.write(
            "Sources that read outside their package must declare it, so that a PR changing "
            "what they read runs them (docs/internals/ci.md, \"Tests of what changed\"):\n"
            + "".join(f"  {p}\n" for p in problems))
        sys.exit(1)
    baked = ws.baked_paths()
    if baked:
        sys.stderr.write(
            "Sources that write the checkout's path into the program are compiled again in "
            "every worktree. Ask at run time (`rinch_core::test_program::manifest_dir()`), or "
            "give `include_str!` a path relative to the file (docs/internals/ci.md, \"Builds "
            "that do not depend on their folder\"):\n"
            + "".join(f"  {p}\n" for p in baked))
        sys.exit(1)
    selected, reasons = select(paths, ws, ws.reads())
    if args.shard in FEATURE_GATED_SHARDS:
        with open(args.landing, encoding="utf-8") as f:
            head = feature_gated_lines(yaml.safe_load(f))
        for shard, entries in head.items():
            for package, command in entries:
                if package not in ws.packages:
                    raise ValueError(f"{LANDING}'s `{shard}` runs `{command}`, and "
                                     f"{package!r} is not a workspace member")
        changed = changed_lines(head, landing_at(args.base))
        lines, more = feature_gated_commands(selected, head, args.shard, changed)
        reasons += more
    else:
        lines = commands(selected, ws, args.shard)

    summary = [f"### test-changed ({args.shard})", "",
               f"{len(paths)} changed path(s) between `{args.base}` and `{args.head}`.", ""]
    summary += [f"- {r}" for r in reasons] or ["- no workspace package is changed or names a changed path"]
    summary += ["", "Commands:" if lines else
                "**Nothing to run in this shard**: no selected package has its targets"
                + (" or a line in it" if args.shard in FEATURE_GATED_SHARDS else "")
                + ". Passing."]
    summary += [f"    {l}" for l in lines]
    text = "\n".join(summary) + "\n"
    sys.stderr.write(text)
    if os.environ.get("GITHUB_STEP_SUMMARY"):
        with open(os.environ["GITHUB_STEP_SUMMARY"], "a", encoding="utf-8") as f:
            f.write(text)
    write_outputs(lines, bool(lines))


if __name__ == "__main__":
    main()
