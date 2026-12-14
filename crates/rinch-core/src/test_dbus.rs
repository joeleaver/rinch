//! A private `dbus-daemon` for tests (`test-util`; #3393).
//!
//! Tests of rinch's D-Bus clients (notifications, the system tray, the
//! colour-scheme portal, the file-dialog portal runtime) talk to a fake service
//! on a bus of their own, never the desktop's session bus. [`PrivateBus::start`]
//! starts that bus: a `dbus-daemon` with no service activation, listening on a
//! socket in a fresh temporary directory, killed and cleaned up on drop.
//!
//! **A missing `dbus-daemon` fails the test.** Each crate used to carry its own
//! copy of this helper, and every copy printed `SKIPPED` and passed when the
//! daemon was missing, so a machine or CI image without one reported those
//! tests green while running none of them. There is no opt-out: every platform
//! this module compiles on (Linux and the BSDs) can install `dbus-daemon`, and
//! CI installs it explicitly (`docs/internals/ci.md`, "The `test` shards").

use std::fs::File;
use std::io::{BufRead, BufReader};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicUsize, Ordering};

/// The program [`PrivateBus::start`] runs.
const DAEMON: &str = "dbus-daemon";

/// A `dbus-daemon` of the test's own, killed on drop. Connect to it by
/// [`address`](Self::address); nothing process-wide
/// (`DBUS_SESSION_BUS_ADDRESS`) is changed.
pub struct PrivateBus {
    program: &'static str,
    child: Option<Child>,
    address: String,
    dir: PathBuf,
}

impl PrivateBus {
    /// Start a bus. `tag` names its directory, to tell buses apart when a test
    /// is debugged; it need not be unique.
    ///
    /// # Panics
    ///
    /// When `dbus-daemon` is not installed, or does not start: the test fails,
    /// naming the package to install, rather than passing untested.
    pub fn start(tag: &str) -> Self {
        Self::start_program(DAEMON, tag)
    }

    fn start_program(program: &'static str, tag: &str) -> Self {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let n = NEXT.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!("rinch-bus-{}-{n}-{tag}", std::process::id()));
        // `sockaddr_un` holds 108 bytes, the terminating NUL included; a longer
        // path would surface as a daemon that fails to listen.
        let socket_len = dir.join("bus").as_os_str().len();
        assert!(
            socket_len < 108,
            "the bus socket path under {} is {socket_len} bytes, past the 107 a Unix \
             socket allows; set TMPDIR to a shorter directory",
            dir.display()
        );
        // A directory left by an earlier process with the same id.
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir)
            .unwrap_or_else(|e| panic!("creating the bus directory {}: {e}", dir.display()));
        std::fs::write(dir.join("bus.conf"), config(&dir.join("bus")))
            .unwrap_or_else(|e| panic!("writing the bus config in {}: {e}", dir.display()));
        let mut bus = Self {
            program,
            child: None,
            address: String::new(),
            dir,
        };
        bus.spawn();
        bus
    }

    /// The address the daemon printed, `unix:path=…,guid=…`.
    pub fn address(&self) -> &str {
        &self.address
    }

    /// The bus's socket address with no `guid`: the address a client must use
    /// to reach the bus again after [`restart`](Self::restart), whose daemon
    /// has a new guid (a client given the old one refuses the new daemon).
    pub fn socket_address(&self) -> String {
        format!("unix:path={}", self.socket().display())
    }

    /// Kill the daemon, as a bus that dies under its clients. The socket file
    /// stays until [`restart`](Self::restart) or drop.
    pub fn stop(&mut self) {
        if let Some(mut child) = self.child.take() {
            let _ = child.kill();
            let _ = child.wait();
        }
    }

    /// Stop the daemon if it runs, and start a new one on the same socket.
    ///
    /// # Panics
    ///
    /// As [`start`](Self::start), when the new daemon does not start.
    pub fn restart(&mut self) {
        self.stop();
        let _ = std::fs::remove_file(self.socket());
        self.spawn();
    }

    fn socket(&self) -> PathBuf {
        self.dir.join("bus")
    }

    /// Start the daemon on this bus's config and read the address it prints,
    /// which it does once it listens.
    fn spawn(&mut self) {
        let log_path = self.dir.join("daemon.log");
        let log = File::create(&log_path)
            .unwrap_or_else(|e| panic!("creating {}: {e}", log_path.display()));
        let mut child = match Command::new(self.program)
            .arg(format!(
                "--config-file={}",
                self.dir.join("bus.conf").display()
            ))
            .args(["--nofork", "--print-address"])
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(log)
            .spawn()
        {
            Ok(child) => child,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => panic!(
                "`{}` is not installed, and this test needs a private D-Bus bus. \
                 Install it (Debian/Ubuntu and Fedora: the `dbus-daemon` package; \
                 Arch: `dbus`). A missing daemon fails the test rather than skipping \
                 it, so that a machine without one cannot pass it untested (#3393).",
                self.program
            ),
            Err(e) => panic!("starting `{}`: {e}", self.program),
        };
        let mut line = String::new();
        let read = child
            .stdout
            .take()
            .map(|out| BufReader::new(out).read_line(&mut line));
        let address = line.trim();
        if !matches!(read, Some(Ok(n)) if n > 0) || !address.starts_with("unix:") {
            let _ = child.kill();
            let _ = child.wait();
            let log = std::fs::read_to_string(&log_path).unwrap_or_default();
            panic!(
                "`{}` started but printed no bus address ({read:?}, {address:?}); its stderr:\n{log}",
                self.program
            );
        }
        self.address = address.to_string();
        self.child = Some(child);
    }
}

