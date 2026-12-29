use super::*;

/// A size new two frames running is animating; a still page, and a size
/// that stops changing, are not.
#[test]
fn size_churn_marks_only_changing_sizes() {
    let f = font(INTER);
    let mut churn = SizeChurn::default();
    let run = |size: f32| RunSpec {
        foreground: [0; 3],
        font: &f,
        size,
        hint: true,
        embolden: 0.0,
        synthetic_bold: 0.0,
        skew: 0.0,
        coords: &[],
        lcd: None,
    };
    // A page with two sizes: first frame new, never animating; still.
    for _ in 0..3 {
        churn.begin_frame();
        assert!(!churn.animating(&run(13.0)));
        assert!(!churn.animating(&run(24.0)));
    }
    // 13px starts growing: the first two new sizes are drawn from the
    // atlas (two first sizes in a row are not yet an animation), the
    // next ones as outlines; 24px beside it stays on the atlas.
    let mut seen = Vec::new();
    for i in 1..=5 {
        churn.begin_frame();
        seen.push(churn.animating(&run(13.0 + i as f32 * 0.5)));
        assert!(
            !churn.animating(&run(24.0)),
            "a still size in the same face"
        );
    }
    assert_eq!(seen, [false, false, true, true, true]);
    // It stops at 15.5px: a slow animation repeats sizes, so it is back on
    // the atlas once four frames have drawn it.
    let held = [(); 5].map(|()| {
        churn.begin_frame();
        churn.animating(&run(15.5))
    });
    assert_eq!(held, [true, true, true, false, false]);
    // A size seen a few frames ago is not new: 14px -> 24px -> 14px.
    churn.begin_frame();
    assert!(!churn.animating(&run(14.0)));
    churn.begin_frame();
    assert!(!churn.animating(&run(24.0)));
    churn.begin_frame();
    assert!(!churn.animating(&run(14.0)));
    // Asked twice in one frame, the answer is the frame's.
    churn.begin_frame();
    let a = churn.animating(&run(16.0));
    assert_eq!(churn.animating(&run(16.0)), a);
}

/// Text is drawn in whole 1/64 px (#3860), so a slow `font-size` animation
/// draws some sizes twice, and one that turns round draws again those it just
/// left. Neither goes back and forth between masks and outlines, which look
/// different: at any speed it changes over once, or stays on the atlas.
#[test]
fn a_slow_animation_does_not_alternate_with_the_atlas() {
    let f = font(INTER);
    for px_per_second in [0.2_f32, 0.5, 0.7, 0.8, 0.9, 1.0, 1.3, 3.0, 20.0] {
        let mut churn = SizeChurn::default();
        let drawn: Vec<bool> = (0..240_i16)
            .map(|frame| {
                churn.begin_frame();
                // Out for two seconds, then back.
                let at = f32::from(120 - (frame - 120).abs()) / 60.0;
                let size = parley::style::UsedSize::made_at(16.0 + at * px_per_second).size;
                churn.animating(&RunSpec {
                    foreground: [0; 3],
                    font: &f,
                    size,
                    hint: true,
                    embolden: 0.0,
                    synthetic_bold: 0.0,
                    skew: 0.0,
                    coords: &[],
                    lcd: None,
                })
            })
            .collect();
        let switches = drawn.windows(2).filter(|w| w[0] != w[1]).count();
        assert!(
            switches <= 1,
            "{px_per_second}px/s switched {switches} times"
        );
    }
}

/// Text whose size has stopped changing is back on the atlas after four
/// repaints and stays there, whether it is repainted every frame, on alternate
/// frames with another line of its animation (partial frames), or seldom.
/// (Three lines or more, each away for over eight frames and then repainted in
/// frames running, are three new sizes running: an animation, by the rule.)
#[test]
fn a_finished_animation_settles_however_often_it_is_repainted() {
    let f = font(INTER);
    let run = |size: f32| RunSpec {
        foreground: [0; 3],
        font: &f,
        size,
        hint: true,
        embolden: 0.0,
        synthetic_bold: 0.0,
        skew: 0.0,
        coords: &[],
        lcd: None,
    };
    for every in 1..=12 {
        for lines in 1..=2_u8 {
            let mut churn = SizeChurn::default();
            let size = |line: u8, step: u8| 13.0 + f32::from(line) * 20.0 + f32::from(step) * 0.5;
            for step in 0..=10 {
                churn.begin_frame();
                for line in 0..lines {
                    assert_eq!(churn.animating(&run(size(line, step))), step >= 2);
                }
            }
            // Each line is repainted every `every` frames, a frame after the
            // line before it; the other frames draw no text.
            let mut drawn = vec![Vec::new(); usize::from(lines)];
            for frame in 0..240 {
                churn.begin_frame();
                for line in 0..lines {
                    if frame % every == i32::from(line) % every {
                        drawn[usize::from(line)].push(churn.animating(&run(size(line, 10))));
                    }
                }
            }
            for (line, drawn) in drawn.iter().enumerate() {
                // The animation's last frame was the first of the four.
                assert!(
                    drawn.iter().skip(3).all(|outline| !outline),
                    "line {line} of {lines}, every {every} frames: {drawn:?}"
                );
            }
        }
    }
}
