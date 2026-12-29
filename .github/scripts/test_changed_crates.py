#!/usr/bin/env python3
"""Self-test of `changed_crates.py`, against a made-up workspace (seconds).

Run by each `test-changed (…)` job before it selects anything, so a PR that
breaks the selection goes red rather than testing nothing.
"""

import os
import sys
import unittest
import unittest.mock

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import changed_crates as cc  # noqa: E402
import integration_shards as ish  # noqa: E402

ROOT = "/ws"


def target(name, *kinds, doctest=False, test=True, required=None):
    """A `cargo metadata` target; `test` and `required` are its `test` and
    `required-features` fields."""
    return {"name": name, "kind": list(kinds), "doctest": doctest, "test": test,
            "required-features": required}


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
        # rinch-core and rinch-words, the canaries, in this made-up workspace too.
        package("rinch-core", "crates/rinch-core",
                targets=[target("rinch_core", "lib", doctest=True), target("main_queue", "test"),
                         target("send_before_host", "test")]),
        package("rinch-words", "crates/rinch-words",
                targets=[target("rinch_words", "lib", doctest=True), target("it", "test")]),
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
            'manifest_dir().join("../../target")'},
    # `view`'s ratchet climbs from its own directory to scan a sibling crate:
    # the shape of rinch-editor-core's data_attr_ratchet.rs (which scans all
    # of `crates/`), a test the old literal search never saw.
    "view": {"crates/view/tests/ratchet.rs":
             'test_program::manifest_dir()\n    .parent()\n    .unwrap()'},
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


REAL_INTEGRATION_1 = ish.INTEGRATION_1
TARGET_SHARDS = ("unit",) + ish.SHARDS

# The made-up workspace's `integration-1`; every other test package is in
# `integration-2`, as in the real one.
INTEGRATION_1 = ("dom", "rinch-core", "view")