impl Drop for PrivateBus {
    fn drop(&mut self) {
        self.stop();
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

/// A session bus listening on `socket`, with no service activation, that lets
/// every client own any name, send to any destination, receive from any sender
/// and eavesdrop (the fakes watch the calls made to other names).
fn config(socket: &Path) -> String {
    format!(
        "<!DOCTYPE busconfig PUBLIC \"-//freedesktop//DTD D-Bus Bus Configuration 1.0//EN\" \
         \"http://www.freedesktop.org/standards/dbus/1.0/busconfig.dtd\">\
         <busconfig><type>session</type>\
         <listen>unix:path={}</listen>\
         <auth>EXTERNAL</auth>\
         <policy context=\"default\">\
         <allow send_destination=\"*\" eavesdrop=\"true\"/>\
         <allow receive_sender=\"*\"/>\
         <allow eavesdrop=\"true\"/>\
         <allow own=\"*\"/>\
         </policy></busconfig>",
        socket.display()
    )
}

#[cfg(test)]
mod tests {
    use super::PrivateBus;
    use std::os::unix::net::UnixStream;

    #[test]
    fn a_bus_starts_listens_and_is_removed_on_drop() {
        let bus = PrivateBus::start("self-test");
        assert!(bus.address().starts_with("unix:path="), "{}", bus.address());
        assert!(bus.address().contains(",guid="), "{}", bus.address());
        let dir = bus.dir.clone();
        UnixStream::connect(bus.socket()).expect("the daemon listens on its socket");
        drop(bus);
        assert!(!dir.exists(), "{} is removed on drop", dir.display());
    }

    #[test]
    fn a_restarted_bus_listens_on_the_same_socket() {
        let mut bus = PrivateBus::start("self-test-restart");
        let socket = bus.socket_address();
        let first = bus.address().to_string();
        bus.stop();
        assert!(
            UnixStream::connect(bus.socket()).is_err(),
            "nothing listens once stopped"
        );
        bus.restart();
        assert_eq!(bus.socket_address(), socket);
        assert!(bus.address().starts_with(&socket), "{}", bus.address());
        assert_ne!(bus.address(), first, "a new daemon, a new guid");
        UnixStream::connect(bus.socket()).expect("the new daemon listens");
    }

    /// #3393: the copies this replaced passed when the daemon was missing.
    #[test]
    #[should_panic(expected = "is not installed, and this test needs a private D-Bus bus")]
    fn a_missing_daemon_fails_the_test() {
        let _bus = PrivateBus::start_program("rinch-no-such-dbus-daemon-3393", "missing");
    }

    /// A program that runs but prints no address fails too, with its stderr.
    #[test]
    #[should_panic(expected = "printed no bus address")]
    fn a_daemon_that_prints_no_address_fails_the_test() {
        let _bus = PrivateBus::start_program("true", "silent");
    }
}
