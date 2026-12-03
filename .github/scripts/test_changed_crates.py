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


def package(name, d, deps=(), targets=(), reads=None):
    pkg = {
        "id": f"{name} 0.1.0 (path+file://{ROOT}/{d})",
        "name": name,
        "manifest_path": f"{ROOT}/{d}/Cargo.toml",
        "dependencies": [
            {"name": n, "path": f"{ROOT}/{p}", "kind": k} for n, p, k in deps
        ] + [{"name": "serde", "kind": None}],  # a registry dependency: no path
        "targets": list(targets),
        "metadata": None,
    }
    if reads is not None:
        pkg["metadata"] = {"ci": {"reads": reads}}
    return pkg


def metadata(reads=None):
    """The made-up workspace; `reads` overrides packages' declarations."""
    reads = {**READS, **(reads or {})}
    pkgs = [
        package("core", "crates/core",
                targets=[target("core", "lib", doctest=True), target("alpha", "test"),
                         target("zeta", "test")]),
        package("dom", "crates/dom", deps=[("core", "crates/core", None)],
                targets=[target("dom", "lib", doctest=True), target("node_tests", "test")],
                reads=reads.get("dom")),
        # Depends on `dom` only as a dev-dependency: still a dependent.
        package("view", "crates/view", deps=[("dom", "crates/dom", "dev")],
                targets=[target("view", "lib"), target("basic", "test"), target("ratchet", "test")],
                reads=reads.get("view")),
        package("tool", "crates/tool", targets=[target("tool", "bin")]),
        package("demo", "examples/demo", deps=[("view", "crates/view", None)],
                targets=[target("demo", "bin")]),
        # `examples/demo-web` is not `examples/demo`'s.
        package("demo-web", "examples/demo-web", targets=[target("demo_web", "cdylib")]),
        package("macros", "crates/macros",
                targets=[target("macros", "proc-macro", doctest=True), target("expand", "test")],
                reads=reads.get("macros")),
        # rinch-core, the canary, in this made-up workspace too.
        package("rinch-core", "crates/rinch-core",
                targets=[target("rinch_core", "lib", doctest=True), target("main_queue", "test"),
                         target("send_before_host", "test")]),
        package("ex", "crates/ex", targets=[target("ex", "lib"), target("hello", "example")],
                reads=reads.get("ex")),
        package("gui", "crates/gui", deps=[("ex", "crates/ex", None)],
                targets=[target("gui", "lib")]),
    ]
    excluded = package("outside", "examples/outside", targets=[target("outside", "bin")])
    return {
        "workspace_root": ROOT,
        "workspace_members": [p["id"] for p in pkgs],
        "packages": pkgs + [excluded],
    }


# Every source in the made-up workspace that reads outside its package.
SOURCES = {
    # A test of `macros` that reads a workflow at run time from another
    # crate's directory: the literal resolves outside the repository.
    "macros": {"crates/macros/tests/expand.rs":
               'fs::read(dir.join("../../../.github/workflows/landing.yml"))'},
    # `dom`'s library includes a fixture of `tool`'s, from the file's directory;
    # a test writes into `target/` (declared as build output).
    "dom": {"crates/dom/src/lib.rs": 'include_bytes!("../../tool/fixtures/data.bin")',
            "crates/dom/tests/node_tests.rs":
            'concat!(env!("CARGO_MANIFEST_DIR"), "/../../target")'},
    # `view`'s ratchet climbs from its own directory to scan a sibling crate:
    # the shape of rinch-editor-core's data_attr_ratchet.rs (which scans all
    # of `crates/`), a test the old literal search never saw.
    "view": {"crates/view/tests/ratchet.rs":
             'Path::new(env!("CARGO_MANIFEST_DIR"))\n    .parent()\n    .unwrap()'},
    # `ex`'s library compiles a file from its `tests/` (a `#[path]` module), and
    # that file includes `tool`'s fixture: a read by the library after all.
    "ex": {"crates/ex/src/lib.rs": '#[path = "../tests/support/shared.rs"]\nmod shared;',
           "crates/ex/tests/support/shared.rs":
           'include_bytes!("../../../tool/fixtures/data.bin")'},
}

