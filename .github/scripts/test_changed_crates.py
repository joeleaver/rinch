#!/usr/bin/env python3
"""Self-test of `changed_crates.py`, against a made-up workspace (seconds).

Run by each `test-changed (…)` job before it selects anything, so a PR that
breaks the selection goes red rather than testing nothing.
"""

import os
import sys
import unittest

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import changed_crates as cc  # noqa: E402

ROOT = "/ws"


def target(name, *kinds, doctest=False):
    return {"name": name, "kind": list(kinds), "doctest": doctest}


def package(name, d, deps=(), targets=()):
    return {
        "id": f"{name} 0.1.0 (path+file://{ROOT}/{d})",
        "name": name,
        "manifest_path": f"{ROOT}/{d}/Cargo.toml",
        "dependencies": [
            {"name": n, "path": f"{ROOT}/{p}", "kind": k} for n, p, k in deps
        ] + [{"name": "serde", "kind": None}],  # a registry dependency: no path
        "targets": list(targets),
    }


def metadata():
    pkgs = [
        package("core", "crates/core",
                targets=[target("core", "lib", doctest=True), target("alpha", "test"),
                         target("zeta", "test")]),
        package("dom", "crates/dom", deps=[("core", "crates/core", None)],
                targets=[target("dom", "lib", doctest=True), target("node_tests", "test")]),
        # Depends on `dom` only as a dev-dependency: still a dependent.
        package("view", "crates/view", deps=[("dom", "crates/dom", "dev")],
                targets=[target("view", "lib"), target("basic", "test")]),
        package("tool", "crates/tool", targets=[target("tool", "bin")]),
        package("demo", "examples/demo", deps=[("view", "crates/view", None)],
                targets=[target("demo", "bin")]),
        # `examples/demo-web` is not `examples/demo`'s.
        package("demo-web", "examples/demo-web", targets=[target("demo_web", "cdylib")]),
        package("macros", "crates/macros",
                targets=[target("macros", "proc-macro", doctest=True), target("expand", "test")]),
        # rinch-core, the canary, in this made-up workspace too.
        package("rinch-core", "crates/rinch-core",
                targets=[target("rinch_core", "lib", doctest=True), target("main_queue", "test"),
                         target("send_before_host", "test")]),
        package("ex", "crates/ex", targets=[target("ex", "lib"), target("hello", "example")]),
    ]
    excluded = package("outside", "examples/outside", targets=[target("outside", "bin")])
    return {
        "workspace_root": ROOT,
        "workspace_members": [p["id"] for p in pkgs],
        "packages": pkgs + [excluded],
    }


SOURCES = {
    # A test of `macros` that reads a workflow at run time, from another
    # crate's directory: resolves to nothing, so it is matched as a suffix.
    "macros": [("crates/macros/tests", 'fs::read(dir.join("../../../.github/workflows/landing.yml"))')],
    # `dom` includes a fixture of `tool`'s, resolved from the file's directory.
    "dom": [("crates/dom/src", 'include_bytes!("../../tool/fixtures/data.bin")'),
            # A run-time path into `target/`: tracked by nothing and one
            # component, so it names nothing.
            ("crates/dom/tests", 'concat!(env!("CARGO_MANIFEST_DIR"), "/../../target")')],
}

TRACKED = {
    "crates", "crates/tool", "crates/tool/fixtures", "crates/tool/fixtures/data.bin",
}


class Fixture(unittest.TestCase):
    def setUp(self):
        self.ws = cc.Workspace(metadata())
        self.readers = self.ws.readers(
            TRACKED, sources=lambda name, d: iter(SOURCES.get(name, [])))

    def select(self, *paths):
        return cc.select(list(paths), self.ws, self.readers)[0]

    def cmds(self, shard, *paths):
        return cc.commands(self.select(*paths), self.ws, shard)


