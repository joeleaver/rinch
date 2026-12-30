//! The counts in the release tier's `test-gpu (lavapipe)` and `vp8-bindings`
//! jobs (`.github/workflows/release.yml`), checked without a GPU.
//!
//! Those jobs run the `#[ignore]`d GPU tests, and rinch-rtc's VP8 tests,
//! through lines of the form
//! `run <count> -p <package> … --test it -- --ignored <filter>`, and fail when
//! a line passes any other number of tests. They run only after a promotion, so
//! until this check a pull request that added a GPU test without changing the
//! count merged green and broke the next release run.
//!
//! The check is exact and needs no adapter: which tests a line runs is decided
//! by libtest's own filters, and `--list` prints that selection without running
//! it. So each test program named by a `run` line lists itself with that line's
//! arguments ([`assert_release_tier_counts`]).
//!
//! A GPU test that no line selects changes no count, and would run nowhere:
//! [`assert_release_tier_runs_gpu_tests`] finds those (#3899).

use std::collections::BTreeSet;
use std::path::PathBuf;
use std::process::Command;

/// One `run <count> <cargo test args…> -- <test program args…>` line.
#[derive(Debug, PartialEq, Eq)]
struct RunLine {
    count: usize,
    /// The words before `--`: the package, its features and the target.
    cargo: Vec<String>,
    /// The words after it: libtest's filters.
    program: Vec<String>,
}

/// The build each checked test program has in the job. A `run` line for any
/// other build has no test that checks its count, so it fails every check
/// until the program makes one and is added here.
const BUILDS: [&str; 6] = [
    "-p rinch --features gpu,video --lib",
    "-p rinch --features gpu,video,surface-worker --lib",
    "-p rinch --features gpu,video --test main_thread",
    "-p rinch --features gpu,video --test it",
    "-p rinch-dom --no-default-features --test it",
    "-p rinch-rtc --features media-cisco-openh264,media-vp8 --lib",
];

/// Every `run` line of the release workflow for the calling test program
/// states the number of tests this program selects for it.
///
/// `build` is the line's cargo arguments (`"-p rinch --features gpu,video
/// --lib"`). The caller must be that program, compiled with the same tests
/// for the line's filters as that build: put it under the `cfg` the tests themselves have.
///
/// `workflow` is the workflow file, relative to the package's directory. Pass
/// `"."` for `manifest_dir`; the variable `cargo test` sets is preferred to
/// it, as in
/// [`assert_every_file_is_a_module`](super::assert_every_file_is_a_module).
///
/// # Panics
///
/// On a line with another count than the program selects, no line at all for
/// `build`, or a `run` line this check cannot read or that names a build
/// nothing checks.
pub fn assert_release_tier_counts(manifest_dir: &str, workflow: &str, build: &str) {
    let (path, text) = read_workflow(manifest_dir, workflow);
    let problems = check(&text, build, |args| list_self(args).len());
    assert!(
        problems.is_empty(),
        "{} does not match this test program ({build}):\n{}",
        path.display(),
        problems.join("\n")
    );
}

/// Every GPU test of the calling test program is run by a `run` line of the
/// release workflow, or is named in `left_out`.
///
/// Nothing but those lines runs an `#[ignore]`d test, so one they all miss is
/// never run anywhere, and changes no count that
/// [`assert_release_tier_counts`] would see. A GPU test is an `#[ignore]`d one
/// with `gpu` in its path or `GPU` in its reason (`#[ignore = "needs a GPU
/// adapter"]`).
///
/// `builds` are the cargo arguments of all the lines that run this program,
/// `manifest_dir` and `workflow` are as for [`assert_release_tier_counts`].
/// `left_out` has the full names of the tests the job is not to run: probes
/// that only print, and tests that need more than an adapter.
///
/// # Panics
///
/// On a GPU test no line runs, a name in `left_out` that is no such test
/// (gone, or run by a line after all), or a program without any GPU test.
pub fn assert_release_tier_runs_gpu_tests(
    manifest_dir: &str,
    workflow: &str,
    builds: &[&str],
    left_out: &[&str],
) {
    let (path, text) = read_workflow(manifest_dir, workflow);
    let problems = check_gpu_tests(&text, builds, &ignored_tests(), left_out, list_self);
    assert!(
        problems.is_empty(),
        "{} does not run every GPU test of this program:\n{}",
        path.display(),
        problems.join("\n")
    );
}