READS = {
    "macros": {"tests/expand.rs": [".github/workflows/landing.yml"]},
    "dom": {"src/lib.rs": ["crates/tool/fixtures/"], "tests/node_tests.rs": ["target/"]},
    "view": {"tests/ratchet.rs": ["crates/tool/"]},
    "ex": {"tests/support/shared.rs": ["crates/tool/fixtures/data.bin"]},
}


def tracked(extra=()):
    files = {f for srcs in SOURCES.values() for f in srcs}
    files |= {"crates/tool/fixtures/data.bin", ".github/workflows/landing.yml",
              "crates/tool/src/main.rs", "crates/core/src/lib.rs", *extra}
    out = set()
    for f in files:
        while f:
            out.add(f)
            f = cc.posixpath.dirname(f)
    return out


def sources_of(table):
    def sources(name, d):
        return iter(sorted(table.get(name, {}).items()))
    return sources


class Fixture(unittest.TestCase):
    def setUp(self):
        self.ws = cc.Workspace(metadata())
        self.readers = self.ws.reads(sources=sources_of(SOURCES))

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
                  ".github/actions/deps-opt-level/action.yml",
                  ".github/actions/apt-install/action.yml",
                  ".github/actions/rust-toolchain/action.yml"):
            self.assertEqual(self.select(p), set(self.ws.packages), p)

    def test_a_member_manifest_is_its_package_only(self):
        self.assertEqual(self.select("examples/demo/Cargo.toml"), {"demo"})

    def test_a_file_a_library_reads_selects_it_and_its_dependents(self):
        # `tool` owns it; `dom`'s library includes it, so `dom`'s dependents
        # follow; `ex`'s library compiles the test file that includes it, so
        # `gui` follows `ex`.
        self.assertEqual(self.select("crates/tool/fixtures/data.bin"),
                         {"tool", "dom", "view", "demo", "ex", "gui"})

    def test_a_file_only_tests_read_selects_the_reader_alone(self):
        # The ratchet: `view`'s test scans `tool`, so a change to `tool` runs
        # `view`, but not `demo`, which depends on `view`.
        self.assertEqual(self.select("crates/tool/src/main.rs"), {"tool", "view"})
        self.assertEqual(self.select(".github/workflows/landing.yml"), {"macros"})

    def test_build_output_selects_nothing(self):
        self.assertEqual(self.select("target/debug/x"), set())

    def test_the_jobs_own_files_add_the_canary(self):
        for p in (".github/workflows/ci.yml", ".github/scripts/changed_crates.py",
                  ".github/scripts/test_changed_crates.py",
                  ".github/actions/some-new-action/action.yml"):
            self.assertEqual(self.select(p), {"rinch-core"}, p)

    def test_no_change_selects_nothing(self):
        self.assertEqual(self.select(), set())


