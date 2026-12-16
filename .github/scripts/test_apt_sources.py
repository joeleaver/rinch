#!/usr/bin/env python3
"""Checks that apt in CI depends only on the sources rinch installs from (#3753).

Takes seconds; the `fmt` job runs it. The runner image has apt sources (Microsoft,
Google Chrome) that no rinch job uses. If one of them fails, `apt-get update`
exits 100 and the job goes red without building anything.
`.github/actions/apt-install/drop-unused-sources.sh` removes them, and every
apt command in CI has to go through that action. docs/internals/ci.md
"apt packages" explains this.
"""

import glob
import os
import re
import subprocess
import tempfile
import unittest

GITHUB = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
REPO = os.path.dirname(GITHUB)
ACTION = os.path.join(GITHUB, "actions", "apt-install", "action.yml")
SCRIPT = os.path.join(GITHUB, "actions", "apt-install", "drop-unused-sources.sh")

# What the ubuntu-24.04 image (20261129.29) has, trimmed.
UBUNTU = "Types: deb\nURIs: http://azure.archive.ubuntu.com/ubuntu/\nSuites: noble noble-updates\nComponents: main universe\n"
MICROSOFT = "deb [arch=amd64,armhf,arm64] https://packages.microsoft.com/ubuntu/24.04/prod noble main\n"
MICROSOFT_822 = "Types: deb\nURIs: https://packages.microsoft.com/repos/azure-cli/\nSuites: noble\nComponents: main\n"
CHROME = "deb [arch=amd64] https://dl.google.com/linux/chrome/deb/ stable main\n"
STUB = "# Ubuntu sources have moved to /etc/apt/sources.list.d/ubuntu.sources\n"


def run(files, unreadable=()):
    """Runs the script over an apt dir holding `files` ({relative path: text}),
    with the `unreadable` ones made unreadable. Returns (exit status, output,
    the files left)."""
    with tempfile.TemporaryDirectory() as apt:
        os.makedirs(os.path.join(apt, "sources.list.d"))
        for rel, text in files.items():
            with open(os.path.join(apt, rel), "w", encoding="utf-8") as f:
                f.write(text)
        for rel in unreadable:
            os.chmod(os.path.join(apt, rel), 0)
        p = subprocess.run(["bash", SCRIPT, apt], capture_output=True, text=True)
        left = sorted(os.path.relpath(f, apt) for f in glob.glob(os.path.join(apt, "**", "*"), recursive=True)
                      if os.path.isfile(f))
        return p.returncode, p.stdout + p.stderr, left


def read(path):
    with open(path, encoding="utf-8") as f:
        return f.read()


def apt_commands(text):
    """The lines of a workflow or action file that run apt, comments left out."""
    return [ln for ln in text.splitlines()
            if not ln.lstrip().startswith("#") and APT.search(ln)]


# `apt-get update`, `apt install`, and the same with options before the
# subcommand (`apt-get -qq update`, `apt-get -o X=Y install`).
APT = re.compile(r"\bapt(-get)?(\s+-\S+(\s+[^-\s]\S*=\S*)?)*\s+(update|install|upgrade|dist-upgrade)\b")


