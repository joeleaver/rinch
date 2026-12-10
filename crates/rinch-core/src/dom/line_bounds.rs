//! A `<textarea>`'s line bounds (#3264): a floor and a cap counted in lines
//! of the control's own text, written by `Textarea`'s `min_rows`/`max_rows`
//! as two attributes both backends read.
//!
//! The bounds are in the control's own terms: so many lines of its own line
//! height, plus whatever padding and border it really has, under either
//! `box-sizing`. CSS has no length for that ("N lines plus this box's
//! padding"), which is why they are not a `min-height`/`max-height` the
//! component writes: one written in the stylesheet's default padding was too
//! tall for a restyled field, and an inline one beat the app's own
//! `min-height` (#3264).
//!
//! - **rinch-dom** bounds the control's content height in its measure: the
//!   floor and the cap clamp the lines it is sized by (its text under
//!   `field-sizing: content`, its `rows` otherwise), as the one-line floor of
//!   `field-sizing: content` is in Chrome. Padding, border and `box-sizing`
//!   are then the layout's own, and an app's `min-height`/`max-height` clamp
//!   the result as they clamp any box's.
//! - **rinch-web** cannot reach the browser's measure, so it writes a
//!   `min-height`/`max-height` worked out from the control's computed padding,
//!   border and `box-sizing`, combined with the app's own values: the larger
//!   of the app's `min-height` and the floor, the smaller of the app's
//!   `max-height` and the cap (`rinch-web`'s `line_bounds` module).

/// The floor: at least this many lines (an HTML non-negative integer above
/// zero; anything else is no floor).
pub const MIN_LINES_ATTR: &str = "data-rinch-min-lines";

/// The cap: at most this many lines (an HTML non-negative integer above
/// zero; anything else is no cap).
pub const MAX_LINES_ATTR: &str = "data-rinch-max-lines";

/// Whether `name` (ASCII case-insensitive, as an HTML attribute name is) is
/// one of the two line-bound attributes.
pub fn is_line_bound_attr(name: &str) -> bool {
    name.eq_ignore_ascii_case(MIN_LINES_ATTR) || name.eq_ignore_ascii_case(MAX_LINES_ATTR)
}

/// A line-bound attribute's value: HTML's rules for parsing non-negative
/// integers, and `None` for zero or anything that does not parse.
pub fn parse_line_bound(value: &str) -> Option<u32> {
    super::parse_html_non_negative_integer(value).filter(|&n| n > 0)
}

/// `height` (a content-box height, px) clamped to at least `min` and at most
/// `max` lines of `line` px. The floor wins where the two cross, as
/// `min-height` beats `max-height` in CSS.
pub fn clamp_to_lines(height: f32, line: f32, min: Option<u32>, max: Option<u32>) -> f32 {
    let capped = max.map_or(height, |n| height.min(n as f32 * line));
    min.map_or(capped, |n| capped.max(n as f32 * line))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn values_parse_as_positive_html_integers() {
        assert_eq!(parse_line_bound("3"), Some(3));
        assert_eq!(parse_line_bound(" 4x"), Some(4));
        assert_eq!(parse_line_bound("0"), None);
        assert_eq!(parse_line_bound("-2"), None);
        assert_eq!(parse_line_bound("lots"), None);
    }

    #[test]
    fn names_match_case_insensitively() {
        assert!(is_line_bound_attr("DATA-RINCH-MIN-LINES"));
        assert!(is_line_bound_attr(MAX_LINES_ATTR));
        assert!(!is_line_bound_attr("rows"));
    }

    #[test]
    fn the_floor_wins_where_the_bounds_cross() {
        assert_eq!(clamp_to_lines(10.0, 20.0, Some(2), Some(5)), 40.0);
        assert_eq!(clamp_to_lines(300.0, 20.0, Some(2), Some(5)), 100.0);
        assert_eq!(clamp_to_lines(70.0, 20.0, Some(2), Some(5)), 70.0);
        assert_eq!(clamp_to_lines(70.0, 20.0, Some(6), Some(2)), 120.0);
        assert_eq!(clamp_to_lines(70.0, 20.0, None, None), 70.0);
    }
}
