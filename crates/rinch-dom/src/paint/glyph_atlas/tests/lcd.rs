use super::super::rasterise::lcd_mask;
use super::*;
use crate::paint::text_rasterization::{LcdFilter, SubpixelOrder};

// ---- Subpixel (LCD) masks, #2286 stage 3 ----

fn lcd(order: SubpixelOrder, filter: LcdFilter) -> Option<LcdMode> {
    Some(LcdMode { order, filter })
}

/// The mask the atlas has for `id` at `bucket` in `spec` (one lookup).
fn mask_of(spec: &RunSpec<'_>, id: u32, bucket: u8) -> GlyphMask {
    let mut atlas = GlyphAtlas::default();
    let mut stats = AtlasStats::default();
    let mut out = None;
    atlas.lookup(spec, &[(id, bucket)], false, &mut stats, |_, m| {
        let m = m.mask().expect("inked");
        out = Some(GlyphMask {
            left: m.left,
            top: m.top,
            width: m.width,
            height: m.height,
            kind: m.kind,
            data: m.data.clone(),
            gpu: None,
        });
    });
    out.unwrap()
}

fn rgb_at(m: &GlyphMask, x: u32, y: u32) -> [u8; 3] {
    let i = ((y * m.width + x) * 3) as usize;
    [m.data[i], m.data[i + 1], m.data[i + 2]]
}

/// An LCD run's glyph is per-channel coverage: on each row through the
/// stem of an `l` (at bucket 1, off the whole pixel), the first inked
/// pixel has more blue than red (its blue subpixel is the nearest the
/// stem) and the last more red than blue, and the three
/// channels' mean carries the grey mask's ink (the filters sum to 1).
/// Red against a grey mask copied into three channels.
#[test]
fn an_lcd_run_is_per_channel_coverage() {
    let f = font(INTER);
    let l = glyph_id(INTER, 'l');
    let mut s = spec(&f, 13.0);
    let grey = mask_of(&s, l, 1);
    s.lcd = lcd(SubpixelOrder::Rgb, LcdFilter::Default);
    let m = mask_of(&s, l, 1);
    assert_eq!(m.kind, MaskKind::Subpixel);
    assert_eq!(m.data.len(), (m.width * m.height * 3) as usize);
    let mut fringed_rows = 0;
    for y in 0..m.height {
        let row: Vec<[u8; 3]> = (0..m.width).map(|x| rgb_at(&m, x, y)).collect();
        let inked = |p: &[u8; 3]| p.iter().any(|&c| c > 8);
        let (Some(first), Some(last)) = (row.iter().position(inked), row.iter().rposition(inked))
        else {
            continue;
        };
        let (left, right) = (row[first], row[last]);
        assert!(left[2] > left[0], "row {y}: the stem's left edge {left:?}");
        assert!(right[0] > right[2], "row {y}: its right edge {right:?}");
        fringed_rows += 1;
    }
    assert!(fringed_rows >= 6, "{fringed_rows} stem rows");
    let ink = |m: &GlyphMask| -> f64 {
        (0..(m.width * m.height) as usize)
            .map(|i| m.grey(i) as f64)
            .sum()
    };
    let (gi, li) = (ink(&grey), ink(&m));
    assert!((li - gi).abs() / gi < 0.06, "grey ink {gi}, LCD ink {li}");
    // The five-tap filter spreads coverage: wider than the grey mask.
    assert!(m.width > grey.width, "{} vs {}", m.width, grey.width);
}

