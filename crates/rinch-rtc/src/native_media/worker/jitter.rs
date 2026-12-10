//! The Opus jitter buffer for received audio: packets back in order,
//! losses concealed with in-band FEC and packet-loss concealment.

use super::*;

/// Opus packets back in sequence order, with losses concealed: a gap
/// is filled from the next packet's in-band FEC (the frame just
/// before it) and Opus's packet-loss concealment (any earlier ones);
/// duplicates and packets older than what was played are dropped. It
/// holds one packet (20 ms) waiting for a late one: longer would
/// outlast the mixer's 60 ms of buffer.
pub(crate) struct OpusJitter {
    dec: opus::Decoder,
    /// Extended (wrap-free) sequence number of the next packet to play.
    next: Option<u64>,
    last_ext: u64,
    pending: BTreeMap<u64, bytes::Bytes>,
    pcm: Vec<f32>,
    /// Samples per channel of the last packet decoded: what one lost
    /// packet is concealed as (10, 20, 40 or 60 ms; 20 to start).
    frame: usize,
}

/// 20 ms at 48 kHz.
const OPUS_FRAME: usize = 960;
const OPUS_HOLD: usize = 1;
/// A gap of more packets than this is not concealed packet by packet
/// but taken as a resync (a sender that restarted its sequence, or a
/// remote sending nonsense): about 300 ms of 20 ms packets. Without
/// the bound, two packets 0x7fff apart made 655 s of concealment in one
/// push, on the worker every peer shares.
const MAX_GAP: u64 = 15;
/// A packet this far behind is a sequence that went backwards, not a
/// late one: start again from it rather than drop everything after it.
const MAX_LATE: u64 = 50;

impl OpusJitter {
    pub(crate) fn new() -> Option<Self> {
        Some(Self {
            dec: opus::Decoder::new(48_000, opus::Channels::Stereo).ok()?,
            next: None,
            last_ext: 0,
            pending: BTreeMap::new(),
            pcm: vec![0f32; 5760 * 2],
            frame: OPUS_FRAME,
        })
    }

    fn extend(&mut self, seq: u16) -> u64 {
        if self.next.is_none() && self.pending.is_empty() && self.last_ext == 0 {
            self.last_ext = u64::from(seq) + (1 << 16);
            return self.last_ext;
        }
        let base = self.last_ext & !0xffff;
        let mut ext = base | u64::from(seq);
        if ext + 0x8000 < self.last_ext {
            ext += 1 << 16;
        } else if ext > self.last_ext + 0x8000 && ext >= 1 << 16 {
            ext -= 1 << 16;
        }
        if ext > self.last_ext {
            self.last_ext = ext;
        }
        ext
    }

    /// Take one packet; append what can be played now (48 kHz stereo)
    /// to `out`.
    pub(crate) fn push(&mut self, seq: u16, payload: bytes::Bytes, out: &mut Vec<f32>) {
        let ext = self.extend(seq);
        let next = *self.next.get_or_insert(ext);
        if ext < next {
            if next - ext <= MAX_LATE {
                return; // late or a duplicate
            }
            // The sequence went back: start again from here.
            self.pending.clear();
            self.last_ext = ext;
            self.next = Some(ext);
        } else if ext - next > MAX_GAP {
            // A jump forward: play what is waiting, then go on from
            // here, with nothing concealed in between.
            let waiting = std::mem::take(&mut self.pending);
            for p in waiting.values() {
                self.decode(p, false, out);
            }
            self.next = Some(ext);
        }
        if self.pending.contains_key(&ext) {
            return; // a duplicate
        }
        self.pending.insert(ext, payload);
        loop {
            let next = self.next.unwrap_or(ext);
            if let Some(p) = self.pending.remove(&next) {
                self.decode(&p, false, out);
                self.next = Some(next + 1);
                continue;
            }
            // A gap: wait for it while there is room, then conceal it
            // (at most MAX_GAP packets, as above).
            if self.pending.len() <= OPUS_HOLD {
                break;
            }
            let Some((&first, first_payload)) = self.pending.iter().next() else {
                break;
            };
            let first_payload = first_payload.clone();
            for lost in next..first {
                if lost + 1 == first {
                    // The next packet's FEC carries this frame.
                    self.decode(&first_payload, true, out);
                } else {
                    self.decode(&[], false, out);
                }
            }
            self.next = Some(first);
        }
    }

