use super::*;

fn rgb(r: u8, g: u8, b: u8) -> AlphaColor<Srgb> {
    AlphaColor::from_rgba8(r, g, b, 255)
}

#[test]
fn light_small_text_gets_the_whole_darkening() {
    let p = ResolvedTextRasterization::default();
    assert_eq!(p.darkening_for(rgb(0xfc, 0xfc, 0xfc), 13.0), 0.09375);
    // 0.10 quantised to 1/64: 6.4 steps round to 6.
    assert_eq!(p.darkening_for(rgb(0xff, 0xff, 0xff), 24.0), 6.0 / 64.0);
}

#[test]
fn dark_and_mid_text_gets_none() {
    let p = ResolvedTextRasterization::default();
    assert_eq!(p.darkening_for(rgb(0x23, 0x26, 0x29), 13.0), 0.0);
    assert_eq!(p.darkening_for(rgb(0x7f, 0x7f, 0x7f), 13.0), 0.0);
}

#[test]
fn darkening_ramps_with_luma_and_tapers_with_size() {
    let p = ResolvedTextRasterization::default().with_darkening(0.32);
    // #b0b0b0: luma 0.690 -> light 0.543 -> 0.1737 px -> 11/64.
    assert_eq!(p.darkening_for(rgb(0xb0, 0xb0, 0xb0), 13.0), 11.0 / 64.0);
    // White at 44 px: taper 0.5 -> 0.16 px -> 10/64 (10.24 steps).
    assert_eq!(p.darkening_for(rgb(0xff, 0xff, 0xff), 44.0), 10.0 / 64.0);
    assert_eq!(p.darkening_for(rgb(0xff, 0xff, 0xff), 64.0), 0.0);
    // Half-transparent white reads as luma 0.5: none.
    let half = AlphaColor::from_rgba8(255, 255, 255, 128);
    assert_eq!(p.darkening_for(half, 13.0), 0.0);
}

#[test]
fn off_turns_it_off() {
    let p = TextRasterization::default()
        .stem_darkening(StemDarkening::Off)
        .resolve(&SystemTextSettings::default());
    assert_eq!(p.darkening_for(rgb(0xff, 0xff, 0xff), 13.0), 0.0);
    let p = TextRasterization::default()
        .stem_darkening(StemDarkening::Px(f32::NAN))
        .resolve(&SystemTextSettings::default());
    assert_eq!(p.darkening_px, 0.0);
    let p = TextRasterization::default()
        .stem_darkening(StemDarkening::Px(9.0))
        .resolve(&SystemTextSettings::default());
    assert_eq!(p.darkening_px, MAX_STEM_DARKENING_PX);
}

#[test]
fn auto_follows_the_os() {
    let kde = SystemTextSettings {
        antialias: Some(true),
        hinting: Some(TextHinting::Slight),
        subpixel_order: Some(SubpixelOrder::Rgb),
        lcd_filter: Some(LcdFilter::Default),
        subpixel_capable: None,
    };
    let r = TextRasterization::default().resolve(&kde);
    assert_eq!(
        r.antialias,
        ResolvedAntialias::Subpixel {
            order: SubpixelOrder::Rgb,
            filter: LcdFilter::Default
        }
    );
    assert!(r.hint());
    let none = SystemTextSettings {
        hinting: Some(TextHinting::None),
        antialias: Some(false),
        subpixel_order: Some(SubpixelOrder::Rgb),
        ..Default::default()
    };
    let r = TextRasterization::default().resolve(&none);
    assert_eq!(r.antialias, ResolvedAntialias::None);
    assert!(!r.hint());
    // `rgba=none` is grayscale.
    let gray = SystemTextSettings {
        subpixel_order: Some(SubpixelOrder::None),
        ..Default::default()
    };
    let r = TextRasterization::default().resolve(&gray);
    assert_eq!(r.antialias, ResolvedAntialias::Grayscale);
    // Nothing known: grayscale, hinted.
    let r = ResolvedTextRasterization::default();
    assert_eq!(r.antialias, ResolvedAntialias::Grayscale);
    assert_eq!(r.hinting, TextHinting::Slight);
}

