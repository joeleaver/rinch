#!/usr/bin/env python3
"""Every feature set the landing tier tests is type-checked on every PR.

The landing tier's `test (feature-gated)` and `test (feature-gated-2)` shards
(`landing.yml`) run `cargo test` under explicit feature sets that, until
#3402, nothing in the per-PR tier built: `--workspace` unifies the default
features on, and `test-changed` built each package with its defaults (its
feature-gated shards now run these lines, but only for the packages a PR
selects). A test module that failed to compile in one of those sets therefore
passed every PR check and turned `develop` red on landing. It happened twice on 2026-12-09 (#3243,
#3245): a new `mod x;` line was inserted directly under the
`#[cfg(feature = "software-renderer")]` of the module above it in rinch-dom's
`tests/it/main.rs`, so that module built ungated and failed to compile under
`cargo test -p rinch-dom --no-default-features` (#3189).

So the per-PR `clippy` job lints each of those configurations with
`--all-targets`, which type-checks the test code as the landing shard will
build it (a lint, not a test run: minutes, where the shards take a quarter of
an hour each). This script keeps the two lists in step: it reads every
`cargo test` line of the feature-gated shards and fails unless `ci.yml`'s
`clippy` job has a `cargo clippy ... --all-targets` line for the same package
and the same features (`--no-default-features` and the `--features` set, in
any order). The job's steps are a local composite action
(`.github/actions/lint/clippy`, which landing.yml's `clippy` runs too, #3446);
a step that uses one is read through to the action's own steps.
Adding a feature set to a landing shard without its lint fails the PR that
adds it.

A target filter on the landing line (`--lib`, `--test it`, a test-name filter
after `--`) does not matter: the lint checks every target, a superset, except
doctests, which `--all-targets` does not compile. Only lines of the `clippy`
job count, outside any step with an `if:` or `continue-on-error`, and not a
lint of another `--target`.

Usage: feature_gated_lints.py [--landing FILE] [--ci FILE]
Run with no arguments from the repository root (the `clippy` job does).
"""

import argparse
import os
import re
import shlex
import sys

import yaml

FEATURE_GATED_SHARD = re.compile(r"^feature-gated(-\d+)?$")
CLIPPY_JOB = "clippy"


def configuration(args):
    """(package, no_default_features, features) of a cargo argument list.

    Returns None when the line names no single package (`-p`), which a
    feature-gated line always does.
    """
    package = None
    no_default = False
    features = set()
    i = 0
    while i < len(args):
        arg = args[i]
        if arg == "--":
            break
        if arg in ("-p", "--package"):
            package = args[i + 1]
            i += 1
        elif arg.startswith("--package="):
            package = arg.split("=", 1)[1]
        elif arg == "--no-default-features":
            no_default = True
        elif arg in ("--features", "-F"):
            features.update(f for f in re.split(r"[ ,]+", args[i + 1]) if f)
            i += 1
        elif arg.startswith("--features="):
            features.update(f for f in re.split(r"[ ,]+", arg.split("=", 1)[1]) if f)
        i += 1
    if package is None:
        return None
    return (package, no_default, frozenset(features))


def shell_pieces(script):
    """The commands of a shell `run:` block, one string each: backslash
    continuations joined, `&&`, `||` and `;` split, blank lines and comment
    lines dropped. As in bash, a comment line ends at its newline (a trailing
    `\\` does not continue it), and is dropped before the split, since it may
    hold a `;`; a `#` line inside a continuation stays, as the shell reads it."""
    lines, current = [], ""
    for raw in script.splitlines():
        if not current and raw.strip().startswith("#"):
            continue
        if raw.endswith("\\"):
            current += raw[:-1] + " "
            continue
        lines.append(current + raw)
        current = ""
    if current:
        lines.append(current)
    # One command per piece: `a && cargo test ...` is two.
    joined = re.sub(r"\s*(?:&&|\|\||;)\s*", "\n", "\n".join(lines))
    return [" ".join(line.split()) for line in joined.splitlines() if line.strip()]


