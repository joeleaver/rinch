"""Tests of generated_paths.py: `python3 .github/scripts/test_generated_paths.py`."""

import json
import os
import tempfile
import unittest

import generated_paths


class GeneratedPaths(unittest.TestCase):
    def setUp(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.target = os.path.join(tmp.name, "target")
        self.checkout = os.path.join(tmp.name, "checkout")

    def generate(self, text, name="g.rs", unit="shaders-0123"):
        out = os.path.join(self.target, "debug", "build", unit, "out")
        os.makedirs(os.path.join(out, "sub"), exist_ok=True)
        with open(os.path.join(out, "sub", name), "w", encoding="utf-8") as f:
            f.write(text.replace("@OUT@", out))
        return [("shaders 1.0", out)]

    def check(self, dirs):
        return generated_paths.problems(dirs, self.checkout)

    def test_an_absolute_out_dir_is_refused(self):
        dirs = self.generate('include_bytes!("@OUT@/a.postcard")')
        self.assertEqual(self.check(dirs), ["shaders 1.0: sub/g.rs"])

    def test_the_checkout_is_refused(self):
        dirs = self.generate(f'include_str!("{self.checkout}/data.json")')
        self.assertEqual(self.check(dirs), ["shaders 1.0: sub/g.rs"])

    def test_the_variable_and_other_files_pass(self):
        dirs = self.generate('include_bytes!(concat!(env!("OUT_DIR"), "/a.postcard"))')
        self.generate("dir=@OUT@", name="CMakeCache.txt")
        self.assertEqual(self.check(dirs), [])

    def test_an_out_dir_that_is_not_there_is_reported(self):
        there = self.generate("")
        gone = os.path.join(self.target, "debug", "build", "gone-0123", "out")
        self.assertEqual(generated_paths.missing(there + [("gone 1.0", gone)]),
                         [f"gone 1.0: {gone}"])

    def test_only_the_out_dirs_cargo_reports_are_read(self):
        lines = [
            "    Finished `dev` profile\n",
            json.dumps({"reason": "compiler-artifact", "package_id": "a"}),
            json.dumps({"reason": "build-script-executed", "package_id": "b", "out_dir": "/t/out"}),
            json.dumps({"reason": "build-script-executed", "package_id": "b", "out_dir": "/t/out"}),
        ]
        self.assertEqual(generated_paths.out_dirs(lines), [("b", "/t/out")])


if __name__ == "__main__":
    unittest.main()