class Fixture(unittest.TestCase):
    def setUp(self):
        patch = unittest.mock.patch.object(ish, "INTEGRATION_1", INTEGRATION_1)
        patch.start()
        self.addCleanup(patch.stop)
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

    def test_the_jobs_own_files_add_the_canaries(self):
        for p in (".github/workflows/ci.yml", ".github/scripts/changed_crates.py",
                  ".github/scripts/test_changed_crates.py",
                  ".github/scripts/integration_shards.py",
                  ".github/scripts/feature_gated_lints.py",
                  ".github/actions/some-new-action/action.yml"):
            self.assertEqual(self.select(p), {"rinch-core", "rinch-words"}, p)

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

    def test_the_run_time_helpers_climb_too(self):
        for text in ("test_program::manifest_dir().parent()", "crate_root().parent()"):
            src = self.with_source("core", "crates/core/tests/alpha.rs", text)
            self.assertEqual(len(self.audit(src, extra=["crates/core/tests/alpha.rs"])), 1, text)

    def baked(self, text):
        src = self.with_source("core", "crates/core/tests/zeta.rs", text)
        problems = cc.Workspace(metadata()).baked_paths(sources=sources_of(src))
        return [p for p in problems if p.startswith("crates/core/")]

    def test_a_baked_checkout_path_is_refused(self):
        for text in ('Path::new(env!("CARGO_MANIFEST_DIR"))',
                     'include_str!(concat!(env!( "CARGO_MANIFEST_DIR"), "/x"))',
                     'option_env!("CARGO_MANIFEST_DIR")',
                     'env!("CARGO_MANIFEST_PATH")',
                     'env!["CARGO_MANIFEST_DIR"]',
                     'env! { r#"CARGO_MANIFEST_DIR"# }'):
            self.assertEqual(self.baked("\n" + text),
                             [f"crates/core/tests/zeta.rs:2: {text}"])

    def test_a_baked_path_split_over_lines_is_refused(self):
        self.assertEqual(self.baked('\n  env!(\n    // why\n    "CARGO_MANIFEST_DIR"\n  )'),
                         ["crates/core/tests/zeta.rs:2: env!("])

    def test_run_time_lookups_and_comments_are_not_baked(self):
        self.assertEqual(self.baked('//! env!("CARGO_MANIFEST_DIR")\n'
                                    'std::env::var_os("CARGO_MANIFEST_DIR");\n'
                                    'include!(concat!(env!("OUT_DIR"), "/g.rs"));\n'
                                    'env!("CARGO_PKG_VERSION");'), [])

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
        for shard in TARGET_SHARDS:
            self.assertEqual(self.cmds(shard, "docs/x.md"), [])

    def test_unit_names_only_target_kinds_that_exist(self):
        # `tool` has a bin and nothing else: no `--lib`, no `--doc`.
        self.assertEqual(self.cmds("unit", "examples/demo/src/main.rs"),
                         ["cargo test -p demo --bins"])
        self.assertEqual(self.cmds("unit", "crates/core/src/lib.rs"),
                         ["cargo test -p core -p demo -p dom -p view --lib --bins",
                          "cargo test -p core -p demo -p dom -p view --doc"])
        self.assertEqual(self.cmds("unit", "crates/ex/src/lib.rs"),
                         ["cargo test -p ex -p gui --lib", "cargo build -p ex -p gui --examples"])

    def test_a_cdylib_or_proc_macro_is_a_lib(self):
        self.assertEqual(self.cmds("unit", "examples/demo-web/src/lib.rs"),
                         ["cargo test -p demo-web --lib"])
        self.assertEqual(self.cmds("unit", ".github/workflows/landing.yml"),
                         ["cargo test -p macros --lib", "cargo test -p macros --doc"])

    def test_integration_shards_split_by_package(self):
        # `core` is in integration-2 with `demo`, which has no integration
        # tests and is named in both shards for its features.
        self.assertEqual(self.cmds("integration-1", "crates/core/src/lib.rs"),
                         ["cargo test -p demo -p dom -p view --test '*'"])
        self.assertEqual(self.cmds("integration-2", "crates/core/src/lib.rs"),
                         ["cargo test -p core -p demo --test '*'"])

    def test_a_target_name_does_not_decide_the_shard(self):
        # `view`'s `basic` and `ratchet`, and `rinch-words`' `it`: by package.
        self.assertEqual(self.cmds("integration-1", "crates/view/src/lib.rs"),
                         ["cargo test -p demo -p view --test '*'"])
        self.assertEqual(self.cmds("integration-2", "crates/rinch-words/src/lib.rs"),
                         ["cargo test -p rinch-words --test '*'"])

    def test_an_integration_shard_with_no_selected_package_runs_nothing(self):
        # `macros` (its test reads landing.yml) is in integration-2.
        self.assertEqual(self.cmds("integration-1", ".github/workflows/landing.yml"), [])
        self.assertEqual(self.cmds("integration-2", ".github/workflows/landing.yml"),
                         ["cargo test -p macros --test '*'"])
        # `dom` and its dependents are all in integration-1 or have no tests.
        self.assertEqual(self.cmds("integration-2", "crates/dom/src/x.rs"), [])
        self.assertEqual(self.cmds("integration-1", "examples/demo/src/main.rs"), [])
        self.assertEqual(self.cmds("integration-2", "examples/demo/src/main.rs"), [])

    def test_the_whole_workspace_is_workspace(self):
        # Each shard excludes only the other's test packages, so every package
        # without integration tests still unifies its features in both.
        self.assertEqual(self.cmds("integration-1", "Cargo.lock"),
                         ["cargo test --workspace --exclude core --exclude macros --exclude rinch-words "
                          "--test '*'"])
        self.assertEqual(self.cmds("integration-2", "Cargo.lock"),
                         ["cargo test --workspace --exclude dom --exclude rinch-core --exclude view "
                          "--test '*'"])
        self.assertEqual(self.cmds("unit", "Cargo.lock"),
                         ["cargo test --workspace --lib --bins", "cargo test --workspace --doc",
                          "cargo build --workspace --examples"])

    def test_the_landing_commands_are_the_whole_workspaces(self):
        for shard in ish.SHARDS:
            self.assertEqual("cargo " + ish.command(self.ws.packages, shard),
                             self.cmds(shard, "Cargo.lock")[0], shard)

    def test_the_two_shards_run_every_test_package_once(self):
        tested = {n for n, p in self.ws.packages.items() if ish.has_integration_tests(p)}
        for shard in ish.SHARDS:
            words = ish.command(self.ws.packages, shard).split()
            excluded = {words[i + 1] for i, w in enumerate(words) if w == "--exclude"}
            other = [s for s in ish.SHARDS if s != shard][0]
            self.assertEqual(excluded, {n for n in tested if ish.shard_of(n) == other}, shard)
        self.assertEqual({ish.shard_of(n) for n in tested}, set(ish.SHARDS))

    def test_the_canaries_run_in_every_target_shard(self):
        for shard in TARGET_SHARDS:
            self.assertTrue(self.cmds(shard, ".github/workflows/ci.yml"), shard)

    def test_a_stale_shard_list_fails(self):
        for stale in (("dom", "gone"), ("dom", "tool")):  # not a member; no tests
            with unittest.mock.patch.object(ish, "INTEGRATION_1", stale):
                for shard in ish.SHARDS:
                    with self.assertRaises(ValueError, msg=stale):
                        ish.command(self.ws.packages, shard)

    def test_the_real_canaries_are_one_per_integration_shard(self):
        with unittest.mock.patch.object(ish, "INTEGRATION_1", REAL_INTEGRATION_1):
            self.assertEqual(sorted(ish.shard_of(c) for c in cc.CANARIES), list(ish.SHARDS))


