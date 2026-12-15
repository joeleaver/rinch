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

# Every repository path this self-test reads, as directories. base-changed.yml's
# `hold` job runs it in a sparse (cone-mode) checkout, which must list each of
# them (#3279): `read` refuses a path outside them, the script stops at once
# naming any that is absent, and `test_base_changed_checks_out_every_input`
# holds the workflow's sparse-checkout lists to this tuple.
INPUTS = (".github/scripts", ".github/workflows", "docs/internals")


def missing_inputs(root=REPO):
    return [d for d in INPUTS if not os.path.isdir(os.path.join(root, d))]


def read(rel):
    """The text of the repository file `rel`, which must lie under INPUTS."""
    if not any(rel.startswith(d + "/") for d in INPUTS):
        raise AssertionError(f"{rel} is not under INPUTS; add its directory to INPUTS "
                             "and to base-changed.yml's sparse-checkout")
    path = os.path.join(REPO, rel)
    if not os.path.isfile(path):
        raise AssertionError(f"input {rel} is missing from this checkout")
    with open(path, encoding="utf-8") as f:
        return f.read()


def jobs(wf):
    """{job id: its text} for the jobs of a workflow file."""
    body = wf.split("\njobs:\n", 1)[1]
    return dict(re.findall(r"(?ms)^  ([\w-]+):\n(.*?)(?=^  [\w-]+:\n|\Z)", body))


def unchecked_out_inputs(job):
    """The INPUTS a job's checkout leaves out: none for a full checkout."""
    m = re.search(r"(?m)^( +)sparse-checkout: *(\|)?(.*)$", job)
    if not m:
        return []
    if re.search(r"(?m)^ +sparse-checkout-cone-mode: *false", job):
        # Patterns, not directories: this check cannot read them, so it fails.
        return list(INPUTS)
    if m.group(2):
        rest = job[m.end() + 1:]
        block = re.match(r"(?:%s  .*(?:\n|$))*" % m.group(1), rest).group(0)
        listed = block.split()
    else:
        listed = m.group(3).split()
    return [d for d in INPUTS if not any(d == p or d.startswith(p + "/") for p in listed)]


def job_body(job):
    """A job's text without its comments, blank lines and job-level `if:`."""
    return "\n".join(line for line in job.split("\n")
                     if line.strip() and not line.lstrip().startswith("#")
                     and not line.startswith("    if:"))


# The jobs landing.yml runs on a push to `develop` so that one run produces
# every check `main` requires (#3446), each with its per-PR twin: (landing.yml
# job id, workflow, that workflow's job id). Their bodies must be identical (a
# checkout and the shared composite action), apart from the twin's `if:`.
TWINS = tuple((name, "ci", name) for name in rc.LINTS) + (("docs", "docs", "build"),)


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
        doc = read("docs/internals/ci.md")
        for branch, names in rc.REQUIRED.items():
            self.assertEqual(sorted(doc_list(doc, branch)), sorted(names), branch)

    def test_every_check_is_a_job_of_its_workflow(self):
        for names in rc.REQUIRED.values():
            for name, workflow in names.items():
                wf = read(f".github/workflows/{workflow}.yml")
                m = re.fullmatch(r"(.+) \((.+)\)", name)
                plain = re.search(rf"^  {re.escape(name)}:$", wf, re.M) or \
                    re.search(rf"^    name: {re.escape(name)}$", wf, re.M)
                matrix = m and re.search(
                    rf"^    name: {re.escape(m.group(1))} \(\$\{{\{{ matrix\.\w+ \}}\}}\)$",
                    wf, re.M) and re.search(rf"^\s+- (?:\w+: )?{re.escape(m.group(2))}$", wf, re.M)
                self.assertTrue(plain or matrix, f"{name} in {workflow}.yml")

    def test_base_changed_calls_each_workflow_and_reports_its_result(self):
        wf = read(".github/workflows/base-changed.yml")
        for workflow in {w for names in rc.REQUIRED.values() for w in names.values()}:
            self.assertRegex(wf, rf"(?m)^  {workflow}:\n(?:    .*\n)*?    uses: \./\.github/"
                                 rf"workflows/{workflow}\.yml$")
            self.assertIn(f'"{workflow}": "${{{{ needs.{workflow}.result }}}}"', wf)

    def test_landing_runs_the_same_jobs_as_their_per_pr_twins(self):
        landing = jobs(read(".github/workflows/landing.yml"))
        for job, workflow, twin in TWINS:
            other = jobs(read(f".github/workflows/{workflow}.yml"))
            self.assertIn("uses: ./.github/actions/", landing[job], job)
            self.assertEqual(job_body(landing[job]), job_body(other[twin]),
                             f"landing.yml's `{job}` and {workflow}.yml's `{twin}`")

    def test_the_twins_share_their_cargo_caches(self):
        # rust-cache keys on every CARGO* variable: a twin with other values
        # would read a cache entry that nothing writes.
        def cargo_env(wf):
            env = re.search(r"(?ms)^env:\n(.*?)^\S", wf)
            self.assertTrue(env, "no workflow-level env")
            return sorted(re.findall(r"(?m)^  (CARGO\w*: .*)$", env.group(1)))
        landing = cargo_env(read(".github/workflows/landing.yml"))
        self.assertTrue(landing)
        for workflow in {w for _, w, _ in TWINS}:
            self.assertEqual(cargo_env(read(f".github/workflows/{workflow}.yml")), landing,
                             workflow)

    def test_base_changed_checks_out_every_input(self):
        wf = read(".github/workflows/base-changed.yml")
        running = {name: job for name, job in jobs(wf).items()
                   if "test_retarget_checks.py" in job}
        self.assertIn("hold", running)
        for name, job in running.items():
            self.assertEqual(unchecked_out_inputs(job), [], name)


