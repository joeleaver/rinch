//! Codec failure injection for rinch-rtc's tests
//! (`testing::fail_video_codecs`): a real codec that fails is hard to come
//! by (openh264 from source always loads), so a test makes the next encoders
//! or decoders fail on purpose and checks the app hears of it (#3280).

use std::sync::atomic::{AtomicU8, Ordering};

use super::{I420, VideoEncoder};

/// Which video codec step fails, for every encoder or decoder made while
/// it is set.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CodecFailure {
    /// Nothing fails (the default).
    None,
    /// Making an encoder fails.
    CreateEncoder,
    /// Each encode fails, on an encoder made while this is set.
    Encode,
    /// Making a decoder fails.
    CreateDecoder,
}

static FAILURE: AtomicU8 = AtomicU8::new(0);

pub(crate) fn set(f: CodecFailure) {
    FAILURE.store(f as u8, Ordering::Relaxed);
}

pub(crate) fn current() -> CodecFailure {
    match FAILURE.load(Ordering::Relaxed) {
        1 => CodecFailure::CreateEncoder,
        2 => CodecFailure::Encode,
        3 => CodecFailure::CreateDecoder,
        _ => CodecFailure::None,
    }
}

/// An encoder whose every frame fails.
pub(crate) struct FailingEncoder;

impl VideoEncoder for FailingEncoder {
    fn encode(&mut self, _pic: &I420, _ts_ms: u64, _key: bool) -> Result<Vec<u8>, String> {
        Err("injected encode failure".into())
    }

    fn set_bitrate(&mut self, _bps: u32) -> Result<(), String> {
        Ok(())
    }
}
