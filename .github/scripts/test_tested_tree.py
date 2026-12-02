#!/usr/bin/env python3
"""Self-tests for `tested_tree.py`, the gate that lets a push to `main` skip
CI's test jobs when the batch PR's own run already tested the same tree.

Run: `python3 .github/scripts/test_tested_tree.py` (ci.yml's `tested-tree` job
runs it on every event, before it decides anything). Git and the GitHub API
are replaced by fakes; the log fixtures are lines of real job logs.
"""

import os
import re
import subprocess
import sys
import unittest

HERE = os.path.dirname(os.path.abspath(__file__))
sys.path.insert(0, HERE)
import tested_tree as tt  # noqa: E402

WORKFLOW = os.path.join(HERE, "..", "workflows", "ci.yml")

SHA, BASE, HEAD = "m" * 40, "b" * 40, "h" * 40
REPO = "owner/repo"

RUST_FOUND = """\
2026-12-01T23:58:00.1Z ##[group]Run Swatinem/rust-cache@d1527c8f67ef9af357290475d4af4b0fab8f12e0
2026-12-01T23:58:01.1Z Restored from cache key "v0-rust-test-Linux-x64-c809c187-f6ca8015" full match: false.
"""
APT_FOUND = """\
2026-12-01T23:57:00.1Z ##[group]Run actions/cache/restore@v4
2026-12-01T23:57:00.2Z   key: apt-norec-ubuntu24-059ed35c80995a3d-20261122.23.1
2026-12-01T23:57:01.1Z Cache restored from key: apt-norec-ubuntu24-059ed35c80995a3d-20261122.23.1
"""
RUST_MISSED = """\
2026-12-01T23:58:00.1Z ##[group]Run Swatinem/rust-cache@d1527c8f67ef9af357290475d4af4b0fab8f12e0
2026-12-01T23:58:01.1Z No cache found.
"""
APT_MISSED = """\
2026-12-01T23:57:00.1Z ##[group]Run actions/cache/restore@v4
2026-12-01T23:57:01.1Z Cache not found for input keys: apt-norec-ubuntu24-2c068a60328fd7c5-20261122.23.1, apt-norec-ubuntu24-2c068a60328fd7c5-
"""


def as_gh_run_view(text, job="test (unit)", step="Cache cargo (dependencies)"):
    """The same lines as `gh run view --log` prints them, coloured."""
    return "".join(f"{job}\t{step}\t\x1b[36;1m{l}\x1b[0m\n" for l in text.splitlines())


def job(name, conclusion="success", job_id=None):
    return {"name": name, "status": "completed", "conclusion": conclusion, "id": job_id or hash(name)}


def all_jobs():
    return [job(n) for n in tt.GATED_JOBS] + [job("clippy"), job(tt.GATE_JOB, "skipped")]


class Fakes:
    """git and the GitHub API of one push to `main`, healthy by default."""

    def __init__(self):
        self.parents = [BASE, HEAD]
        self.ancestor = True
        self.trees = {SHA: "t1", HEAD: "t1"}
        self.cache_inputs_changed = ""
        self.prs = [{
            "number": 7,
            "merged_at": "2026-12-01T00:00:00Z",
            "merge_commit_sha": SHA,
            "base": {"ref": "main"},
            "head": {"sha": HEAD, "ref": "batch/2026-12-01-1"},
        }]
        self.runs = [{"id": 11, "head_sha": HEAD, "head_branch": "batch/2026-12-01-1",
                      "event": "pull_request", "conclusion": "success"}]
        self.jobs = {11: all_jobs()}
        self.logs = {}

    def git(self, *args):
        if args[0] == "rev-list":
            return " ".join([SHA, *self.parents])
        if args[0] == "merge-base":
            if not self.ancestor:
                raise subprocess.CalledProcessError(1, "git")
            return ""
        if args[0] == "rev-parse":
            return self.trees[args[1][: -len("^{tree}")]]
        if args[0] == "diff":
            assert args[-len(tt.CACHE_KEY_PATHS):] == tt.CACHE_KEY_PATHS
            return self.cache_inputs_changed
        raise AssertionError(args)

    def gh_json(self, path):
        if path == f"repos/{REPO}/commits/{SHA}/pulls":
            return self.prs
        if path.startswith(f"repos/{REPO}/actions/workflows/ci.yml/runs?head_sha={HEAD}&"):
            return {"workflow_runs": self.runs}
        m = re.fullmatch(rf"repos/{REPO}/actions/runs/(\d+)/jobs\?filter=latest&per_page=100", path)
        if m:
            return {"jobs": self.jobs[int(m.group(1))]}
        raise AssertionError(path)

    def gh_job_log(self, repo, job_id):
        return self.logs.get(job_id, RUST_FOUND + APT_FOUND)

    def decide(self):
        return tt.decide(REPO, SHA, git=self.git, gh_json=self.gh_json, gh_job_log=self.gh_job_log)


