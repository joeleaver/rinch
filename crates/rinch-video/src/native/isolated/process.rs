//! Starting a decoder process, and ending it.

use std::os::fd::{AsRawFd, BorrowedFd, OwnedFd, RawFd};
use std::os::unix::process::{CommandExt, ExitStatusExt};
use std::process::{Command, ExitStatus, Stdio};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

use rustix::event::{PollFd, PollFlags, Timespec, poll};
use rustix::io::{FdFlags, fcntl_dupfd_cloexec, fcntl_setfd};
use rustix::net::{AddressFamily, SocketFlags, SocketType, socketpair};
use rustix::process::{
    Pid, PidfdFlags, Resource, Rlimit, getrlimit, pidfd_open, pidfd_send_signal,
    set_parent_process_death_signal, setrlimit,
};

use crate::error::VideoError;
use crate::isolation::Isolation;

/// The variable that makes a program the decoder: the number of the socket
/// descriptor it inherited.
pub(super) const VARIABLE: &str = "RINCH_VIDEO_DECODER";

/// How long a child that closed its socket has to exit before it is killed.
const EXIT_GRACE: Duration = Duration::from_millis(200);

/// A running decoder process and the app's end of its socket.
pub(super) struct Process {
    child: std::process::Child,
    socket: OwnedFd,
}

impl Process {
    /// Start one. `decoder_call_made`: whether this program calls
    /// [`run_isolated_decoder_if_asked`](crate::run_isolated_decoder_if_asked)
    /// first, which must be so to start it again.
    pub fn spawn(isolation: &Isolation, decoder_call_made: bool) -> Result<Self, VideoError> {
        let program = match &isolation.executable {
            // Not looked for on PATH.
            Some(program) if !program.is_absolute() => {
                return Err(VideoError::DecoderProcess(format!(
                    "its program must be named by an absolute path, not {}",
                    program.display()
                )));
            }
            Some(program) => program.clone(),
            None if decoder_call_made => "/proc/self/exe".into(),
            None => {
                return Err(VideoError::DecoderProcess(
                    "the program does not call rinch_video::run_isolated_decoder_if_asked() \
                     at the start of main, so it cannot be started as the decoder"
                        .into(),
                ));
            }
        };
        let cannot = |e| VideoError::DecoderProcess(format!("cannot make its socket: {e}"));
        let (ours, theirs) = socketpair(
            AddressFamily::UNIX,
            SocketType::SEQPACKET,
            SocketFlags::CLOEXEC,
            None,
        )
        .map_err(cannot)?;
        // Above the standard streams, which the child's are put over: an app
        // started without them can be given descriptor 0 here.
        let theirs = match theirs.as_raw_fd() {
            0..=2 => fcntl_dupfd_cloexec(&theirs, 3).map_err(cannot)?,
            _ => theirs,
        };

        let limit = isolation.memory_limit;
        let theirs_raw = theirs.as_raw_fd();
        let mut command = Command::new(&program);
        command
            .args(&isolation.args)
            .env(VARIABLE, theirs_raw.to_string())
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::inherit());
        // SAFETY: what runs between fork and exec makes system calls only,
        // which allocate nothing and take no lock.
        unsafe {
            command.pre_exec(move || {
                let cap = Rlimit {
                    current: Some(limit),
                    maximum: Some(limit),
                };
                setrlimit(Resource::Data, cap)?;
                let none = Rlimit {
                    current: Some(0),
                    maximum: Some(0),
                };
                setrlimit(Resource::Core, none)?;
                set_parent_process_death_signal(Some(rustix::process::Signal::KILL))?;
                // The one descriptor it inherits, beside its standard
                // streams: any other, opened without close-on-exec by a
                // library of the app, closes at exec.
                fcntl_setfd(BorrowedFd::borrow_raw(theirs_raw), FdFlags::empty())?;
                close_on_exec_all_but(theirs_raw)?;
                Ok(())
            });
        }
        let child = command.spawn().map_err(|e| {
            VideoError::DecoderProcess(format!("cannot start {}: {e}", program.display()))
        })?;
        drop(theirs);
        #[cfg(test)]
        tests_spawned::record(child.id());
        Ok(Self {
            child,
            socket: ours,
        })
    }

    pub fn socket(&self) -> BorrowedFd<'_> {
        use std::os::fd::AsFd;
        self.socket.as_fd()
    }

    pub fn id(&self) -> u32 {
        self.child.id()
    }

    /// Call `exited` on a thread of its own when the process has exited
    /// (whoever reaps it), or not at all if the system cannot say (Linux
    /// before 5.3).
    pub fn on_exit(&self, exited: impl FnOnce() + Send + 'static) {
        let Some(pidfd) = pidfd(&self.child) else {
            return;
        };
        on_thread("rinch-video-watch", pidfd, None, move |_, _| exited());
    }

    /// Done with it: close the app's end of its socket, which a child still
    /// reading takes as the end, and give it [`EXIT_GRACE`] from now to exit.
    /// It is killed then, by a thread of its own, whether or not anything
    /// still polls its player; its exit wakes the player ([`on_exit`](Self::on_exit)),
    /// which reaps it.
    pub fn end(self) -> Ending {
        let ending = self.into_ending();
        if let Some(pidfd) = pidfd(&ending.child) {
            on_thread(
                "rinch-video-grace",
                pidfd,
                Some(EXIT_GRACE),
                |pidfd, exited| {
                    if !exited {
                        // A pidfd names this process alone, reaped or not:
                        // never another that took its id.
                        let _ = pidfd_send_signal(pidfd, rustix::process::Signal::KILL);
                    }
                },
            );
        }
        ending
    }

    fn into_ending(self) -> Ending {
        drop(self.socket);
        Ending {
            child: self.child,
            deadline: Instant::now() + EXIT_GRACE,
            killed: false,
        }
    }

    /// End it now: kill it, and reap it on a thread of its own so that the
    /// caller never waits.
    pub fn kill(self) {
        self.into_ending().kill();
    }
}

