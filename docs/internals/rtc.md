# rinch-rtc (WebRTC data channels)

Read this page when your task touches `crates/rinch-rtc`: peers, data
channels, the native webrtc-rs worker, the web `RTCPeerConnection` backend,
or the interop tests against str0m. The design and the decisions (D1–D11,
decided 2026-10-25) are in `docs/design/webrtc-data-channels.md`. The user
guide is `docs/src/guide/rtc.md`.

## Shape

- The public types, re-exported from `src/lib.rs`: `src/config.rs`
  (`RtcConfig`, `IceServer`, and the URL check `Peer::new` makes),
  `src/signalling.rs` (`Description`, `IceCandidate`, the peer and channel
  states), `src/peer.rs` (`Peer`, `WeakPeer`), `src/shutdown.rs` and
  `src/channel.rs` (`Channel`, `ChannelOptions`). Every method works on the
  registry of the thread it is called on, then posts to the backend.
- `src/registry.rs`: the app's half, which both backends share, thread-local to
  the thread that made the peer. It holds each
  peer's and channel's state, the callback slots, and the replies the async
  signalling calls wait for. A backend reports an `Event` for a peer id, and
  `dispatch` applies it.
  - The slots are rinch-ws's (`crates/rinch-ws/src/lib.rs`): each records its
    owner and `CallbackFrame`, is taken out while it runs, and is pruned (with
    its dead siblings swept) once its owner has gone.
- `src/native.rs`: webrtc-rs 0.21.1, from rinch's forks (below, "The webrtc-rs forks").
  `src/native/route.rs` is the way back to a peer's thread.
- `src/wasm.rs`: web-sys. The peer's signalling task (the per-peer queue
  worked in order, below) is `src/wasm/task.rs`.

There are no cargo features for the backends: the target picks one.

## Which thread answers

A peer, a track or a listener answers where it was made (#3903): its callbacks
run there, its futures are woken there, and it is used there.

- **Where that is** is a `rinch_core::worker_loop::Home`, taken at the call, as
  `rinch_http` does: an interface thread (the main one, or a `RinchContext`'s
  own), or the loop of a native `rinch::worker`, whose handler's peers answer
  between messages. On a plain thread it names none, and what is sent goes to the
  main thread, which has no such peer (see "Another thread" below). A thread
  that made its peers before `App::run` is the main one by the time they are
  drained.
- **Peers: `native/route.rs`.** The worker, the encoder pumps and the decoder
  threads know a peer by its id, so `ROUTES` (process-wide) holds each peer's
  `Home`, and every report goes through `native::emit(id, event)`. Never call
  `registry::dispatch` or `dispatch_main_callback` from another thread.
- **The thread ends with peers open.** `PeerEntry` holds a `Route`, whose drop
  removes the way back and closes the peer on the worker. The thread-local
  `PEERS` drops every entry at the thread's end, a leaked handle's too, so the
  far side hears the close, the callbacks are dropped unrun, and what was on its
  way is dropped with the thread's queue. A `rinch::worker` that ends is the
  same: its loop closes, then its thread ends. Local tracks: `Sources` (native
  `LOCALS`) tells the pumps to end, `LocalEntry`'s drop tells the app's writer,
  and `CAPTURES` closes the devices.
- **Another thread.** `Peer` and `LocalTrack` are `!Send`, but `Channel`,
  `RemoteTrack`, `Sender` and `Transceiver` are ids. Elsewhere `with_peer` finds
  nothing, so they read as closed or ended, `send` is `NotOpen`,
  `replace_track` is `Closed` (refused before the worker hears of it) and a
  callback is dropped. `route::misplaced` warns once per peer. What
  lives in process-wide maps works from any thread: a remote track's volume,
  `set_playing`, `on_frame` and a `MediaView` of it, and a transceiver's `mid`,
  directions and `stop`.
- **`shutdown()`** (`src/shutdown.rs`) closes the peers of every thread, with what
  hangs on one: channels, senders, transceivers, remote tracks, their callbacks and
  pending calls. It is one number, a watermark. Peers and their async calls take
  their ids from one counter (`next_id`), and `raise` makes every id so far *shut*.
  `is_shut` is asked where a handle is read (`with_peer`, `remote`, `with_mirror`),
  where an event is sent (`emit`), and before a callback runs (`with_peer` in
  `invoke`, `level::deliver`, `RemoteSink::deliver`). So nothing queued needs
  recalling, and a peer being made needs no case of its own. New state of a peer
  that an app can read, or a new callback path of one, must ask it too.
  - Not closed, because they hang on no peer: local tracks (also those a closed
    peer was sending) with their `on_level` and `on_ended`, a camera, microphone or
    screen being opened, and the device listeners. Never ask `is_shut` for them: an
    app may hang up with `shutdown()` and keep its preview.
  - The rest only lets go, in this order: calls waiting in `or_shut` are woken,
    `sweep` is queued on every interface thread (`HostThread::run_on_all`, also for
    a main thread to come) and every worker loop that made a peer
    (`shutdown::workers`), the worker closes the peers that are shut, and the
    caller sweeps. It waits only for the worker.
  - Made while it runs: a loop or a waiting call is listed first and asks
    `is_shut` after, so one of the two sides sees the other. The worker ignores a
    `New` that is shut, and leaves a peer above the watermark open.
- **Views, levels, tracks** carry their own `Home`: `Views` one per view,
  `LevelTap` its listeners', a microphone's `lost` and a screen's `on_ended`
  the track's.
- **Devices** are the process's. `CHANGED_HOMES` and `LOST_HOMES`
  (`media/devices.rs`) list the places that listen; the callbacks stay in
  thread-locals (`Listeners`), each with its `Home`, because a worker's handler
  and a context on its thread are two places. Every listening thread hears an
  event. `Listeners`' drop takes the thread off the list and stops the watcher if
  it was the last.
- **The web** has one thread with peers, the page's; a web worker has no WebRTC.

Pins: `tests/it/interface_threads_3903.rs`.

## Native: one worker thread

- **The worker.** The first `Peer::new` starts a `rinch-rtc` thread running a
  current-thread tokio runtime for the life of the process.
  - A router task owns a map from peer id to a command sender.
  - Each peer is one task that owns its webrtc-rs `PeerConnection` and works
    its commands **in order**. So a peer's calls keep the app's call order,
    and a slow one (an offer waiting for `Gathering::Complete`) holds up only
    that peer.
  - Each channel has a pump task that forwards `DataChannel::poll()` events.
    For a channel the remote side opens, the handler first hands it to the
    peer task (`Adopt`, which starts its pump), and only then announces it
    to the peer's thread (`Incoming`). So a call the app makes from inside
    `on_data_channel`, such as `close()`, finds the channel already there.
    The handler must not await, or it stalls webrtc-rs's driver.
- **Events go out through `emit` (a `Home`), not
  `run_on_main_thread`.** The latter panics on a thread with no dispatcher,
  so a peer created before `App::run` would kill the worker. The former
  queues until a host drains. The same bug in rinch-ws is #1912.
- **A panic in the stack** ends only that peer: a watcher task turns the
  join error into `Error(Internal)` followed by `Closed`. A send to a dead
  worker does the same through a deferred dispatch.
- **Settings:**
  - `with_sctp_max_message_size(256 KiB)`. webrtc-rs sends at most what it
    advertises itself, and its default of 64 KiB capped every send below a
    remote's 256 KiB.
  - `with_data_channel_send_buffer_limit(16 MiB)`, the backstop behind the
    app side's own per-channel limit.
  - `rtc` is a direct dependency only to name `SctpMaxMessageSize`, which
    `webrtc` does not re-export.
- **End-of-candidates** (`on_ice_candidate(None)`) is emitted once per
  gathering round. webrtc-rs can report `Complete` more than once per round,
  and does not always report `Gathering` for an ICE restart, so the restart's
  offer starts a new round itself.
- **Process exit.**
  - `atexit(shut_down_at_exit)` is registered when the worker starts. It
    raises the watermark, sends `Shutdown` and waits up to about 600 ms. The
    router closes every shut peer in its map, **and** waits for the closes already forwarded.
    Every forwarded `Close` carries a completion signal. Without that,
    `close(); exit()` died before the close was sent.
  - `rinch_rtc::shutdown()` does the same on demand, and has every thread drop
    its closed peers (above, "Which thread answers").
  - The `atexit` handler touches only the watermark, the worker channel and the audio
    output's thread (its device is closed, waiting at most 200 ms), never the
    (thread-local) registry.
  - On Windows, `std::process::exit` ends the process through `ExitProcess`,
    which may skip the exe's `atexit` table. The docs tell apps to call
    `shutdown()` first.
- **Test hooks** (`rinch_rtc::testing`, `#[doc(hidden)]`):
  - `set_bind_addrs`: tests bind `127.0.0.1:0`, because webrtc-rs leaves
    loopback out of what it gathers from a wildcard bind.
  - `set_ice_timeouts`: the Disconnected → Failed test.
  - `channel_settings`: the channel's ordered, `max_retransmits` and
    negotiated values as webrtc-rs holds them, asked of the worker directly.

## Registry rules that are easy to break

- **Remote candidates wait** in `early` until a remote description has
  been **applied**, not merely requested. Each `set_remote_description` is
  tracked separately (`remote_pending`, one entry per call). Its successful
  reply sets `has_remote`, records the SDP's `a=max-message-size`, and
  flushes `early`. It does this in `dispatch`, so it happens whether or not
  the app awaits the future.
- **`max_message_size()` is `min(stack's figure, the remote SDP's
  a=max-message-size)`.** An absent attribute means 64 KiB (RFC 8841), and
  `0` means no limit. It is applied in the registry so both backends agree:
  Chrome reports 256 KiB to a peer whose SDP says nothing.
- **`buffered_amount()` is a mirror**: `reported + pending`. `send` adds the
  message to `pending`, and the backend's `Buffered` event moves it into
  `reported`. It can overstate, never understate. On the web, `reported` is
  the browser's own `bufferedAmount`, so the mirror is exact.
- **`on_buffered_amount_low` fires on the stack's falling edge, ungated.**
  An earlier version gated it on the mirror, so a send made in between
  swallowed it and an app that sends only from `on_low` stalled.
- **A negotiated id already used** by an open channel of the same peer is
  refused. webrtc-rs's registry overwrote the first channel's entry and left
  it open but deaf. In-band ids are known only on the web: the backend
  reads the id the browser gives a channel at creation (once the DTLS role
  is known), so an unopened in-band channel's id is checked too.
- **After `close()`,** `state()` answers `Closed` at once, and only the final
  `Closed` event is reported. Late states from the stack are ignored.
  `Event::Closed` closes each channel (`on_close` once), then reports the
  peer's state, then removes the entry.

## Web

- **Signalling ops go through a per-peer queue worked by one local task.**
  The browser's operations chain orders only the calls it has been *given*.
  `create_offer`'s `setLocalDescription` is given only after its
  `createOffer` resolves, so a `set_remote_description` made meanwhile would
  otherwise overtake it.
- **No web-sys bindings** for `restartIce()` (`createOffer({iceRestart})` is
  used), the `onicecandidateerror` setter (an event listener is used), or
  `pc.sctp.maxMessageSize` (read through `Reflect`).
- **`close()` detaches every closure** (`set_on*(None)`,
  `remove_event_listener`) before they drop. The browser then fires nothing,
  so the deferred `Event::Closed` closes the channels in the registry.
- **`createDataChannel` goes through a catching `Function::call2`.** The
  web-sys binding doesn't catch, so a throw (a label over 65535 bytes, id
  65535) unwound out of wasm. A refused channel is reported as native
  reports it: `ChannelError`, then `ChannelClosed`.
