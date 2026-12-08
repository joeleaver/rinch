//! Chrome-compatible line-break overrides: the ASCII pair table, the Hebrew hyphen rule and
//! complex-context seams.

use super::*;

/// Blink's ASCII pair table (`kAsciiLineBreakTable`, written by
/// `character_property_data_generator.cc`): for two printable ASCII
/// characters in a row, whether a line may break between them. Blink reads
/// it in `NextBreakablePosition` *instead of* ICU for every such pair, so it
/// overrides UAX #14 both ways. It glues `/`, `!`, `|` and `}` to what
/// follows, where UAX #14 breaks after them before a letter (SY, EX, BA and
/// CL have no rule against `÷ AL`, LB31): a URL breaks after every `/`
/// under UAX #14 and stays whole in Chrome (#2369, #1910). It breaks before
/// `(`, `<`, `[` and `{` after most marks, after `-` and `?` before most
/// characters, and glues the rest. The same table as parley's own
/// `CHROMIUM_LINE_BREAK_OVERRIDE` (whose table and `LineBreakContext`
/// constructor are private, so [`TextBreaks`] could not ask it), and
/// `tests/it/line_breaking/url_line_break_2369_tests.rs` pins all 8,836 pairs against
/// Chrome 156, between letters and between digits.
static CHROME_ASCII_PAIRS: parley::AsciiLineBreakTable<5> = {
    use parley::AsciiLineBreakTableBuilder as B;
    // The printable ASCII range `'!'..=0x7F`.
    const ALL: std::ops::RangeInclusive<char> = '!'..='\u{7f}';
    B::new()
        .with_pairs(ALL, ALL, false)
        .with_pairs(ALL, '('..='(', true)
        .with_pairs(ALL, '<'..='<', true)
        .with_pairs(ALL, '['..='[', true)
        .with_pairs(ALL, '{'..='{', true)
        .with_pairs('-'..='-', ALL, true)
        .with_pairs('?'..='?', ALL, true)
        .with_pairs('-'..='-', '$'..='$', false)
        .with_pairs(ALL, '!'..='!', false)
        .with_pairs('?'..='?', '"'..='"', false)
        .with_pairs('?'..='?', '\''..='\'', false)
        .with_pairs(ALL, ')'..=')', false)
        .with_pairs(ALL, ','..=',', false)
        .with_pairs(ALL, '.'..='.', false)
        .with_pairs(ALL, '/'..='/', false)
        .with_pairs('-'..='-', '0'..='9', false)
        .with_pairs(ALL, ':'..=':', false)
        .with_pairs(ALL, ';'..=';', false)
        .with_pairs(ALL, '?'..='?', false)
        .with_pairs(ALL, ']'..=']', false)
        .with_pairs(ALL, '}'..='}', false)
        .with_pairs('$'..='$', ALL, false)
        .with_pairs('\''..='\'', ALL, false)
        .with_pairs('('..='(', ALL, false)
        .with_pairs('/'..='/', ALL, false)
        .with_pairs('0'..='9', ALL, false)
        .with_pairs('<'..='<', ALL, false)
        .with_pairs('@'..='@', ALL, false)
        .with_pairs('A'..='Z', ALL, false)
        .with_pairs('['..='[', ALL, false)
        .with_pairs('^'..='`', ALL, false)
        .with_pairs('a'..='z', ALL, false)
        .with_pairs('{'..='{', ALL, false)
        .with_pairs('\u{7f}'..='\u{7f}', ALL, false)
        .build::<5>()
};

/// Chrome's answer for the opportunity between `before` and `after`, with
/// `before_before` the character before them: `Some` where Blink decides
/// without ICU, `None` where UAX #14 (parley's ICU4X segmenter) answers.
///
/// - After a run of spaces, always ([`space_run_break`]).
/// - A hyphen before a digit: only after an ASCII letter or digit
///   (`cccc-1234` breaks, `x -5` and `(-5)` do not — a minus sign), which
///   Blink decides before its table (`ShouldBreakAfter`); UAX #14 LB25 has
///   none there at all.
/// - Any other pair of printable ASCII characters: [`CHROME_ASCII_PAIRS`].
/// - Between two zero width spaces, always (#2944): each is a `<wbr>`
///   ([`WBR_TEXT`]), and Chrome 158 has an opportunity at every `<wbr>`, so
///   `aaaa<wbr><wbr>bbbb` in a 1px `nowrap` box is `aaaa` / an empty line /
///   `bbbb`. UAX #14 has none there (LB7, `× ZW`). Typed ZWSPs get it too;
///   it changes nothing visible for them where text wraps, and where it
///   does not, no ZWSP of their own is an opportunity.
fn chrome_break(before_before: Option<char>, before: char, after: char) -> Option<bool> {
    if space_run_break(before, after) {
        return Some(true);
    }
    if before == '\u{200b}' && after == '\u{200b}' {
        return Some(true);
    }
    if before == '-' && after.is_ascii_digit() {
        return Some(before_before.is_some_and(|c| c.is_ascii_alphanumeric()));
    }
    if hebrew_hyphen_break(before_before, before, after) {
        return Some(true);
    }
    CHROME_ASCII_PAIRS.lookup(before, after)
}

