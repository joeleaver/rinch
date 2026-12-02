#!/usr/bin/env python3
"""Decides whether a push to `main` may skip CI's test jobs (`tested-tree`).

A batch PR is merged with a merge commit, so the commit pushed to `main` is
`M` with parents `main`'s previous tip (`M^1`) and the batch head (`M^2`). When
`M`'s tree is the batch head's tree, and the batch PR's own CI run ran every
test job on that head and passed, running them again on `main` tests the same
tree a second time. This script answers `skip=true` only then, and only when
every one of these holds (docs/internals/ci.md, "Skipping a tested tree"):

1. `M` has exactly two parents, `M^1` is an ancestor of `M^2` (the batch
   contained the `main` it landed on, so every `pull_request` run on it tested
   `M^2`'s own tree: GitHub's test merge of an ancestor is the head), and
   `M^{tree}` is `M^2^{tree}`.
2. A merged pull request into `main` has `M` as its merge commit and `M^2` as
   its head.
3. A `pull_request` run of this workflow (`ci.yml`) on that head, from that
   PR's branch, concluded `success`, and in its latest attempt every job but
   `tested-tree` itself concluded `success` -- none skipped -- with every job in
   `GATED_JOBS` among them. Every gated job's checkout was GitHub's test merge
   of `M^2` into a base that is `M^1` or its ancestor (read from the job log's
   `HEAD is now at … Merge <head> into <base>`), so what it tested is `M^2`'s
   own tree and not a merge into another branch (a stacked batch retargeted to
   `main` after its run). While the PR is open the run also lists it; any
   listed base other than `main` fails.
4. The skipped jobs would save nothing `main` lacks. Only `main` writes the
   caches (docs/internals/ci.md, "The cargo caches"), so a skipped job's save
   is a save that never happens. So: the batch did not change any input of the
   cargo cache key (`Cargo.lock`, a `Cargo.toml`, the toolchain pin, the
   dependencies' opt-level action), and in that run every cache restore of every gated job found its exact key (a
   restore by prefix, such as rust-cache's `full match: false`, is a miss).

Anything else, including any error, answers `skip=false` and the tests run.
The answer is written to `$GITHUB_OUTPUT` and explained in the job summary.

Self-test: `.github/scripts/test_tested_tree.py` (the job runs it first).
"""

import json
import os
import re
import subprocess
import sys

# Every job of ci.yml that `needs: tested-tree` and skips on its answer. The
# self-test checks this list against ci.yml.
GATED_JOBS = (
    "test (unit)",
    "test (integration-a-m)",
    "test (integration-n-z)",
    "test (feature-gated)",
    "test (feature-gated-2)",
    "test-gpu (lavapipe)",
    "test-wasm",
)

GATE_JOB = "tested-tree"
WORKFLOW_FILE = "ci.yml"

# The inputs of rust-cache's key besides the toolchain and the environment:
# its "Lockfiles considered" list (Cargo.lock, every Cargo.toml,
# rust-toolchain.toml and the toolchain action), and the action that sets the
# dependencies' opt-level in `$CARGO_HOME/config.toml`, which rust-cache does
# not hash (the gated jobs name its level in their `shared-key`).
CACHE_KEY_PATHS = (
    "Cargo.lock",
    ":(glob)**/Cargo.toml",
    "rust-toolchain.toml",
    ".github/actions/rust-toolchain",
    ".github/actions/deps-opt-level",
)

ANSI = re.compile(r"\x1b\[[0-9;]*m")
TIMESTAMP = re.compile(r"\d{4}-\d\d-\d\dT\d\d:\d\d:\d\d(?:\.\d+)?Z ?")
RUST_FULL_MATCH = re.compile(r" full match: true\.?$")
APT_KEY = re.compile(r"\s+key: (\S+)")
TEST_MERGE = re.compile(r"HEAD is now at [0-9a-f]+ Merge ([0-9a-f]{40}) into ([0-9a-f]{40})")


class RunTests(Exception):
    """The reason the test jobs must run."""


def log_lines(text):
    """A job log's lines without ANSI colours or the runner's timestamps.

    Accepts both the raw log (`<timestamp> <line>`) and `gh run view --log`'s
    (`<job>\\t<step>\\t<timestamp> <line>`)."""
    out = []
    for line in ANSI.sub("", text).splitlines():
        m = TIMESTAMP.search(line)
        out.append(line[m.end():] if m else line)
    return out