class Canaries(unittest.TestCase):
    """`check_canaries` refuses a canary that would let a shard run nothing
    (#3183): the `test-changed` jobs run it on the real workspace."""

    def setUp(self):
        patch = unittest.mock.patch.object(ish, "INTEGRATION_1", INTEGRATION_1)
        patch.start()
        self.addCleanup(patch.stop)

    def packages(self, **targets):
        """The made-up workspace's members, with `targets` replacing a
        package's target list."""
        ws = cc.Workspace(metadata())
        for name, ts in targets.items():
            ws.packages[name] = {**ws.packages[name], "targets": ts}
        return ws.packages

    def test_the_made_up_workspace_passes(self):
        cc.check_canaries(self.packages())

    def test_a_canary_without_integration_tests_fails(self):
        # The issue's case: rinch-words loses its `tests/`.
        lib = target("rinch_words", "lib", doctest=True)
        with self.assertRaisesRegex(ValueError, "'rinch-words', which has no integration tests"):
            cc.check_canaries(self.packages(**{"rinch-words": [lib]}))

    def test_a_canary_without_a_library_fails(self):
        with self.assertRaisesRegex(ValueError, "'rinch-core', which has no library"):
            cc.check_canaries(self.packages(**{"rinch-core": [target("main_queue", "test")]}))

    def test_a_canary_that_is_not_a_member_fails(self):
        with unittest.mock.patch.object(cc, "CANARIES", ("rinch-core", "gone")):
            with self.assertRaisesRegex(ValueError, "'gone', which is not a workspace member"):
                cc.check_canaries(self.packages())

    def test_a_test_target_cargo_skips_is_not_an_integration_test(self):
        # #3537: `test = false`, or `required-features` the default features
        # do not turn on, and cargo runs nothing; rinch-words' shard would pass.
        lib = target("rinch_words", "lib", doctest=True)
        for it in (target("it", "test", test=False), target("it", "test", required=["net"])):
            with self.assertRaisesRegex(ValueError, "'rinch-words', which has no integration tests"):
                cc.check_canaries(self.packages(**{"rinch-words": [lib, it]}))
        # `dom` (integration-1) the same: the shard list check refuses it.
        for it in (target("node_tests", "test", test=False),
                   target("node_tests", "test", required=["gpu"])):
            packages = self.packages(dom=[target("dom", "lib"), it])
            with self.assertRaisesRegex(ValueError, "'dom', which has no integration tests"):
                ish.command(packages, "integration-1")

    def test_required_features_the_defaults_enable_count(self):
        # `default` -> `desktop` -> `windowing`: on, so the target runs.
        packages = self.packages(**{"rinch-words": [
            target("rinch_words", "lib"), target("it", "test", required=["windowing"])]})
        packages["rinch-words"] = {**packages["rinch-words"], "features": {
            "default": ["desktop"], "desktop": ["windowing", "dep:muda"],
            "windowing": ["dep:winit"], "net": []}}
        self.assertTrue(ish.has_integration_tests(packages["rinch-words"]))
        cc.check_canaries(packages)
        # `muda/x` turns on the optional `muda`'s implicit feature.
        packages["rinch-words"]["features"]["desktop"].append("muda/x")
        packages["rinch-words"]["features"]["muda"] = ["dep:muda"]
        packages["rinch-words"]["targets"][1]["required-features"] = ["muda"]
        self.assertTrue(ish.has_integration_tests(packages["rinch-words"]))
        for missing in (["windowing", "net"], ["muda/y"]):
            words = packages["rinch-words"]
            words["targets"][1]["required-features"] = missing
            self.assertFalse(ish.has_integration_tests(words), missing)

    def test_canaries_in_one_shard_fail(self):
        # `view` is in integration-1 with rinch-core: integration-2 has none.
        with unittest.mock.patch.object(cc, "CANARIES", ("rinch-core", "view")):
            with self.assertRaisesRegex(ValueError, "in integration-2"):
                cc.check_canaries(self.packages())