/// BGR is RGB with red and blue swapped, pixel for pixel, at the same
/// place; so is VBGR of VRGB. A vertical panel fringes vertically: above
/// a horizontal stroke (an unhinted `-`, so the edge falls inside a
/// pixel) the bottom subpixel, blue on VRGB, is the nearest the stroke.
#[test]
fn subpixel_orders() {
    let f = font(INTER);
    let l = glyph_id(INTER, 'l');
    let mut s = spec(&f, 13.0);
    s.lcd = lcd(SubpixelOrder::Rgb, LcdFilter::Default);
    let rgb = mask_of(&s, l, 2);
    s.lcd = lcd(SubpixelOrder::Bgr, LcdFilter::Default);
    let bgr = mask_of(&s, l, 2);
    assert_eq!(
        (rgb.left, rgb.top, rgb.width, rgb.height),
        (bgr.left, bgr.top, bgr.width, bgr.height)
    );
    let swapped: Vec<u8> = rgb
        .data
        .as_chunks::<3>()
        .0
        .iter()
        .flat_map(|p| [p[2], p[1], p[0]])
        .collect();
    assert_eq!(bgr.data, swapped);
    assert_ne!(bgr.data, rgb.data, "the swap shows");

    let dash = glyph_id(INTER, '-');
    let mut s = spec(&f, 13.3);
    s.hint = false;
    s.lcd = lcd(SubpixelOrder::VRgb, LcdFilter::Default);
    let v = mask_of(&s, dash, 0);
    s.lcd = lcd(SubpixelOrder::VBgr, LcdFilter::Default);
    let vb = mask_of(&s, dash, 0);
    let swapped: Vec<u8> = v
        .data
        .as_chunks::<3>()
        .0
        .iter()
        .flat_map(|p| [p[2], p[1], p[0]])
        .collect();
    assert_eq!(vb.data, swapped);
    // Down the middle column: the first row with ink in any channel is
    // above the stroke, blue (bottom subpixel) over red (top).
    let x = v.width / 2;
    let top = (0..v.height)
        .find(|&y| rgb_at(&v, x, y) != [0, 0, 0])
        .unwrap();
    let px = rgb_at(&v, x, top);
    assert!(px[2] > px[0], "above the stroke: {px:?}");
    let bottom = (0..v.height)
        .rev()
        .find(|&y| rgb_at(&v, x, y) != [0, 0, 0])
        .unwrap();
    let px = rgb_at(&v, x, bottom);
    assert!(px[0] > px[2], "below the stroke: {px:?}");
    // Vertically the mask is taller than the stroke's grey mask, not wider.
    s.lcd = None;
    let g = mask_of(&s, dash, 0);
    assert_eq!(v.width, g.width);
    assert!(v.height > g.height);
}

/// An oversampled image of one subpixel inked, at subpixel 4 (pixel 1's
/// green), placed `left` subpixels from the origin.
fn one_subpixel(left: i32) -> swash::scale::image::Image {
    let mut image = swash::scale::image::Image::new();
    image.placement = swash::zeno::Placement {
        left,
        top: 1,
        width: 1,
        height: 1,
    };
    image.data = vec![255];
    image
}

/// FreeType's arithmetic, exactly: one inked subpixel through each
/// filter. lcddefault spreads it over five subpixels as
/// `255 * [8, 77, 86, 77, 8] >> 8`; lcdlight over three; legacy is
/// lcddefault (below); none leaves it alone. The mask's left edge is the
/// first pixel any tap reaches.
#[test]
fn the_filters_are_freetypes() {
    let image = one_subpixel(4);
    let rows = |filter| {
        let m = lcd_mask(
            &image,
            LcdMode {
                order: SubpixelOrder::Rgb,
                filter,
            },
        )
        .unwrap();
        assert_eq!((m.top, m.height), (1, 1));
        (m.left, m.data)
    };
    assert_eq!(
        rows(LcdFilter::Default),
        (0, vec![0, 0, 7, 76, 85, 76, 7, 0, 0])
    );
    assert_eq!(
        rows(LcdFilter::Light),
        (0, vec![0, 0, 0, 84, 85, 84, 0, 0, 0])
    );
    // fontconfig's `lcdlegacy` is lcddefault: current FreeType has no
    // legacy filter (2.14's `FT_Library_SetLcdFilter(LEGACY)` returns
    // `Invalid_Argument`), and 2.9's in-pixel matrix gave one green
    // subpixel `[58, 170, 58]`, which a review caught this transposed.
    assert_eq!(rows(LcdFilter::Legacy), rows(LcdFilter::Default));
    assert_eq!(rows(LcdFilter::None), (1, vec![0, 255, 0]));
    // A negative placement floors to the pixel left of it.
    let m = lcd_mask(
        &one_subpixel(-1),
        LcdMode {
            order: SubpixelOrder::Rgb,
            filter: LcdFilter::None,
        },
    )
    .unwrap();
    assert_eq!((m.left, m.data), (-1, vec![0, 0, 255]));
}