    fn decode(&mut self, data: &[u8], fec: bool, out: &mut Vec<f32>) {
        // Concealment is one packet's worth: the lost packet's own
        // duration for FEC (the next packet's, which carries it), the
        // last packet's for PLC.
        let max = self.pcm.len() / 2;
        let frames = if data.is_empty() {
            self.frame
        } else if fec {
            self.dec.get_nb_samples(data).unwrap_or(self.frame).min(max)
        } else {
            max
        };
        match self
            .dec
            .decode_float(data, &mut self.pcm[..frames * 2], fec)
        {
            Ok(n) => {
                if !data.is_empty() && !fec {
                    self.frame = n.clamp(1, max);
                }
                out.extend_from_slice(&self.pcm[..n * 2]);
            }
            Err(_) if !data.is_empty() && !fec => {
                // A packet libopus refuses: conceal it instead.
                let frames = self.frame;
                if let Ok(n) = self
                    .dec
                    .decode_float(&[], &mut self.pcm[..frames * 2], false)
                {
                    out.extend_from_slice(&self.pcm[..n * 2]);
                }
            }
            Err(_) => {}
        }
    }
}

#[cfg(test)]
mod jitter_tests {
    use super::OpusJitter;

    /// 1 s of a voice-like signal, as the pump encodes it: 20 ms mono
    /// frames, in-band FEC on. Speech-like matters: libopus puts FEC
    /// only in frames its voice detector calls active speech, so a
    /// steady tone (or a steady buzz) gets none and its losses are PLC.
    fn packets() -> Vec<bytes::Bytes> {
        speech(50, 20)
    }

    /// `frames` packets of `ms` each of the same signal.
    fn speech(frames: usize, ms: usize) -> Vec<bytes::Bytes> {
        let n = 48 * ms;
        let mut enc =
            opus::Encoder::new(48_000, opus::Channels::Mono, opus::Application::Voip).unwrap();
        enc.set_inband_fec(true).unwrap();
        enc.set_packet_loss_perc(10).unwrap();
        let mut out = vec![0u8; 4000];
        (0..frames)
            .map(|f| {
                let pcm: Vec<f32> = (0..n)
                    .map(|i| {
                        let t = (f * n + i) as f32 / 48_000.0;
                        // Syllables at 4 Hz with pauses, the pitch gliding
                        // 100-180 Hz: what SILK's voice detector takes for
                        // speech (it sends FEC only for active speech).
                        let env = (t * 4.0 * std::f32::consts::TAU).sin().max(0.0).powi(2);
                        let phase = 140.0 * t
                            - 40.0 / (1.3 * std::f32::consts::TAU)
                                * (t * 1.3 * std::f32::consts::TAU).cos();
                        let v: f32 = (1..8)
                            .map(|k| (phase * k as f32 * std::f32::consts::TAU).sin() / k as f32)
                            .sum();
                        0.2 * env * v
                    })
                    .collect();
                let n = enc.encode_float(&pcm, &mut out).unwrap();
                bytes::Bytes::copy_from_slice(&out[..n])
            })
            .collect()
    }

    /// Play `(sequence number, packet index)` pairs.
    fn play_seqs(packets: &[bytes::Bytes], seqs: &[(u16, usize)]) -> Vec<f32> {
        let mut j = OpusJitter::new().unwrap();
        let mut out = Vec::new();
        for &(s, i) in seqs {
            j.push(s, packets[i].clone(), &mut out);
        }
        out
    }

