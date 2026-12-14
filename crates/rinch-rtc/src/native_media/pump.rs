//! The pump threads that encode a local track: video (one encoder per
//! negotiated codec) and audio (resampled, processed, Opus).

use super::*;

/// One codec's encoder in a video pump.
struct PumpEncoder {
    enc: Box<dyn VideoEncoder>,
    /// The size it was made for (a new size makes a new encoder).
    w: u32,
    h: u32,
    bitrate: u32,
    /// Bits the send budget has left (negative: overspent).
    budget: f64,
    at: Instant,
    /// A new encoder: its first frame is a keyframe.
    fresh: bool,
    /// A keyframe was asked for and this encoder has not sent it yet.
    key_pending: bool,
    last_key: Instant,
    last_sent: Option<Instant>,
}

/// Video: at the track's fps, the latest frame to the self-views and, when
/// a sender carries the track, encoded once per codec the senders
/// negotiated (H.264, VP8) to every sender of that codec.
pub(super) fn video_pump(src: Arc<LocalSource>) {
    let Some(slot) = src.video.clone() else {
        return;
    };
    let period = Duration::from_secs_f64(1.0 / f64::from(src.fps));
    let mut next = Instant::now();
    let mut seen = u64::MAX;
    let mut frame: Vec<u8> = Vec::new();
    let mut black: Vec<u8> = Vec::new();
    let (mut w, mut h) = (0u32, 0u32);
    // One encoder per codec the senders negotiated.
    let mut encoders: HashMap<VideoCodec, PumpEncoder> = HashMap::new();
    let mut last_encode = Instant::now() - Duration::from_secs(1);
    // Per codec that is failing (no encoder, or its encodes fail): the peers
    // told so far. Cleared by the codec's next good frame, so a failure
    // after a recovery is reported again.
    let mut failing: HashMap<VideoCodec, HashSet<u64>> = HashMap::new();
    let mut was_enabled = true;
    let started = Instant::now();
    loop {
        next += period;
        let now = Instant::now();
        if next > now {
            std::thread::sleep(next - now);
        } else {
            next = now;
        }
        // Held to the end of this tick: a `stop` that came during the
        // sleep is seen here, and one that comes now waits until this
        // tick's frame is taken, encoded and sent (#3288).
        let Some(_tick) = src.tick() else {
            break;
        };
        let enabled = src.enabled.load(Ordering::Acquire);
        if enabled && !was_enabled {
            // Re-read the source on enable: a still source pushes no new
            // frame, and what is shown must be its picture again.
            seen = u64::MAX;
            src.request_keyframe();
        }
        was_enabled = enabled;
        let seq = slot.seq.load(Ordering::Acquire);
        let fresh = seq != seen;
        if fresh {
            seen = seq;
            if let Ok(l) = slot.latest.lock()
                && let Some((rgba, fw, fh)) = l.as_ref()
            {
                // openh264 takes nothing under 16 pixels a side: a smaller
                // picture is scaled up by a whole factor (each pixel a
                // k×k block). Then the codecs want even dimensions: an odd
                // last row or column is dropped.
                let (fw, fh) = (*fw as usize, *fh as usize);
                let k = 16usize.div_ceil(fw.min(fh)).max(1);
                let (ew, eh) = ((fw * k) & !1, (fh * k) & !1);
                (w, h) = (ew as u32, eh as u32);
                frame.resize(ew * eh * 4, 0);
                if k == 1 {
                    for row in 0..eh {
                        let s = row * fw * 4;
                        let d = row * ew * 4;
                        frame[d..d + ew * 4].copy_from_slice(&rgba[s..s + ew * 4]);
                    }
                } else {
                    for y in 0..eh {
                        for x in 0..ew {
                            let s = ((y / k) * fw + x / k) * 4;
                            let d = (y * ew + x) * 4;
                            frame[d..d + 4].copy_from_slice(&rgba[s..s + 4]);
                        }
                    }
                }
                slot.taken.fetch_add(1, Ordering::Relaxed);
            }
        }
        if w == 0 {
            continue;
        }
        // Black, as a browser shows and sends a disabled track; the
        // source's own picture is kept for re-enable.
        let picture: &[u8] = if enabled {
            &frame
        } else {
            if black.len() != frame.len() {
                black = frame
                    .iter()
                    .enumerate()
                    .map(|(i, _)| if i % 4 == 3 { 255 } else { 0 })
                    .collect();
            }
            &black
        };
        // A view added since the last frame gets the current picture now:
        // a still source pushes no new one.
        if fresh || !enabled || src.views.waiting() {
            src.show(picture, w, h);
        }
        let codecs = src.wanted_codecs();
        if codecs.is_empty() {
            continue;
        }
        // A still source is re-sent at least twice a second (a viewer that
        // joins late gets a picture); a disabled one once a second.
        let gap = if enabled {
            Duration::from_millis(500)
        } else {
            Duration::from_secs(1)
        };
        if !fresh
            && last_encode.elapsed() < gap
            && !src.keyframe.load(Ordering::Acquire)
            && !encoders.values().any(|e| e.key_pending)
        {
            continue;
        }
        let bitrate = src.bitrate(w, h);
        // A keyframe on request (a new sender, a receiver's PLI or FIR, an
        // enable) and every 10 s as a backstop; at most one a second (a
        // receiver repeats its PLI until a keyframe arrives, and a
        // keyframe still being paced out must not be followed by another).
        // A request is handed to every encoder and kept by each until it
        // sends its keyframe: one the send budget holds back waits for it,
        // and one codec's keyframe does not answer for another's.
        if src.keyframe.swap(false, Ordering::AcqRel) {
            for e in encoders.values_mut() {
                e.key_pending = true;
            }
        }
        let pic = I420::from_rgba(picture, w as usize, h as usize);
        let ts = started.elapsed().as_millis() as u64;
        let now = Instant::now();
        for codec in codecs {
            if encoders.get(&codec).is_none_or(|e| (e.w, e.h) != (w, h)) {
                match crate::native_codec::new_encoder(codec, w, h, src.fps, bitrate, src.hint()) {
                    Ok(enc) => {
                        // A new size is a new encoder, starting with a
                        // keyframe; the send budget and the timing carry
                        // over (a debt is still owed).
                        let old = encoders.remove(&codec);
                        encoders.insert(
                            codec,
                            PumpEncoder {
                                enc,
                                w,
                                h,
                                bitrate,
                                budget: old.as_ref().map_or(0.0, |o| o.budget),
                                at: old.as_ref().map_or(now, |o| o.at),
                                fresh: true,
                                key_pending: false,
                                last_key: now,
                                last_sent: old.as_ref().and_then(|o| o.last_sent),
                            },
                        );
                    }
                    Err(e) => {
                        let told = failing.entry(codec).or_insert_with(|| {
                            tracing::error!("rinch-rtc: {codec:?} encoder: {e}");
                            HashSet::new()
                        });
                        // Retried each frame (a new size may work); a
                        // sender that joins meanwhile is told too.
                        src.report_codec_failure(codec, &format!("encoder failed: {e}"), told);
                        continue;
                    }
                }
            }
            let Some(e) = encoders.get_mut(&codec) else {
                continue;
            };
            if e.bitrate != bitrate {
                // A new cap reaches the running encoder: no keyframe.
                if let Err(err) = e.enc.set_bitrate(bitrate) {
                    tracing::warn!("rinch-rtc: {codec:?} bitrate: {err}");
                }
                e.bitrate = bitrate;
            }
            src.applied_bitrate.store(e.bitrate, Ordering::Relaxed);
            // The send budget: what the bitrate allows since the last
            // frame, with at most half a second saved up. While it is spent
            // no frame is encoded, a keyframe included (it waits), and an
            // overshoot is paid back in skipped frames. Neither encoder
            // holds a cap alone on a hard picture: openh264 overshoots
            // several times even with frame skipping and has nothing to
            // limit a keyframe's size (no max-intra setting; only a QP
            // floor, which costs every frame), and libvpx's keyframes of
            // noise are 36 KB whatever its limit, so a keyframe a second
            // (a lossy link's PLIs) ran VP8 at three times a 100 kbps cap.
            let rate = f64::from(bitrate);
            e.budget = (e.budget + rate * now.duration_since(e.at).as_secs_f64())
                .clamp(-rate * 10.0, rate * 0.5);
            e.at = now;
            // Only an encoder's very first frame goes out on credit.
            if e.last_sent.is_some() && e.budget < 0.0 {
                continue;
            }
            // A keyframe on request (a new sender, a receiver's PLI or FIR,
            // an enable) and every 10 s as a backstop; at most one a second
            // (a receiver repeats its PLI until a keyframe arrives, and a
            // keyframe still being paced out must not be followed by
            // another).
            let since = now.duration_since(e.last_key);
            let key = e.fresh
                || (e.key_pending && since >= Duration::from_secs(1))
                || since > Duration::from_secs(10);
            match e.enc.encode(&pic, ts, key) {
                Ok(data) if !data.is_empty() => {
                    failing.remove(&codec);
                    if key {
                        e.fresh = false;
                        e.key_pending = false;
                        e.last_key = now;
                    }
                    // Overspending is paid back in skipped frames, up to
                    // 10 s of debt (a picture no codec can compress).
                    e.budget = (e.budget - data.len() as f64 * 8.0).max(-rate * 10.0);
                    last_encode = now;
                    // The RTP timestamp advances by the time since this
                    // codec's last frame: the pump takes the latest picture
                    // at each tick, so that is capture time to within a
                    // tick, through skipped and repeated frames alike.
                    let duration = e.last_sent.map_or(period, |t| now.duration_since(t));
                    e.last_sent = Some(now);
                    src.publish(Encoded {
                        data: bytes::Bytes::from(data),
                        duration,
                        codec: Some(codec),
                        // WebRTC's pacing factor: 2.5 times the target.
                        pace_bps: bitrate.saturating_mul(5) / 2,
                    });
                }
                Ok(_) => {} // skipped by rate control
                Err(err) => {
                    let told = failing.entry(codec).or_insert_with(|| {
                        tracing::warn!("rinch-rtc: {codec:?} encode: {err}");
                        HashSet::new()
                    });
                    src.report_codec_failure(codec, &format!("encoder failed: {err}"), told);
                }
            }
        }
    }
}