class Selection(Fixture):
    def test_excluded_package_is_not_a_member(self):
        self.assertNotIn("outside", self.ws.packages)
        self.assertEqual(self.select("examples/outside/src/main.rs"), set())

    def test_a_change_selects_its_package_and_every_dependent(self):
        self.assertEqual(self.select("crates/core/src/lib.rs"),
                         {"core", "dom", "view", "demo"})

    def test_a_dev_dependent_is_a_dependent(self):
        self.assertEqual(self.select("crates/dom/src/x.rs"), {"dom", "view", "demo"})

    def test_a_leaf_selects_itself(self):
        self.assertEqual(self.select("examples/demo/src/main.rs"), {"demo"})

    def test_a_sibling_with_a_longer_name_is_not_the_owner(self):
        self.assertEqual(self.select("examples/demo-web/src/lib.rs"), {"demo-web"})

    def test_docs_and_other_tiers_select_nothing(self):
        self.assertEqual(self.select("docs/src/guide/x.md", "README.md",
                                     ".github/workflows/release.yml"), set())

    def test_workspace_inputs_select_everything(self):
        for p in ("Cargo.lock", "Cargo.toml", "rust-toolchain.toml", ".cargo/config.toml",
                  ".github/actions/deps-opt-level/action.yml"):
            self.assertEqual(self.select(p), set(self.ws.packages), p)

    def test_a_member_manifest_is_its_package_only(self):
        self.assertEqual(self.select("crates/tool/Cargo.toml"), {"tool"})

    def test_a_file_another_package_includes_selects_that_package(self):
        # `tool` owns it; `dom` includes it, and `dom`'s dependents follow.
        self.assertEqual(self.select("crates/tool/fixtures/data.bin"),
                         {"tool", "dom", "view", "demo"})

    def test_a_file_named_by_suffix_selects_its_reader(self):
        self.assertEqual(self.select(".github/workflows/landing.yml"), {"macros"})

    def test_a_one_component_suffix_names_nothing(self):
        self.assertEqual(self.select("target/debug/x"), set())

    def test_the_jobs_own_files_add_the_canary(self):
        for p in (".github/workflows/ci.yml", ".github/scripts/changed_crates.py",
                  ".github/scripts/test_changed_crates.py",
                  ".github/actions/apt-install/action.yml"):
            self.assertEqual(self.select(p), {"rinch-core"}, p)

    def test_no_change_selects_nothing(self):
        self.assertEqual(self.select(), set())


class Commands(Fixture):
    def test_nothing_selected_runs_nothing(self):
        for shard in cc.SHARDS:
            self.assertEqual(self.cmds(shard, "docs/x.md"), [])

    def test_unit_names_only_target_kinds_that_exist(self):
        # `tool` has a bin and nothing else: no `--lib`, no `--doc`.
        self.assertEqual(self.cmds("unit", "examples/demo/src/main.rs"),
                         ["test -p demo --bins"])
        self.assertEqual(self.cmds("unit", "crates/core/src/lib.rs"),
                         ["test -p core -p demo -p dom -p view --lib --bins",
                          "test -p core -p demo -p dom -p view --doc"])
        self.assertEqual(self.cmds("unit", "crates/ex/src/lib.rs"),
                         ["test -p ex --lib", "build -p ex --examples"])

    def test_a_cdylib_or_proc_macro_is_a_lib(self):
        self.assertEqual(self.cmds("unit", "examples/demo-web/src/lib.rs"),
                         ["test -p demo-web --lib"])
        self.assertEqual(self.cmds("unit", ".github/workflows/landing.yml"),
                         ["test -p macros --lib", "test -p macros --doc"])

    def test_integration_shards_split_by_target_name(self):
        self.assertEqual(self.cmds("integration-a-m", "crates/core/src/lib.rs"),
                         ["test -p core -p demo -p dom -p view --test '[a-m]*'"])
        self.assertEqual(self.cmds("integration-n-z", "crates/core/src/lib.rs"),
                         ["test -p core -p demo -p dom -p view --test '[!a-m]*'"])

    def test_an_integration_shard_with_no_matching_target_runs_nothing(self):
        # `macros` has only `expand`, an a-m test.
        self.assertEqual(self.cmds("integration-n-z", ".github/workflows/landing.yml"), [])
        self.assertEqual(self.cmds("integration-a-m", "examples/demo/src/main.rs"), [])

    def test_the_whole_workspace_is_workspace(self):
        self.assertEqual(self.cmds("integration-a-m", "Cargo.lock"),
                         ["test --workspace --test '[a-m]*'"])
        self.assertEqual(self.cmds("unit", "Cargo.lock"),
                         ["test --workspace --lib --bins", "test --workspace --doc",
                          "build --workspace --examples"])

    def test_the_canary_runs_in_every_shard(self):
        for shard in cc.SHARDS:
            self.assertTrue(self.cmds(shard, ".github/workflows/ci.yml"), shard)

    def test_globs_partition_target_names(self):
        for name in ("alpha", "m_last", "n_first", "zeta", "_under", "0digit", "Upper"):
            hits = [s for s, g in cc.TEST_GLOBS.items() if cc.fnmatch.fnmatchcase(name, g)]
            self.assertEqual(len(hits), 1, name)


class TheRealWorkflow(unittest.TestCase):
    """The workflow calls the script with the shards it knows."""

    def test_ci_yml_runs_every_shard(self):
        here = os.path.dirname(os.path.abspath(__file__))
        with open(os.path.join(here, "..", "workflows", "ci.yml"), encoding="utf-8") as f:
            ci = f.read()
        for shard in cc.SHARDS:
            self.assertIn(f"- {shard}\n", ci, shard)
        self.assertIn("changed_crates.py", ci)


if __name__ == "__main__":
    unittest.main()