class TheInputGuard(unittest.TestCase):
    """The guards above fail when an input is left out, not only pass when none is."""

    def test_a_sparse_checkout_missing_an_input_is_caught(self):
        job = ("    steps:\n      - uses: actions/checkout@v4\n        with:\n"
               "          sparse-checkout: .github/scripts\n      - run: x\n")
        self.assertEqual(unchecked_out_inputs(job), [".github/workflows", "docs/internals"])
        job = ("        with:\n          sparse-checkout: |\n            .github\n"
               "            docs/internals\n\n      - run: x\n")
        self.assertEqual(unchecked_out_inputs(job), [])
        job = ("        with:\n          sparse-checkout: |\n            .github/scripts\n"
               "      - run: docs/internals .github/workflows\n")
        self.assertEqual(unchecked_out_inputs(job), [".github/workflows", "docs/internals"])
        self.assertEqual(unchecked_out_inputs("      - uses: actions/checkout@v4\n"), [])
        job = ("        with:\n          sparse-checkout: .github docs/internals\n"
               "          sparse-checkout-cone-mode: false\n")
        self.assertEqual(unchecked_out_inputs(job), list(INPUTS))

    def test_twins_that_differ_are_caught(self):
        a = ("    runs-on: ubuntu-24.04\n    steps:\n      - uses: actions/checkout@v4\n"
             "      - uses: ./.github/actions/lint/fmt\n")
        self.assertEqual(job_body("  # x\n" + a + "\n"), job_body("    if: y\n" + a))
        self.assertNotEqual(job_body(a), job_body(a.replace("lint/fmt", "lint/clippy")))
        self.assertNotEqual(job_body(a), job_body(a + "      - run: extra\n"))

    def test_a_read_outside_the_inputs_or_of_a_missing_file_fails(self):
        with self.assertRaisesRegex(AssertionError, "not under INPUTS"):
            read("Cargo.toml")
        with self.assertRaisesRegex(AssertionError, "missing from this checkout"):
            read("docs/internals/no-such-page.md")

    def test_missing_inputs_names_each_absent_directory(self):
        self.assertEqual(missing_inputs(os.path.join(REPO, "no-such-dir")), list(INPUTS))
        self.assertEqual(missing_inputs(), [])


if __name__ == "__main__":
    gone = missing_inputs()
    if gone:
        sys.exit(f"test_retarget_checks.py: missing input {', '.join(gone)}. Every path in "
                 "INPUTS must be checked out, and a sparse checkout (base-changed.yml's "
                 "hold job) must list each one (#3279).")
    unittest.main()
