use super::*;
use peniko::FontData;

const INTER: &[u8] = include_bytes!("../../../../assets/fonts/Inter-Regular.ttf");
const EMOJI: &[u8] = include_bytes!("../../../../assets/fonts/NotoColorEmoji-U1F600.ttf");

fn font(bytes: &'static [u8]) -> FontData {
    FontData::new(Blob::new(std::sync::Arc::new(bytes)), 0)
}

fn glyph_id(bytes: &[u8], ch: char) -> u32 {
    use swash::FontRef;
    FontRef::from_index(bytes, 0).unwrap().charmap().map(ch) as u32
}

fn spec(f: &FontData, size: f32) -> RunSpec<'_> {
    RunSpec {
        foreground: [0; 3],
        font: f,
        size,
        hint: true,
        embolden: 0.0,
        synthetic_bold: 0.0,
        skew: 0.0,
        coords: &[],
        lcd: None,
    }
}

mod eviction;
/// The kept-outline path (hint once per glyph, rasterise each bucket from the
/// outline, review of #2317's Perf job) gives swash `Render`'s masks byte for
/// byte, placement included, at every bucket and with emboldening, grey and
/// subpixel (LCD). Red with
/// zeno's `render()` (which loses the bottom-left origin) or a missing
/// re-centring offset.
mod kept_outline;
mod keys;
mod lcd;
mod masks;
mod placement;
mod size_churn;