/// UAX #14 LB21a as Unicode 15.1 has it, `HL (HY | BA) × [^HL]` (the soft
/// hyphen is class HH in the Unicode 17 data ICU4X carries, and is BA in
/// 15.1): a Hebrew letter, a hyphen or a soft hyphen, and another Hebrew
/// letter has a break after the hyphen (#2622). The segmenter parley and [`TextBreaks`] use has
/// the older rule, which allows none after `HL HY` or `HL BA`; Chrome 157
/// breaks `שלום&shy;עולם` and `שלום-עולם` in 1px at the hyphen.
fn hebrew_hyphen_break(before_before: Option<char>, before: char, after: char) -> bool {
    use icu_properties::CodePointMapData;
    use icu_properties::props::LineBreak;
    // Cheap first: every pair of the text comes through here.
    if !matches!(after, '\u{5d0}'..='\u{5f2}' | '\u{fb1d}'..='\u{fb4f}') {
        return false;
    }
    let lb = CodePointMapData::<LineBreak>::new();
    lb.get(after) == LineBreak::HebrewLetter
        && matches!(
            lb.get(before),
            LineBreak::Hyphen | LineBreak::UnambiguousHyphen | LineBreak::BreakAfter
        )
        && before_before.is_some_and(|c| lb.get(c) == LineBreak::HebrewLetter)
}

/// [`chrome_break`], where Blink consults it (#2388): not under
/// `line-break: anywhere` (Blink's `kBreakCharacter` breaks around every
/// grapheme and never reads its pair table, and parley has already put an
/// opportunity there), and under `word-break: break-all` only to add an
/// opportunity — Blink's `ShouldBreakFast` returns early only on the table's
/// "break", so its "no break" leaves the break-all rule (parley's segmenter
/// under `BreakAll`) to decide. `keep-all` reads the table as `normal` does.
fn chrome_override(cx: parley::LineBreakContext) -> Option<bool> {
    if cx.line_break == parley::style::LineBreak::Anywhere {
        return None;
    }
    let chrome = chrome_break(cx.before_before, cx.before, cx.after);
    if cx.word_break == parley::style::WordBreak::BreakAll && chrome == Some(false) {
        return None;
    }
    chrome
}

/// CSS `hyphens` as parley's (#2621): `none`, or `manual` (`auto` has no
/// dictionary here and is `manual`).
pub(crate) fn hyphens_to_parley(none: bool) -> parley::style::Hyphens {
    if none {
        parley::style::Hyphens::None
    } else {
        parley::style::Hyphens::Manual
    }
}

/// [`chrome_break`] as parley's line-break override: every builder whose
/// layout rinch breaks into lines sets it (`aaaa~bbbbbb ␣ZWSP␣cc` at 40px
/// is `aaaa~bbbbbb ` / `ZWSP cc` in Chrome 153; parley alone broke after the
/// ZWSP's space; `https://example.com/a/long/url` is one line in Chrome 156,
/// and parley alone broke it after each slash).
pub(crate) static CHROME_LINE_BREAKS: &parley::LineBreakOverrideFn =
    &(chrome_override as fn(parley::LineBreakContext) -> Option<bool>);

/// The UAX #14 break opportunities of a paragraph's text, as parley's own
/// analysis finds them: the same segmenter, with the complex-script
/// dictionaries parley's `complex-scripts` feature turns on, so a line this
/// re-breaks keeps the breaks inside Thai, Lao, Khmer and Burmese words
/// (review of #1878). Segmented once, the first time a break is asked
/// about, over the whole text, under `word-break: normal` and `line-break:
/// strict` (parley splits the text where they change, #2388; this does not,
/// so a line re-broken here inside `break-all` or `anywhere` text keeps the
/// `normal` answer). Less one kind:
/// a break between a complex-context (`SA`) character and a letter or
/// digit of another script, which ICU4X's dictionary segmenter reports and
/// UAX #14 does not (LB1 resolves `SA` to `AL`, and LB28 keeps `AL AL`
/// together): Chrome 155 has none between `ภาษาไทยง่ายมาก` and `w`.
pub(super) struct TextBreaks<'t> {
    text: &'t str,
    positions: std::cell::OnceCell<Vec<usize>>,
}

impl<'t> TextBreaks<'t> {
    pub(super) fn new(text: &'t str) -> Self {
        Self {
            text,
            positions: std::cell::OnceCell::new(),
        }
    }

    /// Whether there is an opportunity at `byte`.
    pub(super) fn at(&self, byte: usize) -> bool {
        if after_a_space_run(self.text, byte) {
            return true;
        }
        if let Some(chrome) = chrome_break_at(self.text, byte) {
            return chrome;
        }
        self.positions
            .get_or_init(|| {
                let mut options = icu_segmenter::options::LineBreakOptions::default();
                options.word_option = Some(icu_segmenter::options::LineBreakWordOption::Normal);
                icu_segmenter::LineSegmenter::new_dictionary(options)
                    .segment_str(self.text)
                    .filter(|&b| !complex_context_seam(self.text, b))
                    .collect()
            })
            .binary_search(&byte)
            .is_ok()
    }
}