# A landing.yml of the made-up workspace: its feature-gated shards, and a
# shard whose lines are not read (a target shard).
def landing(gated=None, gated_2=None, extra=()):
    gated = gated if gated is not None else (
        "# rinch's sets; a comment may hold a `;` or an `&&`\n"
        "cargo test -p view --no-default-features --features a,b\n"
        "X_MODE=tokio cargo test -p view --features c --lib -- dialogs:: file_dialog\n")
    gated_2 = gated_2 if gated_2 is not None else (
        "cargo test -p core --features serde,markdown\n"
        "cargo test -p dom --no-default-features \\\n  --test it\n")
    include = [{"shard": "unit", "run": "cargo test --workspace --lib --bins\n"},
               {"shard": "feature-gated", "run": gated},
               {"shard": "feature-gated-2", "run": gated_2}, *extra]
    return {"jobs": {"test": {"strategy": {"matrix": {"include": include}}}}}


VIEW_A = "cargo test -p view --no-default-features --features a,b"
VIEW_C = "X_MODE=tokio cargo test -p view --features c --lib -- dialogs:: file_dialog"
CORE = "cargo test -p core --features serde,markdown"
DOM = "cargo test -p dom --no-default-features --test it"


class FeatureGated(Fixture):
    """The feature-gated shards run landing.yml's own lines (#3402)."""

    def setUp(self):
        super().setUp()
        self.lines = cc.feature_gated_lines(landing())

    def run_shard(self, shard, *paths, changed=frozenset()):
        return cc.feature_gated_commands(self.select(*paths), self.lines, shard, changed)[0]

    def test_the_lines_are_landing_ymls(self):
        self.assertEqual(self.lines, {
            "feature-gated": [("view", VIEW_A), ("view", VIEW_C)],
            "feature-gated-2": [("core", CORE), ("dom", DOM)],
        })

    def test_a_change_runs_its_packages_feature_sets(self):
        # The #3402 case: a change to `core`'s code runs `core`'s
        # `serde,markdown` line, where the target shards test its defaults.
        self.assertEqual(self.run_shard("feature-gated-2", "crates/core/src/markdown.rs"),
                         [CORE, DOM])
        self.assertEqual(self.run_shard("feature-gated", "crates/core/src/markdown.rs"),
                         [VIEW_A, VIEW_C])

    def test_a_line_runs_only_for_its_selected_package(self):
        # `dom` changed: `dom` and its dependents, never `core`, run.
        self.assertEqual(self.run_shard("feature-gated-2", "crates/dom/src/x.rs"), [DOM])
        self.assertEqual(self.run_shard("feature-gated", "examples/demo/src/main.rs"), [])

    def test_nothing_selected_runs_nothing(self):
        for shard in cc.FEATURE_GATED_SHARDS:
            self.assertEqual(self.run_shard(shard, "docs/x.md"), [])

    def test_the_whole_workspace_runs_the_landing_shards(self):
        for shard in cc.FEATURE_GATED_SHARDS:
            self.assertEqual(self.run_shard(shard, "Cargo.lock"),
                             [c for _, c in self.lines[shard]], shard)

    def test_the_commands_run_as_landing_yml_wrote_them(self):
        # The prefix stays in front of `cargo`, and the filters after `--`.
        env, *rest = cc.shlex.split(VIEW_C)
        self.assertEqual(env, "X_MODE=tokio")
        self.assertEqual(rest[-3:], ["--", "dialogs::", "file_dialog"])

    def test_a_line_the_pr_adds_or_changes_runs_unselected(self):
        base = landing(gated_2="cargo test -p core --features serde\n" + DOM + "\n")
        changed = cc.changed_lines(self.lines, base)
        self.assertEqual(changed, {("feature-gated-2", CORE)})
        self.assertEqual(self.run_shard("feature-gated-2", "docs/x.md", changed=changed), [CORE])
        self.assertEqual(self.run_shard("feature-gated", "docs/x.md", changed=changed), [])
        # A line moved to the other shard is new there.
        moved = landing(gated=VIEW_A + "\n" + CORE + "\n", gated_2=DOM + "\n")
        self.assertIn(("feature-gated", CORE), cc.changed_lines(cc.feature_gated_lines(moved),
                                                                landing()))

    def test_an_absent_or_unreadable_base_makes_every_line_new(self):
        every = {(s, c) for s, e in self.lines.items() for _, c in e}
        self.assertEqual(cc.changed_lines(self.lines, None), every)
        unreadable = landing(gated="export X=1\n" + VIEW_A + "\n")
        self.assertEqual(cc.changed_lines(self.lines, unreadable), every)
        self.assertEqual(cc.changed_lines(self.lines, landing()), set())

    def test_a_shard_list_out_of_step_is_refused(self):
        third = {"shard": "feature-gated-3", "run": CORE + "\n"}
        with self.assertRaises(ValueError):
            cc.feature_gated_lines(landing(extra=[third]))
        with self.assertRaises(ValueError):
            cc.feature_gated_lines(landing(gated="# no lines left\n"))

    def test_a_line_the_job_cannot_copy_is_refused(self):
        for run in ("export X=1\n" + VIEW_A, "cd crates && " + VIEW_A,
                    VIEW_A + " || true", "cargo nextest run -p view"):
            with self.assertRaises(SystemExit, msg=run):
                cc.feature_gated_lines(landing(gated=run + "\n"))
        for run in ("X=$(true) cargo test -p view", "cargo test -p 'view$x'",
                    "cargo test --workspace",
                    "cargo test -p view -- 'x*'", "cargo test -p view -- $FILTER",
                    "cargo test -p view | tee log", "cargo test -p view > log"):
            with self.assertRaises((ValueError, SystemExit), msg=run):
                cc.feature_gated_lines(landing(gated=run + "\n"))

    def test_target_commands_refuse_a_feature_gated_shard(self):
        with self.assertRaises(ValueError):
            cc.commands({"core"}, self.ws, "feature-gated")


