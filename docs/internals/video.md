# rinch-video

The desktop backend. User-facing behaviour is in `docs/src/guide/video.md`; how
a frame is composited is in `game-engine.md`.

## libmpv at run time (#3116)

`native/libmpv/`:

- `ffi.rs`: the C declarations, by hand, and the `symbols!` table. Every
  function is resolved when the library is loaded. Add one there and nowhere
  else; `tests/support/stub.rs` reads the table, so the stub libraries follow.
- `search.rs`: names and places, and the flags a library is opened with.
- `loader.rs`: `Loader`. The version is checked **before** the symbols (an old
  library lacks some, and its version is the better answer). An accepted
  library is leaked: mpv's own threads run its code, and there is no moment at
  which it is known that nothing does. A process has one `Loader`; the tests
  make their own. Two paths are the same library by the loaded file's real path
  (`search::file_of`, from the address of one of its functions), so a library
  found by its soname can be named by path afterwards.
- `release.rs`: mpv 0.33 and 0.34 have one client API version, and only
  `mpv-version` tells them apart, which needs an initialized core. A library
  whose core cannot be made or initialized, or does not answer, is
  `LibmpvError::CannotStart` with the step and mpv's reason, not an unknown
  release (#3123). Once that core has been made, a refused library is leaked
  as an accepted one is: mpv's code has run, and what it or a dependency left
  behind could call into it after an unload.
- `locale.rs`: `mpv_create` answers null unless `LC_NUMERIC` is "C" or
  "C.UTF-8" (it compares the name, so "C.utf8" is refused, which is what
  `tests/locale.rs` uses). The locale is asked for afterwards, never set.
- `handle.rs`, `render.rs`: safe wrappers. A `RenderContext` holds the core it
  renders, and is freed first. `Uninitialized` is a core before
  `mpv_initialize`, the only thing options can be set on.

Two things about mpv's lifetime rules that the code depends on: `mpv_destroy` of
a core's last client returns after the core's threads are joined, so what its
stream callbacks use (`LocalStream`) can be dropped after it; and
`mpv_render_context_free` ends the update callback before it returns.

An END_FILE event whose reason is STOP is ignored: it is about a file that was
stopped or replaced. It used to be taken for the end of the new file, so that a
source set while another played was never shown.

## Stages, the end, and polling (#3949)

`mpv_player/stage.rs`. A source is `Waiting` (mpv has not opened it), `Open`,
`Ended` or `Failed`. The last two are its outcome, and `polling()` follows from
the stage:

- **An outcome that the state shows: `Done`.** One that it does not show
  (`play()` just wrote `Playing`): `Needed`, and the next poll shows it again.
  An outcome ends the poll that reads it, so mpv's own `pause`, which can be
  reported after the end, does not replace it.
- **Paused, by mpv's word: `Done`, unless mpv is at an end not read yet.** mpv
  pauses itself at the end (`keep-open`) and reports `pause` before
  `eof-reached`. A poll between the two that answered `Done` left the player
  `Paused` for good, in a decoder process as in the app's.
- A trusted player that failed is `Done` once mpv is idle: until then its
  playlist may go on. An mpv that has shut down still says it is not idle, so
  one without an event thread is `Done` too.

**`play()` never only unpauses at the end.** mpv would pause itself again, and
as `eof-reached` did not change, report no second end: the player said
`Playing`, or was polled, for good. It seeks to the start, whether the end was
read (`Ended`) or not (`is_at_unread_end`), and `VideoPlayer::pause` leaves an
ended player alone. **`VideoPlayer::seek` makes an ended player `Paused` itself**,
for every backend: an isolated one learns the decoder's state only by being
polled, which an `Ended` player is not, and a browser fires no event for it. The
HTML spec pauses the element at the end (`paused` true, a `pause` event, then
`ended`), so one sought back stays paused, as mpv does. The `pause` and `ended`
events come in one task: the web player ignores an `ended` whose element is
seeking, since an effect on that pause sought it. (A property that changed and changed back unseen is
reported: a replay shorter than the event thread's 8 ms look still ends.)

If the event thread ends (SHUTDOWN, or a poisoned lock), the channel is
disconnected and `reports_are_over` forgets the seek in progress and gives the
source an outcome: `Ended` if mpv is there, else an error. A source set later
fails the same way. (After `cleanup`, which ends the thread itself, neither.)

A player that could not be created has a backend of its own (`hooks.rs`,
`NotCreated`), which shows the error again when polled. In a browser, where
nothing polls, `add_active_player` polls a player once, at once.

An isolated player keeps its own copy of a failure (`IsolatedPlayer::failure`),
since the decoder that reported it is gone.

`stage_polling` does not ask mpv while the state is `Playing` or `Loading`: it
would lock the core every frame of a load (#3136).

## Seeking (#3133)

`mpv_player/seek.rs`. A seek is run with `mpv_command_async`, numbered. Its
reply follows every event from before it ran, and mpv sends PLAYBACK_RESTART
once a seek has shown where it landed (`write_video` waits for the VO to draw
the first frame after a seek, `vo_wait_frame`, before the restart). So the
event thread takes a PLAYBACK_RESTART after a seek's reply as that seek's end
(`MpvUpdate::SeekDone`); a refused seek ends at its reply. A restart from before
the reply is an earlier seek's, and a seek queued while another finishes is
taken in before that one restarts (`handle_playback_restart`), so a stale
restart cannot end a newer seek.

While a seek is in progress (`VideoPlayer::seeking`):

- **`time-pos` reports are dropped.** Those from before the seek are queued
  behind it and would move `position` back. At its end `time-pos` is read from
  mpv, which is where it landed.
- **The player is polled** (`Polling::Needed`), paused or not, and it renders
  whenever mpv's update callback says there is a frame, paused included. Before
  #3133 a paused player was neither polled nor rendered, so a paused seek kept
  the old picture until play. mpv's `flip_page` waits up to 200 ms for the
  frame to be rendered, so rendering while paused also ends the seek sooner.

A seek after the end makes the source `Open` again and leaves the state `Paused`, as mpv
is; if mpv is still at the end when the seek is over, it is `Ended` again. A
paused seek past the end rests `Paused` on the last picture: mpv does not say
`eof-reached` until it plays. A refused seek sets `position` from `time-pos`,
which mpv does not have during a load: the position the seek set then stands
until the next report. A source that failed is not sought in.

## Untrusted players

Three layers, each of which is tested to hold alone where it can be:

1. **`local_stream.rs`.** The app's process opens the file and checks it is a
   regular one. mpv reads it through a `stream_cb` protocol, by a URL that works
   once. mpv has no path to look beside or to resolve a reference against.
2. **`untrusted.rs`.** Options set before `mpv_initialize`. Read its module
   comment before changing a value. An option is `Required`, or `IfPresent`
   (newer than the oldest mpv, or not on every platform: were such an option
   renamed, its new name would go unnoticed), or part of a group
   that a build without scripting lacks as a whole (`Lua`, `Scripting`). One
   that exists and refuses its value always fails the player. Which versions
   lack which is printed by
   `every_option_is_set_after_the_core_is_initialized`.
   `software_decoders.rs` has the decoders, by name.
3. **`frame_size.rs`** and the refusals in `mpv_player.rs` (`FileLoaded`,
   `render_sw_frame`) and `mpv_player/refusal.rs` (`settle`), for what is
   decoded all the same.

None of them bounds memory: each limit is of one picture. An isolated player
(below) does.

**A paused player is polled until its file is settled**: until the first of it
is decoded (PLAYBACK_RESTART), it ended or it was refused.
`VideoPlayerBackend::polling` says so, and `poll_active_players` drops a player
whose answer is `Done`.

Traps found while making it:

- **`avformat_find_stream_info` decodes**, with decoders that get none of
  `vd-lavc-o`. 2 MB of AVI with one huge PNG made it allocate 800 MB on
  opening, before mpv had chosen a decoder. `codec_whitelist=none` in
  `demuxer-lavf-o` stops those decoders and not mpv's
  (`tests/decoder_memory.rs`).
- **`hwdec=no` does not stop hardware decoders.** It is about FFmpeg's own
  decoders. The wrappers (`*_qsv`, `*_cuvid`, `*_v4l2m2m`) are decoders of
  their own, and mpv tries each decoder of a codec until one opens, so a WVC1
  without setup data, which `vc1` cannot open, went on to `vc1_qsv` and then to
  `vc1_v4l2m2m`, which opens every `/dev/video*`. `vd` and `ad` end in `-`
  (mpv calls that deprecated; 0.34 to 0.42 do it), and `codec_whitelist` in
  `vd-lavc-o` and `ad-lavc-o` is the same list a second time. **Run an
  experiment with those options off only where `/dev` is private** (`bwrap
  --dev /dev`).
- **A decoder that refuses every picture is, for mpv, a video that has ended.**
  `width` still answers what the file declared. `video-params/pixelformat` does
  not, and tells (`refuse_undecoded`).
- **The last file's end can come after a new source is set**, and ended the new
  one: reports of it are dropped until the new file is loaded.
- **`max_pixels` is compared with the padded picture** (200 is 256 for PNG), so
  the decoder's limit has to allow for it.
- **mpv does not fail on a bad entry of a key-value option** such as
  `vd-lavc-o`: FFmpeg drops it when it is used. So their effect is tested, not
  only their value.
- **`pause`'s first report can come after the error** of a file that failed at
  once, and overwrote it. A player keeps a failure (`Stage::Failed`) until the
  next source.
- **Every event is matched to a playlist entry**, read as `playlist/0/id`
  after `loadfile`. A source whose entry mpv does not give is refused
  (`take_entry`): no event could be taken as its, so it would neither play
  nor be refused, polled for good (#3123).
- **Events are late.** After a new source is set, reports about the last one are
  still queued: a failure and FILE_LOADED are matched by playlist entry id, and a file
  is refused for its size only after its FILE_LOADED, by the size mpv gives
  then. (`path` does not tell: it was seen naming the new file while `dwidth`
  was still the old one's.)

## Isolated players (#3121)

`src/native/isolated/`, Linux only; the design and what was rejected is
`docs/design/video-isolated-decoder.md`. The app's side is `parent.rs`
(`IsolatedPlayer`, a `VideoPlayerBackend`), with `parent/read.rs` (reading and
checking the child's reports) and `parent/exit.rs` (ending, reaping and saying
why); the decoder's `child.rs`, which runs
an ordinary untrusted `MpvPlayer` (`mpv_player::create_from_file`) and reports
on it. `process.rs` starts it: the app's binary by `/proc/self/exe`, with the
socket's number in `RINCH_VIDEO_DECODER`, `RLIMIT_DATA` hard and soft,
`RLIMIT_CORE` 0 and `PR_SET_PDEATHSIG`. `wire.rs` is the protocol over a
`SOCK_SEQPACKET` pair; the file's descriptor and the frame buffer (a sealed
memfd of two slots, `frames.rs`) cross by `SCM_RIGHTS`.

- **The app's signals are written by the app's process.** A `State` report is
  a whole snapshot, taken only if it answers the last control sent (`ack`):
  one from before would undo what `play()` just set. `has_frame` is never the
  child's.
- **The child exits after its player reports `Error`**, so a failed file
  leaves no process behind. The parent tells a child that closed after an
  `Error` from one that died (the reason then names the signal or status, and
  the memory limit).
- **A player not polled must still learn that its child died.** A paused or
  ended player answers `Polling::Done` and leaves `ACTIVE_PLAYERS`, so nothing
  reads its socket. `watch.rs` waits on each child's pidfd on a thread, and
  has the player polled, on the host thread that made it (`HostThread`), when
  it exits. The child sets close-on-exec on its socket, so nothing it starts
  keeps the socket open past its end. The tests poll only
  through `poll_active_players` and that wake, as the app does; polling the
  player directly hid this. Each test thread is a host
  (`rinch_core::mark_host_thread`, as `TestApp` makes one) and drains the
  main-thread queue, so the wake travels the production path (#3620).
- **Only `create` waits for the child** (#3620): for its `Ready`, so that what
  the child refuses is creation's error, as with an in-process player. A
  child started by `set_source` owes `Ready` (`Decoder::ready`), which a poll
  reads; until then the player asks to be polled, and the timeout runs from
  its start. A child that closed its socket goes to `IsolatedPlayer::exiting`
  (`process::Ending`): a thread waits on its pidfd for the 200 ms grace and
  kills it then (`Process::end`), its exit wakes the player as any exit does,
  and each poll asks `try_wait` once. The reason the player shows waits for its
  exit status. The kill is not left to polls alone: a paused player, or one
  polled once by hand, is not polled again. Before Linux 5.3 (no pidfd) there
  is neither thread, and the grace and the exit are found by polls only.
- **A child heartbeats** every 500 ms while its player needs polling, and is
  silent while it does not (the app would not read them: they filled the
  socket). The parent kills one it has not heard from for the timeout while it
  polls; an idle child's clock starts at the next command. `SIGSTOP` is how
  the test hangs one.
- **`pause` across sources is mpv's**: a new process is started paused if the
  last was paused or ended (keep-open pauses at the end), and not after an
  error (`IsolatedPlayer::paused`).
- **A Rust program goes on after the first `SIGSEGV` sent by `kill`**: std's
  handler resets it and returns, which ends the process only when a fault
  raised it. The crash test sends `SIGABRT`.
- **RLIMIT_DATA failures are soft.** FFmpeg's allocations fail and it gives up
  on the file: the capped file in the test ends in mpv's "no audio or video data
  played", not a killed process. Both are handled; the test pins only that the
  child's `VmData` stayed under the cap and the player is in `Error`.
- **The library is passed by its real path** (`Libmpv::file`, from `dladdr`),
  so the child loads the very file the app checked.

Its tests (`isolated/tests.rs`) run this test binary again as the decoder: the
`decoder_process` "test" is the call `main` would make, and `lying_decoder`
offers a frame over the limits. `tests/lifecycle_tests.rs` has fakes that never
answer, refuse `Init`, or close their socket and stop themselves (`SIGSTOP`, so
the test can see that they have closed it). `mp4_index_bomb` is a 600-byte MP4 whose index
FFmpeg builds at about 300 MB; the test measures a decoder with room for it and
caps the next one halfway.

## Tests

`src/native/tests/` plays files built byte by byte (`media.rs`). Each hostile
file is also played by a trusted player, which must fall for it: without that, a
file that does nothing would pass. `ao=null` is set on every core.

`mpv_player/tests.rs` has what needs the player's private state: the event
thread's end, the core's lock while polling, the playlist entry, an end
reported late or unseen. `tests/replay.rs` is what `play()` and `pause()` do
after the end; `rinch-web`'s `video_after_end_3949.rs` is the same in a browser.
`decoders.rs`'s VC-1 control shows nothing on an FFmpeg with one VC-1
decoder, so an AAC file whose setup FFmpeg's `aac` refuses is the control
that holds everywhere: every FFmpeg has `aac_fixed` too.

`pinned.rs` writes every option and value out a second time: a test that walks
`OPTIONS` cannot see that a row is gone. `each_alone.rs` sets one option on a
trusted player, where an untrusted one has several that overlap. `decoders.rs`
reads which decoders were tried from mpv's log, once that says "finished
playback" (mpv writes it from a thread of its own, and what is unwritten when
the core goes is lost), and refuses to run a core that
could reach a device. `paused.rs` goes through the public API.

They need a libmpv, and print `SKIPPED` without one. `RINCH_REQUIRE_LIBMPV=1`
makes that a failure; CI's `test` shards set it and install `libmpv2`.
`RINCH_TEST_LIBMPV=/absolute/path` runs them against another version: do that
for the oldest and newest you can get when touching `untrusted.rs`. The loader's
own tests (`loader_tests.rs`, `tests/loading.rs`) need none: they compile stub
libraries with `rustc`.
