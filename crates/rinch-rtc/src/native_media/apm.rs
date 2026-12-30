//! Echo cancellation, noise suppression and gain control on the desktop
//! microphone (#3204): `sonora`, a Rust port of WebRTC's audio processing
//! module (AEC3, the noise suppressor, AGC2), the same algorithms a browser
//! runs on `getUserMedia` audio.
//!
//! - The microphone's pump owns a [`Processor`] and runs it on each 20 ms
//!   of 48 kHz audio, before the level meter and the Opus encoder: what the
//!   track sends is processed, and its level is that of what it sends.
//! - The echo canceller's far-end reference is what the call plays: the
//!   mixer hands each block it mixes to [`played`], which copies it (mono)
//!   into the queue of every microphone with echo cancellation on. The pump
//!   feeds that queue to the canceller ahead of each capture frame. AEC3
//!   finds the delay between the two itself (its delay estimator), so the
//!   output and input devices' latencies need not be known.
//! - The switches are a [`Switch`] shared with the app's thread
//!   (`LocalTrack::set_audio_processing`); the pump sees a change before
//!   its next frame and reconfigures in place.

use std::collections::VecDeque;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, Weak};

use sonora::config::{
    AdaptiveDigital, EchoCanceller, GainController2, HighPassFilter, NoiseSuppression,
};
use sonora::{Config, StreamConfig};

use crate::media::AudioProcessing;

/// The processing rate: the pump's (Opus's) 48 kHz.
const RATE: u32 = 48_000;
/// One processing frame, 10 ms, per channel.
pub(super) const FRAME: usize = RATE as usize / 100;
/// At most 1 s of far end is kept for a microphone whose pump is behind.
const MAX_REFERENCE: usize = RATE as usize;

/// A microphone's far-end reference: what the output played, 48 kHz mono,
/// not yet given to its echo canceller.
struct Reference {
    samples: Mutex<VecDeque<f32>>,
}

impl Default for Reference {
    /// Room for the cap plus a block over it, so the audio thread's
    /// `extend` never allocates.
    fn default() -> Self {
        Self {
            samples: Mutex::new(VecDeque::with_capacity(MAX_REFERENCE + RATE as usize / 10)),
        }
    }
}

/// Every live microphone's reference (a processor drops its own to leave).
static REFERENCES: Mutex<Vec<Weak<Reference>>> = Mutex::new(Vec::new());

/// The mixer played `stereo` (48 kHz, interleaved): the far end, for every
/// microphone that cancels echo. Audio thread; cheap when none does.
pub(super) fn played(stereo: &[f32]) {
    let mut refs = REFERENCES.lock().unwrap_or_else(|e| e.into_inner());
    if refs.is_empty() {
        return;
    }
    refs.retain(|w| {
        let Some(r) = w.upgrade() else {
            return false;
        };
        let mut q = r.samples.lock().unwrap_or_else(|e| e.into_inner());
        q.extend(stereo.as_chunks::<2>().0.iter().map(|[l, r]| (l + r) * 0.5));
        let over = q.len().saturating_sub(MAX_REFERENCE);
        q.drain(..over);
        true
    });
}

/// A microphone track's switches, shared by the app's thread and its pump.
pub(crate) struct Switch {
    want: Mutex<AudioProcessing>,
    /// Bumped by each `set`: the pump reconfigures when it moves.
    generation: AtomicU64,
    /// The echo canceller's ERLE (dB) as `f64` bits; NaN while unknown.
    erle: AtomicU64,
}

impl Switch {
    pub(crate) fn new(p: AudioProcessing) -> Arc<Self> {
        Arc::new(Self {
            want: Mutex::new(p),
            generation: AtomicU64::new(0),
            erle: AtomicU64::new(f64::NAN.to_bits()),
        })
    }

    pub(crate) fn get(&self) -> AudioProcessing {
        *self.want.lock().unwrap_or_else(|e| e.into_inner())
    }