class Decide(unittest.TestCase):
    def assertRunsTests(self, fakes, words):
        with self.assertRaises(tt.RunTests) as cm:
            fakes.decide()
        self.assertIn(words, str(cm.exception))

    def test_a_tested_tree_skips(self):
        self.assertIn("run 11 ran and passed every test job", Fakes().decide())

    def test_a_commit_that_is_not_a_merge_runs(self):
        f = Fakes()
        f.parents = [BASE]
        self.assertRunsTests(f, "1 parent(s)")

    def test_a_head_without_mains_previous_tip_runs(self):
        f = Fakes()
        f.ancestor = False
        self.assertRunsTests(f, "does not contain")

    def test_a_different_tree_runs(self):
        f = Fakes()
        f.trees[SHA] = "t2"
        self.assertRunsTests(f, "tree is not")

    def test_a_change_to_the_cache_keys_inputs_runs(self):
        f = Fakes()
        f.cache_inputs_changed = "Cargo.lock\ncrates/rinch/Cargo.toml"
        self.assertRunsTests(f, "Cargo.lock, crates/rinch/Cargo.toml")

    def test_no_merged_pull_request_runs(self):
        f = Fakes()
        f.prs[0]["head"]["sha"] = "x" * 40
        self.assertRunsTests(f, "no merged pull request")

    def test_a_pull_request_into_another_branch_runs(self):
        f = Fakes()
        f.prs[0]["base"]["ref"] = "dev"
        self.assertRunsTests(f, "no merged pull request")

    def test_no_successful_run_runs(self):
        f = Fakes()
        f.runs = []
        self.assertRunsTests(f, "no successful `pull_request` CI run")

    def test_a_run_from_another_branch_does_not_count(self):
        f = Fakes()
        f.runs[0]["head_branch"] = "other"
        self.assertRunsTests(f, "no successful `pull_request` CI run")

    def test_a_skipped_test_job_runs(self):
        # A component PR merged straight into main: its run skipped the tests.
        f = Fakes()
        f.jobs[11][0]["conclusion"] = "skipped"
        self.assertRunsTests(f, "`test (unit)` concluded `skipped`")

    def test_a_missing_test_job_runs(self):
        f = Fakes()
        f.jobs[11] = [j for j in f.jobs[11] if j["name"] != "test-wasm"]
        self.assertRunsTests(f, "has no `test-wasm`")

    def test_a_failed_other_job_runs(self):
        f = Fakes()
        f.jobs[11][-2]["conclusion"] = "failure"
        self.assertRunsTests(f, "`clippy` concluded `failure`")

    def test_a_cache_miss_in_the_batch_runs(self):
        f = Fakes()
        f.logs[hash("test-gpu (lavapipe)")] = RUST_FOUND + APT_MISSED
        self.assertRunsTests(f, "`test-gpu (lavapipe)` found no apt cache entry")

    def test_a_later_good_run_counts_when_an_earlier_one_does_not(self):
        f = Fakes()
        f.runs.append(dict(f.runs[0], id=12))
        f.jobs[12] = all_jobs()
        f.jobs[11][0]["conclusion"] = "skipped"
        self.assertIn("run 12 ran", f.decide())


class CacheRestores(unittest.TestCase):
    def test_found_entries_pass(self):
        tt.cache_restores_found("j", RUST_FOUND + APT_FOUND + APT_FOUND)

    def test_the_gh_run_view_form_parses(self):
        tt.cache_restores_found("j", as_gh_run_view(RUST_FOUND + APT_FOUND))

    def test_no_cargo_entry_fails(self):
        with self.assertRaisesRegex(tt.RunTests, "no cargo cache entry"):
            tt.cache_restores_found("j", as_gh_run_view(RUST_MISSED + APT_FOUND))

    def test_no_apt_entry_fails(self):
        with self.assertRaisesRegex(tt.RunTests, "no apt cache entry"):
            tt.cache_restores_found("j", RUST_FOUND + APT_FOUND + APT_MISSED)

    def test_a_restore_with_no_outcome_line_fails(self):
        # A changed wording must read as a miss, not as a hit.
        with self.assertRaisesRegex(tt.RunTests, "0 of 1 restored"):
            tt.cache_restores_found("j", RUST_FOUND.splitlines()[0] + "\n")

    def test_a_log_without_rust_cache_fails(self):
        with self.assertRaisesRegex(tt.RunTests, "no rust-cache restore"):
            tt.cache_restores_found("j", APT_FOUND)


class TheWorkflow(unittest.TestCase):
    """GATED_JOBS is exactly the jobs of ci.yml that wait for the gate."""

    def jobs(self):
        with open(WORKFLOW, encoding="utf-8") as f:
            text = f.read()
        body = text[text.index("\njobs:\n"):]
        blocks = re.split(r"\n  (?=[a-z][\w-]*:\n)", body)[1:]
        return {b.split(":", 1)[0]: b for b in blocks}

    def test_the_gated_jobs_are_the_list(self):
        names = set()
        for job_id, block in self.jobs().items():
            if not re.search(r"^    needs: tested-tree$", block, re.M):
                continue
            m = re.search(r"^    name: (.+)$", block, re.M)
            name = m.group(1) if m else job_id
            if "${{ matrix.shard }}" in name:
                for shard in re.findall(r"^          - shard: (\S+)$", block, re.M):
                    names.add(name.replace("${{ matrix.shard }}", shard))
            else:
                names.add(name)
        self.assertEqual(names, set(tt.GATED_JOBS))

    def test_each_gated_job_runs_unless_told_to_skip(self):
        for job_id, block in self.jobs().items():
            if re.search(r"^    needs: tested-tree$", block, re.M):
                cond = block[block.index("    if: "):block.index("    runs-on:")]
                self.assertIn("!cancelled()", cond, job_id)
                self.assertIn("needs.tested-tree.outputs.skip != 'true'", cond, job_id)


if __name__ == "__main__":
    unittest.main()
