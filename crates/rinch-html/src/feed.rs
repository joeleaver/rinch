//! A text given to html5ever's tokenizer in pieces, so that no tag costs more
//! than its length.
//!
//! The tokenizer compares each attribute of a tag with all before it, and
//! hands nothing over until the tag ends. So [`feed`] stops after each piece,
//! and once the tokenizer is inside a tag with more than [`MAX_ATTRS`]
//! attributes, it leaves the rest of them out and goes on at the tag's end.
//! Nothing else changes: the tag, and all the text around it, are read as they
//! would have been.
//!
//! **Where the tokenizer is comes from the tokenizer.** Each token it hands
//! over says how far it has read ([`Progress`]). What it has read since the
//! last one gave no token, and there are only a few things that do that: a
//! tag, a comment, a doctype and a CDATA section, each told apart by its first
//! characters. Inside a tag nothing around it matters, so [`Scan`], the
//! tokenizer's own states for a tag, counts the attributes exactly. It never
//! has to know what a `<` in the middle of a comment, a style sheet or a
//! quoted value means, as it never starts at one.
//!
//! **When you bump html5ever, compare [`Scan`] with the tag states of its
//! `tokenizer/mod.rs`,** and check that a comment, a doctype and a CDATA
//! section still end with a token.

use std::cell::Cell;

use html5ever::TokenizerResult;
use html5ever::tendril::StrTendril;
use html5ever::tokenizer::{BufferQueue, Token, TokenSink, Tokenizer};

use crate::depth::MAX_ATTRS;

/// How many bytes the tokenizer is fed at a time: about as many as a tag's
/// attributes past [`MAX_ATTRS`] can come to before they are noticed.
const PIECE: usize = 4 << 10;

/// The first [`PIECE`] bytes of `text`, to the end of a character.
pub(crate) fn piece(text: &str) -> &str {
    &text[..text.ceil_char_boundary(PIECE)]
}

/// How far the tokenizer has read. Its sink holds this, and shows it each
/// token ([`Progress::note`]).
#[derive(Default)]
pub(crate) struct Progress {
    input: BufferQueue,
    /// Where in the text the input ends.
    fed: Cell<usize>,
    /// How many tokens there have been.
    tokens: Cell<usize>,
    /// Where the tokenizer was in the text at the last one.
    at: Cell<usize>,
    /// Whether that one came from the middle of a CDATA section.
    in_cdata: Cell<bool>,
    /// Whether a parse error is the last thing the tokenizer reported.
    error: Cell<bool>,
}

impl Progress {
    /// Takes note of a token, parse errors included.
    pub(crate) fn note(&self, token: &Token) {
        if matches!(token, Token::ParseError(_)) {
            self.error.set(true);
            return;
        }
        // A NUL is the only token inside a CDATA section, and only there
        // no error is reported for it.
        let nul = matches!(token, Token::NullCharacterToken);
        let error = self.error.replace(false);
        self.in_cdata.set(nul && !error);
        self.tokens.set(self.tokens.get() + 1);
        self.at.set(self.fed.get() - self.left());
    }

    /// How much of the input the tokenizer hasn't read.
    fn left(&self) -> usize {
        let Some(first) = self.input.pop_front() else {
            return 0;
        };
        // More than one only while it takes a character reference back.
        let left = first.len() + self.left();
        self.input.push_front(first);
        left
    }

    /// Where what gave no token yet starts, and how to read it.
    fn silent(&self, text: &str) -> (usize, Scan) {
        let at = self.at.get();
        // A `<` that ended a text has been read, and starts what is next.
        let read = text[..at].ends_with('<');
        let state = if self.in_cdata.get() {
            State::Other
        } else {
            State::Text
        };
        (at - usize::from(read), Scan::new(state))
    }
}

