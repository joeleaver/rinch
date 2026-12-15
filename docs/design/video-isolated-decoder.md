# Untrusted video in a separate, memory-capped process (#3121)

**Status:** implemented for Linux (issue #3121). Opt-in, additive API.
**Context:** #3116 / #3120 landed untrusted players with three layers
(`docs/internals/video.md`, "Untrusted players"): the app opens the one file,
mpv is locked down before it starts, and each decoded picture is limited.
None of them bounds memory. A 608-byte MP4 whose `stsz` declares 8 million
samples makes FFmpeg build a 335 MB index (measured with `ffprobe`, FFmpeg
8.0.1; the issue's 32 million samples took 1.2 GB), and the app goes down
with the process that holds it.

## 1. What is wanted

An untrusted file is opened and decoded in a process of its own whose memory
is capped. A file that needs more than the cap fails there. The app's process
keeps running and its player says `PlaybackState::Error`. A decoder bug that
crashes, or a file that makes the decoder hang, is contained the same way.

Not wanted, and not done: scanning files for known tricks. It stops only the
tricks someone already knows.

## 2. Process model

**One decoder process per source.** `set_source` on an isolated player ends
the process of the last source and starts one for the new file. What one
file did to a process (a heap grown to the cap, a decoder bug that corrupted
it) never meets the next file, and an error never has to be recovered from
inside a process that may be in a bad state: the process ends with it.

**The decoder is the app's own program, started again.** A child is started
from `/proc/self/exe` with the variable `RINCH_VIDEO_DECODER` naming the
file descriptor of its end of a socket. The app calls
`rinch::video::run_isolated_decoder_if_asked()` as the first thing in
`main`; in the child that call runs the decoder and never returns, and
everywhere else it returns at once. No second program has to be built,
shipped or found, and the child is always the same build as the app.
`Isolation::executable` names another program instead, for an app that
wants a small helper of its own (its `main` makes the same call).

An app whose `main` does not make the call would start a second copy of
itself. So a player that would start the app's own program refuses unless
this process made the call when it started (a flag the call sets): the
child runs the same `main`, so it will make it too.

The child is spawned with `std::process::Command`: stdin and stdout are
`/dev/null`, stderr is the app's (mpv's and FFmpeg's warnings), and every
other descriptor but its socket is closed on exec: `close_range(..,
CLOSE_RANGE_CLOEXEC)` before exec marks the ones a library of the app opened
without close-on-exec (fcntl on each, before Linux 5.11). The socket is kept
above descriptor 2. A named `Isolation::executable` must be an absolute path. Before exec it gets:

- `RLIMIT_DATA` = the memory cap (section 4), `RLIMIT_CORE` = 0 (a crash
  writes no core file holding the decoded video);
- `PR_SET_PDEATHSIG` = `SIGKILL`, so it does not outlive the app. (The signal
  follows the thread that spawned it; players are created on the main
  thread, which lives as long as the app. A child also ends when its socket
  reaches end of file.)

It then raises its own `oom_score_adj` to 1000, so that under system-wide
memory pressure it is the first process the kernel ends, not the app.

**libmpv in the child.** The app's process loads libmpv as it does now
(the version checks and their errors are unchanged) and sends the child the
real path of that library, which the child loads with `load_from`. So an
app's own copy (`load_from`) is what the child uses too.

**Handing over the file.** The app's process opens the file and checks it is
a regular one, exactly as an untrusted player does now (`open_regular_file`),
and passes the open descriptor with `SCM_RIGHTS`. The child never sees a
path. In the child the file goes through the same `LocalStream` protocol and
the same locked-down core, so all three existing layers hold in it unchanged:
the child runs the existing untrusted `MpvPlayer` and `VideoPlayer`, driven
by its own loop.

## 3. What crosses between the processes

A `SOCK_SEQPACKET` Unix socket pair: messages keep their boundaries, and
descriptors travel with them. Messages are a small hand-written binary
encoding (`isolated/wire.rs`), at most 64 KiB; a longer one, or one that does
not decode, is a protocol error.

From the app to the child: `Init` (the library's path, the picture limits,
paused or not, volume, mute; with the file's descriptor), then `Play`,
`Pause`, `Seek`, `Volume`, `Muted`, each numbered, and `FrameDone`.

From the child: `Ready` or `Failed` (once, after `Init`); `State`, a snapshot
of the player's signals and its `Polling` answer, with the number of the last
command it has carried out; `Buffer` (with a descriptor) and `Frame`.

**State.** The child sends a snapshot after every batch of commands, whenever
something in it changes, and every 500 ms (the heartbeat) while its player
needs polling. When the last snapshot said `Polling::Done`, the app polls the
player no more, so the child sends nothing until a command comes. The app
applies a snapshot only if it has seen every command sent so far: one from
before a command would undo what `VideoPlayer::play` or `seek` already set.
`has_frame` is not taken from the child: it means a frame reached this
process's compositor, and only the app's process knows that.

**Frames: shared memory.** The child creates a `memfd` of two slots, each
large enough for one RGBA picture at the current size, seals it against
shrinking and growing (`F_SEAL_SHRINK | F_SEAL_GROW | F_SEAL_SEAL`) and sends
it. A larger picture gets a new buffer. The child renders into its own
buffer (mpv's render API, as now), copies the picture into a free slot and
sends `Frame`; while both slots are out, it keeps only the newest picture
and sends it when one comes back. The app's process copies the newest slot
out into its own buffer, returns the slot (`FrameDone`) and hands the copy
to the frame sink: nothing but that copy is ever shown to app code, so a
child that writes a slot it does not own can garble a picture but not break
an invariant in the app.

The app's process checks what it maps: the size the descriptor really has,
that it is sealed against shrinking (otherwise the child could truncate it
and make the app's reads fault), and that a slot is no larger than the
player's own picture limits allow. A frame whose size is over those limits
or over its slot is a protocol error.

dmabuf is not used: frames are rendered on the CPU now (`render_sw_frame`),
so there is no GPU buffer to share. When rendering moves to the GPU, a
dmabuf can travel in the same `Buffer` message.

**A/V sync and seeking** stay where they are: in mpv, in the child. The
child's mpv owns the clock and plays the sound itself (its audio output is
mpv's default, as for any player), so the app's process only shows the
newest picture. A seek is a command, and `seeking` is the child's: true
until its player has the picture the seek lands on.

## 4. The memory cap

**`RLIMIT_DATA`**, set before exec. Since Linux 4.7 it limits the private
writable mappings of a process: the heap, every anonymous `mmap`, thread
stacks. That is what a hostile file grows. It does not count shared
mappings, so the frame buffer is outside it (that buffer is bounded by the
picture limits, in both processes). An allocation past the cap fails:
FFmpeg answers `ENOMEM`, mpv fails the file, and the player reports the
error; or mpv or Rust aborts on the failed allocation and the process ends.
Either way only the child is affected, and it ends: a child whose player is
in `Error` reports that and exits.

The default cap is 1 GiB (`Isolation::memory_limit`). A file that plays
legitimately but needs more, such as 8K video with many reference frames,
needs a larger one. Thread stacks count against it, and the untrusted
options already hold the decoder to 8 threads (`vd-lavc-threads`).

Considered and not chosen for now:

- **`RLIMIT_AS`** counts every mapping, libraries and reserved-but-unused
  address space included, so the right number depends on the machine.
- **A cgroup** (`memory.max`) counts resident memory exactly and ends the
  process at the limit, but needs a delegated cgroup: on a systemd desktop,
  a transient scope asked for over D-Bus. That is a later refinement on top
  of the rlimit, not a replacement: the rlimit needs nothing.
- **Watching the child's memory from the app** cannot keep up with one large
  allocation.

## 5. Crash and hang

- **The child ends** (any signal, any exit): its socket reaches end of file
  in the app. A player the app no longer polls (paused or ended) learns it
  from a thread per child waiting on a pidfd, which has the player polled on
  the main thread (`rinch_core::dispatch_main_callback`). The app which reaps it and sets `PlaybackState::Error`: the child's own
  error if it sent one first, otherwise how it ended ("ended by signal
  SIGABRT", "exited with status 1"), and the memory cap, which is the
  likely cause.
- **The child stops answering:** the app sees no message for longer than
  `Isolation::timeout` (default 10 s) while it polls the player, or while it
  waits for `Ready`. An idle child is not watched for a hang (it costs the
  app nothing then); the next command starts the clock. It sends the child `SIGKILL`, reaps it, and reports that
  it did not answer.
- **A protocol error** (a message that does not decode, a frame over its
  limits): the same, with what was wrong.
- **Starting fails** (the program cannot be run, the child fails `Init`):
  creating the player is an error (`VideoError::DecoderProcess`, or
  `RequiredOption` as now). For `set_source` it is the state `Error`.

Creating a player waits for its child's `Ready`, as creating an in-process
player waits for mpv: that is how what the child refuses is creation's error
(#3637 kept it so). An app that must not wait creates the player with an
empty source, which starts no child, and calls `set_source`.
Nothing else waits on the main thread (#3620). `set_source` starts the new
child and returns; the player is `Loading` until a poll reads `Ready`, and the
timeout for it is checked by polls.

A child that has ended is reaped, never left a zombie: one that closed its
socket gets 200 ms to exit and is then killed, by a thread waiting on its
pidfd. Its exit wakes the player, whose poll reaps it without waiting and
says how it ended. A player that is cleaned up or dropped kills its child and reaps it
on a short-lived thread.

## 6. Platform scope

Linux only, now. `memfd`, seals, `SCM_RIGHTS` on `SOCK_SEQPACKET`,
`PR_SET_PDEATHSIG` and `RLIMIT_DATA`'s meaning are Linux's. Elsewhere asking
for an isolated player is `VideoError::IsolationUnsupported`, so an app can
fall back to an in-process untrusted player on purpose rather than by
accident. Later, each needs its own piece:

- **Windows:** a job object with `JobMemoryLimit` (which ends the process,
  as a cgroup does), a pipe, a section object for frames, and the file
  handle duplicated into the child.
- **macOS:** no working memory limit for a process (`RLIMIT_DATA` and
  `RLIMIT_AS` are not enforced); an XPC service with the same frame
  transport over an `IOSurface`, and the memory guarded some other way.
- **Android:** an isolated service process.

## 7. Not done here

**Sandboxing beyond memory.** The child has the user's privileges: a decoder
bug that runs code there can do what the user can. Landlock and seccomp would
take that away (it needs only its socket, the file, the library and what mpv
reads at start). That is its own piece of work; this one bounds memory and
contains crashes and hangs.

## 8. API (all additive)

```rust
pub struct Isolation;               // memory_limit(u64), timeout(Duration), executable(PathBuf)
impl UntrustedOptions { pub fn isolated(self, isolation: Isolation) -> Self }
pub fn run_isolated_decoder_if_asked();
VideoError::DecoderProcess(String); // new variants of a non_exhaustive enum
VideoError::IsolationUnsupported;
```

An untrusted player without `isolated` is what it was. Whether isolation
should become the default for untrusted players is a separate decision: it
asks every app to call `run_isolated_decoder_if_asked`.