def cargo_commands(script, subcommand):
    """(assignments, arguments) of each `cargo <subcommand>` in a shell `run:`
    block (`subcommand` is a regular expression): the leading `VAR=value`
    words, and the argument list after the subcommand.

    Joins backslash continuations, drops comments.
    """
    command = re.compile(
        r"^((?:[A-Za-z_][A-Za-z0-9_]*=\S*\s+)*)cargo\s+(?:" + subcommand + r")(?:\s+(.*))?$"
    )
    out = []
    for line in shell_pieces(script):
        # Only the cargo lines are split as shell words: other lines of a
        # `run:` block (an `echo` with an apostrophe) need not be.
        found = command.match(line)
        if found:
            out.append((found.group(1).split(), shlex.split(found.group(2) or "", comments=True)))
    return out


def cargo_lines(script, subcommand):
    """The argument lists after `cargo <subcommand>` in a shell `run:` block,
    without the leading `VAR=value` assignments (`cargo_commands`)."""
    return [args for _, args in cargo_commands(script, subcommand)]


def landing_commands(landing):
    """(shard, assignments, arguments, configuration) of each `cargo test`
    line of the landing tier's feature-gated shards, in order.

    `changed_crates.py` runs these same lines per PR for the packages a PR
    selects (`test-changed (feature-gated…)`), and this script's `main`
    checks that each has its lint. So a shard may hold nothing but comments
    and `cargo test` lines: anything else (an `export`, a `cd`) would be
    lost to the per-PR copy, and is refused."""
    found = []
    test = landing["jobs"]["test"]
    for entry in test["strategy"]["matrix"]["include"]:
        if not FEATURE_GATED_SHARD.match(entry.get("shard", "")):
            continue
        # A cargo command this script does not read (`cargo nextest`, ...)
        # would go unchecked: refuse it rather than pass it by.
        for _, args in cargo_commands(entry["run"], r"(?!test\b)\S+"):
            raise SystemExit(
                f"feature_gated_lints: `{entry['shard']}` runs a cargo command other than "
                f"`cargo test` (cargo ... {' '.join(args)}); teach this script to read it"
            )
        for piece in shell_pieces(entry["run"]):
            if not cargo_commands(piece, r"\S+"):
                raise SystemExit(
                    f"feature_gated_lints: `{entry['shard']}` runs `{piece}`, which is not a "
                    f"`cargo test` line; the per-PR copy of the shard (changed_crates.py) "
                    f"runs only those"
                )
        for env, args in cargo_commands(entry["run"], "test"):
            config = configuration(args)
            if config is None:
                raise SystemExit(
                    f"feature_gated_lints: a `{entry['shard']}` line names no package: "
                    f"cargo test {' '.join(args)}"
                )
            found.append((entry["shard"], env, args, config))
    return found


def landing_configurations(landing):
    """Each feature-gated shard's `cargo test` configurations, with its line."""
    return [(shard, "cargo test " + " ".join(args), config)
            for shard, _, args, config in landing_commands(landing)]


def run_steps(steps, load_action):
    """The steps of a job, each local composite action (`uses: ./…`) replaced
    by its own steps, recursively. A step with an `if:` or
    `continue-on-error` is dropped with everything under it."""
    for step in steps:
        if step.get("if") or step.get("continue-on-error"):
            continue
        uses = step.get("uses", "")
        if uses.startswith("./"):
            action = load_action(uses)
            if action.get("runs", {}).get("using") != "composite":
                raise SystemExit(f"feature_gated_lints: {uses} is not a composite action")
            yield from run_steps(action["runs"].get("steps", []), load_action)
        else:
            yield step


def load_local_action(uses, root="."):
    """The parsed `action.yml` of a local action (`./path`), from `root`."""
    with open(os.path.join(root, uses, "action.yml")) as f:
        return yaml.safe_load(f)


def ci_lint_configurations(ci, load_action=load_local_action):
    """Every native `cargo clippy ... --all-targets` configuration of the
    `clippy` job: a job every pull request runs, and a required check. A step
    with an `if:` or `continue-on-error`, or a lint of another `--target`
    (`clippy-wasm`'s), does not count."""
    linted = set()
    job = ci["jobs"][CLIPPY_JOB]
    if job.get("if") or job.get("continue-on-error"):
        raise SystemExit(f"feature_gated_lints: ci.yml's `{CLIPPY_JOB}` job must run on every PR")
    for step in run_steps(job.get("steps", []), load_action):
        run = step.get("run")
        if not run:
            continue
        for args in cargo_lines(run, "clippy"):
            cargo_args = args[: args.index("--")] if "--" in args else args
            if "--all-targets" not in cargo_args or any(
                a == "--target" or a.startswith("--target=") for a in cargo_args
            ):
                continue
            config = configuration(args)
            if config is not None:
                linted.add(config)
    return linted