/// A decoder process the app is done with, which has its grace to exit and
/// must still be reaped: by [`status`](Self::status) until it answers, by
/// [`wait`](Self::wait), or by [`kill`](Self::kill). Never dropped otherwise,
/// which would leave a zombie.
pub(super) struct Ending {
    child: std::process::Child,
    /// When it is killed if it has not exited.
    deadline: Instant,
    killed: bool,
}

impl Ending {
    /// Whether it has ended, and if so how, when the system says (`None`
    /// if it was reaped elsewhere): reaped then. Never waits: past its grace
    /// it is sent `SIGKILL` (if the thread of [`Process::end`] has not), and
    /// a later call reaps it.
    pub fn status(&mut self) -> Option<Option<ExitStatus>> {
        match self.child.try_wait() {
            Ok(Some(status)) => Some(Some(status)),
            Ok(None) => {
                if !self.killed && Instant::now() >= self.deadline {
                    let _ = self.child.kill();
                    self.killed = true;
                }
                None
            }
            // Not a child of this process any more: nothing to reap, and
            // nothing to say of how it ended.
            Err(_) => Some(None),
        }
    }

    /// How it ended, waiting for its grace and then for its kill.
    pub fn wait(mut self) -> Option<ExitStatus> {
        loop {
            if let Some(status) = self.status() {
                return status;
            }
            std::thread::sleep(Duration::from_millis(2));
        }
    }

    /// Kill it now, and reap it on a thread of its own so that the caller
    /// never waits.
    pub fn kill(mut self) {
        let _ = self.child.kill();
        let child = Arc::new(Mutex::new(self.child));
        let reaper = Arc::clone(&child);
        let reaped = std::thread::Builder::new()
            .name("rinch-video-reap".into())
            .spawn(move || reap(&reaper));
        if let Err(e) = reaped {
            // No thread: wait here. SIGKILL ends it at once.
            tracing::warn!("rinch-video: no thread to reap a decoder process: {e}");
            reap(&child);
        }
    }
}

/// A pidfd for `child`, which has not been reaped (its id is its own), or
/// none if the system cannot make one (Linux before 5.3).
fn pidfd(child: &std::process::Child) -> Option<OwnedFd> {
    let pid = Pid::from_raw(child.id() as i32)?;
    match pidfd_open(pid, PidfdFlags::empty()) {
        Ok(fd) => Some(fd),
        Err(e) => {
            tracing::warn!("rinch-video: cannot watch a decoder process: {e}");
            None
        }
    }
}