class Main(Fixture):
    """`main` wires the feature-gated shards: the head's file, the base's."""

    def main(self, shard, paths, head, base, meta=None):
        import contextlib
        import io
        import json
        import tempfile
        with tempfile.TemporaryDirectory() as tmp:
            path = os.path.join(tmp, "landing.yml")
            with open(path, "w", encoding="utf-8") as f:
                json.dump(head, f)  # JSON is YAML
            out, err = io.StringIO(), io.StringIO()
            with unittest.mock.patch.dict(os.environ, {"GITHUB_OUTPUT": "",
                                                       "GITHUB_STEP_SUMMARY": ""}), \
                    unittest.mock.patch.object(cc, "changed_paths", return_value=paths), \
                    unittest.mock.patch.object(cc, "load_metadata",
                                               return_value=meta or metadata()), \
                    unittest.mock.patch.object(cc, "tracked_paths", return_value=tracked()), \
                    unittest.mock.patch.object(cc.Workspace, "_sources",
                                               lambda ws, n, d: sources_of(SOURCES)(n, d)), \
                    unittest.mock.patch.object(cc, "landing_at", return_value=base), \
                    contextlib.redirect_stdout(out), contextlib.redirect_stderr(err):
                cc.main(["--base", "B", "--head", "H", "--shard", shard, "--landing", path])
        return out.getvalue()

    def test_a_baked_checkout_path_fails_the_job(self):
        baked = {"core": {"crates/core/src/lib.rs": 'env!("CARGO_MANIFEST_DIR")'}}
        with unittest.mock.patch.dict(SOURCES, baked), self.assertRaises(SystemExit):
            self.main("unit", ["docs/x.md"], landing(), landing())

    def test_a_selected_package_runs_its_line(self):
        out = self.main("feature-gated-2", ["crates/dom/src/x.rs"], landing(), landing())
        self.assertEqual(out, f"run=true\ncommands<<EOF\n{DOM}\nEOF\n")

    def test_nothing_to_run_passes(self):
        out = self.main("feature-gated", ["docs/x.md"], landing(), landing())
        self.assertEqual(out, "run=false\ncommands<<EOF\nEOF\n")

    def test_a_canary_without_integration_tests_fails_every_shard(self):
        # On a PR that changes only CI files, and on one that changes nothing
        # the canaries are for: the check does not wait for the canaries to be
        # selected.
        meta = metadata()
        for pkg in meta["packages"]:
            if pkg["name"] == "rinch-words":
                pkg["targets"] = [t for t in pkg["targets"] if "test" not in t["kind"]]
        for shard in cc.SHARDS:
            for paths in ([".github/workflows/ci.yml"], ["docs/x.md"]):
                with self.assertRaisesRegex(ValueError, "no integration tests", msg=shard):
                    self.main(shard, paths, landing(), landing(), meta=meta)

    def test_a_line_naming_no_member_is_refused(self):
        stale = landing(gated_2=CORE + "\ncargo test -p gone --features x\n")
        with self.assertRaises(ValueError):
            self.main("feature-gated-2", ["docs/x.md"], stale, landing())


