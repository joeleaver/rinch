//! What a text box's measure answered since its cache was last emptied
//! ([`MeasureLog`]): the record that lets a text write stop at the box when
//! its answers stay the same (#3313).
//!
//! Taffy's cache on a box only says what the box answered; the caches of its
//! ancestors hold what they computed **from** those answers, and one of them
//! can outlive the box's own entry (a box holds sixteen, and evicts). So
//! "the box measures the same as before" means: under every input any
//! ancestor asked it since its cache was last emptied, the new content gives
//! the answer the old one gave. The log is that list of inputs with their
//! answers, kept by the root compute's view as it measures the box
//! (`view::LayoutView::compute_uncached`), and dropped with the cache.
//!
//! A log is kept only for a box a text write **armed**
//! ([`super::LayoutTree::arm_measure_log`]): the first write to a text pays
//! the relayout it always paid and arms its box, and from then on a write
//! whose answers all come out the same re-lays out nothing above it. A
//! document whose texts never change keeps no log.

use taffy::{LayoutInput, LayoutOutput};

/// The most inputs a log holds. A box is asked a handful per layout (its
/// min- and max-content sizes, its size at the room it is given, its final
/// layout); a live resize keeps adding widths while nothing clears the box.
/// Past this many the log gives up ([`MeasureLog::valid`] goes `false`), and
/// the next text write relays out as it did before logs.
pub(crate) const MAX_ENTRIES: usize = 24;

/// One armed box's log (see the module docs). No `Default`: an empty log is
/// valid ([`MeasureLog::new`]), and a derived one would not be.
#[derive(Debug, Clone)]
pub(crate) struct MeasureLog {
    /// Each input the box was measured under, with what it answered, one per
    /// distinct input, in the order last measured (so ending with the box's
    /// current final layout).
    pub(crate) entries: Vec<(LayoutInput, LayoutOutput)>,
    /// Whether `entries` covers every measure since the box's cache was last
    /// emptied. `false` once a measure was not recorded: one beside floats
    /// (whose answer the input does not describe), one made by a compute
    /// other than the root compute (with another measure function), one
    /// past [`MAX_ENTRIES`], or a second, different answer to an input
    /// already logged. Cleared to `true` with the cache.
    pub(crate) valid: bool,
}

impl MeasureLog {
    /// An empty, valid log: for a box whose cache is empty.
    pub(crate) fn new() -> Self {
        Self {
            entries: Vec::new(),
            valid: true,
        }
    }

    /// The box's cache was emptied: nothing above it holds an answer of its
    /// any more.
    pub(crate) fn clear(&mut self) {
        self.entries.clear();
        self.valid = true;
    }

    /// Record that the box answered `output` under `input`. The entry goes
    /// last even when the input was logged before: the newest final layout
    /// must be the last one the check replays (Taffy keeps one final layout
    /// per box, and a final layout taken again is measured again, so the
    /// last one logged is the one the box holds). The same input answered
    /// differently means an ancestor may hold either answer: the log gives
    /// up.
    pub(crate) fn record(&mut self, input: LayoutInput, output: LayoutOutput) {
        if !self.valid {
            return;
        }
        if let Some(at) = self.entries.iter().position(|(i, _)| *i == input) {
            if self.entries[at].1 != output {
                self.give_up();
                return;
            }
            let e = self.entries.remove(at);
            self.entries.push(e);
            return;
        }
        if self.entries.len() >= MAX_ENTRIES {
            self.give_up();
            return;
        }
        self.entries.push((input, output));
    }

    /// A measure was made that the log cannot describe.
    pub(crate) fn give_up(&mut self) {
        self.valid = false;
        self.entries = Vec::new();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use taffy::{LayoutInput, LayoutOutput, Size};

    fn input(width: f32) -> LayoutInput {
        LayoutInput {
            known_dimensions: Size {
                width: Some(width),
                height: None,
            },
            ..LayoutInput::HIDDEN
        }
    }

    fn output(height: f32) -> LayoutOutput {
        LayoutOutput::from_outer_size(Size { width: 1.0, height })
    }

    /// Layouts at A, B, then A again: A is the box's current final layout,
    /// and the check must replay it last (review of #3345).
    #[test]
    fn an_input_logged_again_goes_last() {
        let mut log = MeasureLog::new();
        log.record(input(10.0), output(1.0));
        log.record(input(20.0), output(2.0));
        log.record(input(10.0), output(1.0));
        let widths: Vec<_> = log
            .entries
            .iter()
            .map(|(i, _)| i.known_dimensions.width)
            .collect();
        assert_eq!(widths, [Some(20.0), Some(10.0)]);
        assert!(log.valid);
    }

    /// The same input answered differently: an ancestor may hold either
    /// answer, so the log cannot vouch for the box.
    #[test]
    fn a_second_answer_to_the_same_input_gives_up() {
        let mut log = MeasureLog::new();
        log.record(input(10.0), output(1.0));
        log.record(input(10.0), output(2.0));
        assert!(!log.valid);
        assert!(log.entries.is_empty());
    }
}