/// On a thread named `name`: wait for the process of `pidfd` to exit, for at
/// most `limit` (`None`: as long as it takes), then call `then` with the
/// pidfd and whether it has exited.
fn on_thread(
    name: &str,
    pidfd: OwnedFd,
    limit: Option<Duration>,
    then: impl FnOnce(&OwnedFd, bool) + Send + 'static,
) {
    let deadline = limit.map(|limit| Instant::now() + limit);
    let spawned = std::thread::Builder::new()
        .name(name.into())
        .spawn(move || {
            // Readable once it has exited.
            let mut fds = [PollFd::new(&pidfd, PollFlags::IN)];
            let exited = loop {
                let left = deadline
                    .map(|d| Timespec::try_from(d.saturating_duration_since(Instant::now())));
                let timeout = match left {
                    Some(Ok(left)) => Some(left),
                    // Too long to say: as long as it takes.
                    Some(Err(_)) | None => None,
                };
                match poll(&mut fds, timeout.as_ref()) {
                    Ok(0) => break false,
                    Ok(_) => break true,
                    Err(rustix::io::Errno::INTR) => continue,
                    // Cannot wait: as if it had, which ends no process.
                    Err(_) => break true,
                }
            };
            then(&pidfd, exited);
        });
    if let Err(e) = spawned {
        tracing::warn!("rinch-video: no thread to watch a decoder process: {e}");
    }
}

/// Mark every descriptor from 3 up, but `keep`, close-on-exec. Between fork
/// and exec: system calls only.
fn close_on_exec_all_but(keep: RawFd) -> std::io::Result<()> {
    let keep = keep as libc::c_uint;
    let all = |first: libc::c_uint, last: libc::c_uint| {
        if first > last {
            // An empty range (the socket is descriptor 3), which the call
            // refuses.
            return 0;
        }
        // SAFETY: close_range takes any range; with CLOSE_RANGE_CLOEXEC it
        // closes nothing, only sets a flag.
        unsafe {
            libc::syscall(
                libc::SYS_close_range,
                first,
                last,
                libc::CLOSE_RANGE_CLOEXEC,
            )
        }
    };
    if all(3, keep - 1) == 0 && all(keep + 1, libc::c_uint::MAX) == 0 {
        return Ok(());
    }
    // Before Linux 5.11: each descriptor the process may have.
    let most = getrlimit(Resource::Nofile).current.unwrap_or(1 << 20);
    for fd in (3..most.min(1 << 20) as RawFd).filter(|&fd| fd != keep as RawFd) {
        // SAFETY: a descriptor that is not open fails with EBADF, ignored.
        let fd = unsafe { BorrowedFd::borrow_raw(fd) };
        let _ = fcntl_setfd(fd, FdFlags::CLOEXEC);
    }
    Ok(())
}

fn reap(child: &Mutex<std::process::Child>) {
    let _ = child.lock().unwrap_or_else(PoisonError::into_inner).wait();
}

/// How a child ended, in words; `None`: the system did not say.
pub(super) fn describe(status: Option<ExitStatus>) -> String {
    let Some(status) = status else {
        return "ended".into();
    };
    if let Some(signal) = status.signal() {
        let name = match signal {
            libc::SIGABRT => "SIGABRT",
            libc::SIGBUS => "SIGBUS",
            libc::SIGFPE => "SIGFPE",
            libc::SIGILL => "SIGILL",
            libc::SIGKILL => "SIGKILL",
            libc::SIGSEGV => "SIGSEGV",
            libc::SIGTERM => "SIGTERM",
            libc::SIGTRAP => "SIGTRAP",
            _ => return format!("ended by signal {signal}"),
        };
        return format!("ended by signal {name}");
    }
    match status.code() {
        Some(code) => format!("exited with status {code}"),
        None => "ended".into(),
    }
}

/// The ids of the processes this test thread started, for tests that look at
/// them.
#[cfg(test)]
pub(super) mod tests_spawned {
    use std::cell::RefCell;

    thread_local! {
        static SPAWNED: RefCell<Vec<u32>> = const { RefCell::new(Vec::new()) };
    }

    pub fn record(id: u32) {
        SPAWNED.with(|s| s.borrow_mut().push(id));
    }

    /// Every id since the last call.
    pub fn take() -> Vec<u32> {
        SPAWNED.with(|s| std::mem::take(&mut *s.borrow_mut()))
    }
}
