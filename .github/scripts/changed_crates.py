#!/usr/bin/env python3
"""Which workspace packages a pull request's tests must cover (`test-changed`).

`ci.yml`'s `test-changed (…)` jobs run on every pull request into `develop`
and test what the PR changed: the workspace packages whose files it touches,
every package that depends on one of those (normal, dev and build
dependencies, transitively), and every package whose sources name a changed
file by a relative path (an `include_bytes!` of another crate's fixture, a
test that reads a workflow file). docs/internals/ci.md, "Tests of what
changed", is the reference.

Some paths change what every package builds with, and select the whole
workspace (`ALL_PATHS`). Others are this machinery itself, and add a small
canary package so that a PR changing the job still runs tests through it
(`CANARY_PATHS`). Anything else that no package owns or names (the book, the
workflows of other tiers, top-level Markdown) selects nothing, and the job
says so and passes: the full suite still runs on the landing, on `develop`.

Usage:
  changed_crates.py --base REV --head REV --shard SHARD [--metadata FILE]

SHARD is `unit`, `integration-a-m` or `integration-n-z`, the targets the
matching `test-changed` job runs (the landing tier's `test (…)` shards split
the same way). It writes, to `$GITHUB_OUTPUT` when set and to stdout:

  run=true|false        whether there is anything to run
  commands<<EOF ...     one cargo command per line (arguments only), each
                        naming only target kinds that some selected package
                        has: cargo fails a `--lib`, `--doc` or `--test GLOB`
                        that matches no target of any selected package

and explains the selection in `$GITHUB_STEP_SUMMARY` when set.

Self-test: `.github/scripts/test_changed_crates.py` (the job runs it first).
"""

import argparse
import fnmatch
import json
import os
import posixpath
import re
import subprocess
import sys

# A change here changes what every package is built with: the lockfile, the
# workspace manifest (dependency versions, profiles, members), the compiler
# pin, cargo configuration, and the CI action that sets the dependencies'
# opt-level (it changes the code they run).
ALL_PATHS = (
    "Cargo.lock",
    "Cargo.toml",
    "rust-toolchain.toml",
    ".cargo/",
    ".github/actions/deps-opt-level/",
)

# The job, its script and the actions it runs. A PR that changes them gets the
# canary's tests too, so the run shows the job still builds and runs tests.
CANARY_PATHS = (
    ".github/workflows/ci.yml",
    ".github/scripts/changed_crates.py",
    ".github/scripts/test_changed_crates.py",
    ".github/actions/",
)
CANARY = "rinch-core"

SHARDS = ("unit", "integration-a-m", "integration-n-z")
# cargo matches `--test GLOB` with `glob::Pattern`; fnmatch agrees on these.
TEST_GLOBS = {"integration-a-m": "[a-m]*", "integration-n-z": "[!a-m]*"}

LIB_KINDS = {"lib", "rlib", "dylib", "cdylib", "staticlib", "proc-macro"}
PACKAGE_NAME = re.compile(r"^[A-Za-z0-9_-]+$")
# A string literal that leaves its directory (`"../x"`), or one appended to
# `env!("CARGO_MANIFEST_DIR")` (`"/../../x"`).
OUTWARD_LITERAL = re.compile(r'"((?:\.\./|/\.\./)[^"\\\n]*)"')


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

    def readers(self, tracked, sources=None):
        """(name, path, exact) for every outward relative path a member's sources name.

        A literal is resolved against its file's directory, then against the
        package's (`"/../x"` after `env!("CARGO_MANIFEST_DIR")` only against
        the package's). When that names a tracked file or directory, it is
        that path, matched exactly. When it names nothing (a path joined at
        run time onto some other directory, such as a test that reads
        `../../../.github/workflows/landing.yml` from rinch-web's `tests/`),
        the literal without its leading `../` parts is matched as a suffix of
        the changed path, if it has at least two components: that errs
        towards testing more, never less."""
        sources = sources or self._sources
        found = set()
        for name, d in self.dirs.items():
            for file_dir, text in sources(name, d):
                for lit in OUTWARD_LITERAL.findall(text):
                    bases = [d] if lit.startswith("/") else [file_dir, d]
                    hit = None
                    for b in bases:
                        r = posixpath.normpath(posixpath.join(b, lit.lstrip("/")))
                        if not r.startswith("../") and r in tracked:
                            hit = r
                            break
                    if hit is not None:
                        found.add((name, hit, True))
                        continue
                    suffix = re.sub(r"^(?:\.\./|/)+", "", lit).rstrip("/")
                    if "/" in suffix:
                        found.add((name, suffix, False))
        return found

    def _sources(self, name, d):
        base = os.path.join(self.root, d)
        nested = [self.dirs[o] for o in self.dirs if o != name and self.dirs[o].startswith(d + "/")]
        for dirpath, dirnames, filenames in os.walk(base):
            rel = self.rel(dirpath)
            dirnames[:] = [
                x for x in dirnames
                if x != "target" and not x.startswith(".")
                and posixpath.join(rel, x) not in nested
            ]
            for f in filenames:
                if f.endswith(".rs"):
                    with open(os.path.join(dirpath, f), encoding="utf-8", errors="replace") as fh:
                        yield rel, fh.read()


