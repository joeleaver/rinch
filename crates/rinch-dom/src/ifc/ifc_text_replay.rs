//! Pushing text nodes into an `IfcText`, finishing it, replaying it into a Parley builder, and
//! resolving out-of-flow marks.

use super::*;

impl<'a> IfcText<'a> {
    /// Push one text node's text (after `text-transform`), white space
    /// processed by `mode` — its own element's (#1192). Returns its flat
    /// length — the held space included — and its DOM↔flat `offset_map`
    /// (empty when the text is pushed byte for byte).
    ///
    /// Modes meet at the boundaries CSS Text 3 §4.1 draws. A preserved space
    /// is not collapsible, so a collapsible space right after one is kept
    /// (phase I removes a collapsible space only after another *collapsible*
    /// one), and a collapsible space held before preserved text is not at a
    /// line's end. A preserved newline, and a `pre-line` one, is a forced
    /// break, exactly as a `<br>` is: the held space before it goes and the
    /// collapsible spaces after it start a line.
    pub(crate) fn push_text_node(
        &mut self,
        raw: std::borrow::Cow<'a, str>,
        mode: SpaceCollapse,
    ) -> (usize, Vec<(usize, usize)>) {
        use offset_map_note as note;
        let mut map = Vec::new();
        let mode = if self.preserve_all {
            SpaceCollapse::Preserve
        } else {
            mode
        };
        if mode == SpaceCollapse::Preserve {
            if raw.is_empty() {
                return (0, map);
            }
            self.preserved = true;
            if !self.preserve_all {
                // Preserved text is content, a space included: it confirms a
                // held space before it — unless it starts with a newline,
                // which ends that space's line — and leaves nothing
                // collapsible behind it. Each newline starts a line.
                if raw.starts_with('\n') {
                    self.drop_pending();
                }
                self.pending = None;
                self.prev_space = false;
                self.line_start = raw.ends_with('\n');
                if !self.wraps && self.last_wraps == Some(true) && raw.starts_with([' ', '\t']) {
                    self.break_before.push((self.len, false));
                }
                self.last_wraps = Some(self.wraps);
                self.wbr = false;
                self.from_box = false;
            }
            if !may_rewrite_preserved(raw.as_ref()) {
                let n = raw.len();
                self.ops.push(IfcOp::Text(raw));
                self.len += n;
                return (n, map);
            }
            let op = self.ops.len();
            let mut out = String::with_capacity(raw.len() + 6);
            for (i, c) in raw.char_indices() {
                note(&mut map, out.len(), i);
                if c == '\t' {
                    // One space, one flat byte, as the DOM's tab is one
                    // byte; widened to its stop at replay.
                    self.tabs
                        .push((op, out.len(), self.len + out.len(), self.tab_size));
                    out.push(' ');
                } else if let Some(sub) = laid_out_as(c, true) {
                    push_substitute(&mut out, &mut map, sub, i + c.len_utf8());
                } else {
                    out.push(c);
                }
            }
            let n = out.len();
            self.ops.push(IfcOp::Text(out.into()));
            self.len += n;
            return (n, map);
        }
        let keep_breaks = mode == SpaceCollapse::PreserveBreaks;
        let op = self.ops.len();
        // Allocated at the first byte the kept text differs from `raw` in;
        // until then the kept text is `raw[..i]`.
        let mut out: Option<String> = None;
        for (i, c) in raw.char_indices() {
            if keep_breaks && c == '\n' {
                // `pre-line`: a segment break is kept, as a forced break.
                match self.pending {
                    // The held space is this node's own last kept byte:
                    // removed here, so no later offset counts it. A map
                    // entry noted for it now starts an empty stretch, which
                    // maps nothing differently.
                    Some((pop, byte, _)) if pop == op => {
                        let o = out.get_or_insert_with(|| raw[..i].to_string());
                        debug_assert_eq!(o.len(), byte + 1);
                        o.truncate(byte);
                        self.pending = None;
                        self.line_start = true;
                        self.prev_space = false;
                    }
                    _ => self.break_line(),
                }
                let flat = out.as_ref().map_or(i, String::len);
                note(&mut map, flat, i);
                if let Some(o) = out.as_mut() {
                    o.push('\n');
                }
                continue;
            }
            // CSS Text 3 §4.1.1 collapses spaces, tabs and segment breaks (LF,
            // and CR, which HTML folds into one). Not U+000C FORM FEED, which
            // `is_ascii_whitespace` includes: Chrome 153 draws it (#1181).
            let space = matches!(c, ' ' | '\t' | '\n' | '\r');
            if space && (self.line_start || self.prev_space) {
                out.get_or_insert_with(|| raw[..i].to_string());
                continue;
            }
            let sub = laid_out_as(c, false);
            if space {
                self.prev_space = true;
            } else {
                self.prev_space = false;
                self.line_start = false;
                self.pending = None;
                self.last_wraps = Some(self.wraps);
                self.wbr = false;
                self.from_box = false;
            }
            if out.is_none() && ((space && c != ' ') || sub.is_some()) {
                out = Some(raw[..i].to_string());
            }
            let flat = out.as_ref().map_or(i, String::len);
            note(&mut map, flat, i);
            if space {
                self.pending = Some((op, flat, self.len + flat));
                if !self.wraps && self.last_wraps == Some(true) {
                    self.wrap_spaces.push((op, flat));
                    self.break_before.push((self.len + flat, true));
                }
            }
            if let Some(o) = out.as_mut() {
                match sub {
                    Some(sub) => push_substitute(o, &mut map, sub, i + c.len_utf8()),
                    None if space => o.push(' '),
                    None => o.push(c),
                }
            }
        }
        let text: std::borrow::Cow<'a, str> = match out {
            Some(o) => o.into(),
            None => raw,
        };
        let n = text.len();
        if n > 0 {
            self.ops.push(IfcOp::Text(text));
        }
        self.len += n;
        (n, map)
    }

    /// Remove a space held at the IFC's end. Called once, after the walk
    /// and before [`Self::replay`].
    pub(crate) fn finish(&mut self) {
        self.drop_pending();
        // Bidi controls with nothing else to lay out would make parley a
        // line of their own: they go, and every offset after them moves
        // back over their bytes ([`Self::remap`]).
        let content = self.ops.iter().any(|op| match op {
            IfcOp::Text(text) => !text.is_empty(),
            IfcOp::InlineBox(b) => b.kind == parley::InlineBoxKind::InFlow,
            IfcOp::Span(_) | IfcOp::Pop | IfcOp::Control(_) => false,
        });
        if !content && !self.controls.is_empty() {
            for &(op, flat, _) in &self.controls {
                if let IfcOp::Control(c) = &mut self.ops[op] {
                    self.dropped.extend(flat..flat + c.len());
                    *c = "";
                }
            }
            self.dropped.sort_unstable();
        }
    }

    /// The flat offsets of the preserved tabs in the final text (after
    /// [`Self::finish`]), ascending.
    pub(crate) fn tab_offsets(&self) -> Vec<usize> {
        self.tabs
            .iter()
            .map(|&(_, _, f, _)| self.remap(f))
            .collect()
    }

    /// The `tab-size` of each tab of [`Self::tab_offsets`], in its order.
    pub(crate) fn tab_sizes(&self) -> Vec<crate::computed_style::TabSizeValue> {
        self.tabs.iter().map(|&(_, _, _, ts)| ts).collect()
    }

    /// Replay the ops into `builder`, all under `Preserve`: the text is
    /// already collapsed. May be called again with other `tab_spacing`.
    ///
    /// With `emoji_family`, each emoji-presentation cluster of a text is
    /// pushed in a span of that family ([`crate::fonts::TextFamily`], #1204).
    /// A cluster is found within one text op; one split across two (an emoji
    /// and its U+FE0F in two text nodes) is not.
    ///
    /// Each preserved tab is its one space in a span of its own, with no
    /// `word-spacing` and `tab_spacing[i]` (CSS px) of `letter-spacing` for
    /// the `i`th tab (`set_tab_stops`, #1122): what widens it to its stop.
    pub(crate) fn replay(
        &self,
        builder: &mut parley::TreeBuilder<'_, Brush>,
        emoji_family: Option<&parley::style::FontFamily<'static>>,
        tab_spacing: &[f32],
    ) {
        // parley 0.12 made `white-space-collapse` a style (`TextStyle::white_space_collapse`),
        // `Preserve` by default and set by nothing in rinch: the builder collapses nothing.
        use parley::style::StyleProperty as P;
        let emoji_span = emoji_family.map(|f| [P::FontFamily(f.clone())]);
        let push_plain =
            |builder: &mut parley::TreeBuilder<'_, Brush>, text: &str| match &emoji_span {
                Some(span) => {
                    let mut at = 0;
                    for range in crate::fonts::emoji_presentation_ranges(text) {
                        if range.start > at {
                            builder.push_text(&text[at..range.start]);
                        }
                        builder.push_style_modification_span(span.iter());
                        builder.push_text(&text[range.clone()]);
                        builder.pop_style_span();
                        at = range.end;
                    }
                    if at < text.len() {
                        builder.push_text(&text[at..]);
                    }
                }
                None => builder.push_text(text),
            };
        let mut tab = 0usize;
        let mut wrap = 0usize;
        let wrapping = [P::TextWrapMode(parley::style::TextWrapMode::Wrap)];
        for (i, op) in self.ops.iter().enumerate() {
            match op {
                IfcOp::Span(props) => builder.push_style_modification_span(props.iter()),
                IfcOp::Pop => builder.pop_style_span(),
                IfcOp::Text(text) => {
                    let mut at = 0;
                    while let Some(&(op, byte, _, _)) = self.tabs.get(tab) {
                        if op != i {
                            break;
                        }
                        if byte > at {
                            push_plain(builder, &text[at..byte]);
                        }
                        let spacing = [
                            P::LetterSpacing(tab_spacing.get(tab).copied().unwrap_or(0.0)),
                            P::WordSpacing(0.0),
                        ];
                        builder.push_style_modification_span(spacing.iter());
                        builder.push_text(&text[byte..byte + 1]);
                        builder.pop_style_span();
                        at = byte + 1;
                        tab += 1;
                    }
                    while let Some(&(op, byte)) = self.wrap_spaces.get(wrap) {
                        if op != i {
                            break;
                        }
                        wrap += 1;
                        // A held space dropped at a line's end is gone.
                        if text.as_bytes().get(byte) != Some(&b' ') || byte < at {
                            continue;
                        }
                        if byte > at {
                            push_plain(builder, &text[at..byte]);
                        }
                        builder.push_style_modification_span(wrapping.iter());
                        builder.push_text(&text[byte..byte + 1]);
                        builder.pop_style_span();
                        at = byte + 1;
                    }
                    if at < text.len() || at == 0 {
                        push_plain(builder, &text[at..]);
                    }
                }
                IfcOp::InlineBox(b) => push_inline_box(builder, b),
                IfcOp::Control(c) => {
                    if !c.is_empty() {
                        builder.push_text(c);
                    }
                }
            }
        }
        let has_content = self.ops.iter().any(|op| match op {
            IfcOp::Text(text) => !text.is_empty(),
            IfcOp::Control(c) => !c.is_empty(),
            IfcOp::InlineBox(_) => true,
            _ => false,
        });
        if !has_content {
            builder.push_inline_box(parley::InlineBox {
                id: EMPTY_IFC_BOX,
                index: 0,
                width: 0.0,
                height: 0.0,
                kind: parley::InlineBoxKind::OutOfFlow,
                baseline: None,
                vertical_align: parley::style::VerticalAlign::BASELINE,
            });
        }
    }

    /// Whether any text pushed so far could hold an emoji-presentation
    /// cluster: a byte at or above 0xE2, the UTF-8 lead byte of U+231A, the
    /// first `Emoji_Presentation` character (see
    /// [`crate::fonts::emoji_presentation_ranges`]).
    pub(crate) fn may_hold_emoji(&self) -> bool {
        self.ops.iter().any(|op| match op {
            IfcOp::Text(text) => text.bytes().any(|b| b >= 0xE2),
            _ => false,
        })
    }

    /// A flat offset recorded during the walk, in the final text: less the
    /// held spaces [`Self::finish`] removed before it.
    pub(crate) fn remap(&self, flat: usize) -> usize {
        flat - self.dropped.partition_point(|&d| d < flat)
    }

    /// The flat bytes of the bidi controls in the final text (after
    /// [`Self::finish`]), ascending: `(start, end, closing)`. No DOM text owns
    /// them ([`crate::node::InlineLayout::bidi_control_ranges`]).
    pub(crate) fn control_ranges(&self) -> Vec<(usize, usize, bool)> {
        self.controls
            .iter()
            .filter_map(|&(op, flat, closing)| match &self.ops[op] {
                IfcOp::Control(c) if !c.is_empty() => {
                    let start = self.remap(flat);
                    Some((start, start + c.len(), closing))
                }
                _ => None,
            })
            .collect()
    }

    /// The final length, after [`Self::finish`].
    pub(crate) fn final_len(&self) -> usize {
        self.len - self.dropped.len()
    }

    /// The final text, after [`Self::finish`]: its text ops end to end. A
    /// single text node's is the node's own text, borrowed, when nothing was
    /// collapsed.
    pub(crate) fn into_text(self) -> std::borrow::Cow<'a, str> {
        let mut texts = self.ops.into_iter().filter_map(|op| match op {
            IfcOp::Text(t) => Some(t),
            IfcOp::Control(c) => Some(c.into()),
            _ => None,
        });
        let first = texts.next().unwrap_or_default();
        texts.fold(first, |mut all, t| {
            all.to_mut().push_str(&t);
            all
        })
    }
}

