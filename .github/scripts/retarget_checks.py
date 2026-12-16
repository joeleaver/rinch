#!/usr/bin/env python3
"""The required checks of a retargeted pull request (`base-changed.yml`).

A base change fires only `pull_request: edited`, which the tier workflows do
not list (`base-changed.yml` says why). `base-changed.yml` calls them as
reusable workflows instead, and a called workflow's checks are named
`ci / test-changed (unit)` and so on, not the names a branch requires. So on
its own a retarget leaves two holes (docs/internals/ci.md, "Retargets"):

  * the required checks of the new base never report, and the PR waits until
    someone pushes;
  * worse, a PR retargeted from `main` to `develop` still carries the green
    `test-changed (…)` its runs earned against `main`, and the merge box
    counts them for `develop`.

This script closes both. `hold` posts every required check of the new base
on the PR's head commit, under its exact name, in progress: the newest check
run of a name is the one branch protection reads, so the old results stop
counting at once. `report` completes each one with the result of the called
workflow that ran its job against the new base. The check runs are created
with the workflow's `GITHUB_TOKEN`, so their app is GitHub Actions, the
source branch protection names for every required check.

Usage:
  retarget_checks.py hold   --base BRANCH --sha SHA --details URL --run ID
  retarget_checks.py report --base BRANCH --runs JSON --results JSON

`hold` first cancels the head commit's unfinished pull-request runs (other
than its own run, `--run`), which test the old base (`cancel_stale`). It
writes `runs=<JSON {name: check run id}>` to `$GITHUB_OUTPUT`.
`report` takes that JSON and `{workflow: result}` (`needs.<job>.result` of the
calls: success, failure, cancelled or skipped). Self-test:
`test_retarget_checks.py`.
"""

import argparse
import json
import os
import subprocess
import sys

LINTS = ("fmt", "clippy", "clippy-wasm", "clippy-android", "check-android", "check-macos",
         "check-freebsd", "check-windows")

# Each branch's required checks, by the workflow (the `base-changed.yml` job
# that calls it) whose job reports that check. These lists are the branch
# protection's (`gh api repos/joeleaver/rinch/branches/<branch>/protection/
# required_status_checks`) and docs/internals/ci.md's "Required checks";
# the self-test holds all three, and the workflows' job names, to agree.
REQUIRED = {
    "develop": {
        **{name: "ci" for name in LINTS},
        "test-changed (unit)": "ci",
        "test-changed (integration-1)": "ci",
        "test-changed (integration-2)": "ci",
        "test-changed (feature-gated)": "ci",
        "test-changed (feature-gated-2)": "ci",
        "docs (rustdoc)": "docs",
    },
    "main": {
        "test (unit)": "landing",
        "test (integration-1)": "landing",
        "test (integration-2)": "landing",
        "test (feature-gated)": "landing",
        "test (feature-gated-2)": "landing",
        "test-wasm": "landing",
        # landing.yml owns the lints and `docs (full)` too (#3446): one run
        # produces every check `main` requires.
        "docs (full)": "landing",
        **{name: "landing" for name in LINTS},
    },
}

CONCLUSION = {"success": "success", "cancelled": "cancelled"}


def conclusion(result):
    """A called workflow's result as a check conclusion. Anything but success
    or cancelled (a failure, or a call that was skipped and so tested
    nothing) is a failure: a required check never passes untested."""
    return CONCLUSION.get(result, "failure")


def gh_api(method, path, fields=None):
    cmd = ["gh", "api", "-X", method, path]
    if fields is not None:
        cmd += ["--input", "-"]
    out = subprocess.run(
        cmd, input=json.dumps(fields) if fields is not None else None,
        check=True, capture_output=True, text=True,
    ).stdout
    return json.loads(out) if out.strip() else {}


def repo_path(suffix):
    return f"repos/{os.environ['GITHUB_REPOSITORY']}/{suffix}"


def cancel_stale(sha, own_run, api=gh_api):
    """Cancel every unfinished pull-request run on the head commit but this one.

    They were started against the old base (a run started by this retarget is
    this one), and a job of theirs that starts after `hold` would post a
    check of a required name newer than the hold, with a result against the
    old base. Returns the ids cancelled."""
    listed = api("GET", repo_path(f"actions/runs?head_sha={sha}&event=pull_request&per_page=100"))
    stale = [r["id"] for r in listed.get("workflow_runs", [])
             if r["status"] != "completed" and r["id"] != own_run]
    for run in stale:
        api("POST", repo_path(f"actions/runs/{run}/cancel"))
    return stale


def hold(base, sha, details, api=gh_api):
    runs = {}
    for name, workflow in REQUIRED[base].items():
        run = api("POST", repo_path("check-runs"), {
            "name": name,
            "head_sha": sha,
            "status": "in_progress",
            "details_url": details,
            "output": {
                "title": f"Retargeted to {base}: waiting for `{workflow} / …`",
                "summary": (f"This pull request's base changed to `{base}`. This check "
                            f"stands for `{name}` until the `{workflow}` workflow, called "
                            f"by Base changed, has run against `{base}`; results earned "
                            f"against the old base no longer count."),
            },
        })
        runs[name] = run["id"]
    return runs


def report(base, runs, results, api=gh_api):
    for name, workflow in REQUIRED[base].items():
        result = results.get(workflow, "skipped")
        api("PATCH", repo_path(f"check-runs/{runs[name]}"), {
            "status": "completed",
            "conclusion": conclusion(result),
            "output": {
                "title": f"`{workflow}` against {base}: {result}",
                "summary": (f"The `{workflow}` workflow called by Base changed finished "
                            f"`{result}` against `{base}`. Its own check, "
                            f"`{workflow} / {name}` (or the job of that name inside it), "
                            f"has the log."),
            },
        })


def main(argv=None):
    ap = argparse.ArgumentParser()
    sub = ap.add_subparsers(dest="cmd", required=True)
    h = sub.add_parser("hold")
    h.add_argument("--base", required=True, choices=sorted(REQUIRED))
    h.add_argument("--sha", required=True)
    h.add_argument("--details", required=True)
    h.add_argument("--run", required=True, type=int)
    r = sub.add_parser("report")
    r.add_argument("--base", required=True, choices=sorted(REQUIRED))
    r.add_argument("--runs", required=True)
    r.add_argument("--results", required=True)
    args = ap.parse_args(argv)
    if args.cmd == "hold":
        for run in cancel_stale(args.sha, args.run):
            sys.stderr.write(f"cancelled run {run}, which tested the old base\n")
        runs = hold(args.base, args.sha, args.details)
        line = f"runs={json.dumps(runs)}\n"
        if os.environ.get("GITHUB_OUTPUT"):
            with open(os.environ["GITHUB_OUTPUT"], "a", encoding="utf-8") as f:
                f.write(line)
        sys.stdout.write(line)
    else:
        report(args.base, json.loads(args.runs), json.loads(args.results))


if __name__ == "__main__":
    main()