/// A linear resampler for interleaved audio, keeping its phase across
/// chunks.
pub(crate) struct Resampler {
    from: u32,
    to: u32,
    channels: usize,
    /// Position of the next output sample, in input frames, relative to
    /// `last`'s frame (which is input frame -1).
    pos: f64,
    last: Vec<f32>,
}

impl Resampler {
    pub(crate) fn new(from: u32, to: u32, channels: usize) -> Self {
        Self {
            from,
            to,
            channels,
            pos: 0.0,
            last: vec![0.0; channels],
        }
    }

    /// Resample `input` (interleaved, whole frames) and append to `out`.
    pub(crate) fn process(&mut self, input: &[f32], out: &mut Vec<f32>) {
        let c = self.channels;
        if self.from == self.to {
            out.extend_from_slice(input);
            return;
        }
        let frames = input.len() / c;
        let step = f64::from(self.from) / f64::from(self.to);
        let at = |i: isize, ch: usize| -> f32 {
            if i < 0 {
                self.last[ch]
            } else {
                input[i as usize * c + ch]
            }
        };
        // Output frame k sits at input position `pos` (in frames, where -1
        // is the previous chunk's last frame).
        while self.pos <= frames as f64 - 1.0 {
            let i0 = self.pos.floor();
            let t = (self.pos - i0) as f32;
            let i0 = i0 as isize - 1;
            for ch in 0..c {
                let a = at(i0, ch);
                let b = at(i0 + 1, ch);
                out.push(a + (b - a) * t);
            }
            self.pos += step;
        }
        self.pos -= frames as f64;
        if frames > 0 {
            self.last
                .copy_from_slice(&input[(frames - 1) * c..frames * c]);
        }
    }
}

