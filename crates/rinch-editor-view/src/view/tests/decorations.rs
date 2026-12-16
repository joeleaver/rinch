//! Inline decorations project as deco spans without disturbing the document nodes.

use super::*;

// ── inline decorations ───────────────────────────────────────────────────

/// A stand-in for a consumer's spellcheck plugin: it reports whatever ranges
/// the test puts in it, so a test can change the decorations without touching
/// the document (and vice versa).
struct SpellPlugin {
    ranges: RefCell<Vec<(usize, usize, &'static str)>>,
}

impl SpellPlugin {
    fn new() -> Rc<SpellPlugin> {
        Rc::new(SpellPlugin {
            ranges: RefCell::new(Vec::new()),
        })
    }
    fn set(&self, ranges: &[(usize, usize, &'static str)]) {
        *self.ranges.borrow_mut() = ranges.to_vec();
    }
}

impl rinch_editor_core::Plugin for SpellPlugin {
    fn key(&self) -> rinch_editor_core::PluginKey {
        rinch_editor_core::PluginKey("test.spell")
    }
    fn decorations(&self, _state: &EditorState) -> DecorationSet {
        DecorationSet::new(
            self.ranges
                .borrow()
                .iter()
                .map(|(from, to, class)| {
                    rinch_editor_core::decoration::Decoration::inline(
                        rinch_editor_core::Pos(*from),
                        rinch_editor_core::Pos(*to),
                        rinch_editor_core::Attrs::new().with("class", *class),
                    )
                })
                .collect(),
        )
    }
}

/// A state over `doc` whose only plugin is `spell`.
fn spell_state(s: Rc<Schema>, doc: Node, spell: &Rc<SpellPlugin>) -> EditorState {
    EditorState::create(s, doc, vec![spell.clone()])
}

/// `(element id, class)` for every `[data-pm-deco]` segment under `id`, in
/// document order — the squiggles as the host actually carries them.
fn deco_spans(h: &Harness, id: NodeId) -> Vec<(NodeId, String, String)> {
    let mut out = Vec::new();
    if attr_of(h, id, "data-pm-deco").is_some() {
        out.push((
            id,
            attr_of(h, id, "class").unwrap_or_default(),
            text(h, id).unwrap_or_default(),
        ));
    }
    for child in children(h, id) {
        out.extend(deco_spans(h, child));
    }
    out
}

#[test]
fn inline_decoration_wraps_its_range_in_a_deco_span() {
    let h = harness();
    let s = schema();
    let spell = SpellPlugin::new();
    // "hello world": the paragraph's content starts at 1, so "world" is 7..12.
    spell.set(&[(7, 12, "pm-spell-error")]);
    let st = spell_state(
        s.clone(),
        doc_node(&s, vec![para(&s, "hello world")]),
        &spell,
    );
    let _view = RinchDomEditorView::new(h.container.clone(), doc_ref(&h), &st);

    let p = children(&h, h.container_id)[0];
    // The run is split, but the block still reads back as the model text — the
    // caret map and both backends' hit-tests depend on that.
    assert_eq!(text(&h, p).as_deref(), Some("hello world"));
    let spans = deco_spans(&h, p);
    assert_eq!(spans.len(), 1, "expected exactly one decorated segment");
    assert_eq!(spans[0].1, "pm-spell-error");
    assert_eq!(spans[0].2, "world");
    // The segment is a real element inside a wrapper, not the block itself.
    assert_eq!(tag(&h, spans[0].0).as_deref(), Some("span"));
    let wrapper = children(&h, p)[0];
    assert_eq!(
        attr_of(&h, wrapper, "data-pm-deco-run").as_deref(),
        Some("true")
    );
}

#[test]
fn an_undecorated_run_is_still_a_bare_text_node() {
    // The whole point of building the wrapper lazily: a document with no
    // decorations projects exactly the DOM it did before they existed.
    let h = harness();
    let s = schema();
    let spell = SpellPlugin::new();
    let st = spell_state(s.clone(), doc_node(&s, vec![para(&s, "hello")]), &spell);
    let _view = RinchDomEditorView::new(h.container.clone(), doc_ref(&h), &st);

    let p = children(&h, h.container_id)[0];
    let kid = children(&h, p)[0];
    assert_eq!(tag(&h, kid), None, "an undecorated run stays a text node");
    assert!(deco_spans(&h, p).is_empty());
}

#[test]
fn dropping_the_decoration_restores_a_plain_text_node() {
    let h = harness();
    let s = schema();
    let spell = SpellPlugin::new();
    spell.set(&[(1, 6, "pm-spell-error")]);
    let st = spell_state(
        s.clone(),
        doc_node(&s, vec![para(&s, "helo world")]),
        &spell,
    );
    let mut view = RinchDomEditorView::new(h.container.clone(), doc_ref(&h), &st);
    let p = children(&h, h.container_id)[0];
    let wrapper = children(&h, p)[0];
    assert_eq!(deco_spans(&h, p).len(), 1, "precondition: squiggle mounted");

    // The user accepted the correction, the plugin drops the range — a
    // decoration-only change, with no transaction touching the document.
    spell.set(&[]);
    view.update_dom(&st, &st);

    assert!(deco_spans(&h, p).is_empty());
    let kid = children(&h, p)[0];
    assert_eq!(tag(&h, kid), None, "the run is a bare text node again");
    assert_eq!(text(&h, p).as_deref(), Some("helo world"));
    assert_eq!(
        tag(&h, wrapper),
        None,
        "#719: the displaced wrapper must be discarded, not merely detached"
    );
}

#[test]
fn a_decoration_only_change_leaves_the_document_nodes_alone() {
    // Design A4: decorations diff independently of the document. The block
    // elements must keep their identity, or every squiggle would re-create the
    // paragraph it lands in (and with it the caret's host).
    let h = harness();
    let s = schema();
    let spell = SpellPlugin::new();
    let st = spell_state(
        s.clone(),
        doc_node(&s, vec![para(&s, "helo"), para(&s, "there")]),
        &spell,
    );
    let mut view = RinchDomEditorView::new(h.container.clone(), doc_ref(&h), &st);
    let blocks_before = children(&h, h.container_id);
    let untouched_text = children(&h, blocks_before[1])[0];

    spell.set(&[(1, 5, "pm-spell-error")]);
    view.update_dom(&st, &st);

    assert_eq!(children(&h, h.container_id), blocks_before);
    assert_eq!(
        children(&h, blocks_before[1])[0],
        untouched_text,
        "an undecorated block's text node was rebuilt by a decoration change"
    );
    assert_eq!(deco_spans(&h, blocks_before[0]).len(), 1);
}

#[test]
fn a_squiggle_survives_an_edit_that_leaves_the_decoration_set_equal() {
    // The trap this guards: the document diff rebuilds the decorated run (a
    // decorated run cannot be patched in place), and the decoration set is
    // *unchanged*, so a pass that ran only on a decoration diff would leave the
    // fresh text node bare.
    let h = harness();
    let s = schema();
    let spell = SpellPlugin::new();
    spell.set(&[(1, 5, "pm-spell-error")]); // "helo" at the start of the block
    let st = spell_state(
        s.clone(),
        doc_node(&s, vec![para(&s, "helo world")]),
        &spell,
    );
    let mut view = RinchDomEditorView::new(h.container.clone(), doc_ref(&h), &st);
    let p = children(&h, h.container_id)[0];

    // Type at the END of the block: the run's text changes, the misspelling at
    // the start does not move, so the plugin reports the very same range.
    let mut tr = st.tr();
    tr.set_selection(Selection::cursor(rinch_editor_core::Pos(11)));
    tr.insert_text("!").unwrap();
    let next = st.apply(tr);
    assert_eq!(
        st.decorations(),
        next.decorations(),
        "precondition: this edit must leave the decoration set equal"
    );
    view.update_dom(&st, &next);

    assert_eq!(text(&h, p).as_deref(), Some("helo world!"));
    let spans = deco_spans(&h, p);
    assert_eq!(
        spans.len(),
        1,
        "the squiggle was lost when the run was rebuilt"
    );
    assert_eq!(spans[0].2, "helo");
}

#[test]
fn the_caret_map_is_blind_to_the_deco_wrapper() {
    // An inline element contributes nothing to the flat IFC text, so splitting
    // a run must not move a single caret address — in either direction.
    let h = harness();
    let s = schema();
    let spell = SpellPlugin::new();
    let doc = doc_node(&s, vec![para(&s, "héllo wörld")]);
    let st = spell_state(s.clone(), doc.clone(), &spell);
    let mut view = RinchDomEditorView::new(h.container.clone(), doc_ref(&h), &st);

    let addresses: Vec<Option<(u64, usize)>> = (1..=12)
        .map(|i| view.caret_address(&doc, rinch_editor_core::Pos(i)))
        .collect();

    spell.set(&[(7, 12, "pm-spell-error")]);
    view.update_dom(&st, &st);
    assert_eq!(deco_spans(&h, children(&h, h.container_id)[0]).len(), 1);

    for (i, before) in addresses.iter().enumerate() {
        let pos = rinch_editor_core::Pos(i + 1);
        assert_eq!(
            &view.caret_address(&doc, pos),
            before,
            "decorating the run moved the caret address for {pos:?}"
        );
        // And the hit-test inverse still round-trips through the wrapper.
        if let Some((block, byte)) = before {
            assert_eq!(view.pos_at(*block, *byte), Some(pos));
        }
    }
}

#[test]
fn a_hit_on_a_deco_segment_resolves_to_its_run() {
    // A pointer lands on the `<span data-pm-deco>`, not on the run's own host —
    // it must still resolve to the text run, like a hit on a mark wrapper does.
    let h = harness();
    let s = schema();
    let spell = SpellPlugin::new();
    spell.set(&[(7, 12, "pm-spell-error")]);
    let st = spell_state(
        s.clone(),
        doc_node(&s, vec![para(&s, "hello world")]),
        &spell,
    );
    let view = RinchDomEditorView::new(h.container.clone(), doc_ref(&h), &st);

    let p = children(&h, h.container_id)[0];
    let segment = deco_spans(&h, p)[0].0;
    let (pos, node) = view
        .node_pos_for_host(segment.0)
        .expect("a hit on a decoration segment must resolve");
    assert_eq!(pos, 1, "the run starts just inside the paragraph");
    assert_eq!(node.text(), Some("hello world"));
}

#[test]
fn a_decorated_marked_run_keeps_its_mark_wrappers() {
    // Decoration segments live *inside* the mark chain, so a bold misspelling
    // is still bold and `<strong>` is still what the paragraph holds.
    let h = harness();
    let s = schema();
    let spell = SpellPlugin::new();
    spell.set(&[(1, 5, "pm-spell-error")]);
    let bold = mk(&s, "bold", rinch_editor_core::Attrs::new());
    let st = spell_state(
        s.clone(),
        doc_node(&s, vec![marked_para(&s, "helo", vec![bold])]),
        &spell,
    );
    let _view = RinchDomEditorView::new(h.container.clone(), doc_ref(&h), &st);

    let p = children(&h, h.container_id)[0];
    let strong = children(&h, p)[0];
    assert_eq!(tag(&h, strong).as_deref(), Some("strong"));
    assert_eq!(attr_of(&h, strong, "data-pm-mark").as_deref(), Some("bold"));
    let spans = deco_spans(&h, p);
    assert_eq!(spans.len(), 1);
    assert_eq!(spans[0].2, "helo");
    assert_eq!(text(&h, strong).as_deref(), Some("helo"));
}

#[test]
fn decorations_spanning_runs_and_overlapping_each_other_flatten_cleanly() {
    // `run_decos` is the whole of the clipping/overlap policy, so test it
    // directly: a range is clipped to the run, an overlap yields one segment
    // per distinct stretch carrying both classes, and abutting stretches with
    // the same class merge back into one.
    let d = |from: usize, to: usize, class: &str| InlineDeco {
        from,
        to,
        class: Rc::from(class),
    };
    // Run occupying model chars 10..20.
    let decos = vec![d(5, 13, "a"), d(11, 16, "b"), d(30, 40, "a")];
    let out = run_decos(&decos, 10, 10);
    let seen: Vec<(usize, usize, &str)> = out.iter().map(|r| (r.start, r.end, &*r.class)).collect();
    assert_eq!(seen, vec![(0, 1, "a"), (1, 3, "a b"), (3, 6, "b")]);

    // Two decorations that abut and agree are one segment, not two.
    let merged = run_decos(&[d(10, 13, "a"), d(13, 16, "a")], 10, 10);
    let seen: Vec<(usize, usize, &str)> =
        merged.iter().map(|r| (r.start, r.end, &*r.class)).collect();
    assert_eq!(seen, vec![(0, 6, "a")]);

    // A range that misses the run entirely decorates nothing.
    assert!(run_decos(&[d(30, 40, "a")], 10, 10).is_empty());
}

#[test]
fn a_decoration_reaching_across_a_mark_boundary_decorates_both_runs() {
    // Known limitation, pinned here: the model's runs are the unit of
    // decorating (a mark wrapper is shared across runs since #1833, a
    // decoration segment is not), so a decoration crossing a mark boundary
    // becomes one segment per run rather than one continuous element. Visually identical for an
    // underline; worth knowing for anything that draws a box.
    let h = harness();
    let s = schema();
    let spell = SpellPlugin::new();
    let bold = mk(&s, "bold", rinch_editor_core::Attrs::new());
    let p = s
        .branch(
            "paragraph",
            Fragment::from_children(vec![
                s.text("he").unwrap(),
                s.text_with_marks("lo", vec![bold]).unwrap(),
            ]),
        )
        .unwrap();
    spell.set(&[(1, 5, "pm-spell-error")]);
    let st = spell_state(s.clone(), doc_node(&s, vec![p]), &spell);
    let _view = RinchDomEditorView::new(h.container.clone(), doc_ref(&h), &st);

    let block = children(&h, h.container_id)[0];
    let spans = deco_spans(&h, block);
    assert_eq!(spans.len(), 2, "one segment per model run");
    assert_eq!(spans[0].2, "he");
    assert_eq!(spans[1].2, "lo");
    assert_eq!(text(&h, block).as_deref(), Some("helo"));
}
