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

SHA, BASE, HEAD = "c" * 40, "b" * 40, "e" * 40
# A commit on `main` before `BASE`, and the tip of another branch (a stacked
# batch's base) that neither `main` nor the head contains.
OLD_BASE, OTHER = "a" * 40, "f" * 40
REPO = "owner/repo"

RUST_FOUND = """\
2026-12-01T23:58:00.1Z ##[group]Run Swatinem/rust-cache@d1527c8f67ef9af357290475d4af4b0fab8f12e0
2026-12-01T23:58:01.1Z Restored from cache key "v0-rust-test-Linux-x64-c809c187-f6ca8015" full match: true.
"""
# An entry found by rust-cache's restore key (the key's prefix): an older
# cache, whose exact key `main` has still to save.
RUST_PREFIX = """\
2026-12-01T23:58:00.1Z ##[group]Run Swatinem/rust-cache@d1527c8f67ef9af357290475d4af4b0fab8f12e0
2026-12-01T23:58:01.0Z Cache hit for restore-key: v0-rust-test-Linux-x64-c809c187-f6ca8015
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



def checkout(head=HEAD, base=BASE):
    """actions/checkout's lines in a `pull_request` run: GitHub's test merge
    of `head` into `base`, worded as a real batch run prints it."""
    return f"""\
2026-12-01T23:56:00.1Z ##[group]Run actions/checkout@v4
2026-12-01T23:56:39.5Z [command]/usr/bin/git checkout --progress --force refs/remotes/pull/7/merge
2026-12-01T23:56:39.7Z HEAD is now at 91d78a8 Merge {head} into {base}
"""


CHECKOUT = checkout()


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
        # (ancestor, descendant) pairs `git merge-base --is-ancestor` accepts.
        self.ancestry = {(BASE, HEAD), (OLD_BASE, BASE), (OLD_BASE, HEAD)}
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
                      "event": "pull_request", "conclusion": "success", "pull_requests": []}]
        self.jobs = {11: all_jobs()}
        self.logs = {}

    def git(self, *args):
        if args[0] == "rev-list":
            return " ".join([SHA, *self.parents])
        if args[0] == "merge-base":
            assert args[1] == "--is-ancestor", args
            if args[2] != args[3] and (args[2], args[3]) not in self.ancestry:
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
        return self.logs.get(job_id, CHECKOUT + RUST_FOUND + APT_FOUND)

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
        f.ancestry.discard((BASE, HEAD))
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
        f.logs[hash("test-gpu (lavapipe)")] = CHECKOUT + RUST_FOUND + APT_MISSED
        self.assertRunsTests(f, "`test-gpu (lavapipe)` found no apt cache entry")

    def test_a_prefix_restore_in_the_batch_runs(self):
        # The cargo cache came from an older key (say a lockfile change whose
        # entry was never saved). Skipping `main`'s tests would skip the save
        # of the exact key, and every later batch would restore by prefix.
        f = Fakes()
        f.logs[hash("test (unit)")] = CHECKOUT + RUST_PREFIX + APT_FOUND
        self.assertRunsTests(f, "`test (unit)` restored the cargo cache by prefix")

    def test_a_run_against_an_older_main_skips(self):
        # The batch run tested the head merged into an earlier `main`: `main`
        # contains that base and so does the head, so the test merge is the
        # head's own tree.
        f = Fakes()
        f.logs = {hash(n): checkout(base=OLD_BASE) + RUST_FOUND + APT_FOUND for n in tt.GATED_JOBS}
        self.assertIn("run 11 ran", f.decide())

    def test_a_run_against_another_branch_runs(self):
        # A stacked batch: its run tested the head merged into branch X; it was
        # then retargeted to `main` (that run is base-changed.yml's, never
        # read) and merged. The tree that landed is the head's, untested.
        f = Fakes()
        f.logs[hash("test-wasm")] = checkout(base=OTHER) + RUST_FOUND + APT_FOUND
        self.assertRunsTests(f, f"`test-wasm` tested `{HEAD[:10]}` merged into `{OTHER[:10]}`")

    def test_a_run_whose_base_is_not_in_the_head_runs(self):
        # A base on `main` that the head lacks: the test merge is not the head.
        f = Fakes()
        f.ancestry.discard((OLD_BASE, HEAD))
        f.logs[hash("test (unit)")] = checkout(base=OLD_BASE) + RUST_FOUND + APT_FOUND
        self.assertRunsTests(f, f"merged into `{OLD_BASE[:10]}`")

    def test_a_run_of_another_head_runs(self):
        f = Fakes()
        f.logs[hash("test (unit)")] = checkout(head=OTHER) + RUST_FOUND + APT_FOUND
        self.assertRunsTests(f, f"`test (unit)` tested `{OTHER[:10]}`")

    def test_a_job_log_without_the_test_merge_runs(self):
        # A checkout that printed no test merge (a changed wording, or a job
        # that checked out something else) reads as untested.
        f = Fakes()
        f.logs[hash("test (unit)")] = RUST_FOUND + APT_FOUND
        self.assertRunsTests(f, "`test (unit)`'s log shows no checkout")
        f.logs[hash("test (unit)")] = CHECKOUT.splitlines()[0] + "\n" + RUST_FOUND + APT_FOUND
        self.assertRunsTests(f, "`test (unit)`'s checkout shows no test merge")

    def test_a_run_whose_pull_request_targets_another_branch_runs(self):
        # While the PR is open, the run lists it with its base; after the
        # merge the list is empty and the test merge alone decides.
        f = Fakes()
        f.runs[0]["pull_requests"] = [{"number": 7, "base": {"ref": "dev", "sha": BASE}}]
        self.assertRunsTests(f, "into `dev`")

    def test_a_later_good_run_counts_when_an_earlier_one_does_not(self):
        f = Fakes()
        f.runs.append(dict(f.runs[0], id=12))
        f.jobs[12] = all_jobs()
        f.jobs[11][0]["conclusion"] = "skipped"
        self.assertIn("run 12 ran", f.decide())


class CacheRestores(unittest.TestCase):
    def test_found_entries_pass(self):
        tt.cache_restores_found("j", RUST_FOUND + APT_FOUND + APT_FOUND)

    def test_a_prefix_restore_fails(self):
        with self.assertRaisesRegex(tt.RunTests, "restored the cargo cache by prefix"):
            tt.cache_restores_found("j", as_gh_run_view(RUST_PREFIX + APT_FOUND))

    def test_an_apt_prefix_restore_fails(self):
        # A new runner image version: the packages of the previous one.
        prefix = APT_FOUND.replace("Cache restored from key: apt-norec-ubuntu24-059ed35c80995a3d-20261122.23.1",
                                   "Cache restored from key: apt-norec-ubuntu24-059ed35c80995a3d-20261115.1.1")
        self.assertNotEqual(prefix, APT_FOUND)
        with self.assertRaisesRegex(tt.RunTests, "restored the apt cache by prefix"):
            tt.cache_restores_found("j", as_gh_run_view(RUST_FOUND + APT_FOUND + prefix))

    def test_an_apt_restore_without_its_key_line_fails(self):
        no_key = "".join(l + "\n" for l in APT_FOUND.splitlines() if "  key: " not in l)
        with self.assertRaisesRegex(tt.RunTests, "restored the apt cache by prefix"):
            tt.cache_restores_found("j", RUST_FOUND + no_key)

    def test_one_prefix_restore_among_exact_ones_fails(self):
        with self.assertRaisesRegex(tt.RunTests, "by prefix"):
            tt.cache_restores_found("j", RUST_FOUND + RUST_PREFIX + APT_FOUND)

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