class Audit(unittest.TestCase):
    """The audit fails every undeclared read, in each shape it knows."""

    def audit(self, sources, reads=None, extra=()):
        ws = cc.Workspace(metadata(reads))
        return ws.audit(tracked(extra), sources=sources_of(sources))

    def with_source(self, pkg, path, text):
        table = {k: dict(v) for k, v in SOURCES.items()}
        table.setdefault(pkg, {})[path] = text
        return table

    def test_the_made_up_workspace_is_clean(self):
        self.assertEqual(self.audit(SOURCES), [])

    def test_an_undeclared_climb_from_the_manifest_dir_fails(self):
        # data_attr_ratchet.rs's shape, undeclared.
        problems = self.audit(SOURCES, reads={"view": {}})
        self.assertEqual(len(problems), 1, problems)
        self.assertIn("crates/view/tests/ratchet.rs:2:", problems[0])
        self.assertIn("[package.metadata.ci.reads] 'tests/ratchet.rs'", problems[0])

    def test_ancestors_and_current_dir_climb_too(self):
        src = self.with_source("core", "crates/core/tests/alpha.rs",
                               "let root = std::env::current_dir().unwrap();\n"
                               "for dir in root.ancestors() {}")
        problems = self.audit(src, extra=["crates/core/tests/alpha.rs"])
        self.assertEqual(len(problems), 1, problems)
        self.assertIn("crates/core/tests/alpha.rs:2:", problems[0])

    def test_an_undeclared_include_fails(self):
        for text in ('include_str!("../../../docs/x.md")',
                     'include_bytes!("../../tool/fixtures/data.bin")',
                     '#[path = "../../tool/src/main.rs"]'):
            src = self.with_source("core", "crates/core/tests/zeta.rs", text)
            problems = self.audit(src, extra=["crates/core/tests/zeta.rs"])
            self.assertEqual(len(problems), 1, (text, problems))

    def test_an_undeclared_path_literal_fails(self):
        for text in ('fs::read("../../docs/internals/ci.md")',
                     'concat!(env!("CARGO_MANIFEST_DIR"), "/../../docs")',
                     'Path::new("..")'):
            src = self.with_source("core", "crates/core/tests/zeta.rs", text)
            problems = self.audit(src, extra=["crates/core/tests/zeta.rs"])
            self.assertEqual(len(problems), 1, (text, problems))

    def test_asking_for_the_repository_root_fails(self):
        src = self.with_source("core", "crates/core/tests/zeta.rs",
                               'Command::new("git").args(["rev-parse", "--show-toplevel"])')
        self.assertEqual(len(self.audit(src, extra=["crates/core/tests/zeta.rs"])), 1)

    def test_reads_inside_the_package_pass(self):
        src = self.with_source("core", "crates/core/tests/zeta.rs",
                               'include_str!("../src/lib.rs");\n'
                               '#[path = "../tests/support/x.rs"]\n'
                               'fs::read(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/x"))')
        self.assertEqual(self.audit(src, extra=["crates/core/tests/zeta.rs"]), [])

    def test_comments_and_marked_lines_are_not_reads(self):
        src = self.with_source("core", "crates/core/tests/zeta.rs",
                               '//! include_bytes!("../../../assets/x.ttf")\n'
                               'r.split_once("..") // ci-reads: not a read: a separator\n'
                               '// ci-reads: not a read: a refused name.\n'
                               'refuse("../libmpv.so.2");')
        self.assertEqual(self.audit(src, extra=["crates/core/tests/zeta.rs"]), [])

    def test_a_declaration_must_cover_what_a_literal_names(self):
        problems = self.audit(SOURCES, reads={"dom": {"src/lib.rs": ["crates/tool/src/"],
                                                      "tests/node_tests.rs": ["target/"]}})
        self.assertEqual(len(problems), 1, problems)
        self.assertIn("reads crates/tool/fixtures/data.bin", problems[0])

    def test_a_declaration_must_name_real_paths(self):
        bad = {"dom": {"src/lib.rs": ["crates/tool/fixtures/"], "tests/node_tests.rs": ["target/"],
                       "tests/gone.rs": ["crates/tool/"]},
               "view": {"tests/ratchet.rs": ["crates/nope/"]},
               "ex": {"tests/support/shared.rs": ["crates/tool/fixtures/data.bin",
                                                  "crates/ex/src/"]}}
        problems = self.audit(SOURCES, reads=bad)
        self.assertEqual(len(problems), 3, problems)
        self.assertTrue(any("'tests/gone.rs', which is not a tracked file" in p for p in problems))
        self.assertTrue(any("'crates/nope/', which is not a tracked path" in p for p in problems))
        self.assertTrue(any("inside ex already" in p for p in problems))

    def test_a_malformed_declaration_is_refused(self):
        for reads in ({"dom": {"src/lib.rs": []}}, {"dom": {"src/lib.rs": "crates/"}},
                      {"dom": {"src/lib.rs": ["../crates/"]}},
                      {"dom": {"src/lib.rs": ["crates/./tool"]}}):
            with self.assertRaises(ValueError, msg=reads):
                cc.Workspace(metadata(reads))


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
                         ["test -p ex -p gui --lib", "build -p ex -p gui --examples"])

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
