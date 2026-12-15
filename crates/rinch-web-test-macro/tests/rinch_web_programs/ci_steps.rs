//! The `cargo test -p rinch-web --target wasm32-unknown-unknown` lines of
//! `test-wasm`'s steps ([`STEPS_FILE`]): which programs, features and test names
//! each one runs, and in which browser.

use std::collections::{BTreeMap, BTreeSet};

/// The composite action holding the steps of landing.yml's `test-wasm` job
/// (#3448), relative to the repository root.
pub const STEPS_FILE: &str = ".github/actions/test-wasm/action.yml";

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Browser {
    Chrome,
    Firefox,
}

pub const BROWSERS: [Browser; 2] = [Browser::Chrome, Browser::Firefox];

#[derive(Debug)]
pub struct Step {
    /// 1-based line of [`STEPS_FILE`] the command starts on.
    pub line: usize,
    pub browser: Browser,
    /// `--test` programs; empty is every program.
    pub programs: Vec<String>,
    /// rinch-web's own features as cargo resolves them, defaults included.
    pub features: BTreeSet<String>,
    filter: Option<String>,
    skips: Vec<String>,
    exact: bool,
    /// `-- --ignored`: only ignored tests.
    ignored_only: bool,
}

impl Step {
    /// Whether this step runs the test `path` (as the runner names it) of
    /// `program`, ignored tests aside.
    pub fn runs(&self, program: &str, path: &str) -> bool {
        let matches = |pattern: &str| {
            if self.exact {
                path == pattern
            } else {
                path.contains(pattern)
            }
        };
        (self.programs.is_empty() || self.programs.iter().any(|p| p == program))
            && self.filter.as_deref().is_none_or(matches)
            && !self.skips.iter().any(|s| matches(s))
            && !self.ignored_only
    }
}

/// rinch-web's `[features]`, and what each turns on of the others.
pub struct Features {
    table: BTreeMap<String, Vec<String>>,
}

impl Features {
    pub fn from_manifest(manifest: &str) -> Features {
        let manifest: toml::Table = manifest.parse().unwrap();
        let table = manifest["features"]
            .as_table()
            .unwrap()
            .iter()
            .map(|(name, list)| {
                let list = list.as_array().unwrap().iter();
                let list = list.map(|f| f.as_str().unwrap().to_owned()).collect();
                (name.clone(), list)
            })
            .collect();
        Features { table }
    }

    /// `requested` and every rinch-web feature it turns on.
    fn resolve(&self, requested: impl IntoIterator<Item = String>) -> BTreeSet<String> {
        let mut on = BTreeSet::new();
        let mut queue: Vec<String> = requested.into_iter().collect();
        while let Some(feature) = queue.pop() {
            let known = self.table.get(&feature);
            assert!(known.is_some(), "rinch-web has no feature `{feature}`");
            if on.insert(feature.clone()) {
                // `dep:x` and `crate/feature` are other crates' business.
                let own = known.unwrap().iter().filter(|f| !f.contains([':', '/']));
                queue.extend(own.cloned());
            }
        }
        on.remove("default");
        on
    }
}

/// Every rinch-web wasm test command in `ci_yml`. Panics on a command it
/// cannot read, so a new way of writing one is taught here rather than
/// silently counted as running nothing (or everything).
pub fn rinch_web_steps(ci_yml: &str, features: &Features) -> Vec<Step> {
    let mut steps = Vec::new();
    let mut step_name = String::new();
    let mut lines = ci_yml.lines().enumerate().peekable();
    while let Some((index, line)) = lines.next() {
        let trimmed = line.trim();
        if trimmed.starts_with('#') {
            continue;
        }
        if let Some(name) = trimmed.strip_prefix("- name:") {
            step_name = name.trim().to_owned();
        }
        let mut command = trimmed.to_owned();
        while command.ends_with('\\') {
            command.pop();
            let Some((_, next)) = lines.next() else { break };
            command.push(' ');
            command.push_str(next.trim());
        }
        if let Some(step) = parse(&command, index + 1, &step_name, features) {
            steps.push(step);
        }
    }
    steps
}

