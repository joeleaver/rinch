#!/usr/bin/env python3
"""Checks of how the workflows use the repository's 10 GB Actions cache (#3607).

Seconds; the `fmt` job runs it. Every rule here is one that, broken, lets the
cache outgrow its budget, and GitHub then evicts the entries read least often
(`test-gpu (lavapipe)`'s first), so those jobs build from cold without any
check going red. docs/internals/ci.md "The cargo caches" explains each.
"""

import glob
import os
import re
import unittest

import workflow_runs

GITHUB = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
REPO = os.path.dirname(GITHUB)
PRUNE = "./.github/actions/cargo-cache-prune"


def read(rel):
    with open(os.path.join(REPO, rel), encoding="utf-8") as f:
        return f.read()


def jobs(wf):
    """{job id: its text} for the jobs of a workflow file."""
    body = wf.split("\njobs:\n", 1)[1]
    return dict(re.findall(r"(?ms)^  ([\w-]+):\n(.*?)(?=^  [\w-]+:\n|\Z)", body))


def steps(text):
    """The steps of a job or composite action, each as a dict of the keys this
    test reads (`name`, `id`, `uses`, `if`, `shared-key`, `save-if`,
    `packages`)."""
    m = re.search(r"(?m)^( +)steps:\n", text)
    if not m:
        return []
    indent = m.group(1) + "  "
    chunks = re.split(r"(?m)^%s- " % indent, text[m.end():])[1:]
    out = []
    for chunk in chunks:
        # A step ends at the first line indented less than its own keys.
        lines = []
        for ln in chunk.split("\n"):
            if lines and ln.strip() and len(ln) - len(ln.lstrip()) < len(indent) + 2:
                break
            if not ln.lstrip().startswith("#"):
                lines.append(ln)
        chunk = "\n".join(lines)
        step = {}
        for key in ("name", "id", "uses", "if", "shared-key", "save-if"):
            km = re.search(r"(?m)^(?:\s*)%s: *(.*)$" % re.escape(key), chunk)
            if km:
                step[key] = km.group(1).strip()
        pm = re.search(r"(?m)^( *)packages: *(>-)?(.*)$", chunk)
        if pm:
            words = pm.group(3).split()
            if pm.group(2):
                rest = chunk[pm.end() + 1:]
                block = re.match(r"(?:%s  .*(?:\n|$))*" % pm.group(1), rest).group(0)
                words = block.split()
            step["packages"] = sorted(set(words))
        out.append(step)
    return out


def composite(uses):
    """The composite action a `uses: ./...` names, or None."""
    m = re.match(r"\./(?:head/)?(\.github/actions/\S+)$", uses or "")
    if not m:
        return None
    path = os.path.join(m.group(1), "action.yml")
    return read(path) if os.path.isfile(os.path.join(REPO, path)) else None


def expanded(job_steps):
    """A job's steps with each local composite action's steps in its place."""
    out = []
    for step in job_steps:
        out.append(step)
        inner = composite(step.get("uses"))
        if inner is not None and step.get("uses") != PRUNE:
            out.extend(expanded(steps(inner)))
    return out


def workflow_jobs():
    for path in sorted(glob.glob(os.path.join(GITHUB, "workflows", "*.yml"))):
        rel = os.path.relpath(path, REPO)
        for job, text in jobs(read(rel)).items():
            yield f"{rel}:{job}", text


def strip_expr(value):
    m = re.fullmatch(r"\$\{\{\s*(.*?)\s*\}\}", value or "")
    return m.group(1) if m else (value or "")


def saving_caches(job_steps):
    """The rust-cache steps of a job (composites expanded) that can save."""
    return [s for s in expanded(job_steps)
            if "Swatinem/rust-cache@" in s.get("uses", "") and strip_expr(s.get("save-if")) != "false"]


def is_prune(step):
    uses = step.get("uses", "")
    return uses == PRUNE or uses.endswith("/.github/actions/cargo-cache-prune")