def describe(config):
    package, no_default, features = config
    parts = [f"-p {package}"]
    if no_default:
        parts.append("--no-default-features")
    if features:
        parts.append("--features " + ",".join(sorted(features)))
    return " ".join(parts)


def self_test():
    """The parser's own checks, so a broken parser cannot pass by finding nothing."""
    assert configuration(
        shlex.split("-p rinch-dom --no-default-features --test it -- x::")
    ) == ("rinch-dom", True, frozenset())
    assert configuration(
        shlex.split("-p rinch --no-default-features --features desktop,embed --lib")
    ) == ("rinch", True, frozenset({"desktop", "embed"}))
    assert configuration(shlex.split("--workspace --lib")) is None
    lines = cargo_lines(
        "# a comment\nRINCH_X=1 cargo test -p a --features b \\\n  --lib\ncargo build -p c\n",
        "test",
    )
    assert lines == [["-p", "a", "--features", "b", "--lib"]], lines
    assert shell_pieces("# a; b && c \\\n\ncargo test -p a \\\n  --lib; cargo test -p b\n") == [
        "cargo test -p a --lib",
        "cargo test -p b",
    ]
    # A `#` line inside a continuation ends the command there, as in bash.
    assert shell_pieces("cargo test -p a \\\n# x\n--lib\n") == ["cargo test -p a # x", "--lib"]
    assert cargo_commands("RINCH_X=1 Y=a,b cargo test -p a -- x::", "test") == [
        (["RINCH_X=1", "Y=a,b"], ["-p", "a", "--", "x::"])
    ]
    assert cargo_lines("cargo build -p a && cargo test -p b; X=1 cargo test -p c", "test") == [
        ["-p", "b"],
        ["-p", "c"],
    ]
    # A local composite action is read through, recursively; a gated step,
    # and everything under it, is not.
    actions = {
        "./a": {"runs": {"using": "composite", "steps": [
            {"run": "cargo clippy -p x --features f --all-targets"},
            {"uses": "./b"},
            {"if": "false", "run": "cargo clippy -p gated --all-targets"},
        ]}},
        "./b": {"runs": {"using": "composite", "steps": [
            {"run": "cargo clippy -p y --no-default-features --all-targets"}]}},
    }
    ci = {"jobs": {CLIPPY_JOB: {"steps": [
        {"uses": "actions/checkout@v4"}, {"uses": "./a"},
        {"if": "x", "uses": "./b"}]}}}
    assert ci_lint_configurations(ci, actions.__getitem__) == {
        ("x", False, frozenset({"f"})),
        ("y", True, frozenset()),
    }, ci_lint_configurations(ci, actions.__getitem__)


def main():
    parser = argparse.ArgumentParser(description=__doc__.split("\n\n")[0])
    parser.add_argument("--landing", default=".github/workflows/landing.yml")
    parser.add_argument("--ci", default=".github/workflows/ci.yml")
    opts = parser.parse_args()
    self_test()
    with open(opts.landing) as f:
        landing = yaml.safe_load(f)
    with open(opts.ci) as f:
        ci = yaml.safe_load(f)
    tested = landing_configurations(landing)
    # A positive control: the shards exist and hold lines. Finding none means
    # the parser or the workflow's shape changed, never that all is linted.
    if not tested:
        raise SystemExit(
            "feature_gated_lints: found no `cargo test` line in any feature-gated "
            "shard of the landing workflow; the shard names or the matrix moved"
        )
    linted = ci_lint_configurations(ci)
    missing = [(shard, line, c) for shard, line, c in tested if c not in linted]
    for shard, line, config in tested:
        mark = "missing" if (shard, line, config) in missing else "linted"
        print(f"{mark:8} {shard}: {line}")
    if missing:
        for shard, line, config in missing:
            print(
                f"::error::`test ({shard})` runs `{line}`, but ci.yml has no "
                f"`cargo clippy {describe(config)} --all-targets` line: add one to the "
                "\"Lint the landing tier's feature-gated sets\" step of .github/actions/lint/clippy"
            )
        return 1
    print(f"all {len(tested)} feature-gated configurations are linted per PR")
    return 0


if __name__ == "__main__":
    sys.exit(main())
