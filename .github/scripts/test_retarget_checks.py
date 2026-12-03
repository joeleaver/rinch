#!/usr/bin/env python3
"""Self-test of `retarget_checks.py` (seconds; `ci.yml`'s `fmt` job runs it).

Holds its lists of required checks to docs/internals/ci.md and to the job
names in the workflows, so a renamed job or a changed list cannot leave a
retarget holding a check no workflow reports.
"""

import os
import re
import sys
import unittest

HERE = os.path.dirname(os.path.abspath(__file__))
sys.path.insert(0, HERE)
import retarget_checks as rc  # noqa: E402

GITHUB = os.path.dirname(HERE)
REPO = os.path.dirname(GITHUB)


def read(*parts):
    with open(os.path.join(*parts), encoding="utf-8") as f:
        return f.read()


class FakeApi:
    def __init__(self, runs=()):
        self.calls = []
        self.runs = list(runs)

    def __call__(self, method, path, fields=None):
        self.calls.append((method, path, fields))
        if method == "GET":
            return {"workflow_runs": self.runs}
        return {"id": len(self.calls)}


class HoldAndReport(unittest.TestCase):
    def setUp(self):
        os.environ["GITHUB_REPOSITORY"] = "o/r"

    def test_hold_posts_every_required_check_in_progress_on_the_head(self):
        for base, names in rc.REQUIRED.items():
            api = FakeApi()
            runs = rc.hold(base, "abc123", "https://x/run", api=api)
            self.assertEqual(set(runs), set(names))
            for method, path, fields in api.calls:
                self.assertEqual((method, path), ("POST", "repos/o/r/check-runs"))
                self.assertEqual(fields["head_sha"], "abc123")
                self.assertEqual(fields["status"], "in_progress")
                self.assertNotIn("conclusion", fields)

    def test_report_completes_each_check_with_its_workflows_result(self):
        runs = {name: i for i, name in enumerate(rc.REQUIRED["develop"])}
        api = FakeApi()
        rc.report("develop", runs, {"ci": "failure", "docs": "success"}, api=api)
        got = {path: fields["conclusion"] for _, path, fields in api.calls}
        for name, workflow in rc.REQUIRED["develop"].items():
            want = "failure" if workflow == "ci" else "success"
            self.assertEqual(got[f"repos/o/r/check-runs/{runs[name]}"], want, name)
        self.assertTrue(all(m == "PATCH" and f["status"] == "completed"
                            for m, _, f in api.calls))

    def test_unfinished_runs_on_the_head_but_this_one_are_cancelled(self):
        api = FakeApi(runs=[{"id": 1, "status": "in_progress"}, {"id": 2, "status": "queued"},
                            {"id": 3, "status": "completed"}, {"id": 9, "status": "in_progress"}])
        self.assertEqual(rc.cancel_stale("abc", own_run=9, api=api), [1, 2])
        self.assertIn("head_sha=abc&event=pull_request", api.calls[0][1])
        self.assertEqual([c[1] for c in api.calls[1:]],
                         ["repos/o/r/actions/runs/1/cancel", "repos/o/r/actions/runs/2/cancel"])

    def test_only_success_passes(self):
        self.assertEqual(rc.conclusion("success"), "success")
        self.assertEqual(rc.conclusion("cancelled"), "cancelled")
        for result in ("failure", "skipped", "", "anything"):
            self.assertEqual(rc.conclusion(result), "failure", result)

    def test_a_workflow_with_no_result_fails_its_checks(self):
        runs = {name: 1 for name in rc.REQUIRED["main"]}
        api = FakeApi()
        rc.report("main", runs, {"ci": "success", "docs": "success"}, api=api)
        self.assertIn("failure", {f["conclusion"] for _, _, f in api.calls})


def doc_list(doc, branch):
    """The backticked names after "**`<branch>`** requires" in ci.md."""
    m = re.search(r"- \*\*`%s`\*\* requires(.*?)(?=\n- \*\*|\n\n)" % branch, doc, re.S)
    assert m, branch
    text = m.group(1).split(". All of them")[0]
    return re.findall(r"`([^`]+)`", text)


class TheRealFiles(unittest.TestCase):
    def test_the_lists_are_the_docs(self):
        doc = read(REPO, "docs", "internals", "ci.md")
        for branch, names in rc.REQUIRED.items():
            self.assertEqual(sorted(doc_list(doc, branch)), sorted(names), branch)

    def test_every_check_is_a_job_of_its_workflow(self):
        for names in rc.REQUIRED.values():
            for name, workflow in names.items():
                wf = read(GITHUB, "workflows", f"{workflow}.yml")
                m = re.fullmatch(r"(.+) \((.+)\)", name)
                plain = re.search(rf"^  {re.escape(name)}:$", wf, re.M) or \
                    re.search(rf"^    name: {re.escape(name)}$", wf, re.M)
                matrix = m and re.search(
                    rf"^    name: {re.escape(m.group(1))} \(\$\{{\{{ matrix\.\w+ \}}\}}\)$",
                    wf, re.M) and re.search(rf"^\s+- (?:\w+: )?{re.escape(m.group(2))}$", wf, re.M)
                self.assertTrue(plain or matrix, f"{name} in {workflow}.yml")

    def test_base_changed_calls_each_workflow_and_reports_its_result(self):
        wf = read(GITHUB, "workflows", "base-changed.yml")
        for workflow in {w for names in rc.REQUIRED.values() for w in names.values()}:
            self.assertRegex(wf, rf"(?m)^  {workflow}:\n(?:    .*\n)*?    uses: \./\.github/"
                                 rf"workflows/{workflow}\.yml$")
            self.assertIn(f'"{workflow}": "${{{{ needs.{workflow}.result }}}}"', wf)


if __name__ == "__main__":
    unittest.main()