fn parse(command: &str, line: usize, step_name: &str, features: &Features) -> Option<Step> {
    // The command itself, not what its output is piped to or what follows it.
    let command = command
        .split(['|', ';', '&'])
        .next()
        .unwrap()
        .trim_end_matches(" 2>");
    let words: Vec<&str> = command.split_whitespace().collect();
    let start = words.windows(2).position(|w| w == ["cargo", "test"])?;
    let args = &words[start + 2..];
    let is_rinch_web = args.windows(2).any(|w| w == ["-p", "rinch-web"]);
    let is_wasm = args
        .windows(2)
        .any(|w| w == ["--target", "wasm32-unknown-unknown"]);
    if !is_rinch_web || !is_wasm {
        return None;
    }
    let browser = if step_name.contains("Firefox") {
        Browser::Firefox
    } else if step_name.contains("Chrome") {
        Browser::Chrome
    } else {
        panic!(
            "{STEPS_FILE}:{line}: a rinch-web wasm step whose name names no browser: `{step_name}`"
        )
    };
    let mut step = Step {
        line,
        browser,
        programs: Vec::new(),
        features: BTreeSet::new(),
        filter: None,
        skips: Vec::new(),
        exact: false,
        ignored_only: false,
    };
    let mut requested = vec!["default".to_owned()];
    let mut harness = false;
    let mut args = args.iter().copied();
    while let Some(arg) = args.next() {
        let mut value = || {
            args.next()
                .unwrap_or_else(|| panic!("{STEPS_FILE}:{line}: `{arg}` with no value"))
        };
        assert!(
            !arg.contains('$'),
            "{STEPS_FILE}:{line}: `{arg}` is not known until the step runs"
        );
        match (harness, arg) {
            (false, "--") => harness = true,
            (false, "-p" | "--target") => {
                value();
            }
            (false, "--no-fail-fast") => {}
            (false, "--no-default-features") => requested.retain(|f| f != "default"),
            (false, "--all-features") => requested.extend(features.table.keys().cloned()),
            (false, "--features" | "-F") => {
                requested.extend(value().split(',').map(str::to_owned));
            }
            (false, "--test") => step.programs.push(value().to_owned()),
            (true, "--nocapture" | "--include-ignored") => {}
            (true, "--format") => {
                value();
            }
            (true, "--exact") => step.exact = true,
            (true, "--ignored") => step.ignored_only = true,
            (true, "--skip") => step.skips.push(value().to_owned()),
            (_, filter) if !filter.starts_with('-') && step.filter.is_none() => {
                step.filter = Some(filter.to_owned());
            }
            _ => panic!("{STEPS_FILE}:{line}: `{arg}` is not understood here: teach ci_steps.rs"),
        }
    }
    step.features = features.resolve(requested);
    Some(step)
}

/// Whether `cfg` holds in a wasm test build of rinch-web with `features`.
pub fn holds(cfg: &syn::Meta, features: &BTreeSet<String>) -> bool {
    let name = |path: &syn::Path| path.get_ident().map(|i| i.to_string()).unwrap_or_default();
    match cfg {
        syn::Meta::Path(path) => match name(path).as_str() {
            "test" | "debug_assertions" => true,
            other => panic!("`cfg({other})` is not understood here: teach ci_steps.rs"),
        },
        syn::Meta::NameValue(pair) => {
            let syn::Expr::Lit(syn::ExprLit {
                lit: syn::Lit::Str(value),
                ..
            }) = &pair.value
            else {
                panic!("a `cfg` value that is not a string");
            };
            let value = value.value();
            match name(&pair.path).as_str() {
                "feature" => features.contains(&value),
                "target_arch" => value == "wasm32",
                "target_family" => value == "wasm",
                "target_os" => value == "unknown",
                other => panic!("`cfg({other} = …)` is not understood here: teach ci_steps.rs"),
            }
        }
        syn::Meta::List(list) => {
            let inner = list
                .parse_args_with(
                    syn::punctuated::Punctuated::<syn::Meta, syn::Token![,]>::parse_terminated,
                )
                .unwrap();
            let mut each = inner.iter().map(|m| holds(m, features));
            match name(&list.path).as_str() {
                "all" => each.all(|b| b),
                "any" => each.any(|b| b),
                "not" => {
                    assert_eq!(inner.len(), 1, "`not` takes one predicate");
                    !each.next().unwrap()
                }
                other => panic!("`cfg({other}(…))` is not understood here: teach ci_steps.rs"),
            }
        }
    }
}