    pub(crate) fn set(&self, p: AudioProcessing) {
        *self.want.lock().unwrap_or_else(|e| e.into_inner()) = p;
        // Generation first: a pump store that lands after the clear below
        // sees it moved and clears again.
        self.generation.fetch_add(1, Ordering::AcqRel);
        if !p.echo_cancellation {
            self.erle.store(f64::NAN.to_bits(), Ordering::Release);
        }
    }

    /// Echo return loss enhancement: how far (dB) the canceller has brought
    /// the echo down (near 0 until it has adapted); `None` with echo
    /// cancellation off.
    pub(crate) fn erle(&self) -> Option<f64> {
        let v = f64::from_bits(self.erle.load(Ordering::Acquire));
        v.is_finite().then_some(v)
    }
}

/// What sonora runs for `p`. The high-pass filter (below ~80 Hz) goes with
/// any of them, as WebRTC pairs it.
fn config(p: AudioProcessing) -> Config {
    Config {
        high_pass_filter: p.any().then(HighPassFilter::default),
        echo_canceller: p.echo_cancellation.then(EchoCanceller::default),
        noise_suppression: p.noise_suppression.then(NoiseSuppression::default),
        // Digital gain only: the OS's input volume is the user's.
        gain_controller2: p.auto_gain_control.then(|| GainController2 {
            input_volume_controller: false,
            adaptive_digital: Some(AdaptiveDigital::default()),
            ..Default::default()
        }),
        ..Default::default()
    }
}

/// The pump's processor for one microphone.
pub(super) struct Processor {
    switch: Arc<Switch>,
    seen: u64,
    channels: usize,
    /// `None` while everything is off: the audio passes untouched.
    apm: Option<sonora::AudioProcessing>,
    /// Registered in `REFERENCES` while echo cancellation is on.
    reference: Option<Arc<Reference>>,
    planes: Vec<Vec<f32>>,
    out: Vec<Vec<f32>>,
    far: Vec<f32>,
    far_out: Vec<f32>,
}

impl Processor {
    /// For `channels` interleaved channels at 48 kHz.
    pub(super) fn new(switch: Arc<Switch>, channels: usize) -> Self {
        let channels = channels.max(1);
        let mut p = Self {
            seen: switch.generation.load(Ordering::Acquire),
            switch,
            channels,
            apm: None,
            reference: None,
            planes: vec![vec![0.0; FRAME]; channels],
            out: vec![vec![0.0; FRAME]; channels],
            far: vec![0.0; FRAME],
            far_out: vec![0.0; FRAME],
        };
        p.configure();
        p
    }

    fn configure(&mut self) {
        let want = self.switch.get();
        if !want.any() {
            self.apm = None;
        } else if let Some(apm) = &mut self.apm {
            apm.apply_config(config(want));
        } else {
            let ch = self.channels as u16;
            self.apm = Some(
                sonora::AudioProcessing::builder()
                    .config(config(want))
                    .capture_config(StreamConfig::new(RATE, ch))
                    .render_config(StreamConfig::new(RATE, 1))
                    .build(),
            );
        }
        match (want.echo_cancellation, &self.reference) {
            (true, None) => {
                let r = Arc::new(Reference::default());
                let mut refs = REFERENCES.lock().unwrap_or_else(|e| e.into_inner());
                // `played` prunes only while audio plays: prune here too.
                refs.retain(|w| w.strong_count() > 0);
                refs.push(Arc::downgrade(&r));
                self.reference = Some(r);
            }
            // Dropped: `played` forgets it at its next block.
            (false, Some(_)) => self.reference = None,
            _ => {}
        }
        if !want.echo_cancellation {
            self.switch
                .erle
                .store(f64::NAN.to_bits(), Ordering::Release);
        }
    }

