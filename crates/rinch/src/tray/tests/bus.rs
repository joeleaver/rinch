//! A private `dbus-daemon`, and this test binary run again on it.

use std::io::{BufRead, BufReader};
use std::process::{Child, Command, Stdio};

/// A `dbus-daemon` of its own with nothing on it, killed on drop.
pub(super) struct PrivateBus {
    child: Child,
    pub(super) address: String,
    dir: std::path::PathBuf,
}

impl Drop for PrivateBus {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

impl PrivateBus {
    /// `None` when the host has no `dbus-daemon` (said on stderr).
    pub(super) fn start(tag: &str) -> Option<Self> {
        let dir = std::env::temp_dir().join(format!("rinch-2474-bus-{}-{tag}", std::process::id()));
        std::fs::create_dir_all(&dir).ok()?;
        let config = dir.join("bus.conf");
        std::fs::write(
            &config,
            format!(
                "<!DOCTYPE busconfig PUBLIC \"-//freedesktop//DTD D-Bus Bus Configuration 1.0//EN\" \
                 \"http://www.freedesktop.org/standards/dbus/1.0/busconfig.dtd\">\
                 <busconfig><type>session</type>\
                 <listen>unix:path={}/bus</listen>\
                 <auth>EXTERNAL</auth>\
                 <policy context=\"default\"><allow send_destination=\"*\" eavesdrop=\"true\"/>\
                 <allow eavesdrop=\"true\"/><allow own=\"*\"/></policy></busconfig>",
                dir.display()
            ),
        )
        .ok()?;
        let mut child = match Command::new("dbus-daemon")
            .arg(format!("--config-file={}", config.display()))
            .args(["--nofork", "--print-address"])
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
        {
            Ok(c) => c,
            Err(e) => {
                eprintln!("SKIPPED: no dbus-daemon on this host ({e})");
                return None;
            }
        };
        let mut line = String::new();
        BufReader::new(child.stdout.take()?)
            .read_line(&mut line)
            .ok()?;
        Some(Self {
            child,
            address: line.trim().to_string(),
            dir,
        })
    }
}

/// Run the test `tray::tests::{test}` in a child process on `bus`, with `mode`
/// in `RINCH_2474_CHILD` and `desktop` in `XDG_CURRENT_DESKTOP`; returns its
/// stderr, after asserting it succeeded.
pub(super) fn run_child(test: &str, mode: &str, desktop: &str, bus: &PrivateBus) -> String {
    let out = Command::new(std::env::current_exe().unwrap())
        .args([
            "--exact",
            &format!("tray::tests::{test}"),
            "--nocapture",
            "--test-threads=1",
        ])
        .env("RINCH_2474_CHILD", mode)
        .env("XDG_CURRENT_DESKTOP", desktop)
        .env("DBUS_SESSION_BUS_ADDRESS", &bus.address)
        .stdin(Stdio::null())
        .output()
        .expect("the test binary re-runs itself");
    let stderr = String::from_utf8_lossy(&out.stderr).into_owned();
    assert!(
        out.status.success(),
        "child {mode} failed:\n{}\n{stderr}",
        String::from_utf8_lossy(&out.stdout)
    );
    stderr
}