/// The workflow's path and text.
fn read_workflow(manifest_dir: &str, workflow: &str) -> (PathBuf, String) {
    let path = std::env::var_os("CARGO_MANIFEST_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(manifest_dir))
        .join(workflow);
    let text = std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
    (path, text)
}

/// What this very program prints for `args`.
fn run_self(args: &[String]) -> String {
    let exe = std::env::current_exe().expect("this test program's path");
    let out = Command::new(exe)
        .args(args)
        .output()
        .expect("run this test program");
    assert!(
        out.status.success(),
        "this test program failed for {args:?}:\n{}",
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8_lossy(&out.stdout).into_owned()
}

/// The tests this very program selects for `args`.
fn list_self(args: &[String]) -> Vec<String> {
    let mut args = args.to_vec();
    args.push("--list".into());
    listed(&run_self(&args))
}

/// The tests in libtest's `--list` output, one `<name>: test` line each.
fn listed(listing: &str) -> Vec<String> {
    listing
        .lines()
        .filter_map(|l| l.strip_suffix(": test"))
        .map(str::to_string)
        .collect()
}

/// This program's `#[ignore]`d tests, each with its reason (empty for none).
///
/// `--list` leaves the reasons out. A run without `--ignored` prints them, and
/// one asked for ignored tests alone runs nothing.
fn ignored_tests() -> Vec<(String, String)> {
    let names = list_self(&["--ignored".into()]);
    if names.is_empty() {
        // No names would ask for every test of the program.
        return Vec::new();
    }
    let mut args = vec!["--exact".into(), "--color=never".into()];
    args.extend(names.iter().cloned());
    let tests = ignore_reasons(&run_self(&args));
    assert_eq!(
        tests.len(),
        names.len(),
        "libtest no longer prints `test <name> ... ignored, <reason>` for each ignored test"
    );
    tests
}

/// The `test <name> ... ignored, <reason>` lines of a run.
fn ignore_reasons(output: &str) -> Vec<(String, String)> {
    output
        .lines()
        .filter_map(|l| l.strip_prefix("test ")?.split_once(" ... ignored"))
        .map(|(name, reason)| {
            let name = name.strip_suffix(" - should panic").unwrap_or(name);
            let reason = reason.strip_prefix(", ").unwrap_or(reason);
            (name.to_string(), reason.to_string())
        })
        .collect()
}

/// The check of [`assert_release_tier_runs_gpu_tests`]: one line per problem.
fn check_gpu_tests(
    text: &str,
    builds: &[&str],
    ignored: &[(String, String)],
    left_out: &[&str],
    select: impl Fn(&[String]) -> Vec<String>,
) -> Vec<String> {
    // A line that cannot be read is `check`'s to report.
    let run: BTreeSet<String> = run_lines(text)
        .into_iter()
        .flatten()
        .filter(|line| builds.contains(&line.cargo.join(" ").as_str()))
        .flat_map(|line| select(&line.program))
        .collect();
    let gpu: BTreeSet<&str> = ignored
        .iter()
        .filter(|(name, reason)| name.contains("gpu") || reason.contains("GPU"))
        .map(|(name, _)| name.as_str())
        .collect();
    let mut problems = Vec::new();
    if gpu.is_empty() {
        problems.push("this program has no `#[ignore]`d GPU test: is it the right build?".into());
    }
    for name in &gpu {
        if !run.contains(*name) && !left_out.contains(name) {
            let filter = name.rsplit_once("::").map_or(*name, |(module, _)| module);
            problems.push(format!(
                "`{name}` runs nowhere: add `run <count> {} -- --ignored {filter} \
                 --test-threads=1` to the test-gpu job, or, if it is a probe or needs more \
                 than a GPU adapter, name it in the `left_out` of this check",
                builds.first().unwrap_or(&"<cargo args>")
            ));
        }
    }
    for name in left_out {
        if run.contains(*name) {
            problems.push(format!(
                "`{name}` is run by a line: take it out of `left_out`, or `--skip` it there"
            ));
        } else if !gpu.contains(name) {
            problems.push(format!(
                "`{name}` is no `#[ignore]`d GPU test of this program: take it out of `left_out`"
            ));
        }
    }
    problems
}

/// The check itself: one line per problem in the workflow `text`.
fn check(text: &str, build: &str, select: impl Fn(&[String]) -> usize) -> Vec<String> {
    let mut problems = Vec::new();
    let mut own = 0;
    for line in run_lines(text) {
        let line = match line {
            Ok(line) => line,
            Err(problem) => {
                problems.push(problem);
                continue;
            }
        };
        let cargo = line.cargo.join(" ");
        if !BUILDS.contains(&cargo.as_str()) {
            problems.push(format!(
                "`run {} {cargo} …`: no test checks this build's counts; call \
                 `assert_release_tier_counts` in that program and add it to `BUILDS`",
                line.count
            ));
        }
        if cargo != build {
            continue;
        }
        own += 1;
        let selected = select(&line.program);
        if selected != line.count {
            let change = match selected {
                0 => "correct its filter, or remove the line".to_string(),
                n => format!("write `run {n}`"),
            };
            problems.push(format!(
                "`run {} {cargo} -- {}` runs {selected} tests: {change}",
                line.count,
                line.program.join(" ")
            ));
        }
    }
    if own == 0 {
        problems.push(format!("no `run <count> {build} -- …` line"));
    }
    problems
}

/// The workflow's `run <count> …` commands, `\`-continued lines joined.
///
/// Comments, the `run()` function and YAML's `run:` keys are not commands. Any
/// other line that starts with the word `run` must parse, so that a form this
/// does not know is an error and not a line left unchecked.
fn run_lines(text: &str) -> Vec<Result<RunLine, String>> {
    let mut found = Vec::new();
    let mut lines = text.lines().map(str::trim);
    while let Some(first) = lines.next() {
        if !first.starts_with("run ") {
            continue;
        }
        let mut command = first.to_string();
        while let Some(head) = command.strip_suffix('\\') {
            command = format!("{} {}", head.trim_end(), lines.next().unwrap_or_default());
        }
        found.push(parse(&command).ok_or_else(|| {
            format!(
                "`{command}`: expected `run <count> <cargo args> -- <test args>` in plain words"
            )
        }));
    }
    found
}

fn parse(command: &str) -> Option<RunLine> {
    // A word the shell would expand or unquote is not what libtest is given.
    let plain = |w: &str| {
        w.chars()
            .all(|c| c.is_ascii_alphanumeric() || "-_=:,./".contains(c))
    };
    let words: Vec<String> = command.split_whitespace().map(str::to_string).collect();
    if !words.iter().all(|w| plain(w)) {
        return None;
    }
    let count = words.get(1)?.parse().ok()?;
    let split = words.iter().position(|w| w == "--")?;
    Some(RunLine {
        count,
        cargo: words.get(2..split)?.to_vec(),
        program: words[split + 1..].to_vec(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const LIB: &str = "-p rinch --features gpu,video --lib";
    const IT: &str = "-p rinch --features gpu,video --test it";

    const WORKFLOW: &str = r"
      - name: Run the GPU tests
        run: |
          run() {
            local want=$1; shift
          }
          # run 9 -p rinch --features gpu,video --lib -- --ignored old_
          run 3 -p rinch --features gpu,video --lib -- \
            --ignored gpu_ --skip gpu_probe \
            --skip slow --test-threads=1
          run 2 -p rinch --features gpu,video --test it -- \
            --ignored gpu_a:: --test-threads=1
          run 1 -p rinch --features gpu,video --test it -- --ignored gpu_b::
";

    fn by_filter(args: &[String]) -> usize {
        match args[1].as_str() {
            "gpu_" => 3,
            "gpu_a::" => 2,
            "gpu_b::" => 1,
            other => panic!("{other}"),
        }
    }

    #[test]
    fn right_counts_pass() {
        assert_eq!(check(WORKFLOW, LIB, by_filter), Vec::<String>::new());
        assert_eq!(check(WORKFLOW, IT, by_filter), Vec::<String>::new());
    }

    #[test]
    fn a_line_is_read_whole_with_its_continuations() {
        let lines = run_lines(WORKFLOW);
        assert_eq!(lines.len(), 3);
        let first = lines[0].as_ref().unwrap();
        assert_eq!(first.count, 3);
        assert_eq!(first.cargo.join(" "), LIB);
        assert_eq!(
            first.program.join(" "),
            "--ignored gpu_ --skip gpu_probe --skip slow --test-threads=1"
        );
    }

    /// Too many and too few both fail, each naming its line, and one wrong
    /// line does not hide another.
    #[test]
    fn every_wrong_count_is_reported() {
        let problems = check(WORKFLOW, IT, |args| 3 - by_filter(args));
        assert_eq!(problems.len(), 2, "{problems:?}");
        assert!(problems[0].contains("gpu_a::") && problems[0].contains("write `run 1`"));
        assert!(problems[1].contains("gpu_b::") && problems[1].contains("write `run 2`"));
    }

    #[test]
    fn a_build_nothing_checks_is_reported() {
        let text = "run 1 -p rinch-other --lib -- --ignored gpu_\n".to_string() + WORKFLOW;
        let problems = check(&text, LIB, by_filter);
        assert_eq!(problems.len(), 1, "{problems:?}");
        assert!(problems[0].contains("rinch-other"));
    }

    #[test]
    fn no_line_for_the_program_is_reported() {
        let problems = check("run: |\n", LIB, by_filter);
        assert_eq!(problems, [format!("no `run <count> {LIB} -- …` line")]);
    }

    #[test]
    fn an_unreadable_line_is_reported() {
        for bad in [
            "run $N -p rinch --features gpu,video --lib -- gpu_",
            "run many -p rinch --features gpu,video --lib -- gpu_",
            "run 3 -p rinch --features gpu,video --lib",
            "run 3 -p rinch --features gpu,video --lib -- 'gpu_'",
        ] {
            let text = format!("{bad}\n{WORKFLOW}");
            assert_eq!(check(&text, LIB, by_filter).len(), 1, "{bad}");
        }
    }

    /// A GPU test is known by its path or its reason; each one that no line of
    /// the program's builds runs is named, unless it is left out by name.
    #[test]
    fn a_gpu_test_no_line_runs_is_reported() {
        let ignored = ignore_reasons(
            "\nrunning 5 tests\n\
             test gpu_a::one ... ignored, needs a GPU adapter\n\
             test plain::gpu_two ... ignored\n\
             test plain::three - should panic ... ignored, needs a GPU adapter\n\
             test plain::cost ... ignored, a measurement; needs a GPU adapter\n\
             test plain::timing ... ignored, a timing\n\n\
             test result: ok. 0 passed; 0 failed; 5 ignored; 0 measured\n",
        );
        assert_eq!(ignored.len(), 5, "{ignored:?}");
        let select = |args: &[String]| match args[1].as_str() {
            "gpu_a::" => vec!["gpu_a::one".to_string()],
            _ => Vec::new(),
        };
        let check =
            |left_out: &[&str]| check_gpu_tests(WORKFLOW, &[IT], &ignored, left_out, select);

        let problems = check(&["plain::cost"]);
        assert_eq!(problems.len(), 2, "{problems:?}");
        assert!(problems[0].contains("`plain::gpu_two` runs nowhere"));
        assert!(problems[0].contains(&format!("run <count> {IT} -- --ignored plain ")));
        assert!(problems[1].contains("`plain::three` runs nowhere"));

        let all = ["plain::cost", "plain::gpu_two", "plain::three"];
        assert_eq!(check(&all), Vec::<String>::new());
        // Another build's lines do not count.
        assert_eq!(
            check_gpu_tests(WORKFLOW, &[LIB], &ignored, &all, |_| Vec::new()).len(),
            1
        );
    }

    #[test]
    fn a_stale_left_out_name_is_reported() {
        let ignored = [("gpu_a::one".to_string(), String::new())];
        let select = |_: &[String]| vec!["gpu_a::one".to_string()];
        let problems = check_gpu_tests(
            WORKFLOW,
            &[IT],
            &ignored,
            &["gpu_a::one", "gpu_a::gone"],
            select,
        );
        assert_eq!(problems.len(), 2, "{problems:?}");
        assert!(problems[0].contains("is run by a line"));
        assert!(problems[1].contains("`gpu_a::gone` is no"));
        let problems = check_gpu_tests(WORKFLOW, &[IT], &[], &[], select);
        assert!(problems[0].contains("no `#[ignore]`d GPU test"));
    }

    /// This program's own listing: the filter, `--skip` and `--ignored` are
    /// libtest's, so what is listed is what the same arguments run.
    #[test]
    fn a_program_lists_what_its_filters_select() {
        let args = |s: &str| s.split(' ').map(str::to_string).collect::<Vec<_>>();
        let here = "test_program::release_tier::tests::";
        let count = |s: &str| list_self(&args(s)).len();
        assert_eq!(count(here), 9);
        assert_eq!(count(&format!("{here} --skip right_counts_pass")), 8);
        assert_eq!(count(&format!("--ignored {here}")), 0);
    }
}