    /// Process `pcm` (48 kHz, interleaved, whole 10 ms frames) in place.
    pub(super) fn process(&mut self, pcm: &mut [f32]) {
        let generation = self.switch.generation.load(Ordering::Acquire);
        if generation != self.seen {
            self.seen = generation;
            self.configure();
        }
        let Some(apm) = &mut self.apm else {
            return;
        };
        let ch = self.channels;
        let frames = pcm.len() / (FRAME * ch);
        // The far end queued now, shared out over this block's capture
        // frames (as WebRTC interleaves them), not all ahead of the first.
        let mut queued = self.reference.as_ref().map_or(0, |r| {
            r.samples.lock().unwrap_or_else(|e| e.into_inner()).len() / FRAME
        });
        for (n, frame) in pcm.chunks_exact_mut(FRAME * ch).enumerate() {
            // The far end played since the last frame, ahead of it; the
            // last frame takes whatever is left, including what arrived.
            let last = n + 1 == frames;
            let mut share = queued.div_ceil(frames - n);
            queued -= share;
            if let Some(r) = &self.reference {
                loop {
                    if !last && share == 0 {
                        break;
                    }
                    share = share.saturating_sub(1);
                    {
                        let mut q = r.samples.lock().unwrap_or_else(|e| e.into_inner());
                        if q.len() < FRAME {
                            break;
                        }
                        for (d, s) in self.far.iter_mut().zip(q.drain(..FRAME)) {
                            *d = s;
                        }
                    }
                    if let Err(e) = apm.process_render_f32(&[&self.far], &mut [&mut self.far_out]) {
                        tracing::warn!("rinch-rtc: echo canceller reference: {e:?}");
                    }
                }
            }
            for (i, s) in frame.iter().enumerate() {
                self.planes[i % ch][i / ch] = *s;
            }
            let src: Vec<&[f32]> = self.planes.iter().map(Vec::as_slice).collect();
            let mut dst: Vec<&mut [f32]> = self.out.iter_mut().map(Vec::as_mut_slice).collect();
            if let Err(e) = apm.process_capture_f32(&src, &mut dst) {
                tracing::warn!("rinch-rtc: audio processing: {e:?}");
                continue;
            }
            for (i, s) in frame.iter_mut().enumerate() {
                *s = self.out[i % ch][i / ch];
            }
        }
        // Not after a switch the pump has yet to see: off clears it.
        if self.reference.is_some() && self.switch.generation.load(Ordering::Acquire) == self.seen {
            let erle = apm
                .statistics()
                .echo_return_loss_enhancement
                .unwrap_or(f64::NAN);
            self.switch.erle.store(erle.to_bits(), Ordering::Release);
            // A switch-off that landed between the check and the store has
            // already cleared it: clear it again.
            if self.switch.generation.load(Ordering::Acquire) != self.seen
                && !self.switch.get().echo_cancellation
            {
                self.switch
                    .erle
                    .store(f64::NAN.to_bits(), Ordering::Release);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Off is a pass-through, bit for bit, and no reference is registered.
    #[test]
    fn off_passes_the_audio_untouched() {
        let switch = Switch::new(AudioProcessing::OFF);
        let mut p = Processor::new(switch, 2);
        assert!(p.reference.is_none());
        let original: Vec<f32> = (0..FRAME * 2 * 2)
            .map(|i| (i as f32 * 0.01).sin())
            .collect();
        let mut pcm = original.clone();
        p.process(&mut pcm);
        assert_eq!(pcm, original);
    }

    /// Turning echo cancellation off drops the reference, so the mixer
    /// stops copying the far end for this microphone.
    #[test]
    fn the_reference_follows_the_switch() {
        let switch = Switch::new(AudioProcessing::ON);
        let mut p = Processor::new(switch.clone(), 1);
        let weak = Arc::downgrade(p.reference.as_ref().unwrap());
        switch.set(AudioProcessing {
            echo_cancellation: false,
            ..AudioProcessing::ON
        });
        p.process(&mut vec![0.0; FRAME]);
        assert!(p.reference.is_none());
        assert!(weak.upgrade().is_none());
        assert!(switch.erle().is_none());
    }
}