def tracked_paths():
    """Every tracked file and every directory that holds one."""
    out = subprocess.run(["git", "ls-files", "-z"], check=True, capture_output=True, text=True).stdout
    paths = set()
    for f in out.split("\0"):
        while f:
            paths.add(f)
            f = posixpath.dirname(f)
    return paths


def names(path, reader_path, exact):
    """Whether a changed `path` is what a reader's literal names."""
    if exact:
        return path == reader_path or path.startswith(reader_path + "/")
    return ("/" + reader_path + "/") in ("/" + path + "/")


def select(paths, ws, readers):
    """The selected members, and a list of reasons for the summary."""
    reasons = []
    hit = [p for p in paths if matches_prefix(p, ALL_PATHS)]
    if hit:
        reasons.append(f"every package: {', '.join(hit)} changes what all of them build with")
        return set(ws.packages), reasons

    direct = set()
    for p in paths:
        owner = ws.owner(p)
        if owner:
            direct.add(owner)
        named = sorted({n for n, r, exact in readers if n != owner and names(p, r, exact)})
        if named:
            direct.update(named)
            reasons.append(f"{p}: named by {', '.join(named)}")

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
    if any(matches_prefix(p, CANARY_PATHS) for p in paths) and CANARY not in selected:
        selected.add(CANARY)
        reasons.append(f"{CANARY}: the canary, since this PR changes the test-changed job's own files")
    return selected, reasons


def commands(selected, ws, shard):
    """The cargo argument lines for `shard`, naming only targets that exist."""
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
            lines.append(f"test {pkgs} {' '.join(kinds)}")
        if has(lambda t: LIB_KINDS & set(t["kind"]) and t.get("doctest")):
            lines.append(f"test {pkgs} --doc")
        if has(lambda t: "example" in t["kind"]):
            lines.append(f"build {pkgs} --examples")
        return lines
    glob = TEST_GLOBS[shard]
    if has(lambda t: "test" in t["kind"] and fnmatch.fnmatchcase(t["name"], glob)):
        return [f"test {pkgs} --test '{glob}'"]
    return []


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
    args = ap.parse_args(argv)

    paths = changed_paths(args.base, args.head)
    ws = Workspace(load_metadata(args.metadata))
    selected, reasons = select(paths, ws, ws.readers(tracked_paths()))
    lines = commands(selected, ws, args.shard)

    summary = [f"### test-changed ({args.shard})", "",
               f"{len(paths)} changed path(s) between `{args.base}` and `{args.head}`.", ""]
    summary += [f"- {r}" for r in reasons] or ["- no workspace package is changed or names a changed path"]
    summary += ["", "Commands:" if lines else
                "**Nothing to run in this shard**: no selected package has its targets. Passing."]
    summary += [f"    cargo {l}" for l in lines]
    text = "\n".join(summary) + "\n"
    sys.stderr.write(text)
    if os.environ.get("GITHUB_STEP_SUMMARY"):
        with open(os.environ["GITHUB_STEP_SUMMARY"], "a", encoding="utf-8") as f:
            f.write(text)
    write_outputs(lines, bool(lines))


if __name__ == "__main__":
    main()