/// An LCD run and a grey run of the same glyph are two masks; a colour
/// glyph is colour whatever the run; the GPU copy of a subpixel mask is
/// its three channels with their mean in alpha.
#[test]
fn lcd_masks_are_keyed_and_uploaded_as_rgb() {
    let f = font(INTER);
    let a = glyph_id(INTER, 'a');
    let mut atlas = GlyphAtlas::default();
    let mut stats = AtlasStats::default();
    let grey = spec(&f, 13.0);
    let mut s = spec(&f, 13.0);
    s.lcd = lcd(SubpixelOrder::Rgb, LcdFilter::Default);
    atlas.lookup(&grey, &[(a, 1)], false, &mut stats, |_, _| {});
    assert!(atlas.holds(&grey, a, 1));
    assert!(!atlas.holds(&s, a, 1), "a grey mask is not an LCD one");
    let mut checked = false;
    atlas.lookup(&s, &[(a, 1)], true, &mut stats, |_, m| {
        let m = m.mask().unwrap();
        assert_eq!(m.kind, MaskKind::Subpixel);
        let img = m.gpu_image().expect("made for a GPU draw");
        assert_eq!((img.width, img.height), (m.width, m.height));
        let px: &[u8] = img.data.as_ref();
        for (i, c) in m.data.as_chunks::<3>().0.iter().enumerate() {
            assert_eq!(px[i * 4..i * 4 + 4], [c[0], c[1], c[2], grey_of(*c)]);
        }
        checked = true;
    });
    assert!(checked);
    assert_eq!(stats.misses, 2);
    assert_eq!(stats.uploads, 1);
    assert_eq!(
        atlas.run_lcd_modes(),
        vec![None, lcd(SubpixelOrder::Rgb, LcdFilter::Default)]
    );
    s.lcd = lcd(SubpixelOrder::Bgr, LcdFilter::Default);
    assert!(!atlas.holds(&s, a, 1), "the order is part of the key");

    let e = font(EMOJI);
    let id = glyph_id(EMOJI, '\u{1F600}');
    let mut es = spec(&e, 20.0);
    es.lcd = lcd(SubpixelOrder::Rgb, LcdFilter::Default);
    let m = mask_of(&es, id, 0);
    assert!(matches!(m.kind, MaskKind::Color { .. }), "{:?}", m.kind);
}

/// Stem darkening thickens an LCD glyph as it does a grey one: by the
/// same device amount, so the ink grows by about the same fraction.
#[test]
fn lcd_masks_take_the_stem_darkening() {
    let f = font(INTER);
    let n = glyph_id(INTER, 'n');
    let ink = |embolden: f32, lcd_mode: Option<LcdMode>| -> f64 {
        let mut s = spec(&f, 13.0);
        s.embolden = embolden;
        s.lcd = lcd_mode;
        let m = mask_of(&s, n, 1);
        (0..(m.width * m.height) as usize)
            .map(|i| m.grey(i) as f64)
            .sum()
    };
    let l = lcd(SubpixelOrder::Rgb, LcdFilter::Default);
    let grey = ink(0.25, None) / ink(0.0, None);
    let sub = ink(0.25, l) / ink(0.0, l);
    assert!(grey > 1.05, "{grey}");
    assert!((sub - grey).abs() < 0.03, "grey grows {grey}, LCD {sub}");
}