class TheRealWorkflow(unittest.TestCase):
    """The workflow calls the script with the shards it knows, and the real
    landing.yml is one the script can read."""

    def read(self, name):
        here = os.path.dirname(os.path.abspath(__file__))
        with open(os.path.join(here, "..", "workflows", name), encoding="utf-8") as f:
            return f.read()

    def test_ci_yml_runs_every_shard(self):
        ci = cc.yaml.safe_load(self.read("ci.yml"))
        job = ci["jobs"]["test-changed"]
        self.assertEqual(job["strategy"]["matrix"]["shard"], list(cc.SHARDS))
        self.assertIn("changed_crates.py", self.read("ci.yml"))

    def test_the_real_landing_yml_is_read(self):
        lines = cc.feature_gated_lines(cc.yaml.safe_load(self.read("landing.yml")))
        self.assertEqual(sorted(lines), sorted(cc.FEATURE_GATED_SHARDS))
        # #3402's case, as a positive control: rinch-editor-core's Markdown
        # tests are behind a feature its landing line turns on, so the per-PR
        # copy must carry it.
        editor_core = [c for _, e in lines.items() for p, c in e if p == "rinch-editor-core"]
        self.assertTrue(any("markdown" in c for c in editor_core), editor_core)


if __name__ == "__main__":
    unittest.main()
