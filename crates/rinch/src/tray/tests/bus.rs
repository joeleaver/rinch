//! This test binary run again on a private `dbus-daemon`
//! ([`PrivateBus`], the shared helper; #3393).

use std::process::{Command, Stdio};

pub(super) use rinch_core::test_dbus::PrivateBus;

/// Run the test `tray::tests::{test}` in a child process on `bus`, with `mode`
/// in `RINCH_2474_CHILD` and `desktop` in `XDG_CURRENT_DESKTOP`; returns its
/// stderr, after asserting it succeeded.
pub(super) fn run_child(test: &str, mode: &str, desktop: &str, bus: &PrivateBus) -> String {
    run_child_with(test, mode, desktop, bus, &[])
}

/// [`run_child`], with each of `env` set (`Some`) or removed (`None`) in the
/// child as well.
pub(super) fn run_child_with(
    test: &str,
    mode: &str,
    desktop: &str,
    bus: &PrivateBus,
    env: &[(&str, Option<&str>)],
) -> String {
    let mut child = Command::new(std::env::current_exe().unwrap());
    for (name, value) in env {
        match value {
            Some(value) => child.env(name, value),
            None => child.env_remove(name),
        };
    }
    let out = child
        .args([
            "--exact",
            &format!("tray::tests::{test}"),
            "--nocapture",
            "--test-threads=1",
        ])
        .env("RINCH_2474_CHILD", mode)
        .env("XDG_CURRENT_DESKTOP", desktop)
        .env("DBUS_SESSION_BUS_ADDRESS", bus.address())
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
