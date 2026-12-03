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
    // It stops at 15.5px: drawn last frame, so back on the atlas at once.
    churn.begin_frame();
    assert!(!churn.animating(&run(15.5)));
    churn.begin_frame();
    assert!(!churn.animating(&run(15.5)));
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
