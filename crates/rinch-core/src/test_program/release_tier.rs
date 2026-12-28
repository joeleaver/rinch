//! The counts in the release tier's `test-gpu (lavapipe)` job
//! (`.github/workflows/release.yml`), checked without a GPU.
//!
//! That job runs the `#[ignore]`d GPU tests through lines of the form
//! `run <count> -p <package> … --test it -- --ignored <filter>`, and fails when
//! a line passes any other number of tests. It runs only after a promotion, so
//! until this check a pull request that added a GPU test without changing the
//! count merged green and broke the next release run.
//!
//! The check is exact and needs no adapter: which tests a line runs is decided
//! by libtest's own filters, and `--list` prints that selection without running
//! it. So each test program named by a `run` line lists itself with that line's
//! arguments ([`assert_release_tier_counts`]).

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
const BUILDS: [&str; 5] = [
    "-p rinch --features gpu,video --lib",
    "-p rinch --features gpu,video,surface-worker --lib",
    "-p rinch --features gpu,video --test main_thread",
    "-p rinch --features gpu,video --test it",
    "-p rinch-dom --no-default-features --test it",
];

/// Every `run` line of the release workflow for the calling test program
/// states the number of tests this program selects for it.
///
/// `build` is the line's cargo arguments (`"-p rinch --features gpu,video
/// --lib"`). The caller must be that program, compiled with the same GPU tests
/// as that build: put it under the `cfg` the tests themselves have.
///
/// `workflow` is the workflow file, relative to the package's directory. Pass
/// `env!("CARGO_MANIFEST_DIR")` for `manifest_dir`; the variable `cargo test`
/// sets is preferred to it, as in
/// [`assert_every_file_is_a_module`](super::assert_every_file_is_a_module).
///
/// # Panics
///
/// On a line with another count than the program selects, no line at all for
/// `build`, or a `run` line this check cannot read or that names a build
/// nothing checks.
pub fn assert_release_tier_counts(manifest_dir: &str, workflow: &str, build: &str) {
    let path = std::env::var_os("CARGO_MANIFEST_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(manifest_dir))
        .join(workflow);
    let text = std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
    let problems = check(&text, build, list_self);
    assert!(
        problems.is_empty(),
        "{} does not match this test program ({build}):\n{}",
        path.display(),
        problems.join("\n")
    );
}

/// How many tests this very program selects for `args`.
fn list_self(args: &[String]) -> usize {
    let exe = std::env::current_exe().expect("this test program's path");
    let out = Command::new(exe)
        .args(args)
        .arg("--list")
        .output()
        .expect("run this test program with --list");
    assert!(
        out.status.success(),
        "`--list` failed for {args:?}:\n{}",
        String::from_utf8_lossy(&out.stderr)
    );
    count_listed(&String::from_utf8_lossy(&out.stdout))
}

/// The tests in libtest's `--list` output, one `<name>: test` line each.
fn count_listed(listing: &str) -> usize {
    listing.lines().filter(|l| l.ends_with(": test")).count()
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
            problems.push(format!(
                "`run {} {cargo} -- {}` runs {selected} tests: write `run {selected}`",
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

    /// This program's own listing: the filter, `--skip` and `--ignored` are
    /// libtest's, so what is listed is what the same arguments run.
    #[test]
    fn a_program_lists_what_its_filters_select() {
        let args = |s: &str| s.split(' ').map(str::to_string).collect::<Vec<_>>();
        let here = "test_program::release_tier::tests::";
        assert_eq!(list_self(&args(here)), 7);
        assert_eq!(
            list_self(&args(&format!("{here} --skip right_counts_pass"))),
            6
        );
        assert_eq!(list_self(&args(&format!("--ignored {here}"))), 0);
    }
}