/// Audio: every 20 ms, 20 ms of the source (silence when short or
/// disabled), resampled to 48 kHz, through a microphone's voice processing
/// (`apm`), metered, Opus-encoded, to every sender.
pub(super) fn audio_pump(src: Arc<LocalSource>) {
    let Some(queue) = src.audio.clone() else {
        return;
    };
    let in_ch = usize::from(queue.channels.max(1));
    let out_ch = if in_ch == 1 { 1 } else { 2 };
    let mut encoder = match opus::Encoder::new(
        48_000,
        if out_ch == 1 {
            opus::Channels::Mono
        } else {
            opus::Channels::Stereo
        },
        opus::Application::Voip,
    ) {
        Ok(e) => e,
        Err(e) => {
            tracing::error!("rinch-rtc: Opus encoder: {e}");
            return;
        }
    };
    // In-band FEC: each packet carries a coarse copy of the one before, so
    // the far side can rebuild a single lost packet (OpusJitter).
    let _ = encoder.set_inband_fec(true);
    let _ = encoder.set_packet_loss_perc(10);
    let mut resampler = Resampler::new(queue.sample_rate, 48_000, out_ch);
    let mut processor = src
        .processing
        .get()
        .map(|s| apm::Processor::new(s.clone(), out_ch));
    // Frames per 20 ms tick, with the remainder carried: a rate that is not
    // a multiple of 50 (11025, 22050) would otherwise take too few
    // frames each tick and fall behind.
    let rate = queue.sample_rate as u64;
    let mut ticks = 0u64;
    let mut taken_frames = 0u64;
    let mut pending: Vec<f32> = Vec::new();
    let mut out = vec![0u8; 4000];
    let period = Duration::from_millis(20);
    let mut next = Instant::now();
    loop {
        next += period;
        let now = Instant::now();
        if next > now {
            std::thread::sleep(next - now);
        } else {
            next = now;
        }
        // As in `video_pump`: no samples are taken or sent once stopped.
        let Some(_tick) = src.tick() else {
            break;
        };
        ticks += 1;
        let due = rate * ticks / 50;
        let per_tick = (due - taken_frames) as usize * in_ch;
        taken_frames = due;
        let mut chunk: Vec<f32> = match queue.samples.lock() {
            Ok(mut q) => {
                let n = q.len().min(per_tick);
                queue.taken.fetch_add(n as u64, Ordering::Relaxed);
                let chunk = q.drain(..n).collect();
                // Latency must not ratchet: after a stall (this thread
                // late, the process paused) the source has run ahead, and
                // the 20 ms ticks would carry that backlog for the rest of
                // the call. Past 60 ms the oldest audio is dropped, down to
                // one tick's worth.
                let tick = per_tick.max(in_ch);
                if q.len() > tick * 3 {
                    let drop = q.len() - tick;
                    q.drain(..drop);
                    queue.taken.fetch_add(drop as u64, Ordering::Relaxed);
                }
                chunk
            }
            Err(_) => Vec::new(),
        };
        chunk.resize(per_tick, 0.0);
        if !src.enabled.load(Ordering::Acquire) {
            chunk.iter_mut().for_each(|s| *s = 0.0);
        }
        // To the encoder's channel count: first two channels (or the one).
        let frames = chunk.len() / in_ch;
        let mut mapped = Vec::with_capacity(frames * out_ch);
        for f in 0..frames {
            for c in 0..out_ch {
                mapped.push(chunk[f * in_ch + c.min(in_ch - 1)]);
            }
        }
        resampler.process(&mapped, &mut pending);
        let frame = 960 * out_ch;
        while pending.len() >= frame {
            let mut pcm: Vec<f32> = pending.drain(..frame).collect();
            // Processed and metered with or without a sender: the echo
            // canceller keeps adapting, and the level is what would be sent.
            if let Some(p) = &mut processor {
                p.process(&mut pcm);
            }
            src.level.feed(&pcm, out_ch as u16, 48_000);
            if !src.has_subscribers() {
                continue;
            }
            match encoder.encode_float(&pcm, &mut out) {
                Ok(n) => src.publish(Encoded {
                    data: bytes::Bytes::copy_from_slice(&out[..n]),
                    duration: period,
                    codec: None,
                    pace_bps: 0,
                }),
                Err(e) => tracing::warn!("rinch-rtc: Opus encode: {e}"),
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::Resampler;
    use crate::media::{AudioSourceOptions, LocalTrack, VideoSourceOptions};
    use crate::native_media::testing;
    use std::time::{Duration, Instant};

    fn wait_for(what: &str, mut done: impl FnMut() -> bool) {
        let until = Instant::now() + Duration::from_secs(10);
        while !done() {
            assert!(Instant::now() < until, "timed out waiting for {what}");
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    /// #3288: a pump asleep between ticks when the track stops took the
    /// frame pushed meanwhile on waking. At 1 fps the pump sleeps a whole
    /// second after its first take, so the stop lands in that sleep every
    /// time.
    #[test]
    fn a_stopped_video_track_takes_no_frame_after_the_stop() {
        let (track, writer) = LocalTrack::video_source(VideoSourceOptions {
            width: 16,
            height: 16,
            fps: 1,
        })
        .unwrap();
        writer.push_rgba(&[9; 16 * 16 * 4], 16, 16);
        wait_for("the first frame", || {
            testing::video_frames_taken(&writer) >= 1
        });
        // Well inside the pump's one-second sleep, past its loop check.
        std::thread::sleep(Duration::from_millis(200));
        writer.push_rgba(&[7; 16 * 16 * 4], 16, 16);
        track.stop();
        assert!(writer.is_ended());
        let taken = testing::video_frames_taken(&writer);
        assert_eq!(taken, 1);
        // Past the pump's next wake-up.
        std::thread::sleep(Duration::from_millis(1500));
        assert_eq!(
            testing::video_frames_taken(&writer),
            taken,
            "a frame was taken after the track stopped"
        );
    }

    /// The audio pump likewise: samples queued before the stop stay queued.
    #[test]
    fn a_stopped_audio_track_takes_no_samples_after_the_stop() {
        let (track, writer) = LocalTrack::audio_source(AudioSourceOptions {
            sample_rate: 48_000,
            channels: 1,
        })
        .unwrap();
        writer.push(&[0.25; 4800]);
        wait_for("the first samples", || {
            testing::audio_samples_taken(&writer) > 0
        });
        // Half a second queued: far more than one 20 ms tick takes.
        writer.push(&[0.25; 24_000]);
        track.stop();
        assert!(writer.is_ended());
        let taken = testing::audio_samples_taken(&writer);
        std::thread::sleep(Duration::from_millis(100));
        assert_eq!(
            testing::audio_samples_taken(&writer),
            taken,
            "samples were taken after the track stopped"
        );
    }

    #[test]
    fn the_resampler_keeps_length_and_phase_across_chunks() {
        // 1 s of 44.1 kHz mono in 441-sample chunks gives 1 s at 48 kHz.
        let mut r = Resampler::new(44_100, 48_000, 1);
        let mut out = Vec::new();
        let tone: Vec<f32> = (0..44_100)
            .map(|i| (i as f32 * 440.0 * std::f32::consts::TAU / 44_100.0).sin())
            .collect();
        for c in tone.chunks(441) {
            r.process(c, &mut out);
        }
        assert!((out.len() as i64 - 48_000).abs() <= 2, "{}", out.len());
        // Still a clean 440 Hz: compare with the ideal at a few points.
        for i in [100usize, 12_345, 40_000] {
            let ideal =
                ((i as f32 - 48_000.0 / 44_100.0) * 440.0 * std::f32::consts::TAU / 48_000.0).sin();
            assert!(
                (out[i] - ideal).abs() < 0.08,
                "sample {i}: {} vs {ideal}",
                out[i]
            );
        }
        // Same rate: a copy.
        let mut same = Resampler::new(48_000, 48_000, 2);
        let mut o = Vec::new();
        same.process(&[0.1, 0.2, 0.3, 0.4], &mut o);
        assert_eq!(o, vec![0.1, 0.2, 0.3, 0.4]);
    }
}