- **An incoming channel is wired into the peer's map before `Incoming` is
  dispatched,** for the same reason as native's `Adopt` ordering.
- **A channel's closures are freed when it closes:** detached and dropped
  after its own `close` callback returns. `close()` also settles a pending
  `Gathering::Complete` wait: it removes the listener and resolves the
  promise, so the peer's task ends.
- **Test hooks** (`testing`, wasm): `channel_settings` (the browser
  channel's ordered, maxRetransmits and negotiated values),
  `browser_low_threshold`, `pending_gathering_waits` and `live_channels`.
- **An announced in-band channel may already be open** when `ondatachannel`
  fires. The backend dispatches `Open` there too. The registry opens a
  channel once, so the later `open` event is a no-op.

## Tests

- **Native** (`tests/it/`, one program, a module per former test file):
  `register_main_thread` and the cross-thread dispatcher are process-global,
  so each test takes its turn at the
  main-thread stand-in (`tests/it/common/mod.rs`'s `init`, which also turns
  off the `testing` hooks an earlier test left on) and holds it for its whole
  body. Three tests stay programs of their own (`before_app_run.rs`,
  `media_lifetime.rs`, `review_1993_reneg.rs`), each saying why at its top.
  The cases are listed in each module's docs.
  - **`media_lifetime` counts threads from a listing the kernel's count
    agrees with (#3582).** One read of `/proc/self/task` can leave out a
    live thread when another thread exits during it (measured: 9 in a
    million listings). The test's wait after each call lists threads every
    2 ms while the call's threads exit, so it once saw "no `rinch-rtc-`
    thread" with an encoder pump still exiting, and the check after it
    failed with `threads left ["rinch-rtc-enc-5"]`. No thread had outlived
    its call: the run reached call 22 at the pace of calls with no wait.
    The test now accepts a listing only when its length equals the
    `Threads:` count of `/proc/self/status` read before and after it, and a
    failure gives each leftover thread's state, system call and kernel wait.
  - `interop_lite`: against `tests/it/common/lite.rs`, a str0m 0.24.1 ICE-lite
    peer shaped like Playweft's server (one UDP port, a host candidate, never
    told the client's candidates). It counts what it receives (the positive
    control) and records each channel's settings, which for in-band channels
    arrive over DCEP. Two harness facts:
    - its SCTP send buffer is raised to 1 MiB: str0m's 128 KiB default can
      never send a message over 128 KiB;
    - str0m does not deliver a close on a stream that has carried nothing
      yet, so the test closes a used one.
  - `two_peers`, `lifetime`.
  - `before_app_run`: no dispatcher, headless drains.
  - `exit_closes`: re-runs its own binary as a child that connects to a lite
    peer in the parent and exits four ways: open, `close()` then exit, drop
    then exit, and `shutdown()` then `_exit`. The child leaves only on the
    parent's `LEAVE` line, after the parent has checked that nothing closed
    yet: every mode closes at once, so that check raced the close (#1972).
- **str0m is a dev-dependency with `openssl`, not `rust-crypto`.**
  `str0m-rust-crypto` turns on dimpl's `rcgen` feature, which turns on
  rcgen's `aws_lc_rs`. Cargo unifies that into the rcgen webrtc-rs uses, so
  the tests would have made certificates with aws-lc instead of the ring
  that ships, and every workspace build would compile aws-lc-sys.
  `openssl-sys` builds against the system OpenSSL (libssl-dev), for these
  tests only (rinch-webrtc, whose str0m 0.7 built a vendored one, is gone).
- **Web** (`tests/web_*.rs`, Chrome and Firefox in `test-wasm`):
  - `web_in_page` needs no server.
  - `web_live_lite` talks to `examples/lite_echo.rs`, which CI starts. It
    advertises the primary IPv4, because Chrome offers no loopback
    candidates. The URL is baked in at build time as `RINCH_RTC_TEST_URL`.
    (CI's echo ports, and why they are fixed and below the ephemeral range:
    `ci.md`, "`test-wasm`'s echo ports".)
    With `RINCH_RTC_REQUIRE_LIVE=1`, the test fails rather than skips when
    the URL is missing.
    - **The `tick` channel loses messages, and the test allows for it
      (#3014).** `tick` is unordered with no retransmits, so a datagram lost
      on the way takes its message with it. Chrome's 200 kB `control` burst
      overflows lite_echo's UDP receive buffer (a debug str0m reads one
      datagram per loop): the kernel's per-socket drop count was 2 to 6 per
      run locally, and the three ticks sent beside the burst failed to come
      back in 2 runs of 10 (CI: batches #2971 and #3004). The test still
      sends its ticks beside the burst, so unordered, unreliable traffic
      shares the association with a reliable burst in flight, and resends
      every tick not yet echoed each 250 ms until its echo arrives, as a game
      would. A passing run logs how many sends each tick took and how much of
      the control echo had come back by then (in practice none: the ticks are
      echoed while the burst is still in flight).
    - **A channel can be open while the peer still says `Connecting`**: the
      browser fires the channel's `open` and `connectionstatechange` as
      separate tasks in either order. The test waits for both.
    - **Its time is budgeted to fit the runner's timeout.**
      `wasm-bindgen-test-runner` kills a test binary that runs past
      `WASM_BINDGEN_TEST_TIMEOUT` (20 s by default) without printing the
      test's panic, so a report that arrives late is lost. Every wait is
      wall-clock (`performance.now()`) and ends at one budget for the whole
      test, 12 s from its first line (a passing run takes under a second;
      the slowest single wait measured was 487 ms), and each fetch to
      lite_echo (the offer, `/stats`, each response body) gives up after
      2 s. The worst case, a wait that times out and then a `/stats` whose
      response and body each take the full 2 s, reports at 16 s plus the
      page load, inside even the default 20 s; measured: 14.0 s with
      lite_echo stopped (`SIGSTOP`) mid-test, where the response never came.
      CI's steps set 180 s explicitly on this run as well as through the
      job's environment. Raising the budget past ~15 s needs
      `WASM_BINDGEN_TEST_TIMEOUT` set wherever the test runs locally.
    - A timeout reports how long that wait took and how far into the
      budget the test was, the peer and channel states as they were at the
      timeout, and lite_echo's `GET /stats`: what the newest peer received
      per channel, its datagram counts, str0m's errors and the kernel's drop
      count for its socket. A passing run logs each wait's time
      (`--nocapture` shows them).
  - Locally, run Firefox through Playwright's bundled build against
    `wasm-bindgen-test-runner`'s interactive page (`NO_HEADLESS=1`).

## Media (the `media` feature, #1916)

Design record: `docs/design/rtc-media.md`. Features: `media` (openh264 from
source) or `media-cisco-openh264` (Cisco's binary, loaded at run time); the
code's gate is `media-core`, which both turn on. `media-vp8` (VP8 on libvpx)
is `["media-core", "dep:vpx-sys"]` and is added to either: alone it has no
H.264 backend, and `lib.rs` stops it with a `compile_error!` naming the two
valid combinations (without that, `media-core` alone fails with E0599 on
`OpenH264API::from_source`).

- **Layout.** `media/` holds the API and the app's state, thread-local: `mod.rs`
  the types and the source writers, `local.rs` / `remote.rs` / `sender.rs`
  the tracks, senders and transceivers, `peer_api.rs` the `Peer` methods,
  `devices.rs` the device lists, the audio output choice and the device
  events (#3206), `level.rs` audio levels and voice activity (#3205),
  `peer.rs` the per-peer state and event dispatch. It keeps:
  - local tracks in their own thread-local `LOCALS` (`local.rs`; they belong
    to no peer);
  - remote tracks and the `on_track` / `on_negotiation_needed` slots in the
    peer's registry entry (`PeerEntry::media`, `peer.rs`), so they follow the
    data-channel rules: a batch, owner pruning in `sweep_dead`, `on_ended`
    for every remote track when the peer closes (`media::peer_closed`);
  - the `on_devices_changed` and `on_audio_output_lost` slots in
    thread-locals of `devices.rs` (the output is the process's, not a
    peer's). They are run through `registry::run_slot`, so a slot whose
    owner has unmounted is dropped.
  - audio level listeners and each track's detector state in `level.rs`'s
    `LEVELS`, keyed by `Target` (local key, or peer and remote key). The
    backend sends one dBov per 50 ms window to `level::deliver`, which runs
    the voice-activity decision (threshold, hang counted in windows, so no
    clock is needed on the web) the same way on both backends. The first
    listener turns the backend's meter on (`backend::meter_level`); a
    window that finds no listener left (its owner unmounted) turns it off,
    and a track that ends (`local_ended`, a dropped `LocalTrack`,
    `remote_ended`) is forgotten.

  A backend reports `Event::Media(MediaEvent)` through
  `registry::dispatch`. `media/view.rs` is `MediaView`.
- **Web (`wasm_media.rs`).**
  - Levels (`wasm_media/level.rs`): one metering `AudioContext` (never
    connected to the speakers), and per metered track a
    `MediaStreamAudioSourceNode` into an `AnalyserNode` (`fftSize` 2048)
    read by a 50 ms interval. A remote track is metered from its
    `MediaStreamTrack`; Chrome feeds a remote WebRTC track into Web Audio
    only while a media element plays it, which the hidden `<audio>` does.
    A suspended context reads silence: it is resumed at once and on the
    page's next gesture.
  - `attach` / `detach` are called from `wasm.rs`'s `new_peer` / `close`.
    They own `ontrack`, `onnegotiationneeded` and every remote track's
    closures. Detached closures are dropped after the current call, which
    may be one of them.
  - Everything a peer sends goes in one `MediaStream`, so the far side's
    `stream_ids` group one person's audio and video.
  - `addTrack`, `addTransceiver`, `setParameters` and
    `transceiver.stop` go through a catching `Function::apply`.
  - A transceiver gets its keys when first seen (ours, or one the far side's
    offer made). A sender is keyed separately, because `addTrack` may reuse
    an existing transceiver.
  - `video_source` is a detached canvas's `captureStream(fps)`, painted by a
    timer from the writer's latest frame.
  - `audio_source` is an `AudioContext` into a
    `MediaStreamAudioDestinationNode`. A `ScriptProcessorNode` feeds it at
    once; an `AudioWorklet` (module from a Blob URL, fed by a 10 ms pump
    through its port) replaces it once loaded.
  - A remote audio track gets a hidden `<audio data-rinch-rtc-audio>` in
    the body, removed on `ended` or close.
  - Devices are in `wasm_media/devices.rs`. `set_audio_output` checks the
    id against `enumerateDevices`, records the choice first (so an
    `<audio>` made while it waits takes it too, through `sink_new` in
    `play_audio`), then awaits `setSinkId` on every remote `<audio>`. On
    failure it restores the old choice and sinks. `setSinkId` is called
    through `Reflect`: web-sys has it only behind `web_sys_unstable_apis`.
    The watcher is a `devicechange` listener (added with
    `addEventListener`, so an app's own `ondevicechange` is untouched). On
    each event it first drops a chosen output that is no longer listed,
    resetting the sinks to `""` and firing `output_lost`.
  - `MediaView` looks its `<video>` up by `data-rtc-view` on animation
    frames, for up to ~5 s, then sets `srcObject`, and `muted` as a
    property as well as the attribute.
  - `on_frame` uses `requestVideoFrameCallback`. A live stream's
    `currentTime` advances with the clock, frames or not, so rAF plus
    `currentTime` re-read the frozen last frame.
- **Desktop (`native_media.rs`).** The module comment lists the threads.
  The remote-audio mixer is in `native_media/mixer.rs`. Its devices
  (#3206) are in four modules:
  - `host.rs`, the seam: a `Host` trait listing devices and opening an
    output, an input (the microphone, since #3204) or a camera (#3271),
    with rinch-av (`RinchAv`) the real one. Tests swap in `fake.rs`'s
    `FakeDevices` (`testing::fake_devices`), whose outputs pull the mixer
    on a thread paced like a device, whose inputs capture a test's signal
    (`set_input_signal`) plus, with `set_echo`, an output's playback after
    a delay and a gain (a speaker the microphone hears), and whose cameras
    send frames of `FakeDevices::CAMERA_RGBA` at the asked size and rate.
    So no test lists or opens a real device. Each fake device of a kind
    is flagged default when first plugged in, and `set_default` moves it;
    `None` opens the flagged one.
  - The lists (#3272) are what a browser's `enumerateDevices` gives:
    `media::default_first` puts the flagged default first (both backends),
    and the web flags each kind's first entry, which the spec makes the
    default. rinch-av decides what is listed on Linux:
    `camera/v4l_list.rs` keeps the V4L2 nodes whose `VIDIOC_QUERYCAP`
    device caps include video capture (not a UVC camera's metadata node),
    named by the USB `product` from sysfs (V4L2's `card` is cut to 31
    bytes); and cpal's `pulseaudio` feature makes `default_host()` the
    sound server's client where one runs, so every sink and source is
    listed and opened by its server name (`native/cpal_devices.rs` drops
    the `.monitor` sources). Through ALSA a PipeWire desktop listed only
    the `pulse` PCM. That host is a server connection whose reactor
    thread never exits while the server is up, so rinch-av makes it once
    per process (`native/cpal_host.rs`) and replaces it only when its
    requests fail `StreamInvalidated` (the server went away): a host per
    call leaked a thread and a descriptor on each of the watcher's lists. Neither opens a real device in a test: both are
    tested on fixtures. `common::init` installs an empty fake with one output for
    every test, so a test that plays remote audio without
    `capture_audio_output` still opens no speaker. `set_host` bumps a
    generation, and the watcher treats a new host's lists as a new
    baseline, not a change.
  - `output.rs`, the process's output stream, on a thread of its own
    (`rinch-rtc-output`, started at the first remote audio or the first
    `set_audio_output`, kept for the life of the process). A cpal stream is
    `!Send`, and one held by an interface thread would end with that thread,
    under every other thread's calls (#3903; it was the main thread's before).
    It works its commands in order and waits for no app thread, so
    `set_audio_output` and the watcher may wait for it. `STATE` (the choice,
    what plays) is readable from any thread. Moving it opens the new stream
    first and drops the
    old after. A global `GEN` is bumped on each open, and a fill callback
    whose generation is stale plays silence, so two streams never pull the
    mixer at once. A device-lost report (cpal's `DeviceNotAvailable`, via
    rinch-av's `on_device_lost`) comes back to that thread with its
    generation. Only the current stream's report counts: the stream falls
    back to the default and fires `output_lost`. A chosen device that is
    `NotFound` at open also falls back.
  - `watch.rs`, the `rinch-rtc-devices` thread. cpal has no general
    hot-plug notification, so it lists the devices every `POLL_MS` (2 s)
    while `WANTED`, and compares ids and each kind's default (a browser
    fires `devicechange` when the default moves). It runs while an `on_devices_changed`
    listener is registered or an output is chosen. On a difference, it
    has the output thread check its device (`output::outputs_changed`: a playing
    or chosen device that left the list is lost), then tells the listeners, so
    a lost output's callbacks are queued first. Its first look
    (`baseline`) runs `outputs_changed` too, so an output unplugged between
    `set_audio_output` and that look is still reported.
  - A microphone's `on_device_lost` stops the capture and ends its
    `LocalTrack` (`media::local_ended`).
  - Levels (#3205, `native_media/level_tap.rs`): a `LevelTap` (off until
    `meter_level` sets a target: one atomic load per buffer) on each
    `LocalSource` and each `RemoteSink`. It sums squares over 50 ms windows
    (the mean over channels) and dispatches each window's dBov.
    - A local track's is fed by its audio pump, on the pump's 20 ms clock,
      with the 48 kHz audio about to be encoded (mapped to at most two
      channels, so an `audio_source` with more measures the first two
      only, since #3204): after the zero padding,
      the `enabled` mask and a microphone's voice processing. A source that
      stops pushing, or a muted track, reads silence, as on the web, and a
      microphone's level is that of what it sends (echo removed). Not in
      `AudioSourceWriter::push` or the microphone callback, which see none
      of that (review of #3247).
    - A remote track's is fed with the decoded 48 kHz stereo PCM just
      before `mixer_push` (so before volume and pause). Packets stop when
      the far side stops sending, so the `rinch-rtc-levels` thread ticks
      every metering tap each window, and a tap with nothing for two
      windows reports silence once a window. Without it the last level,
      `speaking` included, stood until audio came back. The thread ends
      when no tap meters.
  - Voice processing (#3204, `native_media/apm.rs`): `sonora` 0.3, a
    pure-Rust port of WebRTC's audio processing module (AEC3, the noise
    suppressor, AGC2 with adaptive digital gain, the high-pass filter).
    Chosen over `webrtc-audio-processing` (which binds the C++ library: a
    system package or a C++ build) and over the speexdsp bindings (an older
    canceller, and C): same algorithms as the browsers, no system
    dependency, BSD-3-Clause.
    - Only a microphone's `LocalSource` has a `Switch` (`processing`, set
      once at open); `audio_source` tracks are sent as the app gives them.
      The pump owns a `Processor` and runs it on each 20 ms of 48 kHz audio
      (two 10 ms frames, sonora's unit) after resampling, before the level
      meter and the encoder, with or without a sender, so the canceller
      keeps adapting. `set_audio_processing` writes the `Switch` and bumps
      its generation; the pump reconfigures before its next frame
      (`apply_config`, or dropped entirely when all three are off).
    - The far-end reference is what is played: `mixer::mix` hands each
      block (48 kHz stereo, after volume and clamping) to `apm::played`,
      which appends it as mono to the queue of every processor with echo
      cancellation on (`REFERENCES`, weak; a processor drops its own to
      leave). The pump feeds the queued far end to `process_render_f32`
      ahead of each capture frame. The device latencies are never measured:
      AEC3's delay estimator finds the echo's delay itself
      (`set_stream_delay_ms` is left at 0).
    - Gain control is digital only (`input_volume_controller: false`): the
      OS's microphone volume stays the user's. It raises only what its RNN
      voice detector takes for speech; a steady tone is noise to it, which
      is why its test uses a synthesized vowel.
    - `testing::echo_return_loss_enhancement` reads AEC3's ERLE, which the
      pump stores after each block (near 0 until it adapts; cleared by the
      switch itself when echo cancellation goes off, and cleared again if
      the pump's store raced that).
    - The queued far end is shared out over a block's two capture frames
      rather than all fed ahead of the first, so a late pump does not hand
      AEC3 a long burst of render frames.
    - The web asks the browser instead (`wasm_media/processing.rs`): the
      three constraints on `getUserMedia`, and `applyConstraints` for a
      change, whose rejection is the error. `MICS` remembers what was asked
      per microphone.
  Things that are not obvious:
  - **Stopping a local track is synchronous with its pump** (#3288). The
    pump thread is never joined. Instead each tick, after its sleep, the
    pump takes `LocalSource::pump_turn` (`LocalSource::tick`), reads
    `stopped` under it, and holds it across the take from the source
    (`VideoSlot` / `AudioQueue`), the encode, the self-views and the
    hand-off to the senders. `LocalSource::stop` (from `stop_local`, so
    `stop` and drop) sets `stopped`, then takes the lock, and clears the
    subscribers and views before it lets go. So once `stop_local` returns,
    and so before the writer's `is_ended()` is true, nothing more is taken,
    encoded, sent or shown. The flag is set *before* the lock is taken
    because a std mutex is not fair: an overloaded pump (ticks longer than
    its period, so no sleep between them) wins the lock back each time,
    and would keep `stop` out for as long as it stays behind. Reading the
    flag set first, it ends at its next turn. The price is that `stop` can
    hold up the calling thread for one tick: an encode, or making an encoder.
    Before, the pump read an `AtomicBool` only
    at the top of its loop, then slept up to a period: a pump asleep at the
    stop took the next frame or 20 ms of samples on waking, and one that
    took a frame before the stop could still encode and queue it to the
    senders. On the web, `stop_local` clears the canvas timer and
    the audio pump's interval, which a browser never runs again after
    that, so nothing more is taken there either (`web_media.rs`'s
    `source_writers_keep_up_and_see_the_end` checks this).
  - **One webrtc-rs track per sender, for life.** webrtc-rs 0.21's
    `RtpSender::replace_track` swaps the track in its core but never binds
    the new handle, so its writes fail ("bind failed"). `replace_track` here
    re-points the sender's forwarder from one source to another, and the
    SSRC and sequence numbers run on, as a browser's replaceTrack does.
    `add_transceiver` makes its transceiver from a track of ours
    (`add_transceiver_from_track`) for the same reason. A transceiver that
    the far side's offer made still goes through webrtc-rs's
    `replace_track`.
  - **Senders are `TrackLocalStaticRTP`.** The worker packetizes each
    sender's frames itself (`forward`, one packetizer per sender), because
    the codec, and so the payloader, is known only after negotiation.
  - **The codec and payload type** come from `RtpSender::get_parameters`,
    polled on a 250 ms tick until known. They are kept per sender: the
    parameters of a replaced track report no codecs. The sender's codec goes
    into an `AtomicU8` the pump reads (`wanted_codecs`), so the pump encodes
    once per codec in use and nothing before any is known.
    rtc has no sender while the transceiver's direction does not send, so
    `get_parameters` fails then: `forward` keeps waiting rather than ending
    (a track added and set `RecvOnly` before the first offer, as Postrinch
    does, never sent once the direction came back to `SendRecv`; #3276).
    The worker ends a forwarder whose sender is gone: on close, on
    `replace_track`, and when its transceiver stops (`stop_sending`, here
    or by a rejecting description).
  - **A transceiver's kind** is webrtc-fork's `RtpTransceiver::kind`. One a
    remote offer made has neither a sender track nor a receiver until media
    flows, and read from those an answerer's audio transceiver was called
    video (#3276; `tests/it/media_answerer_section.rs`).
  - **A remote track's kind and id** are the stack track's. Its kind is the
    section's, whatever the far side's description says; a track with none
    is not handed over, and `on_error` says so (`RtcError::Media`): it is
    never guessed to be video (#3974). Its id is the far side's `a=msid`,
    and one of its own when there is none or another section has the same
    (#3989). It stays for as long as the description gives the section the
    same name, also when the other section with that name stops or pauses.
    The stack delivers packets by track id, so two sections with one id
    were one track. Chrome 159
    and Firefox 161 make up an id for a section with no `a=msid`; for the
    same one twice Firefox does too, and Chrome refuses the description.
  - **A stream the description does not declare** (no `a=ssrc`, no rids) is
    allowed on any number of sections, as in both browsers (#3989). Its
    packets go to the section their MID header extension names, else to
    the only one whose payload type it is, else nowhere (RFC 8843 9.2;
    measured: neither browser plays two audio sections with neither SSRC
    nor MID). The sections that count are those the applied descriptions
    set up to receive, and while an offer is open also those it adds: the
    far side may send for them before its answer arrives. So an open offer
    costs a call no media unless it makes the payload type ambiguous. A
    stopped section counts until a description without it is applied, and
    its known SSRCs are not matched by payload type after that.
    `media_engine` asks for the MID on audio too. A
    retransmission (RTX) or FEC packet never opens one.
  - **One table says whose an SSRC is** (rtc-fork's
    `peer_connection/remote_streams/`; its module docs list the ways in and
    out and the invariants, which debug builds check after every change).
    The tracks' codings, the interceptors' bindings and the statistics are
    made from it. A stream comes in by a description, a MID or a payload
    type. A sender stops sending the MID and RID once they are
    acknowledged, so a learned stream stays through a renegotiation and a
    pause. It goes when its transceiver stops or is rejected, the
    connection closes, the description names the section's streams another
    way, or a newer packet's MID names another section. Late packets of a
    section that is over reach nobody.
  - **Per-section stream state is bounded.** Each layer is kept once, with
    16 streams (a section without rids is one layer), and a section has 64
    in all; past that, the one not heard for the longest time goes, so a
    sender may change its SSRC as often as it likes. webrtc-fork has one
    entry for each receiver: a track that a renegotiation replaces ends. A
    peer remembers its live tracks and the newest 64 ended ones
    (`ENDED_KEPT`); an older one answers as after the peer has closed.
  - **Media that beats the answer** opens no track. A section turns to
    receiving with the remote offer, or with our own `set_direction`, but
    its receiver gets the far side's track only when the answer is set, and
    the far side may send before that. The stack drops those packets; the
    first one after the answer opens the track. Up to #3974 a call with one
    section got `on_track` twice: a "video" with an empty id, then the real
    track. Dropped packets start no NACK, receiver report or inbound stats
    (those begin with the first packet of an opened stream), and
    transport-wide feedback counts them as received, or starts after them
    when they are the call's first media, so none is reported lost. A video's first keyframe can be among them: the reader asks for a
    new one.
  - **Codec order.** `media_engine` registers VP8 (only with `media-vp8`)
    then H.264 (when `h264_available()`: built from source, or Cisco's
    binary loaded), no RTX. Without `media-vp8` the `VideoCodec::Vp8`
    variant, the VP8 payloader/assembler and `native_codec/vp8.rs` are
    cfg'd out, and `VideoCodec::from_mime("video/VP8")` is `None`, so a
    stream in VP8 is never decoded. Test hooks: `testing::prefer_h264` puts
    H.264 first, `testing::h264_only` drops VP8 (`media_echo --h264-only`);
    both are read when the worker builds the peer's connection, and both
    change nothing in a build without VP8, which is H.264-only already.
    `tests/it/media_codecs.rs` checks both builds: with VP8, the order and a
    VP8→H.264 renegotiation; without, that a VP8-first offer (a browser's,
    munged in) is answered with H.264 alone and flows both ways.
  - **An offer with no video codec in common is reported.** After a remote
    *offer* is applied, `PeerWorker::check_remote_offer` runs
    `unanswerable_video` over it: a live (port not 0) video m-line listing
    codecs, none of them in `video_codecs()`, gets one
    `on_error(RtcError::Media(..))` naming both sides' codecs and the cure
    (`media-vp8` for VP8, `load_openh264` for H.264 not yet loaded). The
    answer still rejects that m-line (port 0) and the call goes on; webrtc-rs
    itself says nothing, so before this a VP8-only offer to a build without
    `media-vp8` lost its video silently (#1975's review;
    `tests/media_vp8_only_offer.rs`).
  - **A video codec that fails is reported, and the track stays live**
    (#3280). An encoder that cannot be made, or whose encodes fail, gives
    each peer with a sender of that codec one `on_error(RtcError::Media(..))`
    naming the local track id, the codec and the error
    (`LocalSource::report_codec_failure`). The pump retries the encoder each
    frame (a new size may work) and stays quiet until the codec has produced
    a frame again; a failure after that is told again, and a sender that
    joins meanwhile is told too. A decoder that cannot be made gives the
    receiving peer one error naming the remote track id
    (`start_video_decoder`). A frame that fails to decode is not reported:
    loss does that, and the keyframe request recovers it. **Neither ends the
    track**, as in a browser: Chrome and Firefox report a codec failure
    (an `RTCError`, a log, stats), and the `MediaStreamTrack` stays `live`,
    because a track is its source (the camera still works, and a self-view
    keeps showing it), not its encoding; a remote one just shows no new
    frames. An app that wants to stop the call or switch codec does so
    from `on_error`. Tests inject the failure
    (`testing::fail_video_codecs`): `tests/it/media_codec_failure.rs`.
  - **Trap: a sender track's codec label.** rtc uses it twice.
    `codec_preferences_from_encodings` makes it the transceiver's only
    codec preference (a labelled track offers that codec alone), and
    `interceptor_local_streams_op` binds the sender to the interceptors
    (NACK responder, sender reports) only if the label is among the
    negotiated codecs, so an unlabelled track is never bound and nothing
    is retransmitted. `video_label` picks the label (the remote offer's
    first supported codec, else ours) and the worker resets the
    transceiver's preferences to all codecs, the label first. rtc binds a
    sender once, in `start_rtp_senders`, when the description that
    completes its first negotiation is applied, so a label the
    negotiation leaves out would send unbound (no retransmission, no SRs).
    The worker relabels such a sender just before that binding (#1954):
    after a remote offer is applied (the binding comes with our answer),
    to the first codec in the sender's `get_parameters`; before a remote
    answer is applied, to the first codec of that sender's m-section
    (found by mid) that we have. `relabel` passes a fresh
    `TrackLocalStaticRTP` (same track id, stream and SSRC) to the
    sender's `replace_track`, which in webrtc-rs swaps only rtc's copy of
    the track: the webrtc-rs track the forwarder writes to stays bound
    and RTCP still reaches it by track id. Once a negotiation completes,
    `check_labels` marks each newly negotiated video sender settled and
    logs one `tracing` warning for one still unmatched; settled senders
    are never relabelled. `tests/it/media_unlabelled_codec.rs` counts SRs in
    a UDP relay for both shapes (answerer's track before an offer without
    VP8, offerer's VP8 label left out of the answer).
  - **No RTX.** rtc's NACK generator records arrivals by SSRC before RTX
    is resolved, so an RTX repair never counted and the same packet was
    NACKed every 100 ms. Without RTX registered the responder resends the
    original packet. `tests/it/media_wire_loss.rs` drops packets in a UDP
    relay between the peers, which is the only place loss is visible to
    the interceptors.
  - **Receive by payload type.** `read_remote` maps payload types to codecs
    from the receiver's `get_parameters` (refreshed on an unknown one) and
    rebuilds the decoder and `Assembler` when a packet's codec differs
    from the current one.
  - **Keyframes.** On request, plus a 10 s backstop. The default
    interceptors deliver no PLI/FIR to the sender
    (`TrackLocalEvent::OnRtcpPacket` fires only for packets an interceptor
    marks), so `KeyframeRequests`, last in the chain, marks them
    `Attribute::DeliverToApplication`; the worker's `poll_rtcp` sets the
    pump's keyframe flag. Also a keyframe on a new sender, on the codec
    becoming known, and on enable (which also re-reads the source's slot,
    so a still picture comes back).
  - **Receive.** `Assembler` is a `SampleBuilder` per codec (512 packets,
    `with_max_time_delay(500 ms)`: without it one lost packet stalled every
    later frame). A sequence gap still open after `REPAIR` (200 ms: time for a
    retransmission) sets `KeyGate::awaiting`: a PLI goes at once (and
    every 500 ms while it stays set), and frames are held back from the
    decoder until `VideoCodec::is_keyframe`; it starts set, a codec change
    sets it, and so does a jump of over 256 (`gate_tests`). The decoder thread sends a PLI on a decode error (at
    most once a second). The sender honours at most one keyframe request
    a second.
  - **Rate.** `PumpEncoder` per codec: a new cap goes to the running
    encoder (`VideoEncoder::set_bitrate`), and a send budget gates every
    frame, keyframes included (the request flag is cleared only when a
    keyframe goes out). libvpx gets `VP8E_SET_MAX_INTRA_BITRATE_PCT`, a
    fixed one-period duration per frame and a synthetic pts (frame count
    × period): given the real gap or the wall clock, its rate control read
    the budget's skipped frames as a slower stream and made larger frames
    (180 KB, or 4 fps on camera-like content at 300 kbps). Keyframe
    requests are per encoder (`PumpEncoder::key_pending`). `forward`
    paces a frame's packets at `Encoded::pace_bps` (2.5 × the bitrate).
  - **RTP timestamps** step by the time since the codec's last frame
    (`PumpEncoder::last_sent`), not by 1/fps, before the frame:
    `forward` calls `skip_samples` and then `packetize(…, 0)`.
  - **Sizes.** The pump scales a picture under 16 pixels a side up by a
    whole factor (openh264's minimum) and drops an odd last row or column.
  - **Mute.** webrtc-rs reports no mute when negotiation stops a track's
    media (inactive, sendonly on our side). `PeerWorker::refresh`, which
    runs after every offer, answer and remote description, mutes the
    remote tracks of transceivers that no longer receive. The reader
    unmutes on the next packet.
  - **A remote track belongs to its receiver**, not to a track id
    (`PeerWorker::remotes`, one entry per transceiver; #3989). Names move
    between sections, so two tracks can have had the same id. Every
    `on_track` is a new track with a key and a reader of its own: the
    worker finds its receiver by the track itself (`Arc::ptr_eq`) and ends
    the one that receiver had. A track whose receiver has a newer one by
    then is not handed over. A reader ends its own key only, so an end that
    comes late ends no other track. A pause makes no `on_track`.
  - **Rollback.** `apply_remote` rolls our pending offer back
    (`SetLocal(rollback)`) before an incoming offer, because webrtc-rs has
    no implicit rollback. An explicit `Description::rollback()` goes to
    SetLocal or SetRemote by which offer is pending
    (`pending_local_description`). `testing::pending_descriptions` reads the
    native state back, so a test checks that a rollback happened, not just
    that it returned `Ok`.
  - **Mirror.** The app side answers `transceivers()`, `mid()` and the
    directions from `MIRRORS`. `add_track` and `add_transceiver` push an
    entry at once; `refresh` fills in mids and negotiated directions. The
    direction *asked for* is the app's own and `refresh` leaves it
    alone (a SetDirection still on its way would otherwise be overwritten).
  - **Audio.**
    - Sources are resampled linearly to 48 kHz (`Resampler`), not with
      rubato as the record said: one small resampler shared with playback,
      no new dependency. Fine for voice; a music app may want better.
    - A source rate that isn't a multiple of 50 Hz (11025, 22050) carries
      its remainder from one 20 ms tick to the next.
    - Remote Opus goes through `OpusJitter` on the worker: ordered by
      extended sequence number, duplicates and late packets dropped, one
      packet held (`OPUS_HOLD`; more outlasts the mixer's 60 ms), a loss
      rebuilt from the next packet's in-band FEC or concealed by PLC. The
      encoder has in-band FEC on, expecting 10% loss. libopus writes FEC
      only for frames its voice detector calls active speech: a steady tone
      (the loopback tests' source) gets none, which is why `jitter_tests`
      encodes a gliding, syllabic buzz.
    - `OpusJitter` resyncs on a jump: more than `MAX_GAP` (15) packets
      ahead skips instead of concealing, more than `MAX_LATE` (50) behind
      starts again; concealment is one packet's duration (`frame`, the
      last decoded packet's; FEC uses the next packet's).
    - The send side trims a backlog past 60 ms down to one tick
      (`audio_pump`), so a stall leaves no lasting latency.
    - The per-track buffer: 60 ms before it starts, 300 ms at most, and
      trimmed to 80 ms past 160 ms (`DRIFT_HIGH` / `DRIFT_TARGET`: a sender
      whose clock runs fast).
    - The output's rate is published only once the stream is open (0 until
      then), so the resampler never runs at the wrong rate.
    - One mixer feeds one rinch-av output, opened on its own thread on the
      first remote audio. With no device (a CI runner) that is reported
      once as `RtcError::Media`, and decoding carries on.
    - `testing::capture_audio_output` replaces the device with a 20 ms
      pull into a buffer.
    - A remote track is mixed silent until the app's `on_track` has run
      for it (`RemoteSink::announced`, set by `media::dispatch` right after
      the callback; #2649). The reader decodes from the first packet, one
      hop to the peer's thread before the app sees the track, and a track starts
      playing: without the gate, audio arriving in that hop was heard at
      full volume although the app paused the track in `on_track`
      (ui-zoo's in-page call, once in CI). Samples in the hop are drained
      as silence, not held. The web needs nothing: its `<audio>` is made
      and `on_track` runs in one task.
  - **Video sink (M6).** `rinch_core::video_sink` holds the factory the
    shell installs (`rinch::render_surface::create_video_frame_sink`) from
    `RinchRuntime::new`; `video_sink::installs_on_this_thread` lets a test
    see it. rinch-video's `set_frame_sink_factory` forwards to it, and so
    now takes a `Send + Sync` factory (an API break).
    `MediaView`'s sink is created on the thread of its document (the surface
    registry is thread-local) and dropped by the view's scope cleanup.
  - **Ready on the first frame (#3271).** `create_view` stamps
    `data-viewport-ready="false"` and a black background, and
    `rinch_dom::paint::viewport_ready` paints no surface until it reads
    `"true"`. A local track's and a remote track's views are one `Views`
    (`native_media/view.rs`): `deliver` feeds the sinks and, on the first
    frame since a view was added, sends `view_ready` to each view's
    thread. Until #3271 only `RemoteSink::deliver` readied its views, so a
    local camera's self-view got every frame and stayed black. `add`
    resets `shown` under the list's lock, or a frame delivered between the
    reset and the push readied only the older views and left the new one
    black. A still `video_source` pushes no new frame, so the video pump
    also shows its current picture again while `Views::waiting` (a view
    added since the last frame). `tests/it/media_view.rs` mounts views in
    rinch-core's mock document with a recording sink factory, on the fake
    camera.
- **Trap: `MediaStreamTrack` and `MediaStream` have an inherent `clone()`**
  (JS `clone()`, which makes a *new* track), and it outranks `Clone::clone`.
  `track.clone()` handed the sender a copy that `set_enabled` never
  reached: the first test run sent the box while "disabled". Write
  `Clone::clone(&track)`. `testing::sender_track_id` pins it.
- **Tests:**
  - `tests/it/web_media.rs` runs two peers in the page with synthetic sources.
    It covers:
    - a moving box through `video_source`: at least 80% of frames show it,
      checked by its bright bounding box;
    - disabled sends black;
    - `replace_track` with no negotiation;
    - `set_max_bitrate`;
    - Inactive mutes the far side after renegotiating;
    - close ends the remote track;
    - a 440 Hz tone through `audio_source`, analysed on the far side;
    - `MediaView` mounted through rinch-web and read back;
    - recvonly and the refusals.
  - The crate's `webdriver.json` allows autoplay.
  - Native unit tests (`src/tests.rs`, `media_events`) dispatch media
    events by hand.
- **Review of #1933, as fixed:**
  - Remote tracks are deduplicated on the browser track: `track` fires again
    when a transceiver comes back from inactive.
  - `on_frame`'s loop is a `Loop` the `RemoteWeb` can stop. A
    requestVideoFrameCallback closure holds itself to re-register, and a
    video that presents no more frames never calls it again, so close and
    `ended` break it from outside.
  - `audio_source` keeps the AudioContext's `statechange` handler and a
    window gesture listener while the context is held (`LocalStatus`).
  - `getUserMedia` runs in its own task (`request`, with a one-shot
    channel), so a dropped future leaves no device on: `keep_local` stops a
    track whose handle is gone.
  - `MediaView` clears `srcObject` from a scope cleanup.
  - Signalling state is tracked in the registry per request kind
    (`SignalingOp`). An offer in flight reads as `HaveLocalOffer`.
  - Test hooks: `video_frames_taken`, `audio_samples_taken`,
    `sender_track_id`, `remote_audio_elements`, `live_local_tracks`.
  - CI runs `web_media` in Firefox after a null PulseAudio sink is started.
    CI also runs `web_media_native` (a desktop peer, `media_echo`, against
    the browser) in Chrome over VP8 and over H.264, and in Firefox over VP8
    (CI's Firefox has no OpenH264 plugin). The VP8 echo (27812) is built
    with `media,media-vp8`; the H.264 echo (27813) is a plain `media` build
    copied to `media_echo_h264`, the build an app gets by default.
    It passed without one too, but rinch-av's capture needs it. A Chrome
    step without the autoplay flag pins `WaitingForGesture`
    (`RINCH_RTC_NO_AUTOPLAY`).
- **Known gaps:**
  - The worklet-or-processor choice is not reported.
  - The gesture that unblocks autoplay is the app's job.

### Screen share (#3207)

`LocalTrack::screen(ScreenOptions)` is a local video track like a camera's.
The backends' `open_screen` gives the future.

- **Desktop (`native_media/screen.rs`).**
  - The picker is behind `ScreenHost`, a process-wide seam: `System` is
    rinch-screen-capture's portal and PipeWire stream (Linux, `media-screen`;
    `NotSupported` elsewhere), and the tests install `FakeScreen`
    (`screen_fake.rs`, `testing::fake_screen`). **`testing::reset_devices`
    installs a fresh fake too**, so no test can reach the real portal.
  - `ScreenHost::availability` answers `LocalTrack::can_share_screen`
    without a picker, and `open` returns the same refusal before one. The
    system's is `rinch_screen_capture::availability()`: whether libpipewire
    loads. `FakeScreen::set_available(false)` plays a machine without it.
  - **libpipewire at run time (#3325, #3326).** rinch-screen-capture links
    no PipeWire and generates no bindings. `pipewire_capture/`:
    `ffi.rs` declares by hand the 18 functions and the libspa structs used
    (`spa_buffer`/`spa_data`/`spa_chunk`, `spa_hook`, the loop's utils
    interface, `pw_stream_events` version 0), all fixed by the
    `libpipewire-0.3.so.0` soname's ABI; a test checks their offsets.
    `loader.rs` opens the library by that soname at the first share (or
    `availability()`), calls `pw_init` and keeps it for the process, as
    rinch-video keeps libmpv; a library that fails is closed and the next
    ask starts over. `pod.rs` writes the `EnumFormat` offer and reads the
    negotiated `Format` (libspa's pod builder and parser are inline header
    code), tested against bytes pipewire-rs 0.8 wrote. `stream.rs` runs the
    loop: the timer (`pw_loop_add_timer` is an inline call through the
    loop's utils before libpipewire 1.4, so it goes through the interface)
    and every object are freed in reverse order, before the state the
    callbacks point to. A panic in a callback ends the share rather than
    unwinding into C. Before this the `pipewire` crate linked the library
    (an app without PipeWire did not start) and `libspa-sys` 0.8 ran
    bindgen 0.69, whose output lost `spa_pod_builder`'s fields under
    libclang 22.
  - **One ashpd runtime (#3322).** The portal is ashpd on tokio, and so is
    rinch's rfd (`default-features = false`, `xdg-portal` and `tokio`);
    ashpd does not compile with both its runtimes, so rfd's default
    `async-std` beside screen share broke an app with file dialogs. CI's
    `clippy` job builds the two features together and fails if ashpd's
    `async-std` or PipeWire bindings come back.
  - `open` blocks until the person picks, so it runs on its own thread
    (`rinch-rtc-screen-<key>`) and hands the capture to the future through a
    oneshot. The future finishes on the thread that asked: the track's
    `LocalSource` and pump start there, and the capture handle is kept in
    `CAPTURES` (`Capture::Screen`), so `stop_local` (`stop`, drop) drops it,
    which ends the portal session. A future dropped while the picker is
    open drops the receiver, and the share is dropped on the picker thread.
  - Frames arrive on the capture's thread at the screen's size. `frame_feed`
    fits them to `max_width`×`max_height` (shape kept, never enlarged,
    `fit`) with a box filter (`scale_down`: thin text fades rather than
    vanishing) and pushes them into the track's `VideoSlot`. The pump then
    treats it as any source: unchanged frames are skipped, a still screen is
    re-sent every 500 ms. rinch-screen-capture caps the buffers at
    `fps` (`pipewire_capture/throttle.rs`). A screencast sends a buffer
    only when the picture changes, so one that comes too soon is held,
    not dropped (it may be the last before the screen goes still), and
    the capture loop's timer delivers it when its turn comes.
  - The source carries `ContentHint::Detail` (`LocalSource::set_hint`).
    The pump hands it to `native_codec::new_encoder`: openh264's
    `ScreenContentRealTime` usage, libvpx's `VP8E_SET_SCREEN_CONTENT_MODE`.
    `LocalSource::bitrate` uses `screen_bitrate` for it (2.5 Mb/s above
    1280×720, 1.5 above 640×480, 0.8 below) before any cap.
  - **The end of a share.** rinch-screen-capture reports the person's "Stop
    sharing" through `ScreenCapture::on_ended`: the portal session's
    `Closed` signal, or the PipeWire stream leaving the graph
    (`Unconnected`, `Error`). Our own `stop` or a drop never fires it.
    `open_screen`'s `on_ended` posts `stop_local` and `local_ended` to the
    track's thread, as an unplugged microphone does. A share ended before the
    future finished (`ended_early`, or the end already run) comes back as
    an ended track, and its capture is dropped. `on_ended` does not fire
    for an already-ended track, so the guide's recipe checks `ended()`.
- **Web (`wasm_media/screen.rs`).** `getDisplayMedia` with
  `{ video: { width: {max}, height: {max}, frameRate: {max}, cursor }, audio:
  false }`, called synchronously in `open_screen` (inside the app's click
  handler, where a browser allows it), awaited through `request_with` (the same own-task request as
  `getUserMedia`, so a dropped future leaves nothing on). The track gets
  `contentHint = "detail"` (by `Reflect`: web-sys lacks it) before
  `keep_local`, whose `onended` ends the local track when the person stops.
  `testing::fake_display_media` replaces `getDisplayMedia` with a test's
  function. A dismissed picker's `NotAllowedError` maps to
  `PermissionDenied` (`gum_error`).
- **The far side.** A browser does not end a remote track when its sender's
  source ends: the app stops the transceiver and renegotiates (the guide's
  recipe). A browser offers a stopped transceiver's m-section with port 0.
  The native worker's `refresh` ends every remote track whose m-section the
  negotiated descriptions reject (`worker/rejected.rs`, `rejected_mids`:
  port 0, not `bundle-only`). It aborts the track's reader and emits
  `Ended` once (`remote_ended`, shared with the reader's own end).
  webrtc-rs has no end for that case: it stops the transceiver, but its
  `TrackRemote` reports nothing. Upstream 0.21.1 also offered a stopped
  transceiver on port 9 with `a=inactive`; the rtc fork (below, "The
  webrtc-rs forks") offers and answers it on port 0, as a browser does, so
  the far track ends between two desktops too (#3267).
- **Tests.** `tests/it/media_screen.rs` (native, fake picker): an
  800×500 screen reaches the far peer at 400×250 with its box intact, the
  screen bitrate is chosen, "Stop sharing" ends the local track once, the
  transceiver's stop then sends a port-0 offer and answer and ends the far
  track once, a refusal is
  `PermissionDenied`, `stop` and drop end the share, and a share stopped
  before the future finished comes back ended.
  `tests/it/web_screen.rs` (browser, a canvas stream as the "screen"):
  the constraints asked for, `contentHint`, frames at the far peer, the
  `ended` event and the far end after renegotiating, and a refusal.
  `an_unavailable_screen_share_is_not_supported_before_any_picker` checks
  `can_share_screen` and a refused share with no picker opened.
  rinch-screen-capture's own unit tests cover the stride-aware conversion,
  which stream states end a share, the pods, the FFI layouts, the loader
  (a missing library is `Unavailable`; libc is refused for lacking
  `pw_init`; the installed one loads, required where CI sets
  `RINCH_REQUIRE_LIBPIPEWIRE`), and that the test binary has no
  `NEEDED` libpipewire (`readelf -d`).

## The call demos, and what they replaced (#1916, step 4)

`rinch-webrtc` (a str0m 0.7 media crate that never carried media),
`rinch-signaling` and `rinch-signaling-server` were removed in the same PR
that ported their two users onto rinch-rtc, so the tree never had two call
stacks or none (M12). Their workspace members went with them; str0m 0.7,
its vendored OpenSSL build (`openssl-src`), `audiopus_sys` and
`sctp-proto` 0.3 left `Cargo.lock`. str0m 0.24 stays, as rinch-rtc's
test-only interop peer, and with it `sctp-proto` 0.10.

- **`examples/video-call`** (two machines). JSON over a rinch-ws socket to
  `examples/rtc-room-relay`, which forwards text between the two peers of
  a room and adds `{"type":"peer-joined"}` (to the one already waiting)
  and `{"type":"bye"}` (to the one left behind). The waiting side offers
  on `peer-joined`; the newcomer is the polite one. Both senders exist
  before the first offer (video: `add_track` of a generated pattern;
  audio: `add_transceiver(Audio, SendRecv)` with no track), so "Start
  camera", "send a test pattern instead", mute and video off are all
  `replace_track` / `set_enabled`, never a renegotiation. The relay is a
  library with a thin binary (`rtc_room_relay::run`), so video-call's
  `src/tests.rs` starts one on an ephemeral port and runs two calls
  through it with no window: who offers, the pattern arriving both ways,
  "bye".
- **ui-zoo's WebRTC section** (`sections/webrtc_call.rs` for the logic,
  `webrtc.rs` for the rsx). Two peers in the window, signalling by direct
  hand-off. A sends a pattern and a 440 Hz tone, B a pattern back;
  `negotiate` offers A→B, then B→A only if B's transceiver found no m-line
  in A's offer (so it does not depend on whether the backend reuses B's
  `add_track` transceiver for A's m-line). The sources are fed by
  `set_interval` on the UI thread, which works the same on desktop and
  web. The call is made during the section's render: peers, timers and
  callbacks are the section's, and `on_cleanup` closes it.
  `tests/it/webrtc_in_page.rs` runs that logic with no window (the test
  thread as main thread, as rinch-rtc's own tests do).
- **Devices open only from a click.** video-call's "Start camera", the
  WebRTC section's "Use camera", and the av section's "Start camera" /
  "Start microphone" are the only paths to a camera or a microphone; the
  av section used to open both while rendering. Other buttons reach other
  devices: the av section's "Share screen" (screen capture) and the mic
  test's "Play" (an audio output). `rinch_av::testing` (behind rinch-av's
  `test-util` feature, off by default; ui-zoo's dev-dependency turns it
  on) counts every device open in rinch-av and can deny them before they
  reach hardware;
  `examples/ui-zoo/tests/it/av_opens_no_device.rs` renders the av section
  with devices denied and asserts zero opens, then clicks both buttons as
  its positive control.
- **A track held at thread exit.** A `LocalTrack` kept in a signal (or any
  thread-local registered before rinch-rtc's tables) is dropped during
  thread-local teardown, after `LOCALS` and `CAPTURES` are gone. Its drop
  uses `try_with` for them: with `with` it panicked there, which aborts
  the process (`tests/it/media_drop_at_exit.rs`).
- **A peer held at thread exit.** `PeerInner::drop` reaches the registry
  (`registry::remove_peer`), `SENDING` (`native_media/transceivers.rs`) and, on the web,
  `wasm::PEERS` and `PEERS` (`wasm_media/local.rs`), all with `try_with` (#1916, #1952).
  `tests/it/review_peer_drop_at_exit.rs` is the order-dependent shape (a peer in
  an app's thread-local); `tests/it/peer_drop_in_registry_teardown_1952.rs` the
  forced one, a peer owned by another peer's callback and so dropped by the
  registry as it is destroyed.
- **CI.** With ui-zoo and video-call in the workspace, every `--workspace`
  build compiles `media` (openh264 and libopus, both from source). Nothing
  in the workspace turns on `media-vp8` (VP8, on the system libvpx), so
  `libvpx-dev` is installed only where it is named: the `feature-gated-2`
  test shard (`cargo test -p rinch-rtc --features media,media-vp8`), the
  `clippy` job's `media,media-vp8` and `media-cisco-openh264,media-vp8`
  lines, and `test-wasm` (the VP8
  `media_echo`). The other shards, the docs build and the visual tests
  need no libvpx (until 2026-10-28 VP8 was part of `media` and they all
  installed it).

## The webrtc-rs forks

`webrtc` and `rtc` come from joeleaver/webrtc-fork, pinned by rev. Its `rtc` submodule is
joeleaver/rtc-fork. What they change from upstream 0.21.1: a stopped transceiver's m-section
goes out on port 0, as a browser's does, and a rejecting offer or answer stops the transceiver
on the other side; `a=inactive` is a direction (it mutes, and can come back), not a stop, and an
answer's direction is intersected with the offer's; and every transceiver has a receiver, so a
section the answerer made while it did not receive gets the far track once the offerer sends on
it, and a transceiver knows its own kind (#3276); and a stream the description does not declare
opens no track before the answer is set (#3974), finds its section among several and stays with
it through renegotiations, every section's track has an id of its own that lasts, and
per-section stream state is bounded (#3989). Between two desktops, stopping the transceiver now ends the far track
(`worker/rejected.rs` ends it, as it does for a browser's offer; #3267). Why there are two
forks, the revs, how to move a fix in, and how to check there is one `rtc`:
`dependencies.md` "webrtc-rs Forks".

## Known gaps

- On native, TURN is UDP only (D11; #1917).
- Screen share has no macOS or Windows backend yet (#3265).
- An unpatched webrtc-rs peer stops a transceiver with port 9 and `a=inactive`, not port 0: a
  rinch peer reads that as a pause, so its remote track mutes and does not end. Browsers and
  rinch peers send port 0.
- On native, an in-band channel's stream id is unknown (webrtc-rs 0.21 does
  not expose it).
- rtc-sctp's full-window escape may let an endless fragmented message grow
  without bound (#1913, upstream).