def cache_restores_found(job, text):
    """Raises unless every cache restore in this job's log found its own key.

    rust-cache prints `Restored from cache key "…" full match: true.` when it
    found the exact key, `… full match: false.` when it found only an older
    entry through its restore key (the key's prefix), and `No cache found.`
    when it found nothing. A prefix restore counts as a miss: the exact key is
    then saved only by `main`'s own run, and skipping that run would leave it
    unsaved for every later batch too. actions/cache/restore (the apt
    packages, `.github/actions/apt-install`) prints the `key:` it asked for in
    its step header, then `Cache restored from key: …` (which may be a
    `restore-keys` prefix match, so it must equal the key asked for) or `Cache
    not found for input keys: …`. Each restore must be accounted for by a found
    line, so a log that changed its wording reads as a miss rather than as a
    hit."""
    lines = log_lines(text)
    rust = sum(1 for l in lines if l.startswith("##[group]Run Swatinem/rust-cache@"))
    rust_found = [l for l in lines if l.startswith('Restored from cache key "')]
    apt_restores = apt_cache_restores(lines)
    apt = len(apt_restores)
    apt_found = sum(1 for _, found in apt_restores if found is not None)
    if rust == 0:
        raise RunTests(f"`{job}`'s log shows no rust-cache restore")
    if any(l.startswith("No cache found.") for l in lines) or len(rust_found) != rust:
        raise RunTests(f"`{job}` found no cargo cache entry ({len(rust_found)} of {rust} restored)")
    prefix = [l for l in rust_found if not RUST_FULL_MATCH.search(l)]
    if prefix:
        raise RunTests(
            f"`{job}` restored the cargo cache by prefix, not its exact key "
            f"({len(prefix)} of {rust} restores)"
        )
    if any(l.startswith("Cache not found for input keys") for l in lines) or apt_found != apt:
        raise RunTests(f"`{job}` found no apt cache entry ({apt_found} of {apt} restored)")
    apt_prefix = sum(1 for key, found in apt_restores if key is None or found != key)
    if apt_prefix:
        raise RunTests(
            f"`{job}` restored the apt cache by prefix, not its exact key "
            f"({apt_prefix} of {apt} restores)"
        )


def apt_cache_restores(lines):
    """[(key asked for, key restored)] of each actions/cache/restore step.

    The key asked for is the `key:` line of the step's header group (`None` if
    it printed none); the key restored is the `Cache restored from key:` line
    after it (`None` if none came before the next restore step)."""
    restores = []
    in_header = False
    for l in lines:
        if l.startswith("##[group]Run actions/cache/restore@"):
            restores.append([None, None])
            in_header = True
        elif l.startswith("##[endgroup]"):
            in_header = False
        elif restores and in_header and restores[-1][0] is None and (m := APT_KEY.fullmatch(l)):
            restores[-1][0] = m.group(1)
        elif restores and l.startswith("Cache restored from key: "):
            restores[-1][1] = l[len("Cache restored from key: "):].strip()
    return [tuple(r) for r in restores]


def tested_merges(job, text):
    """The (head, base) of every test merge this job's log checked out.

    In a `pull_request` run, actions/checkout checks out GitHub's test merge
    `refs/pull/N/merge` and prints `HEAD is now at <short> Merge <head> into
    <base>`, both full shas: exactly what the job tested. Raises unless every
    checkout in the log printed one, so a checkout of anything else (or a
    changed wording) reads as untested."""
    lines = log_lines(text)
    checkouts = sum(1 for l in lines if l.startswith("##[group]Run actions/checkout@"))
    if checkouts == 0:
        raise RunTests(f"`{job}`'s log shows no checkout")
    merges = [m.groups() for m in map(TEST_MERGE.fullmatch, lines) if m]
    if len(merges) != checkouts:
        raise RunTests(
            f"`{job}`'s checkout shows no test merge ({len(merges)} of {checkouts} checkouts)"
        )
    return merges


def jobs_all_ran(jobs):
    """Raises unless the run's jobs are complete and every one passed.

    `jobs` is the `jobs` list of the REST API's latest attempt. Returns the
    {name: id} of the gated jobs."""
    by_name = {}
    for job in jobs:
        name = job["name"]
        if name == GATE_JOB:
            continue
        if job.get("status") != "completed" or job.get("conclusion") != "success":
            raise RunTests(f"`{name}` concluded `{job.get('conclusion')}` in the batch's run")
        by_name[name] = job["id"]
    missing = [n for n in GATED_JOBS if n not in by_name]
    if missing:
        raise RunTests("the batch's run has no " + ", ".join(f"`{n}`" for n in missing))
    return {n: by_name[n] for n in GATED_JOBS}


def git(*args):
    return subprocess.run(
        ["git", *args], check=True, capture_output=True, text=True
    ).stdout.strip()


def gh_json(path):
    return json.loads(
        subprocess.run(
            ["gh", "api", path], check=True, capture_output=True, text=True
        ).stdout
    )


def gh_job_log(repo, job_id):
    return subprocess.run(
        ["gh", "run", "view", "--repo", repo, "--log", "--job", str(job_id)],
        check=True,
        capture_output=True,
        text=True,
    ).stdout