class DropUnusedSources(unittest.TestCase):
    def test_drops_the_image_sources_nothing_uses(self):
        status, out, left = run({
            "sources.list": STUB,
            "sources.list.d/ubuntu.sources": UBUNTU,
            "sources.list.d/microsoft-prod.list": MICROSOFT,
            "sources.list.d/azure-cli.sources": MICROSOFT_822,
            "sources.list.d/google-chrome.list": CHROME,
        })
        self.assertEqual(status, 0, out)
        self.assertEqual(left, ["sources.list", "sources.list.d/ubuntu.sources"])
        # The log names what's still used.
        self.assertIn("http://azure.archive.ubuntu.com/ubuntu/", out)

    def test_matches_by_host_not_file_name(self):
        status, out, left = run({
            "sources.list.d/ubuntu.sources": UBUNTU,
            "sources.list.d/some-new-name.list": MICROSOFT,
        })
        self.assertEqual(status, 0, out)
        self.assertEqual(left, ["sources.list.d/ubuntu.sources"])

    def test_a_source_it_cannot_drop_fails(self):
        # The main sources.list isn't deleted. An unused host there would still
        # fail `apt-get update` later, so the script fails now and names it.
        status, out, _ = run({"sources.list": MICROSOFT, "sources.list.d/ubuntu.sources": UBUNTU})
        self.assertNotEqual(status, 0)
        self.assertIn("packages.microsoft.com", out)

    def test_a_commented_out_line_is_not_a_source(self):
        status, out, left = run({"sources.list": "# " + MICROSOFT, "sources.list.d/ubuntu.sources": UBUNTU})
        self.assertEqual(status, 0, out)
        self.assertIn("sources.list", left)

    def test_a_file_shared_with_a_needed_source_is_kept_and_fails(self):
        # Deleting it would lose the Ubuntu archive with it.
        status, out, left = run({"sources.list.d/ubuntu.sources": UBUNTU + "\n" + MICROSOFT_822})
        self.assertNotEqual(status, 0)
        self.assertIn("sources.list.d/ubuntu.sources", left)
        self.assertIn("packages.microsoft.com", out)

    def test_a_uris_line_shared_with_a_needed_source_is_kept_and_fails(self):
        mixed = UBUNTU.replace("ubuntu/\n", "ubuntu/ https://packages.microsoft.com/ubuntu/24.04/prod\n")
        status, out, left = run({"sources.list.d/ubuntu.sources": mixed})
        self.assertNotEqual(status, 0)
        self.assertIn("sources.list.d/ubuntu.sources", left)

    def test_files_apt_ignores_are_ignored(self):
        status, out, left = run({"sources.list.d/ubuntu.sources": UBUNTU,
                                 "sources.list.d/microsoft-prod.list.save": MICROSOFT})
        self.assertEqual(status, 0, out)
        self.assertIn("sources.list.d/microsoft-prod.list.save", left)

    @unittest.skipIf(os.geteuid() == 0, "root reads an unreadable file")
    def test_an_unreadable_source_file_fails(self):
        status, out, _ = run({"sources.list.d/ubuntu.sources": UBUNTU, "sources.list.d/other.list": CHROME},
                             unreadable=["sources.list.d/other.list"])
        self.assertNotEqual(status, 0, out)

    def test_the_apt_pattern(self):
        for ln in ["sudo apt-get update", "sudo apt-get -qq update", "apt install -y x",
                   "sudo apt-get -o APT::Keep-Downloaded-Packages=true install x", "apt-get -y -qq install x"]:
            self.assertRegex(ln, APT)
        for ln in ["sudo apt-get clean", "apt-cache policy x", "uses: ./.github/actions/apt-install"]:
            self.assertNotRegex(ln, APT)

    def test_no_source_left_fails(self):
        status, out, _ = run({"sources.list": STUB, "sources.list.d/microsoft-prod.list": MICROSOFT})
        self.assertNotEqual(status, 0)
        self.assertIn("no apt source is left", out)


class AptGoesThroughTheAction(unittest.TestCase):
    def test_sources_are_dropped_before_the_update(self):
        action = read(ACTION)
        drop = action.find('sudo bash "$GITHUB_ACTION_PATH/drop-unused-sources.sh"')
        update = action.find("sudo apt-get update")
        self.assertTrue(0 <= drop < update, "drop-unused-sources.sh must run before apt-get update")

    def test_no_other_step_runs_apt(self):
        files = sorted(f for ext in ("yml", "yaml", "sh", "py")
                       for f in glob.glob(os.path.join(GITHUB, "**", "*." + ext), recursive=True)
                       if f != os.path.abspath(__file__))
        found = {os.path.relpath(f, REPO): apt_commands(read(f)) for f in files}
        # A positive control: the scan sees the action's own commands. The
        # action's other files (its script) are its own business too.
        self.assertTrue(found[".github/actions/apt-install/action.yml"],
                        "the scan found no apt command in apt-install itself")
        found = {f: c for f, c in found.items() if not f.startswith(".github/actions/apt-install/")}
        self.assertEqual({f: c for f, c in found.items() if c}, {},
                         "run apt through ./.github/actions/apt-install, which drops the unused sources first")


if __name__ == "__main__":
    unittest.main()
