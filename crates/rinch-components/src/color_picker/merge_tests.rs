use super::*;

/// What the merge writes is a fixed point of the gate: applied once, the
/// store's text reads as self on the next run of the `value_fn` effect.
/// The hue-0 carve-out broke this for `hsl(0, 0%, l)` — the kept hue
/// re-formatted as `hsl(267, 0%, 50%)`, never the store's spelling, so
/// every run re-applied.
#[test]
fn an_applied_hsl_grey_echoes_on_the_next_run() {
    let current = parse_color("#8844dd").expect("a colour"); // h ≈ 266.7
    for external in [
        "hsl(0, 0%, 50%)",
        "hsl(240, 0%, 50%)",
        "hsl(205, 0.3%, 49%)",
    ] {
        let (parsed, notation) = parse_color_with_notation(external).expect("a colour");
        assert!(!text_denotes(external, current), "{external} is foreign");
        let applied = merge_unrepresentable(parsed, notation, current);
        assert_eq!(applied.h, parsed.h, "{external} states its hue");
        assert!(
            text_denotes(external, applied),
            "{external} is self once applied — the apply does not repeat"
        );
    }
}

/// The RGB-family arms never state a hue: a grey keeps the current one,
/// a black keeps saturation too, whatever the parse's noise says.
#[test]
fn rgb_family_greys_keep_the_current_hue() {
    let current = parse_color("#8844dd").expect("a colour");
    for external in [
        "#808080",
        "gray",
        "rgb(127.9999999999, 128, 128)",
        "#000000",
    ] {
        let (parsed, notation) = parse_color_with_notation(external).expect("a colour");
        let applied = merge_unrepresentable(parsed, notation, current);
        assert_eq!(applied.h, current.h, "{external} carries no hue");
        assert!(
            text_denotes(external, applied),
            "{external} is self once applied"
        );
    }
}