#[test]
fn an_app_choice_overrides_the_os() {
    let kde = SystemTextSettings {
        antialias: Some(true),
        hinting: Some(TextHinting::Slight),
        subpixel_order: Some(SubpixelOrder::Bgr),
        lcd_filter: Some(LcdFilter::Light),
        subpixel_capable: None,
    };
    let r = TextRasterization::default()
        .antialias(TextAntialias::Grayscale)
        .hinting(TextHinting::None)
        .resolve(&kde);
    assert_eq!(r.antialias, ResolvedAntialias::Grayscale);
    assert!(!r.hint());
    let r = TextRasterization::default()
        .antialias(TextAntialias::Subpixel)
        .resolve(&SystemTextSettings::default());
    assert_eq!(
        r.antialias,
        ResolvedAntialias::Subpixel {
            order: SubpixelOrder::Rgb,
            filter: LcdFilter::Default
        }
    );
}

/// macOS draws no subpixel text, by policy: neither `Auto` nor an app's
/// `Subpixel` turns it on there, whatever order is named.
#[test]
fn never_subpixel_on_macos() {
    let mac = SystemTextSettings::default()
        .with_antialias(Some(true))
        .with_hinting(Some(TextHinting::None))
        .with_subpixel_order(Some(SubpixelOrder::None))
        .with_subpixel_capable(Some(false));
    for app in [
        TextRasterization::default(),
        TextRasterization::default().antialias(TextAntialias::Subpixel),
        TextRasterization::default()
            .antialias(TextAntialias::Subpixel)
            .subpixel_order(Some(SubpixelOrder::Rgb)),
        TextRasterization::default().subpixel_order(Some(SubpixelOrder::Bgr)),
    ] {
        let r = app.resolve(&mac);
        assert_eq!(r.antialias, ResolvedAntialias::Grayscale, "{app:?}");
        assert_eq!(r.subpixel(), None);
    }
}

/// The app's subpixel order and filter override the OS's (a BGR or
/// rotated panel the OS reports wrongly); `SubpixelOrder::None` turns
/// subpixel text off. Joe's KDE (`rgba=1`, `lcddefault`) is RGB through
/// the default filter.
#[test]
fn the_app_overrides_order_and_filter() {
    let kde = SystemTextSettings::default()
        .with_antialias(Some(true))
        .with_subpixel_order(Some(SubpixelOrder::Rgb))
        .with_lcd_filter(Some(LcdFilter::Default));
    let r = TextRasterization::default().resolve(&kde);
    assert_eq!(r.subpixel(), Some((SubpixelOrder::Rgb, LcdFilter::Default)));
    let r = TextRasterization::default()
        .subpixel_order(Some(SubpixelOrder::VBgr))
        .lcd_filter(Some(LcdFilter::Light))
        .resolve(&kde);
    assert_eq!(r.subpixel(), Some((SubpixelOrder::VBgr, LcdFilter::Light)));
    for aa in [TextAntialias::Auto, TextAntialias::Subpixel] {
        let r = TextRasterization::default()
            .antialias(aa)
            .subpixel_order(Some(SubpixelOrder::None))
            .resolve(&kde);
        assert_eq!(r.antialias, ResolvedAntialias::Grayscale, "{aa:?}");
    }
    // An order the OS does not name turns `Auto` on.
    let r = TextRasterization::default()
        .subpixel_order(Some(SubpixelOrder::Bgr))
        .resolve(&SystemTextSettings::default());
    assert_eq!(r.subpixel(), Some((SubpixelOrder::Bgr, LcdFilter::Default)));
}

#[test]
fn the_policy_is_per_thread() {
    set_thread_policy(ResolvedTextRasterization::default().with_darkening(0.0));
    assert_eq!(thread_policy().darkening_px, 0.0);
    std::thread::spawn(|| {
        assert_eq!(thread_policy(), ResolvedTextRasterization::default());
    })
    .join()
    .unwrap();
    reset_thread_policy();
    assert_eq!(thread_policy(), ResolvedTextRasterization::default());
}