    /// A jump in the sequence (two packets from any remote can make
    /// one) is a resync: bounded work and output in one push, and the
    /// packets after it are played, forwards or backwards. #1947's
    /// second review: +0x7fff took 0.8 s and made 655 s of
    /// concealment; +0x8000 or a step back dropped everything after it
    /// as "late" for minutes.
    #[test]
    fn a_sequence_jump_is_a_resync() {
        let p = speech(50, 20);
        for jump in [100u16, 0x7fff, 0x8000, 0x9000, 0xc000] {
            let mut seqs: Vec<(u16, usize)> = (0..25).map(|i| (1000 + i as u16, i)).collect();
            seqs.extend((25..50).map(|i| (1000u16.wrapping_add(jump).wrapping_add(i as u16), i)));
            let t = std::time::Instant::now();
            let out = play_seqs(&p, &seqs);
            assert!(
                t.elapsed() < std::time::Duration::from_millis(200),
                "+{jump:#x}: {:?}",
                t.elapsed()
            );
            // 50 packets of 20 ms, give or take the held one.
            let ms = out.len() / 96;
            assert!(
                (960..=1000).contains(&ms),
                "+{jump:#x}: {ms} ms out for 1000 ms in"
            );
        }
        let mut seqs: Vec<(u16, usize)> = (0..25).map(|i| (5000 + i as u16, i)).collect();
        seqs.extend((25..50).map(|i| (100 + i as u16, i)));
        let ms = play_seqs(&p, &seqs).len() / 96;
        assert!(
            (960..=1000).contains(&ms),
            "backwards: {ms} ms out for 1000 ms in"
        );
        // Wrapping through 65535 is no jump.
        let wrap: Vec<(u16, usize)> = (0..50)
            .map(|i| (65_530u16.wrapping_add(i as u16), i))
            .collect();
        let straight: Vec<(u16, usize)> = (0..50).map(|i| (1000 + i as u16, i)).collect();
        assert_eq!(play_seqs(&p, &wrap), play_seqs(&p, &straight));
    }

    /// A lost packet is concealed as long as the packets are: 60 ms
    /// packets were spliced (40 ms short a loss), 10 ms ones stretched.
    #[test]
    fn concealment_follows_the_packet_duration() {
        for (ms, n) in [(10usize, 100usize), (40, 25), (60, 20)] {
            let p = speech(n, ms);
            let all: Vec<(u16, usize)> = (0..n).map(|i| (1000 + i as u16, i)).collect();
            let clean = play_seqs(&p, &all).len();
            // Two lost in a row: the first is concealed by PLC, the
            // second rebuilt from the next packet's FEC.
            let lossy: Vec<(u16, usize)> = all
                .iter()
                .copied()
                .filter(|&(_, i)| i != n / 2 && i != n / 2 + 1)
                .collect();
            assert_eq!(
                play_seqs(&p, &lossy).len(),
                clean,
                "{ms} ms packets, two lost"
            );
        }
    }

    fn play(packets: &[bytes::Bytes], order: &[usize]) -> Vec<f32> {
        let mut j = OpusJitter::new().unwrap();
        let mut out = Vec::new();
        for &i in order {
            j.push(1000 + i as u16, packets[i].clone(), &mut out);
        }
        out
    }

    /// Error against the loss-free decode over the frame `lost`.
    fn error(clean: &[f32], got: &[f32], lost: usize) -> f32 {
        let r = lost * 1920..(lost + 1) * 1920;
        clean[r.clone()]
            .iter()
            .zip(&got[r])
            .map(|(a, b)| (a - b) * (a - b))
            .sum::<f32>()
            .sqrt()
    }

    #[test]
    fn a_lost_packet_is_rebuilt_from_the_next_ones_fec() {
        let p = packets();
        let all: Vec<usize> = (0..50).collect();
        let clean = play(&p, &all);
        assert_eq!(clean.len(), 50 * 1920);
        // Frame 30 lost: rebuilt from 31's FEC.
        let lossy = play(
            &p,
            &all.iter().copied().filter(|&i| i != 30).collect::<Vec<_>>(),
        );
        // Frames 30 and 31 lost: 30 has no FEC to come from (PLC), 31
        // is rebuilt from 32's.
        let two = play(
            &p,
            &all.iter()
                .copied()
                .filter(|&i| i != 30 && i != 31)
                .collect::<Vec<_>>(),
        );
        assert!(
            lossy.len() >= 49 * 1920,
            "nothing spliced out: {}",
            lossy.len()
        );
        let fec = error(&clean, &lossy, 30);
        let plc = error(&clean, &two, 30);
        assert!(
            fec * 2.0 < plc,
            "FEC {fec:.3} should be well under PLC {plc:.3} against the clean decode"
        );
    }

    #[test]
    fn late_and_duplicate_packets_are_dropped_and_order_restored() {
        let p = packets();
        let all: Vec<usize> = (0..50).collect();
        let clean = play(&p, &all);
        let mut order = all.clone();
        order.swap(10, 11); // one packet a frame late
        order.insert(20, 19); // a duplicate
        let got = play(&p, &order);
        assert_eq!(got.len(), clean.len());
        assert!(error(&clean, &got, 10) < 1e-3 && error(&clean, &got, 19) < 1e-3);
    }
}