def decide(repo, sha, git=git, gh_json=gh_json, gh_job_log=gh_job_log):
    """Returns the reason the test jobs may be skipped; raises RunTests."""
    parents = git("rev-list", "--parents", "-n", "1", sha).split()[1:]
    if len(parents) != 2:
        raise RunTests(f"`{sha[:10]}` has {len(parents)} parent(s), not a batch's merge commit")
    base, head = parents
    try:
        git("merge-base", "--is-ancestor", base, head)
    except subprocess.CalledProcessError:
        raise RunTests(f"the merged head `{head[:10]}` does not contain `main`'s previous tip `{base[:10]}`")
    if git("rev-parse", f"{sha}^{{tree}}") != git("rev-parse", f"{head}^{{tree}}"):
        raise RunTests(f"`{sha[:10]}`'s tree is not the merged head `{head[:10]}`'s")
    changed = git("diff", "--name-only", base, sha, "--", *CACHE_KEY_PATHS)
    if changed:
        raise RunTests("the merge changes the cargo cache key's inputs: " + ", ".join(changed.split()))

    prs = [
        pr
        for pr in gh_json(f"repos/{repo}/commits/{sha}/pulls")
        if pr.get("merged_at")
        and pr.get("merge_commit_sha") == sha
        and pr["base"]["ref"] == "main"
        and pr["head"]["sha"] == head
    ]
    if len(prs) != 1:
        raise RunTests(f"no merged pull request has `{sha[:10]}` as its merge commit and `{head[:10]}` as its head")
    pr = prs[0]

    runs = gh_json(
        f"repos/{repo}/actions/workflows/{WORKFLOW_FILE}/runs"
        f"?head_sha={head}&event=pull_request&status=success&per_page=100"
    )["workflow_runs"]
    runs = [
        r
        for r in runs
        if r["head_sha"] == head
        and r["head_branch"] == pr["head"]["ref"]
        and r["event"] == "pull_request"
        and r["conclusion"] == "success"
    ]
    if not runs:
        raise RunTests(f"PR #{pr['number']} has no successful `pull_request` CI run on `{head[:10]}`")
    def is_ancestor(a, b):
        try:
            git("merge-base", "--is-ancestor", a, b)
            return True
        except subprocess.CalledProcessError:
            # Not an ancestor, or a commit this checkout lacks.
            return False

    reasons = []
    for run in sorted(runs, key=lambda r: r["id"], reverse=True):
        try:
            # Listed only while the PR is open; empty once it is merged.
            for listed in run.get("pull_requests") or []:
                if listed["base"]["ref"] != "main":
                    raise RunTests(f"it tested PR #{listed['number']} into `{listed['base']['ref']}`")
            jobs = gh_json(f"repos/{repo}/actions/runs/{run['id']}/jobs?filter=latest&per_page=100")["jobs"]
            gated = jobs_all_ran(jobs)
            for name, job_id in gated.items():
                log = gh_job_log(repo, job_id)
                cache_restores_found(name, log)
                for tested_head, tested_base in tested_merges(name, log):
                    if tested_head != head:
                        raise RunTests(f"`{name}` tested `{tested_head[:10]}`, not the merged head `{head[:10]}`")
                    # The test merge of the head into an ancestor of the head
                    # is the head's own tree, the tree that landed. An
                    # ancestor of `M^1` is a `main` the batch was tested on,
                    # not another branch's tip (a stacked batch's base).
                    if not (is_ancestor(tested_base, base) and is_ancestor(tested_base, head)):
                        raise RunTests(
                            f"`{name}` tested `{head[:10]}` merged into `{tested_base[:10]}`, "
                            f"which is not `main`'s previous tip `{base[:10]}` or its ancestor"
                        )
        except RunTests as e:
            reasons.append(f"run {run['id']}: {e}")
            continue
        return (
            f"`{sha[:10]}` has the tree of `{head[:10]}`, PR #{pr['number']}'s head, "
            f"whose CI run {run['id']} ran and passed every test job"
        )
    raise RunTests("; ".join(reasons))


def main():
    repo = os.environ["GITHUB_REPOSITORY"]
    sha = os.environ["GITHUB_SHA"]
    try:
        reason = decide(repo, sha)
        skip = "true"
        verdict = f"Skipping the test jobs: {reason}."
    except RunTests as e:
        skip = "false"
        verdict = f"Running the test jobs: {e}."
    except Exception as e:  # noqa: BLE001 -- any doubt runs the tests
        skip = "false"
        verdict = f"Running the test jobs: the check failed ({type(e).__name__}: {e})."
    print(verdict)
    with open(os.environ["GITHUB_OUTPUT"], "a", encoding="utf-8") as f:
        f.write(f"skip={skip}\n")
    summary = os.environ.get("GITHUB_STEP_SUMMARY")
    if summary:
        with open(summary, "a", encoding="utf-8") as f:
            f.write(f"{verdict}\n")


if __name__ == "__main__":
    sys.exit(main())
