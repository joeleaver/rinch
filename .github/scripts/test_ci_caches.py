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


def last_unconditional_index(job_steps):
    """The index of the last step that runs only on success: steps after it are
    reports (`if: always()`) that cannot fail the save."""
    idx = [i for i, s in enumerate(job_steps) if not s.get("if", "").startswith("always()")]
    return idx[-1] if idx else -1


class CargoCachePrune(unittest.TestCase):
    def test_every_saving_job_prunes_last_with_its_key(self):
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
                prunes = [s for s in home if s.get("uses", "").endswith("/.github/actions/cargo-cache-prune")
                          or s.get("uses") == PRUNE]
                self.assertEqual(len(prunes), 1, f"{where}: a cache that saves ({cache.get('shared-key')}) "
                                                 "needs one cargo-cache-prune step beside it")
                prune = prunes[0]
                self.assertEqual(prune.get("shared-key"), cache.get("shared-key"), where)
                self.assertTrue(cache.get("id"), f"{where}: the cache step needs an `id`")
                cond = prune.get("if", "")
                self.assertIn(f"steps.{cache['id']}.outputs.cache-hit != 'true'", cond, where)
                save_if = strip_expr(cache.get("save-if"))
                if save_if != "true":
                    self.assertIn(save_if, cond, f"{where}: prune only when rust-cache saves")
                if home is top:
                    self.assertEqual(top.index(prune), last_unconditional_index(top),
                                     f"{where}: the prune must be the job's last step")
                else:
                    self.assertIs(home[-1], prune, f"{where}: the prune must be the composite's last step")
                    holder = next(s for s in top if composite(s.get("uses")) is not None
                                  and steps(composite(s["uses"])) == home)
                    self.assertEqual(top.index(holder), last_unconditional_index(top),
                                     f"{where}: the composite holding the prune must be the job's last step")
        self.assertGreaterEqual(found, 10, "the check found fewer saving caches than the workflows have")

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


def apt_lists(rel, job):
    text = jobs(read(rel))[job]
    return [s["packages"] for s in expanded(steps(text)) if s.get("uses", "").endswith("actions/apt-install")]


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

    def test_pull_request_jobs_read_lists_develop_saves(self):
        # (PR job, the `develop` push job whose entry it reads.)
        pairs = [
            ((".github/workflows/ci.yml", "test-changed"), (".github/workflows/landing.yml", "test")),
            ((".github/workflows/perf.yml", "instruction-counts"), (".github/workflows/perf.yml", "seed-cache")),
            ((".github/workflows/docs.yml", "rustdoc"), (".github/workflows/landing.yml", "docs")),
        ]
        for (pr_wf, pr_job), (dev_wf, dev_job) in pairs:
            saved = apt_lists(dev_wf, dev_job)
            for lst in apt_lists(pr_wf, pr_job):
                self.assertIn(lst, saved, f"{pr_wf}'s `{pr_job}` installs {lst}, which "
                                          f"{dev_wf}'s `{dev_job}` does not, so no entry for it is ever saved")

    def test_the_parser_reads_folded_lists(self):
        text = ("    steps:\n      - name: a\n        uses: ./x/apt-install\n        with:\n"
                "          packages: >-\n            b a\n            c\n\n      - name: d\n")
        self.assertEqual(steps(text)[0]["packages"], ["a", "b", "c"])
        self.assertEqual(steps(text)[1], {"name": "d"})


if __name__ == "__main__":
    unittest.main()
