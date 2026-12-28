//! A private X server, for the programs that run a real app on one.

use std::io::{BufRead, BufReader};
use std::process::{Child, Command, Stdio};

/// A private Xvfb, killed on drop.
pub struct PrivateX {
    child: Child,
    pub display: String,
}

impl Drop for PrivateX {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

impl PrivateX {
    /// `None`, and why, without Xvfb.
    pub fn start(test: &str) -> Option<Self> {
        let xvfb = std::env::var_os("RINCH_XVFB").unwrap_or_else(|| "Xvfb".into());
        let spawned = Command::new(&xvfb)
            .args(["-displayfd", "1", "-nolisten", "tcp", "-screen", "0"])
            .args(["800x600x24", "-noreset"])
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn();
        let mut child = match spawned {
            Ok(child) => child,
            Err(e) => {
                assert!(
                    std::env::var_os("RINCH_REQUIRE_XVFB").is_none_or(|v| v.is_empty()),
                    "RINCH_REQUIRE_XVFB is set and {xvfb:?} does not start: {e}"
                );
                eprintln!("{test}: no {xvfb:?} ({e}), not run");
                return None;
            }
        };
        let mut line = String::new();
        BufReader::new(child.stdout.take().expect("piped"))
            .read_line(&mut line)
            .expect("Xvfb's display number");
        let number = line.trim();
        assert!(!number.is_empty(), "Xvfb did not start");
        Some(Self {
            display: format!(":{number}"),
            child,
        })
    }

    #[allow(dead_code, reason = "one of the two programs needs it")]
    pub fn pid(&self) -> u32 {
        self.child.id()
    }
}