/// Feeds the tokenizer `text`; whether attributes were left out. `progress`
/// is the one its sink holds.
pub(crate) fn feed<S: TokenSink>(
    tokenizer: &Tokenizer<S>,
    progress: &Progress,
    text: &str,
) -> bool {
    // Feeds one piece of what is from `from` to `to`; where it ends.
    let push = |from: usize, to: usize| {
        let mut end = from + piece(&text[from..to]).len();
        // The tokenizer drops a byte order mark at the start of a feed, and
        // the next parser is fed the text whole.
        while text[end..to].starts_with('\u{feff}') {
            end += '\u{feff}'.len_utf8();
        }
        progress.fed.set(end);
        let input = &progress.input;
        input.push_back(StrTendril::from_slice(&text[from..end]));
        // It stops at each `</script>`, for a script to run.
        while !matches!(tokenizer.feed(input), TokenizerResult::Done) {}
        end
    };
    let bytes = text.as_bytes();
    let mut left_out = false;
    let (mut scanned, mut scan) = (0, Scan::new(State::Text));
    let mut tokens = 0;
    let mut from = 0;
    while from < text.len() {
        from = push(from, text.len());
        if progress.tokens.get() != tokens {
            tokens = progress.tokens.get();
            (scanned, scan) = progress.silent(text);
        }
        bytes[scanned..from].iter().for_each(|&b| scan.step(b));
        scanned = from;
        if scan.attributes <= MAX_ATTRS {
            continue;
        }
        // The tokenizer is in a tag, with enough attributes. To the end of
        // the one it is in, which is where the next starts, or the tag's end…
        let mut to = text.len();
        while scanned < text.len() {
            let (before, had) = (scan.state, scan.attributes);
            scan.step(bytes[scanned]);
            scanned += 1;
            let next = scan.attributes > had || scan.state == State::Slash;
            // (A `/` that was fed would make the tag's `>` a `/>`.)
            if next && before != State::Slash || matches!(scan.state, State::End { .. }) {
                to = scanned - 1;
                break;
            }
        }
        while from < to {
            from = push(from, to);
        }
        // …and on from the tag's own, `>` or `/>`.
        while !matches!(scan.state, State::End { .. }) && scanned < text.len() {
            scan.step(bytes[scanned]);
            scanned += 1;
        }
        let end = match scan.state {
            // (Unless that `/` has been fed.)
            State::End { closed } => from.max(scanned - 1 - usize::from(closed)),
            _ => text.len(),
        };
        left_out |= end > from;
        from = end;
        // The next piece starts with that end, which gives a token.
        scanned = from;
    }
    left_out
}

/// Where the tokenizer is in a tag, or what it is in instead.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum State {
    /// Before any `<`.
    Text,
    /// After `<`.
    Open,
    /// After `</`.
    OpenEnd,
    /// In something that is no tag, until it gives a token.
    Other,
    Name,
    /// Before an attribute, or the tag's end.
    Before,
    Attribute,
    /// After an attribute's name.
    After,
    BeforeValue,
    /// In a value in these quotes.
    Quoted(u8),
    Unquoted,
    AfterQuoted,
    /// After a `/`.
    Slash,
    /// The tag's `>` has been read; `closed` if it was `/>`.
    End {
        closed: bool,
    },
}

/// Reads one tag, a byte at a time, as the tokenizer does.
#[derive(Debug)]
struct Scan {
    state: State,
    /// How many attributes the tag has so far, those named twice included.
    attributes: usize,
}

impl Scan {
    fn new(state: State) -> Self {
        Self {
            state,
            attributes: 0,
        }
    }

    fn step(&mut self, byte: u8) {
        self.state = self.next(byte);
    }

    fn next(&mut self, byte: u8) -> State {
        let blank = byte.is_ascii_whitespace();
        match (self.state, byte) {
            (State::Text, b'<') => State::Open,
            (State::Text, _) => State::Text,
            (State::Open, b'/') => State::OpenEnd,
            (State::Open | State::OpenEnd, _) if byte.is_ascii_alphabetic() => State::Name,
            // `</>` is nothing at all.
            (State::OpenEnd, b'>') => State::Text,
            (State::Open | State::OpenEnd | State::Other | State::End { .. }, _) => State::Other,
            (State::Quoted(quote), _) if byte == quote => State::AfterQuoted,
            (State::Quoted(_), _) => self.state,
            (State::BeforeValue, _) if blank => State::BeforeValue,
            (State::BeforeValue, b'"' | b'\'') => State::Quoted(byte),
            (_, b'>') => State::End {
                closed: self.state == State::Slash,
            },
            (State::BeforeValue, _) => State::Unquoted,
            (State::Unquoted, _) if !blank => State::Unquoted,
            (State::Attribute | State::After, _) if blank => State::After,
            (_, _) if blank => State::Before,
            (_, b'/') => State::Slash,
            (State::Attribute | State::After, b'=') => State::BeforeValue,
            (State::Name | State::Attribute, _) => self.state,
            _ => {
                self.attributes += 1;
                State::Attribute
            }
        }
    }
}