class CargoCachePrune(unittest.TestCase):
    def test_every_saving_cache_has_its_prune_step_just_before_it(self):
        # The prune's post step deletes the old entries; post steps run in the
        # reverse order of the steps, so it runs after rust-cache's save only
        # if its step comes before rust-cache's (#3610).
        found = 0
        for where, text in workflow_jobs():
            top = steps(text)
            for cache in saving_caches(top):
                found += 1
                # The prune step is in the same step list as the cache: the
                # job's, or the composite action's that holds the cache.
                lists = [top] + [steps(composite(s["uses"])) for s in top
                                 if composite(s.get("uses")) is not None and s.get("uses") != PRUNE]
                home = next(lst for lst in lists if any(s is cache or s == cache for s in lst))
                prunes = [s for s in home if is_prune(s)]
                self.assertEqual(len(prunes), 1, f"{where}: a cache that saves ({cache.get('shared-key')}) "
                                                 "needs one cargo-cache-prune step beside it")
                prune = prunes[0]
                self.assertEqual(prune.get("shared-key"), cache.get("shared-key"), where)
                self.assertEqual(home.index(prune), home.index(cache) - 1,
                                 f"{where}: the prune step must come just before the cache step, "
                                 "so that its post step runs after the save")
                save_if = strip_expr(cache.get("save-if"))
                if save_if == "true":
                    self.assertNotIn("if", prune, f"{where}: the cache always saves; the prune needs no `if`")
                else:
                    self.assertEqual(prune.get("if"), save_if, f"{where}: prune exactly when rust-cache saves")
        self.assertGreaterEqual(found, 10, "the check found fewer saving caches than the workflows have")

    def test_the_prune_deletes_in_a_post_step(self):
        # The order above holds only for an action with a post step (a
        # composite action has none), and the decision itself has its tests.
        action = read(".github/actions/cargo-cache-prune/action.yml")
        self.assertRegex(action, r"(?m)^  using: node\d+$")
        self.assertRegex(action, r"(?m)^  post: post\.js$")
        fmt = read(".github/actions/lint/fmt/action.yml")
        self.assertIn("node --test .github/actions/cargo-cache-prune/prune.test.js", fmt)

    def test_every_pruning_job_may_delete_caches(self):
        for where, text in workflow_jobs():
            if not any(s.get("uses", "").endswith("cargo-cache-prune") for s in expanded(steps(text))):
                continue
            self.assertRegex(text, r"(?m)^    permissions:\n(?:      .*\n)*?      actions: write\n",
                             f"{where}: deleting a cache needs the job's `actions: write`")

    def test_a_caller_grants_what_its_called_workflow_asks(self):
        wf = jobs(read(".github/workflows/base-changed.yml"))
        for job, text in wf.items():
            m = re.search(r"(?m)^    uses: \./\.github/workflows/(\S+)$", text)
            if not m:
                continue
            called = read(f".github/workflows/{m.group(1)}")
            if re.search(r"(?m)^      actions: write$", called):
                self.assertRegex(text, r"(?m)^      actions: write$",
                                 f"base-changed.yml's `{job}` must grant `actions: write` to {m.group(1)}")

    def test_the_test_gpu_entry_is_saved_on_develop_only(self):
        gpu = jobs(read(".github/workflows/release.yml"))["test-gpu"]
        (cache,) = saving_caches(steps(gpu))
        self.assertEqual(strip_expr(cache["save-if"]), "github.ref == 'refs/heads/develop'")


def apt_lists(job_text):
    return [s["packages"] for s in expanded(steps(job_text)) if s.get("uses", "").endswith("actions/apt-install")]


def all_workflows():
    return {os.path.relpath(p, REPO): read(os.path.relpath(p, REPO))
            for p in sorted(glob.glob(os.path.join(GITHUB, "workflows", "*.yml")))}