/// [`chrome_break`] at `byte` of `text`, for the lines [`css_line`] breaks
/// (#1426, #1238, #1243): the same answer parley's breaker gets from
/// [`CHROME_LINE_BREAKS`] (review of #1897 measured the glue after `!`,
/// `/`, `|` and `}`; #2369 the whole table).
fn chrome_break_at(text: &str, byte: usize) -> Option<bool> {
    let head = text.get(..byte)?;
    let mut back = head.chars().rev();
    let before = back.next()?;
    let after = text.get(byte..)?.chars().next()?;
    chrome_break(back.next(), before, after)
}

/// Whether `byte` of `text` lies between a complex-context (`SA`) character
/// and a letter or digit (`AL`, `HL`, `NU`) — UAX #14 has no break there
/// ([`TextBreaks`]).
fn complex_context_seam(text: &str, byte: usize) -> bool {
    use icu_properties::CodePointMapData;
    use icu_properties::props::LineBreak;
    let (Some(before), Some(after)) = (
        text.get(..byte).and_then(|t| t.chars().next_back()),
        text.get(byte..).and_then(|t| t.chars().next()),
    ) else {
        return false;
    };
    let lb = CodePointMapData::<LineBreak>::new();
    let letter = |c: char| {
        matches!(
            lb.get(c),
            LineBreak::Alphabetic | LineBreak::HebrewLetter | LineBreak::Numeric
        )
    };
    let sa = |c: char| lb.get(c) == LineBreak::ComplexContext;
    (sa(before) && letter(after)) || (letter(before) && sa(after))
}

#[cfg(test)]
mod chrome_break_tests {
    use super::{chrome_break, chrome_break_at};

    /// The table has the opportunity after a hyphen before `>`, which the
    /// bundled Inter shapes into one arrow ligature with it: a line breaks
    /// inside the ligature there, as in Chrome 156 (#2381,
    /// `tests/it/line_breaking/ligature_break_2381_tests.rs`).
    #[test]
    fn a_hyphen_before_a_greater_than_sign_is_an_opportunity() {
        assert_eq!(chrome_break(Some('a'), '-', '>'), Some(true));
        assert_eq!(chrome_break_at("a->b", 2), Some(true));
    }

    /// Spaces, tabs and non-ASCII characters are UAX #14's, except the
    /// opportunity after a space run; a hyphen before a digit is Blink's
    /// minus-sign rule, which reads the character before the hyphen.
    #[test]
    fn what_the_table_leaves_to_uax_14() {
        assert_eq!(chrome_break(Some('a'), ' ', ')'), Some(true));
        assert_eq!(chrome_break(Some('a'), ' ', ' '), None);
        assert_eq!(chrome_break(Some('a'), ' ', '\t'), None);
        assert_eq!(chrome_break(Some('a'), 'b', 'é'), None);
        assert_eq!(chrome_break(Some('a'), '/', '日'), None);
        assert_eq!(chrome_break(Some('c'), '-', '1'), Some(true));
        assert_eq!(chrome_break(Some(' '), '-', '1'), Some(false));
        assert_eq!(chrome_break(None, '-', '1'), Some(false));
        assert_eq!(chrome_break_at("-1", 1), Some(false));
        assert_eq!(chrome_break_at("x", 0), None);
    }

    /// Two `<wbr>`s in a row are two opportunities (#2944), which UAX #14's
    /// `× ZW` (LB7) leaves one of.
    #[test]
    fn two_zero_width_spaces_have_an_opportunity_between_them() {
        assert_eq!(chrome_break(Some('a'), '\u{200b}', '\u{200b}'), Some(true));
        assert_eq!(chrome_break_at("a\u{200b}\u{200b}b", 4), Some(true));
        assert_eq!(chrome_break(Some('a'), 'a', '\u{200b}'), None);
    }
}

#[cfg(test)]
mod hebrew_hyphen_tests {
    /// #2622: `HL (HY | BA) × [^HL]` (Unicode 15.1): a break after a hyphen
    /// or a soft hyphen between Hebrew letters, none after one before a
    /// Latin letter or between Latin letters.
    #[test]
    fn a_hyphen_between_hebrew_letters_breaks() {
        assert_eq!(super::chrome_break(Some('ם'), '\u{ad}', 'ע'), Some(true));
        assert_eq!(super::chrome_break(Some('ם'), '-', 'ע'), Some(true));
        assert!(!super::hebrew_hyphen_break(Some('ם'), '\u{ad}', 'a'));
        assert!(!super::hebrew_hyphen_break(Some('a'), '\u{ad}', 'ע'));
        assert!(!super::hebrew_hyphen_break(Some('ם'), 'ל', 'ע'));
    }
}
