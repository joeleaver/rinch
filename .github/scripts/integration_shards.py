#!/usr/bin/env python3
"""Which packages' integration tests each `integration-*` shard runs.

The landing tier's `test (integration-1)` / `test (integration-2)` jobs
(`landing.yml`) and the per-PR `test-changed (integration-1|2)` jobs
(`ci.yml`, through `changed_crates.py`) split the integration tests by
PACKAGE, here, and never by test-program name: a crate's integration tests are
one program, `tests/it/main.rs`, so a name says nothing about where it runs
(docs/internals/ci.md, "The `test` shards").

`INTEGRATION_1` names the packages whose integration tests run in
`integration-1`; every other package's run in `integration-2`, so a new crate
lands there without an edit here.

**Feature unification.** Both landing commands keep `--workspace` and
`--exclude` only the OTHER shard's test packages, so every package with no
integration test (the examples, which turn features on in the libraries:
`rinch/gpu`, `rinch-rtc/media`, ...) stays selected in both and still unifies
its features, as one `cargo test --workspace` does. What a shard does lose is
what the other shard's excluded packages contribute by being selected: their
default features and their dev-dependencies' features. docs/internals/ci.md
lists what that changes for the current split, and how the test lists of the
two commands were compared with the single `--workspace` run's.

Usage (the landing jobs):

  integration_shards.py SHARD [--metadata FILE]

prints the shard's cargo arguments on one line (`test --workspace --exclude
... --test '*'`) and fails when the list names a package that is not a
workspace member with integration tests (`has_integration_tests`). A rename
or a merge of crates must update it, not silently move every test to one
shard.

Self-test: `.github/scripts/test_changed_crates.py`.
"""

import argparse
import json
import re
import subprocess
import sys

SHARDS = ("integration-1", "integration-2")

# Balanced on the per-program times of landing runs 47182099864,
# 47190331161 and 47197790609 (2026-12-03, still split by program name),
# summed per package: rinch-rtc about 263 s and rinch-dom about 188 s of
# tests, 451 s, against about 406 s for every other package together
# (rinch-editor-core 184 s, rinch-editor-view 98 s, rinch-editor-collab 71 s,
# rinch 32 s, ui-zoo 12 s, the rest under 10 s). The rinch-editor crates stay
# together: rinch-editor-collab's dev-dependencies turn on rinch-editor-core's
# `cost-counters`, which a rinch-editor-core test needs. rinch-core (under a
# second) is here as `changed_crates.py`'s canary for this shard, and
# rinch-words is the other shard's.
INTEGRATION_1 = ("rinch-core", "rinch-dom", "rinch-rtc")

PACKAGE_NAME = re.compile(r"^[A-Za-z0-9_-]+$")


def default_features(pkg):
    """Every entry the package's default features turn on, transitively: its
    own feature names (`windowing`) and what they enable in dependencies
    (`dep:winit`, `rinch-dom/software-renderer`).

    No shard command passes `--features`, so a package's tests are built with
    its default features, plus whatever other selected packages unify onto it.
    Only the first is counted here."""
    features = pkg.get("features") or {}
    seen = set()
    todo = list(features.get("default", ()))
    while todo:
        entry = todo.pop()
        if entry in seen:
            continue
        seen.add(entry)
        if entry in features:
            todo.extend(features[entry])
        # `foo/bar` turns on the optional dependency `foo`, and with it the
        # implicit feature `foo` (`foo = ["dep:foo"]` in the metadata).
        dep = entry.split("/")[0]
        if "/" in entry and "?" not in dep and features.get(dep) == [f"dep:{dep}"]:
            todo.append(dep)
    return seen


def runs(target, enabled):
    """Whether `cargo test` runs this `[[test]]` target with features
    `enabled` (`default_features`): it is not `test = false`, and its
    `required-features` are all on. Without them cargo skips the target
    silently (`cargo test`) or refuses the command (`--test '*'`), so it is not
    counted: a shard would pass running nothing, or fail (#3537)."""
    if "test" not in target["kind"] or target.get("test") is False:
        return False
    return all(f in enabled for f in target.get("required-features") or ())


def has_integration_tests(pkg):
    """Whether the package has an integration-test target that the shard
    commands run.

    A target that needs a feature only another package unifies onto this one
    does not count: then the package is in neither shard's `--exclude`, so
    such a test runs in both shards rather than in none."""
    enabled = default_features(pkg)
    return any(runs(t, enabled) for t in pkg["targets"])


def shard_of(name):
    return SHARDS[0] if name in INTEGRATION_1 else SHARDS[1]


def check(packages):
    """Fail when `INTEGRATION_1` names a package that is not a workspace
    member with integration tests."""
    for name in INTEGRATION_1:
        if name not in packages:
            raise ValueError(f"integration_shards.INTEGRATION_1 names {name!r}, "
                             f"which is not a workspace member")
        if not has_integration_tests(packages[name]):
            raise ValueError(f"integration_shards.INTEGRATION_1 names {name!r}, "
                             f"which has no integration tests")


def command(packages, shard, selected=None):
    """The cargo arguments for `shard`, or None when it has nothing to run.

    `packages` maps each workspace member's name to its `cargo metadata`
    package. `selected` is the set of packages to test (`test-changed`); None,
    or every member, is the landing's whole workspace.

    The whole workspace is `--workspace` with the other shard's test packages
    excluded (see the module's note on feature unification). A part of it
    names, with `-p`, this shard's selected test packages and every selected
    package that has no integration tests, so the selection's features unify
    as they did when both shards named all of it."""
    if shard not in SHARDS:
        raise ValueError(f"unknown integration shard {shard!r}")
    check(packages)
    for name in packages:
        if not PACKAGE_NAME.match(name):
            raise ValueError(f"unexpected package name {name!r}")
    tested = {n for n, p in packages.items() if has_integration_tests(p)}
    mine = {n for n in tested if shard_of(n) == shard}
    if selected is None or set(selected) == set(packages):
        if not mine:
            return None
        excluded = "".join(f" --exclude {n}" for n in sorted(tested - mine))
        return f"test --workspace{excluded} --test '*'"
    selected = set(selected)
    if not selected & mine:
        return None
    names = sorted((selected & mine) | (selected - tested))
    return "test " + " ".join(f"-p {n}" for n in names) + " --test '*'"


def members(metadata):
    ids = set(metadata["workspace_members"])
    return {p["name"]: p for p in metadata["packages"] if p["id"] in ids}


def main(argv=None):
    ap = argparse.ArgumentParser()
    ap.add_argument("shard", choices=SHARDS)
    ap.add_argument("--metadata")
    args = ap.parse_args(argv)
    if args.metadata:
        with open(args.metadata, encoding="utf-8") as f:
            metadata = json.load(f)
    else:
        metadata = json.loads(subprocess.run(
            ["cargo", "metadata", "--no-deps", "--offline", "--format-version", "1"],
            check=True, capture_output=True, text=True).stdout)
    line = command(members(metadata), args.shard)
    if not line:
        sys.exit(f"{args.shard}: no package has integration tests in this shard")
    print(line)


if __name__ == "__main__":
    main()