def unsaved_pull_request_lists(workflows):
    """Each apt list a pull-request job may install that no push or scheduled
    run surely saves where that pull request can read it (its base branch or
    the default branch), as (workflow, job, base, list). A pull request never
    saves a .deb entry (the apt-install action's save step), so such a list is
    fetched from the mirror on every run (#3607, #3609)."""
    saved = {}  # branch ("*": any) -> the lists a run there saves
    wanted = []
    for path, job, text, ctx, sure in workflow_runs.job_runs(workflows, jobs):
        lists = apt_lists(text)
        if ctx["event"] == "pull_request":
            wanted += [(path, job, ctx["base"], lst) for lst in lists]
        elif sure:
            saved.setdefault(ctx["ref"], []).extend(lists)
    out = []
    for path, job, base, lst in wanted:
        readable = {"*", workflow_runs.DEFAULT_BRANCH} | ({base} if base != "*" else set())
        if not any(lst in saved.get(ref, []) for ref in readable):
            out.append((path, job, base, lst))
    return out


class AptCache(unittest.TestCase):
    def test_a_pull_request_never_saves_debs(self):
        action = read(".github/actions/apt-install/action.yml")
        save = next(s for s in steps(action) if s.get("name") == "Save the downloaded packages")
        self.assertIn("github.event_name != 'pull_request'", save["if"])

    def test_each_step_saves_only_its_own_debs(self):
        # Both directories a job's apt-install steps share start empty: the
        # one the cache is restored into (before the restore) and apt's own
        # (before the restored .debs are copied into it).
        action = read(".github/actions/apt-install/action.yml")
        names = [s.get("name") for s in steps(action)]
        restore = names.index("Restore the downloaded packages")
        before = action.split("    - name: Restore the downloaded packages", 1)[0]
        self.assertGreater(restore, 0)
        self.assertRegex(before, r'(?m)^\s*echo "dir=\$HOME/\.apt-archives"')
        self.assertRegex(before, r'(?m)^\s*rm -rf "\$HOME/\.apt-archives"$',
                         "the restore's directory must be emptied before the restore")
        clean = action.find("sudo apt-get clean")
        copy_in = action.find('sudo cp "$DIR"/*.deb /var/cache/apt/archives/')
        self.assertTrue(0 <= clean < copy_in, "apt-get clean must run before the restored .debs go in")

    def test_pull_request_jobs_read_lists_a_push_saves(self):
        self.assertEqual(unsaved_pull_request_lists(all_workflows()), [],
                         "a pull request installs an apt list that no push to its base or to the "
                         "default branch installs, so no entry for it is ever saved")

    def test_the_pull_request_jobs_are_found(self):
        # A positive control: the derivation must see the pull-request jobs
        # that install packages, or the check above passes on nothing.
        pr_jobs = {(path, job) for path, job, text, ctx, _ in workflow_runs.job_runs(all_workflows(), jobs)
                   if ctx["event"] == "pull_request" and apt_lists(text)}
        for known in [(".github/workflows/ci.yml", "test-changed"), (".github/workflows/ci.yml", "clippy"),
                      (".github/workflows/perf.yml", "instruction-counts"), (".github/workflows/docs.yml", "rustdoc"),
                      (".github/workflows/release.yml", "test-gpu")]:
            self.assertIn(known, pr_jobs)
        # And jobs that never run on a pull request are not among them.
        self.assertNotIn((".github/workflows/perf.yml", "seed-cache"), pr_jobs)
        self.assertNotIn((".github/workflows/docs.yml", "build"), pr_jobs)

    def test_a_pull_request_only_list_is_caught(self):
        wf = ("on:\n  push:\n    branches: [develop]\n  pull_request:\n    branches: [develop]\n\njobs:\n"
              "  a:\n    if: github.event_name == 'pull_request'\n    steps:\n"
              "      - uses: ./.github/actions/apt-install\n        with:\n          packages: x y\n\n"
              "  b:\n    if: github.event_name != 'pull_request'\n    steps:\n"
              "      - uses: ./.github/actions/apt-install\n        with:\n          packages: x\n")
        self.assertEqual(unsaved_pull_request_lists({".github/workflows/w.yml": wf}),
                         [(".github/workflows/w.yml", "a", "develop", ["x", "y"])])
        # Saved by the push, it passes; saved only by a push to another
        # branch, which the pull request cannot read, it does not.
        self.assertEqual(unsaved_pull_request_lists({".github/workflows/w.yml": wf.replace("packages: x\n", "packages: y x\n")}), [])
        other = wf.replace("packages: x\n", "packages: y x\n").replace("push:\n    branches: [develop]",
                                                                            "push:\n    branches: [feature]")
        self.assertEqual(len(unsaved_pull_request_lists({".github/workflows/w.yml": other})), 1)

    def test_a_saver_that_only_may_run_does_not_count(self):
        wf = ("on:\n  push:\n    branches: [develop]\n  pull_request:\n    branches: [develop]\n\njobs:\n"
              "  a:\n    if: github.event_name == 'pull_request'\n    steps:\n"
              "      - uses: ./.github/actions/apt-install\n        with:\n          packages: x\n\n"
              "  b:\n    if: >-\n      github.event_name == 'push' &&\n      contains(github.event.head_commit.message, 'go')\n"
              "    steps:\n      - uses: ./.github/actions/apt-install\n        with:\n          packages: x\n")
        self.assertEqual(len(unsaved_pull_request_lists({".github/workflows/w.yml": wf})), 1)

    def test_a_called_workflow_runs_in_its_callers_events(self):
        caller = ("on:\n  push:\n    branches: [develop]\n\njobs:\n  call:\n    uses: ./.github/workflows/b.yml\n")
        called = ("on:\n  pull_request:\n    branches: [develop]\n  workflow_call:\n\njobs:\n"
                  "  t:\n    steps:\n      - uses: ./.github/actions/apt-install\n        with:\n          packages: z\n")
        runs = [(p, j, c["event"], s) for p, j, _, c, s in workflow_runs.job_runs(
            {".github/workflows/a.yml": caller, ".github/workflows/b.yml": called}, jobs) if j == "t"]
        self.assertIn((".github/workflows/b.yml", "t", "push", True), runs)
        self.assertIn((".github/workflows/b.yml", "t", "pull_request", True), runs)

    def test_job_conditions_are_read_three_valued(self):
        perf = jobs(read(".github/workflows/perf.yml"))["instruction-counts"]
        cond = workflow_runs.job_if(perf)
        pr = {"event": "pull_request", "base": "develop"}
        # The labels and `needs` are unknown on a pull request; a push decides.
        self.assertIsNone(workflow_runs.evaluate(cond, pr))
        self.assertIs(workflow_runs.evaluate(cond, {"event": "push", "ref": "main"}), True)
        self.assertIs(workflow_runs.evaluate(cond, {"event": "push", "ref": "develop"}), False)
        ev = workflow_runs.evaluate
        self.assertIs(ev("github.event_name != 'pull_request'", pr), False)
        self.assertIs(ev("!(github.event_name == 'PUSH')", {"event": "push", "ref": "x"}), False)
        self.assertIsNone(ev("github.ref == 'refs/heads/develop'", pr))
        self.assertIs(ev("github.ref == 'refs/heads/develop' || always()", pr), True)
        self.assertIs(ev("needs.x.result == 'success' && false", pr), False)

    def test_unmodelled_trigger_filters_are_refused(self):
        for on in ("  push:\n    branches: ['release/*']\n", "  push:\n    branches-ignore: [main]\n",
                   "  push:\n    tags: [v1]\n"):
            with self.assertRaises(ValueError):
                workflow_runs.triggers("on:\n" + on + "\njobs:\n")
        self.assertEqual(workflow_runs.triggers("on:\n  push:\n    branches:\n      - a\n      - b\n\njobs:\n"),
                         [{"event": "push", "ref": "a"}, {"event": "push", "ref": "b"}])

    def test_the_parser_reads_folded_lists(self):
        text = ("    steps:\n      - name: a\n        uses: ./x/apt-install\n        with:\n"
                "          packages: >-\n            b a\n            c\n\n      - name: d\n")
        self.assertEqual(steps(text)[0]["packages"], ["a", "b", "c"])
        self.assertEqual(steps(text)[1], {"name": "d"})


if __name__ == "__main__":
    unittest.main()
