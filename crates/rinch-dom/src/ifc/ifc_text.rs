//! The flattened text of an IFC (`IfcText`) and its operations: spans, inline boxes, edge boxes,
//! wraps and bidi controls.

use super::*;

/// One step of an IFC's parley tree-builder program, recorded by
/// [`IfcText`] and replayed once the whole IFC has been walked (#1180).
pub(super) enum IfcOp<'a> {
    // 'a: a span borrows from the node slab, as a text op does. Every
    // property `inline_style_props` pushes is a Copy value, an owned
    // `FontFamily` (#677), or the feature and variation lists borrowed from
    // the element's computed style (#3382, which they used to be copied out
    // of for every span on every build). `parley::TreeBuilder::
    // push_style_modification_span` resolves each property within the call.
    Span(Vec<parley::style::StyleProperty<'a, Brush>>),
    Pop,
    Text(std::borrow::Cow<'a, str>),
    InlineBox(parley::InlineBox),
    /// Bidi control characters ([`IfcText::push_bidi_control`], #2588):
    /// text to parley, and nothing that holds an element or a line up. Empty
    /// once [`IfcText::finish`] has found nothing else in the IFC.
    Control(&'static str),
}

/// The text of one inline formatting context on its way to parley, with its
/// white space collapsed by rinch rather than by parley (#1180).
///
/// **Why rinch collapses.** parley 0.11.1's `WhiteSpaceCollapse::Collapse`
/// collapses and trims per *style span*: it trims a span's start and its end
/// (`is_span_first` / `is_span_last` in `resolve/tree.rs`). rinch pushes one
/// span per inline element, so a collapsible space at an element's edge was
/// removed — `a<span> b</span>` laid out `ab`, `rsx! { p { "Hello" b { "
/// world" } } }` `Helloworld`. CSS Text 3 §4.1.1 collapses across the whole
/// inline formatting context: phase I removes a collapsible space that
/// follows another one, "even one outside the boundary of the inline
/// containing that space", and phase II removes the spaces at a *line's*
/// start and end. And its trims took every Unicode `White_Space` character,
/// where CSS collapses only spaces, tabs and segment breaks — an NBSP at an
/// edge went too (#1154).
///
/// **What this does instead.** The walk hands every text node to
/// [`Self::push_text_node`] with the collapse mode of the element the text is
/// in ([`SpaceCollapse`], #1192 — not the root's: CSS applies
/// `white-space-collapse` per character), which applies both phases in
/// document order across element boundaries: each run of spaces,
/// tabs and segment breaks (LF, CR) becomes one space — not U+000C FORM FEED,
/// which Chrome draws as a character (#1181) — a space after another collapsible space is
/// removed wherever an element boundary falls between them, and a space at
/// the start of the IFC or after a `<br>` is removed. A space at the *end*
/// of the IFC or before a `<br>` cannot be known to be one until the walk
/// gets there, so the last kept space is held as `pending` and removed then
/// ([`Self::push_forced_break`], [`Self::finish`]); anything that is
/// content — any other character, an atomic inline —
/// confirms it. An out-of-flow box or an empty element is not content. A
/// space at a *soft* wrap is left to parley, which hangs it (a collapsible
/// space is never next to another now). The walk's ops are recorded rather than pushed,
/// because a removed trailing space may sit in a span that has already been
/// closed, and every op is replayed under `Preserve`, so parley trims
/// nothing: what it lays out is exactly this text.
///
/// **The flat offsets are offsets into that text.** They used to count the
/// text as pushed, so after any collapsed run every recorded offset — the
/// DOM↔flat caret maps, an inline background's range, the visibility mask —
/// was late by what parley had removed. [`Self::len`] is the text as kept so
/// far, with a held space counted; [`Self::remap`] takes such an offset to
/// the final text once `finish` has removed the held spaces. A text node's
/// own DOM↔flat correspondence is its `offset_map` (see
/// [`crate::node::IfcTextRange`]).
///
/// U+2028 LINE SEPARATOR, U+2029 PARAGRAPH SEPARATOR and U+0085 NEXT LINE,
/// in any mode, and U+000C FORM FEED in preserved text, are handed to parley
/// as substitutes that lay out the way Chrome 153 draws them, `letter-spacing`
/// and `word-spacing` aside ([`laid_out_as`], #1181): parley reads
/// the first two as forced line breaks, where Chrome draws an ordinary
/// space-wide character with a break opportunity after it (`x&#x2028;y` is
/// one line). The substitute's length differs from the character's, which
/// the `offset_map` records like any collapsed run.
///
/// Text under `pre`, `pre-wrap` or `break-spaces`, and all the text of a `contenteditable`
/// root, is pushed verbatim, a tab as one space that the replay widens to
/// its tab stop ([`TabStops`], #1122) and the characters above as their
/// substitutes. It is content to the collapsible text around
/// it: a preserved space confirms a held space before
/// it and is not collapsible, so a collapsible space right after it is kept,
/// and a preserved newline is a forced break, as a `<br>` is. `pre-line`
/// collapses spaces and tabs and keeps each segment break as a forced break.
pub(crate) struct IfcText<'a> {
    /// Every text node is pushed verbatim, whatever its own `white-space`: a
    /// `contenteditable` root, whose caret mapping needs the DOM text.
    pub(super) preserve_all: bool,
    /// Some text was pushed with its spaces preserved ([`SpaceCollapse::Preserve`]).
    pub(super) preserved: bool,
    pub(super) ops: Vec<IfcOp<'a>>,
    pub(super) len: usize,
    /// Nothing has been kept on this line yet: the IFC's start, or after a
    /// forced break (a `<br>`, a preserved newline).
    pub(super) line_start: bool,
    /// The last thing kept was a collapsible space.
    pub(super) prev_space: bool,
    /// That space, while it could still turn out to end a line: `(op, byte
    /// in the op's text, flat offset)`.
    pub(super) pending: Option<(usize, usize, usize)>,
    /// Flat offsets (in [`Self::len`]'s terms) of the held spaces removed,
    /// ascending.
    pub(super) dropped: Vec<usize>,
    /// The last atomic inline pushed and the flat offset it was pushed at.
    last_box: Option<(RawNodeId, usize)>,
    /// The out-of-flow boxes met ([`Self::note_out_of_flow`]), their offsets
    /// in [`Self::len`]'s terms and no position yet.
    out_of_flow: Vec<crate::node::OutOfFlowMark>,
    /// Every preserved tab, in order: `(op, byte in the op's text, flat
    /// offset in [`Self::len`]'s terms, the `tab-size` of the element its
    /// text is in)`. A tab is pushed as one space and widened to its tab stop
    /// when replayed ([`Self::replay`], #1122).
    pub(super) tabs: Vec<(usize, usize, usize, crate::computed_style::TabSizeValue)>,
    /// The `tab-size` of the text pushed next ([`Self::set_tab_size`], #1584).
    pub(super) tab_size: crate::computed_style::TabSizeValue,
    /// An edge box was pushed ([`Self::push_edge_box`], #1426).
    edge_boxes: bool,
    /// The elements with edge boxes ([`Self::open_edges`], #3870), and how
    /// many inline boxes of any kind were pushed.
    pub(super) edges: InlineEdgeList,
    /// Whether the text or atomic inline being pushed may wrap
    /// ([`Self::set_wraps`]).
    pub(super) wraps: bool,
    /// Whether a run of spaces that does not wrap, pushed next, has a break
    /// opportunity before it: `None` before any content, then what the
    /// items since the last content (not a collapsible space) say
    /// ([`Self::open_element`], [`Self::close_element`]).
    ///
    /// Chrome 156 decides it item by item, as its line breaker carries the
    /// opportunity after its last item: text or an atomic inline whose
    /// element wraps allows it and one whose element does not takes it away;
    /// an element's end passes it on, and allows it when the element does
    /// not wrap and the one it closes into does; an element's start allows
    /// it when that element wraps and takes it away when it does not, even
    /// an empty one. So `aa<span normal>hello</span> ccc` in a `nowrap` root
    /// breaks after `hello`, with end padding on the span or a padded child
    /// too, and so do `aa<span><span normal>hello</span></span> ccc` and
    /// `aa<span normal><span nowrap>hello</span></span> ccc`; but
    /// `…hello</span><span></span> ccc` and `…hello</span><span> ccc</span>`
    /// do not (#2238). An element ends into its nearest ancestor with a box
    /// (a `display: contents` one has none), text that does not wrap in a
    /// contents element whose boxed ancestor wraps takes the opportunity
    /// away, and a `<wbr>` gives one that elements after it do not take
    /// away ([`Self::push_wbr`], review of #2258).
    pub(super) last_wraps: Option<bool>,
    /// A `<wbr>` was met since the last content ([`Self::push_wbr`]).
    pub(super) wbr: bool,
    /// A `<wbr>` was pushed anywhere ([`Self::has_wbr`]).
    any_wbr: bool,
    /// [`Self::last_wraps`] is an atomic inline's own, passed on by element
    /// ends only ([`Self::nowrap_text_in_wrapping_box`]).
    pub(super) from_box: bool,
    /// The collapsible spaces of text that may not wrap that
    /// [`Self::last_wraps`] gives an opportunity before: `(op, byte in the
    /// op's text)`. Each is handed to parley as wrapping ([`Self::replay`]):
    /// parley 0.12 decides a soft wrap by the space's own wrap mode (0.11.1
    /// hung an overflowing space whatever its mode, which broke there too).
    pub(super) wrap_spaces: Vec<(usize, usize)>,
    /// The flat offset (in [`Self::len`]'s terms) of the first space of every
    /// run of spaces, collapsible (`true`) or preserved, that
    /// [`Self::last_wraps`] gives an opportunity before
    /// ([`Self::breaks_before_spaces`]).
    pub(super) break_before: Vec<(usize, bool)>,
    /// Every [`IfcOp::Control`] pushed: `(op, flat offset in [`Self::len`]'s
    /// terms, closing)`.
    pub(super) controls: Vec<(usize, usize, bool)>,
}

impl<'a> IfcText<'a> {
    /// `preserve_all`: push every text node verbatim (a `contenteditable`
    /// root); otherwise each is collapsed by the mode it is pushed with.
    pub(crate) fn new(preserve_all: bool) -> Self {
        Self {
            preserve_all,
            preserved: preserve_all,
            ops: Vec::new(),
            len: 0,
            line_start: true,
            prev_space: false,
            pending: None,
            dropped: Vec::new(),
            last_box: None,
            out_of_flow: Vec::new(),
            tabs: Vec::new(),
            tab_size: Default::default(),
            edge_boxes: false,
            edges: InlineEdgeList::default(),
            wraps: true,
            last_wraps: None,
            wbr: false,
            any_wbr: false,
            from_box: false,
            wrap_spaces: Vec::new(),
            break_before: Vec::new(),
            controls: Vec::new(),
        }
    }

    /// Whether the text or atomic inline pushed next may wrap (the
    /// `white-space` of the element it is in is not `nowrap` or `pre`): see
    /// [`Self::last_wraps`].
    pub(crate) fn set_wraps(&mut self, wraps: bool) {
        self.wraps = wraps;
    }

    /// The `tab-size` of the element the text pushed next is in: each tab
    /// takes its own text's, as in Chrome 155 (#1584).
    pub(crate) fn set_tab_size(&mut self, tab_size: crate::computed_style::TabSizeValue) {
        self.tab_size = tab_size;
    }

    /// An inline element starts, `wraps` by its `white-space`: the
    /// opportunity before a run of spaces that does not wrap is the
    /// element's from here ([`Self::last_wraps`]).
    pub(crate) fn open_element(&mut self, wraps: bool) {
        self.edges.open_element(self.len);
        if self.last_wraps.is_some() && !self.wbr {
            self.last_wraps = Some(wraps);
            self.from_box = false;
        }
    }

    /// An inline element ends, `wraps` by its `white-space`, into one that
    /// `parent_wraps`: the opportunity is passed on, and one is given where
    /// an element that does not wrap closes into one that does
    /// ([`Self::last_wraps`]).
    pub(crate) fn close_element(&mut self, wraps: bool, parent_wraps: bool) {
        self.edges.close_element(self.len);
        if !wraps && parent_wraps && self.last_wraps.is_some() && !self.wbr {
            self.last_wraps = Some(true);
            self.from_box = false;
        }
    }

    /// A `<wbr>`: an opportunity whatever the `white-space` (Chrome 156:
    /// `aa<span nowrap>hello</span><wbr> ccc` breaks after `hello`), which
    /// elements starting or ending after it, before the next content, do not
    /// take away (review of #2258). It reaches a run of spaces after it; a
    /// `<wbr>` right before text that does not wrap has its own opportunity
    /// from the character [`Self::push_wbr`] pushes (#2261), not from here.
    /// Text that does not wrap starts in a `display: contents` element whose
    /// nearest boxed ancestor wraps: the opportunity before its spaces goes,
    /// unless an atomic inline gave it (Chrome 156, review of #2258:
    /// `aa<span contents nowrap><span normal>hello</span> ccc</span>` in a
    /// `normal` root does not break after `hello`, and `…[1] ccc</span>`
    /// breaks after `[1]`), or a `<wbr>`.
    pub(crate) fn nowrap_text_in_wrapping_box(&mut self) {
        if self.last_wraps.is_some() && !self.wbr && !self.from_box {
            self.last_wraps = Some(false);
        }
    }

    /// A `<wbr>`'s own opportunity (#2386): a ZERO WIDTH SPACE in the text
    /// parley lays out ([`WBR_TEXT`]), which UAX #14 breaks after (LB8) and
    /// [`TextBreaks`] reads the same way. It is not content to white-space
    /// processing — a space held before it stays held and a space after it
    /// still collapses (`a <wbr> b` is `a b`, as in Chrome) — and it owns no
    /// DOM text: its flat bytes lie between the text ranges around it.
    ///
    /// The character is pushed in a span of its own that wraps, whatever
    /// the `white-space` around it (#2261): parley decides an opportunity
    /// after a character by that character's wrap mode (its line breaker
    /// and its min-content pass both lag the mode by one atom), so the
    /// `<wbr>`'s own `nowrap` or `pre` would take the opportunity away.
    /// Chrome 156 breaks there: `aaaa<wbr>bbbb cc` in a `nowrap` or `pre`
    /// box 1px wide is `aaaa` / `bbbb cc`, and its `min-content` is `bbbb
    /// cc`'s width.
    ///
    /// The `<wbr>`'s own wrap mode, `own_wraps` by its `white-space`, goes
    /// to parley beside it (`StyleProperty::Wbr`, #2944): where a line that
    /// already overflows ends at the opportunity before a `<wbr>`, Chrome 158
    /// keeps one that wraps on that line and starts the next with one that
    /// does not, so `aaaa<wbr><wbr>bbbb` in a 1px `nowrap` box is `aaaa` /
    /// an empty line / `bbbb`, and two lines when the second `<wbr>` alone
    /// is `normal`.
    pub(crate) fn push_wbr(&mut self, own_wraps: bool) {
        use parley::style::TextWrapMode;
        self.last_wraps = Some(true);
        self.wbr = true;
        self.any_wbr = true;
        let own = if own_wraps {
            TextWrapMode::Wrap
        } else {
            TextWrapMode::NoWrap
        };
        self.ops.push(IfcOp::Span(vec![
            parley::style::StyleProperty::TextWrapMode(TextWrapMode::Wrap),
            parley::style::StyleProperty::Wbr(Some(own)),
        ]));
        self.ops.push(IfcOp::Text(WBR_TEXT.into()));
        self.ops.push(IfcOp::Pop);
        self.len += WBR_TEXT.len();
    }

    /// Whether a `<wbr>` was pushed: its opportunity wraps whatever the
    /// `white-space` around it ([`Self::push_wbr`]), so the paragraph is
    /// broken at the available width even where none of its text wraps.
    pub(crate) fn has_wbr(&self) -> bool {
        self.any_wbr
    }

    /// Bidi control characters an element's `unicode-bidi` puts around its
    /// content ([`inline_bidi_controls`], #2588). Like a `<wbr>`'s character
    /// they are not content to white-space processing (a space held before
    /// them stays held, a space after them still collapses: Chrome collapses
    /// `a <span isolate> b</span>` to `a b`) and own no DOM text; unlike it
    /// they give no break opportunity. Returns their flat length.
    ///
    /// They are not content either: an inline element holding only them
    /// still gets its [`EMPTY_INLINE_BOX`], and an IFC holding nothing else
    /// has them removed by [`Self::finish`], so it makes no line (Chrome
    /// 157: a block holding an empty `isolate` span, or an empty
    /// `bidi-override` block, is 0 tall).
    /// `closing`: they end an element's content (PDF/PDI), else they start
    /// it ([`Self::control_ranges`]).
    pub(crate) fn push_bidi_control(&mut self, controls: &'static str, closing: bool) -> usize {
        self.controls.push((self.ops.len(), self.len, closing));
        self.ops.push(IfcOp::Control(controls));
        self.len += controls.len();
        controls.len()
    }

    /// The runs of spaces that do not wrap and have a break opportunity
    /// before them ([`Self::last_wraps`]), ascending: the flat offset in the
    /// final text (after [`Self::finish`]) of each run's first space, and
    /// whether the run is collapsible. A collapsible space [`Self::finish`]
    /// removed (held at the end) is left out.
    pub(crate) fn breaks_before_spaces(&self) -> Vec<(usize, bool)> {
        self.break_before
            .iter()
            .filter(|(f, _)| self.dropped.binary_search(f).is_err())
            .map(|&(f, collapsible)| (self.remap(f), collapsible))
            .collect()
    }

    /// Whether any text was pushed with its spaces preserved: only then can a
    /// line end in spaces that are content ([`InlineLayout::measured_width`],
    /// [`break_lines_hanging_spaces`]).
    pub(crate) fn preserved(&self) -> bool {
        self.preserved
    }

    /// The flat length so far, a held space included.
    pub(crate) fn len(&self) -> usize {
        self.len
    }

    pub(crate) fn push_span(&mut self, props: Vec<parley::style::StyleProperty<'a, Brush>>) {
        self.ops.push(IfcOp::Span(props));
    }

    pub(crate) fn pop_span(&mut self) {
        self.ops.push(IfcOp::Pop);
    }

    /// An atomic inline is content: a held space before it stays, and a
    /// space after it is not at a line's start.
    pub(crate) fn push_inline_box(&mut self, inline_box: parley::InlineBox) {
        self.pending = None;
        self.line_start = false;
        self.prev_space = false;
        self.last_wraps = Some(self.wraps);
        self.wbr = false;
        self.from_box = true;
        self.last_box = Some((inline_box.id as RawNodeId, self.len));
        self.edges.count_box();
        self.edges.atomics += 1;
        self.ops.push(IfcOp::InlineBox(inline_box));
    }

    /// An inline element's start or end edge box (#1426): `width` CSS px
    /// (already scaled) of room and no height. Not content to white-space
    /// processing — CSS collapses spaces across an inline box's padding
    /// (css-text-3 §4.1.1: "even one outside the boundary of the inline"),
    /// and removes a space at a line's start whatever padding precedes it —
    /// so the held space, the line start and the last atomic inline are left
    /// as they were.
    ///
    /// An end box after a forced break that ends the element's content (a
    /// `<br>`, a preserved newline, with only closing spans after it) goes
    /// before that break: the element's last fragment is the line the break
    /// ends, and what follows starts the next line at its edge, as in Chrome
    /// 155 (review of #1823).
    /// Where float `float` stands in the content: a box of no size, which the
    /// line breaker places when it reaches it ([`FLOAT_BOX`]). Like an edge
    /// box, not content to white-space processing: a float does not end a
    /// run of spaces (`a <float> b` keeps one space).
    pub(crate) fn push_float_box(&mut self, float: RawNodeId) {
        self.edges.count_box();
        self.ops.push(IfcOp::InlineBox(parley::InlineBox {
            id: float_box_id(float),
            index: 0,
            width: 0.0,
            height: 0.0,
            kind: parley::InlineBoxKind::CustomOutOfFlow,
            baseline: None,
            vertical_align: parley::style::VerticalAlign::BASELINE,
        }));
    }

    /// The number of ops pushed so far: a mark for
    /// [`Self::push_empty_inline_box`].
    pub(crate) fn op_count(&self) -> usize {
        self.ops.len()
    }

    /// Whether an atomic inline was pushed since op `since`: one its edge
    /// boxes, an empty element's box and a float's do not count as (#2597).
    pub(crate) fn holds_inline_box_since(&self, since: usize) -> bool {
        self.ops[since.min(self.ops.len())..]
            .iter()
            .any(|op| matches!(op, IfcOp::InlineBox(b) if !is_edge_box(b.id)))
    }

    /// An inline element opened at op `since` is closing: when nothing since
    /// is text or an inline box, give its span an [`EMPTY_INLINE_BOX`] so
    /// that parley puts its span box on the line (#1463). Like a float's box,
    /// not content to white-space processing.
    ///
    /// The box is no shaping boundary (a parley `Strut` box, #2470): Chrome
    /// 157 kerns `A<span style="font-size: 32px"></span>V` as `AV` (21px,
    /// 20.98 without the span). Unless `cuts_shaping`: CSS Text 3 §7.3 breaks
    /// shaping at the boundary of a box with `vertical-align` other than
    /// `baseline`, and Chrome does at an empty one too (`A<span
    /// style="vertical-align: 10px"></span>V` is 22.09, unkerned); the box is
    /// then `OutOfFlow`, which parley shapes the two sides of apart. (Chrome
    /// cuts at `0px` as well, which Stylo computes as `baseline`.)
    /// Non-zero margins, borders and padding are edge boxes, which cut
    /// shaping already.
    pub(crate) fn push_empty_inline_box(&mut self, since: usize, cuts_shaping: bool) {
        let holds = self.ops[since..].iter().any(|op| match op {
            IfcOp::Text(text) => !text.is_empty(),
            IfcOp::InlineBox(_) => true,
            IfcOp::Span(_) | IfcOp::Pop | IfcOp::Control(_) => false,
        });
        if holds {
            return;
        }
        self.edges.count_box();
        self.ops.push(IfcOp::InlineBox(parley::InlineBox {
            id: EMPTY_INLINE_BOX,
            index: 0,
            width: 0.0,
            height: 0.0,
            kind: if cuts_shaping {
                parley::InlineBoxKind::OutOfFlow
            } else {
                parley::InlineBoxKind::Strut
            },
            baseline: None,
            vertical_align: parley::style::VerticalAlign::BASELINE,
        }));
    }

    pub(crate) fn push_edge_box(&mut self, owner: RawNodeId, end: bool, width: f32) {
        self.edges.count_box();
        let edge = IfcOp::InlineBox(parley::InlineBox {
            id: edge_box_id(owner, end),
            index: 0,
            width,
            height: 0.0,
            kind: parley::InlineBoxKind::InFlow,
            baseline: None,
            vertical_align: parley::style::VerticalAlign::BASELINE,
        });
        self.edge_boxes = true;
        if end {
            // The last text op, past closing spans and end boxes only.
            let at = self.ops.iter().rposition(|op| match op {
                IfcOp::Pop | IfcOp::Control(_) => false,
                IfcOp::InlineBox(b) => !(is_edge_box(b.id) && b.id & EDGE_BOX_END != 0),
                _ => true,
            });
            if let Some(at) = at
                && let IfcOp::Text(text) = &self.ops[at]
                && text.ends_with('\n')
            {
                if text.len() > 1 {
                    // Split the newline off; tabs recorded in this op are
                    // before it and keep their op and byte.
                    let IfcOp::Text(text) = &mut self.ops[at] else {
                        unreachable!()
                    };
                    let mut prefix = std::mem::take(text).into_owned();
                    prefix.pop();
                    *text = prefix.into();
                    self.ops.insert(at + 1, IfcOp::Text("\n".into()));
                    self.shift_ops_after(at + 1);
                    self.ops.insert(at + 1, edge);
                    self.shift_ops_after(at + 1);
                } else {
                    self.ops.insert(at, edge);
                    self.shift_ops_after(at);
                }
                return;
            }
        }
        self.ops.push(edge);
    }

    /// An op was inserted at `at`: the recorded op indices from there on
    /// move up one.
    fn shift_ops_after(&mut self, at: usize) {
        for tab in &mut self.tabs {
            if tab.0 >= at {
                tab.0 += 1;
            }
        }
        if let Some(p) = &mut self.pending
            && p.0 >= at
        {
            p.0 += 1;
        }
    }

    /// Whether any edge box ([`Self::push_edge_box`]) was pushed.
    pub(crate) fn has_edge_boxes(&self) -> bool {
        self.edge_boxes
    }

    /// The node ids of the in-flow atomic inlines pushed, in order (#1238).
    pub(crate) fn atomic_box_ids(&self) -> impl Iterator<Item = RawNodeId> + '_ {
        self.ops.iter().filter_map(|op| match op {
            IfcOp::InlineBox(b)
                if !is_edge_box(b.id) && b.kind == parley::InlineBoxKind::InFlow =>
            {
                Some(b.id as RawNodeId)
            }
            _ => None,
        })
    }

    /// An out-of-flow box stands here in the content. It is not content — a
    /// held space before it is neither confirmed nor dropped, and it takes
    /// no room — but its static position is where it would have been
    /// (#632): remember the place.
    pub(crate) fn note_out_of_flow(&mut self, id: RawNodeId) {
        self.out_of_flow.push(crate::node::OutOfFlowMark {
            id,
            flat: self.len,
            after_box: self.last_box,
            inline: (0.0, 0.0),
            block_y: 0.0,
            block_x: 0.0,
        });
    }

    /// The out-of-flow boxes met, with their offsets in the final text
    /// (after [`Self::finish`]) and no position yet
    /// ([`resolve_out_of_flow_marks`]).
    pub(crate) fn out_of_flow_marks(&self) -> Vec<crate::node::OutOfFlowMark> {
        self.out_of_flow
            .iter()
            .map(|mark| crate::node::OutOfFlowMark {
                flat: self.remap(mark.flat),
                after_box: mark.after_box.map(|(b, f)| (b, self.remap(f))),
                ..*mark
            })
            .collect()
    }

    /// A `<br>`: one `"\n"`, a forced break. The held space before it ends
    /// a line and goes, and the next line starts afresh.
    pub(crate) fn push_forced_break(&mut self) {
        self.break_line();
        self.ops.push(IfcOp::Text("\n".into()));
        self.len += 1;
    }

    /// A forced break: the held space before it ends a line and goes, and
    /// the next line starts afresh.
    pub(super) fn break_line(&mut self) {
        self.drop_pending();
        self.line_start = true;
        self.prev_space = false;
    }

    pub(super) fn drop_pending(&mut self) {
        if let Some((op, byte, flat)) = self.pending.take() {
            if let IfcOp::Text(text) = &mut self.ops[op] {
                text.to_mut().remove(byte);
            }
            self.dropped.push(flat);
        }
    }
}
