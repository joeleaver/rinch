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
  make their own.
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

## Untrusted players

Three layers, each of which is tested to hold alone where it can be:

1. **`local_stream.rs`.** The app's process opens the file and checks it is a
   regular one. mpv reads it through a `stream_cb` protocol, by a URL that works
   once. mpv has no path to look beside or to resolve a reference against.
2. **`untrusted.rs`.** Options set before `mpv_initialize`. Read its module
   comment before changing a value. An option is `Required`, or `IfPresent`
   (newer than the oldest mpv, or not on every platform), or part of a group
   that a build without scripting lacks as a whole (`Lua`, `Scripting`). One
   that exists and refuses its value always fails the player. Which versions
   lack which is printed by
   `every_option_is_set_after_the_core_is_initialized`.
3. **`frame_size.rs`** and the two refusals in `mpv_player.rs`
   (`FileLoaded`, `render_sw_frame`), for what is decoded all the same.

Traps found while making it:

- **`avformat_find_stream_info` decodes**, with decoders that get none of
  `vd-lavc-o`. 2 MB of AVI with one huge PNG made it allocate 800 MB on
  opening, before mpv had chosen a decoder. `codec_whitelist=none` in
  `demuxer-lavf-o` stops those decoders and not mpv's
  (`tests/decoder_memory.rs`).
- **`max_pixels` is compared with the padded picture** (200 is 256 for PNG), so
  the decoder's limit has to allow for it.
- **mpv does not fail on a bad entry of a key-value option** such as
  `vd-lavc-o`: FFmpeg drops it when it is used. So their effect is tested, not
  only their value.
- **`pause`'s first report can come after the error** of a file that failed at
  once, and overwrote it. An untrusted player keeps a failure
  (`MpvPlayer::reject`) until the next source.
- **Events are late.** After a new source is set, reports about the last one are
  still queued: a failure and FILE_LOADED are matched by playlist entry id, and a file
  is refused for its size only after its FILE_LOADED, by the size mpv gives
  then. (`path` does not tell: it was seen naming the new file while `dwidth`
  was still the old one's.)

## Tests

`src/native/tests/` plays files built byte by byte (`media.rs`). Each hostile
file is also played by a trusted player, which must fall for it: without that, a
file that does nothing would pass. `ao=null` is set on every core.

They need a libmpv, and print `SKIPPED` without one. `RINCH_REQUIRE_LIBMPV=1`
makes that a failure; CI's `test` shards set it and install `libmpv2`.
`RINCH_TEST_LIBMPV=/absolute/path` runs them against another version: do that
for the oldest and newest you can get when touching `untrusted.rs`. The loader's
own tests (`loader_tests.rs`, `tests/loading.rs`) need none: they compile stub
libraries with `rustc`.
