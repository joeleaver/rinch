//! The probe app these tests run, and the X tools they ask about its window.

use std::io::{BufRead, BufReader, Write};
use std::path::PathBuf;
use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};
use std::time::{Duration, Instant};

pub(super) const TITLE: &str = "rinch-geom-probe";

pub(super) fn probe_binary() -> PathBuf {
    let exe = std::env::current_exe().expect("this test binary's own path");
    let profile_dir = exe
        .parent()
        .and_then(|deps| deps.parent())
        .expect("a test binary lives in <target>/<profile>/deps/");
    // A `build.build-dir` of its own holds the test binary but not the probe.
    let target = std::env::var_os("CARGO_TARGET_DIR").map_or_else(
        || PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../target"),
        PathBuf::from,
    );
    let profile = profile_dir
        .file_name()
        .expect("the profile directory has a name");
    let candidates = [profile_dir.to_path_buf(), target.join(profile)]
        .map(|dir| dir.join("examples").join("hide_show_geometry"));
    candidates
        .iter()
        .find(|probe| probe.is_file())
        .cloned()
        .unwrap_or_else(|| {
            panic!(
                "probe not found at {candidates:?} — build it first:\n  \
                 cargo build -p rinch --example hide_show_geometry"
            )
        })
}

pub(super) struct Probe {
    pub(super) child: Child,
    pub(super) stdin: ChildStdin,
    pub(super) stdout: BufReader<ChildStdout>,
}

impl Probe {
    pub(super) fn spawn(envs: &[(&str, &str)]) -> Self {
        let mut cmd = Command::new(probe_binary());
        cmd.stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .env("RINCH_RENDERER", "software")
            // Logical = physical unless a test says otherwise, so the
            // expected numbers are the ones written.
            .env("WINIT_X11_SCALE_FACTOR", "1");
        for (k, v) in envs {
            cmd.env(k, v);
        }
        let mut child = cmd.spawn().expect("spawn the probe");
        let stdin = child.stdin.take().unwrap();
        let stdout = BufReader::new(child.stdout.take().unwrap());
        Probe {
            child,
            stdin,
            stdout,
        }
    }

    /// [`Self::spawn`], with the probe's stderr written to `log`.
    pub(super) fn spawn_logging(envs: &[(&str, &str)], log: &std::path::Path) -> Self {
        let file = std::fs::File::create(log).expect("create the probe's log");
        let mut cmd = Command::new(probe_binary());
        cmd.stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(file)
            .env("RINCH_RENDERER", "software")
            .env("WINIT_X11_SCALE_FACTOR", "1");
        for (k, v) in envs {
            cmd.env(k, v);
        }
        let mut child = cmd.spawn().expect("spawn the probe");
        let stdin = child.stdin.take().unwrap();
        let stdout = BufReader::new(child.stdout.take().unwrap());
        Probe {
            child,
            stdin,
            stdout,
        }
    }

    pub(super) fn send(&mut self, line: &str) {
        writeln!(self.stdin, "{line}").unwrap();
        self.stdin.flush().unwrap();
    }

    /// `current_window_position` and `current_window_size`, as the probe
    /// prints them.
    pub(super) fn geom(&mut self) -> Vec<f64> {
        self.send("geom");
        let mut line = String::new();
        loop {
            line.clear();
            assert!(
                self.stdout.read_line(&mut line).unwrap() > 0,
                "probe exited"
            );
            if let Some(rest) = line.trim().strip_prefix("geom ") {
                return rest.split(' ').map(|w| w.parse().unwrap()).collect();
            }
        }
    }
}

impl Drop for Probe {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

pub(super) fn run(cmd: &str, args: &[&str]) -> String {
    let out = Command::new(cmd)
        .args(args)
        .output()
        .unwrap_or_else(|e| panic!("run {cmd}: {e}"));
    let mut text = String::from_utf8_lossy(&out.stdout).into_owned();
    text.push_str(&String::from_utf8_lossy(&out.stderr));
    text
}

/// The probe's mapped window, waiting for it to appear.
pub(super) fn visible_window() -> Option<String> {
    run("xdotool", &["search", "--onlyvisible", "--name", TITLE])
        .lines()
        .next()
        .map(str::to_string)
}

pub(super) fn wait_for<T>(what: &str, mut f: impl FnMut() -> Option<T>) -> T {
    let deadline = Instant::now() + Duration::from_secs(20);
    loop {
        if let Some(v) = f() {
            return v;
        }
        assert!(Instant::now() < deadline, "timed out waiting for {what}");
        std::thread::sleep(Duration::from_millis(100));
    }
}

/// `(x, y, width, height)` of a window, from `xwininfo`.
pub(super) fn geometry(wid: &str) -> (i32, i32, i32, i32) {
    let info = run("xwininfo", &["-id", wid]);
    let field = |name: &str| -> i32 {
        info.lines()
            .find_map(|l| l.trim().strip_prefix(name))
            .unwrap_or_else(|| panic!("no `{name}` in xwininfo:\n{info}"))
            .trim()
            .parse()
            .unwrap()
    };
    (
        field("Absolute upper-left X:"),
        field("Absolute upper-left Y:"),
        field("Width:"),
        field("Height:"),
    )
}

/// Wait until the window reports `want`.
pub(super) fn settle(wid: &str, want: (i32, i32, i32, i32)) -> (i32, i32, i32, i32) {
    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        let got = geometry(wid);
        if got == want || Instant::now() > deadline {
            return got;
        }
        std::thread::sleep(Duration::from_millis(100));
    }
}

/// Hide, wait until no window is mapped, show, and return the new window.
pub(super) fn hide_and_show(probe: &mut Probe) -> String {
    probe.send("hide");
    wait_for("the window to go", || {
        visible_window().is_none().then_some(())
    });
    probe.send("show");
    wait_for("the window to come back", visible_window)
}

pub(super) fn moved_and_resized_comes_back(envs: &[(&str, &str)]) -> (Probe, String) {
    moved_and_resized_comes_back_at(envs, (220, 224, 560, 280), (300, 378, 700, 200))
}

/// Start (expecting `start`, physical), move and resize to `to` (physical)
/// from outside, hide, show, and expect `to` again. Returns the probe (alive)
/// and the re-shown window.
pub(super) fn moved_and_resized_comes_back_at(
    envs: &[(&str, &str)],
    start: (i32, i32, i32, i32),
    to: (i32, i32, i32, i32),
) -> (Probe, String) {
    let mut probe = Probe::spawn(envs);
    let wid = wait_for("the probe's window", visible_window);
    // Positive control: the window starts where WindowProps put it.
    assert_eq!(settle(&wid, start), start);

    // The user moves and resizes it.
    let (x, y, w, h) = to;
    run(
        "xdotool",
        &["windowmove", &wid, &x.to_string(), &y.to_string()],
    );
    run(
        "xdotool",
        &["windowsize", &wid, &w.to_string(), &h.to_string()],
    );
    assert_eq!(
        settle(&wid, to),
        to,
        "positive control: the move and resize reached the window"
    );
    std::thread::sleep(Duration::from_millis(300));

    let shown = hide_and_show(&mut probe);
    assert_eq!(
        settle(&shown, to),
        to,
        "the re-shown window is back where it was hidden, at its size"
    );
    (probe, shown)
}