/// Find, in `layout`'s lines, where each out-of-flow box of `marks` would
/// have sat — its static position (CSS 2.1 §10.3.7, §10.6.4; issues #632 and
/// #634). `text` is the flat text and `scale` what the layout was built at.
///
/// Measured in Chrome 153 (`tests/it/positioning/static_position_tests.rs`):
///
/// - a box that was **inline-level** sits where the content before it ends
///   on its line, at the line box's top — whatever makes that line tall. At
///   a soft wrap it stays on the line the content before it is on, at the end
///   of that line's content (a space hung there is not counted); after a
///   forced break it starts the next line; with nothing before it, it starts
///   the first line. `text-align` moves it with its line;
/// - a **block-level** box goes at the content box's left edge, below the
///   line holding the content before it — or at the first line's top when
///   nothing precedes it. (After a forced break that is the next line's top:
///   the same number.)
///
/// "The content before it" is the last atomic inline pushed before the box
/// when no text followed that one ([`crate::node::OutOfFlowMark::after_box`]),
/// else the cluster of the byte before it.
pub(crate) fn resolve_out_of_flow_marks(
    layout: &parley::Layout<Brush>,
    text: &str,
    scale: f32,
    marks: &mut [crate::node::OutOfFlowMark],
) {
    use parley::layout::{Cluster, PositionedLayoutItem};
    if marks.is_empty() {
        return;
    }
    let after_box = |m: &crate::node::OutOfFlowMark| {
        m.after_box
            .filter(|&(_, at)| at == m.flat)
            .map(|(id, _)| id)
    };
    // The atomic inlines some box stands right after: line and right edge.
    let mut boxes: HashMap<RawNodeId, (usize, f32)> = HashMap::new();
    if marks.iter().any(|m| after_box(m).is_some()) {
        for (index, line) in layout.lines().enumerate() {
            for item in line.items() {
                if let PositionedLayoutItem::InlineBox(b) = item {
                    boxes.insert(b.id as RawNodeId, (index, b.x + b.width));
                }
            }
        }
    }
    // Each line box's top: the lines stack by their line heights. (Not
    // `block_min_coord`, which leaves a negative half-leading out — the top
    // of the glyphs' own box, above the line box's when a 32px run stands in
    // a 20px line.)
    let mut tops: Vec<f32> = Vec::with_capacity(layout.len() + 1);
    let mut y = 0.0;
    for line in layout.lines() {
        tops.push(y);
        y += line.metrics().line_height;
    }
    tops.push(y);
    let top = |index: usize| tops.get(index).copied().unwrap_or(y);
    for mark in marks.iter_mut() {
        // (x, the line's top, the line's bottom): the end of the content
        // before the box, or — with the two the same — the start of a line
        // nothing precedes it on.
        let at_line_start = |index: usize| {
            layout.get(index).map(|line| {
                let m = line.metrics();
                (m.inline_min_coord + m.offset, top(index), top(index))
            })
        };
        let found = if let Some(&(index, right)) = after_box(mark).and_then(|id| boxes.get(&id)) {
            Some((right, top(index), top(index + 1)))
        } else if mark.flat == 0 {
            at_line_start(0)
        } else {
            Cluster::from_byte_index(layout, mark.flat - 1).map(|cluster| {
                let index = cluster.path().line_index();
                let line = cluster.line();
                let m = line.metrics();
                if text.as_bytes().get(mark.flat - 1) == Some(&b'\n') {
                    // A forced break: the box starts the next line. A text-
                    // final break has none (`phantom_last_line`); the box
                    // still goes below this one.
                    return at_line_start(index + 1).unwrap_or((
                        m.inline_min_coord + m.offset,
                        top(index + 1),
                        top(index + 1),
                    ));
                }
                let line_start = m.inline_min_coord + m.offset;
                let start = crate::float_wrap::cluster_x(&cluster).unwrap_or(line_start);
                let x = if cluster.is_rtl() {
                    start
                } else {
                    // Not past the line's content: a space hung at a soft
                    // wrap takes no room there.
                    (start + cluster.advance()).min(line_start + m.advance - m.hanging_advance)
                };
                (x, top(index), top(index + 1))
            })
        };
        let (x, top, bottom) = found.unwrap_or((0.0, 0.0, 0.0));
        mark.inline = (x / scale, top / scale);
        mark.block_y = bottom / scale;
    }
}
