//! Tab containment (`data-trap-focus`, issue #474), and Tab from a
//! rich-text editor's place in the page (#833, #3474): the Tab stops rinch
//! itself walks, where the browser's own Tab would go wrong.

use wasm_bindgen::JsCast;

/// A live focus trap. The `:not(…"false" i)` half is rinch's own boolean-attribute
/// escape, spelled here exactly as `data-nofocus`'s is — desktop reads the same
/// rule through `rinch_core::dom::data_attr_is_on`.
const TRAP_SELECTOR: &str = "[data-trap-focus]:not([data-trap-focus=\"false\" i])";

/// Everything that could be a Tab stop, before the per-element filtering in
/// [`trap_focusables`].
///
/// `[tabindex]` catches an explicit one on any tag, and `[data-oninput]` a
/// custom text control — both because desktop's `effective_tabindex` does. A
/// negative `tabindex` is filtered below rather than excluded here, so an
/// explicit `tabindex` beats the tag exactly as it does on desktop (issue #252).
const FOCUSABLE_SELECTOR: &str =
    "a[href], button, input, select, textarea, [tabindex], [data-oninput]";

/// Whether an element occupies a box the user could reach.
///
/// Deliberately the same two questions desktop's `RinchApp::node_is_visible`
/// asks — a non-zero box and a `visibility` that is not `hidden`/`collapse` —
/// so a closed `Modal` (whose root is `display: none`) is skipped by both.
pub(crate) fn element_is_visible(el: &web_sys::Element) -> bool {
    let rect = el.get_bounding_client_rect();
    if rect.width() <= 0.0 || rect.height() <= 0.0 {
        return false;
    }
    let Some(win) = web_sys::window() else {
        return true;
    };
    match win.get_computed_style(el) {
        Ok(Some(style)) => !matches!(
            style.get_property_value("visibility").as_deref(),
            Ok("hidden") | Ok("collapse")
        ),
        _ => true,
    }
}

/// The focus trap Tab is confined to, if any.
///
/// The same two rules, in the same order, as desktop's `RinchApp::tab_trap_root`
/// — see that function for why nesting resolves innermost-first and why a
/// fallback picks the *last* trap rather than the first.
fn trap_root(browser_doc: &web_sys::Document) -> Option<web_sys::Element> {
    trap_root_from(browser_doc, browser_doc.active_element())
}

/// [`trap_root`] for a Tab that starts at `start` rather than at the
/// browser's focused element — a read-only editor's container, whose
/// keyboard the hidden capture textarea holds from the end of `<body>`
/// (#833).
fn trap_root_from(
    browser_doc: &web_sys::Document,
    start: Option<web_sys::Element>,
) -> Option<web_sys::Element> {
    // 1. The nearest visible trap the focus sits inside. The loop is what makes
    //    "nearest *visible*" true: `closest` answers with the nearest match
    //    whether or not it is showing, so a hidden one is stepped over rather
    //    than accepted, which is how an outer trap takes back over the moment a
    //    nested one closes.
    let mut probe = start;
    while let Some(el) = probe {
        let Some(hit) = el.closest(TRAP_SELECTOR).ok().flatten() else {
            break;
        };
        if element_is_visible(&hit) {
            return Some(hit);
        }
        probe = hit.parent_element();
    }

    // 2. Otherwise the last one in document order. `query_selector_all` is in
    //    document order, so walking it backwards finds the last.
    let all = browser_doc.query_selector_all(TRAP_SELECTOR).ok()?;
    (0..all.length()).rev().find_map(|i| {
        let el = all.item(i)?.dyn_into::<web_sys::Element>().ok()?;
        element_is_visible(&el).then_some(el)
    })
}

/// The Tab stops inside `root`, in document order, `root` itself included.
///
/// **Tree order, not Tab order**: [`handle_trapped_tab`] sorts positive
/// `tabindex` first itself (issue #435), and `focus_into` wants tree order —
/// HTML picks a dialog's focus delegate in tree order.
///
/// **This is not desktop's collector, and cannot be.** It is a CSS selector
/// plus a filter where desktop walks its own tree, so the two sets are computed
/// by different code and agree only as far as they are each written to. Known
/// differences include: `:disabled` reaches the descendants of a
/// `<fieldset disabled>` for form controls only, where desktop's
/// `node_is_disabled` is tag-agnostic and would also take a `tabindex` div out;
/// rinch's own `data-disabled` is honoured here explicitly because no browser
/// knows the attribute; `<a href="">` is a stop here (matched by presence) and
/// not on desktop, which trims the href. (`tabindex` is read by one parser on
/// both, `rinch_core::dom::parse_html_integer` — HTML's rules, as the browser's
/// own `tabIndex` reads it (#1138); this used `trim().parse::<i32>()`, which
/// kept `"-1.5"` here while the browser answered `-1`.) That list is open
/// rather than closed, which is the point of the next paragraph.
///
/// **The set is not the authority — the browser is**, and
/// [`handle_trapped_tab`] is written that way. This filter is best-effort: no
/// enumeration of it can be complete, because focusability is the browser's own
/// computation over the whole ancestor chain, the shadow tree, `inert`, and
/// whatever the platform adds next. So the caller *verifies the move* and steps
/// on when the browser declines, and this function only has to be close enough
/// to keep that loop short. Tightening it is still worth doing — `:disabled` is
/// here because it is exactly the browser's own rule and it covers the common
/// `<fieldset disabled>` case with no retry — but nothing may depend on it
/// being exhaustive.
///
/// The set is also **narrower than the browser's** in the other direction:
/// `contenteditable`, `<iframe>`, `<summary>`, `<audio controls>` and
/// `<area href>` are browser Tab stops and are in neither backend's set, so an
/// overlay containing one loses it while trapped. Consistent between backends,
/// divergent from the browser, and noted in `docs/src/guide/focus.md`.
pub(crate) fn trap_focusables(root: &web_sys::Element) -> Vec<web_sys::HtmlElement> {
    let mut out = Vec::new();
    let mut consider = |el: web_sys::Element| {
        // `:disabled` is the browser's own rule, and it is the one that reaches
        // *down* from a `<fieldset disabled>` — which `Fieldset { disabled }`
        // ships, and which a form section disabled mid-save inside a `Modal`
        // reaches every time. The explicit `has_attribute("disabled")` stays
        // beside it because `:disabled` matches form controls only, while
        // desktop's `node_is_disabled` is tag-agnostic.
        if el.matches(":disabled").unwrap_or(false)
            || el.has_attribute("disabled")
            || el
                .get_attribute("data-disabled")
                .is_some_and(|v| rinch_core::dom::data_attr_is_on(&v))
            || el
                .get_attribute("tabindex")
                .is_some_and(|v| rinch_core::dom::parse_html_integer(&v).is_some_and(|n| n < 0))
            || !element_is_visible(&el)
        {
            return;
        }
        if let Ok(html) = el.dyn_into::<web_sys::HtmlElement>() {
            out.push(html);
        }
    };

    if root.matches(FOCUSABLE_SELECTOR).unwrap_or(false) {
        consider(root.clone());
    }
    // An `HtmlView`'s links are in its shadow root (`isolate_styles`,
    // #2357), where `querySelectorAll` does not look: with such a host in
    // the trap, walk the tree, shadow roots included, in tree order.
    if root
        .query_selector("[rinch-style-isolated]")
        .ok()
        .flatten()
        .is_some()
    {
        let mut found = Vec::new();
        focusables_composed(root, &mut found);
        for el in found {
            consider(el);
        }
    } else if let Ok(list) = root.query_selector_all(FOCUSABLE_SELECTOR) {
        for i in 0..list.length() {
            if let Some(el) = list.item(i).and_then(|n| n.dyn_into().ok()) {
                consider(el);
            }
        }
    }
    out
}

/// Every [`FOCUSABLE_SELECTOR`] element below `node`, in tree order, with
/// an open shadow root's content where its host is (its light children,
/// which it does not render, after; the visibility filter drops them).
fn focusables_composed(node: &web_sys::Node, out: &mut Vec<web_sys::Element>) {
    let mut child = node.first_child();
    while let Some(c) = child {
        if let Some(el) = c.dyn_ref::<web_sys::Element>() {
            if el.matches(FOCUSABLE_SELECTOR).unwrap_or(false) {
                out.push(el.clone());
            }
            if let Some(shadow) = el.shadow_root() {
                focusables_composed(&shadow, out);
            }
        }
        focusables_composed(&c, out);
        child = c.next_sibling();
    }
}

/// The focused element, inside open shadow roots too: `activeElement` at
/// the document answers a shadow host (an `HtmlView`, #2357) for focus on
/// a link in its document.
pub(crate) fn deep_active_element(doc: &web_sys::Document) -> Option<web_sys::Element> {
    let mut active = doc.active_element()?;
    while let Some(inner) = active.shadow_root().and_then(|s| s.active_element()) {
        active = inner;
    }
    Some(active)
}

/// Whether a `focus()` of `el` took: `el` holds the browser's focus, or `el`
/// is the container of the editor that now holds the keyboard. A focus on an
/// editor's container is handed to its capture textarea at once (#3474), so
/// `activeElement` is never the container itself.
pub(crate) fn focus_landed_on(doc: &web_sys::Document, el: &web_sys::Element) -> bool {
    deep_active_element(doc).is_some_and(|a| el.is_same_node(Some(a.unchecked_ref())))
        || crate::editor_input::keyboard_editor(doc).is_some_and(|(_, c)| el.is_same_node(Some(&c)))
}

/// Move focus within the live trap, if there is one. Returns whether the key
/// was consumed.
///
/// A trap with nothing focusable inside it consumes the key and moves nothing:
/// containment means Tab does not leave, and that is the one case where "does
/// not leave" and "goes nowhere" are the same thing. Desktop's `handle_tab`
/// returns on the same empty list for the same reason.
///
/// **The move is verified, and a refusal steps on.** `focus()` is a request the
/// browser may decline — for a `<button>` inside a `<fieldset disabled>`, a
/// `tabindex` it parsed differently, an `inert` subtree, anything it knows about
/// focusability that [`trap_focusables`] does not. Taking the first candidate on
/// trust and preventing the default anyway is how forward Tab **dies** inside a
/// dialog: the refused element is not focused, the next press recomputes the
/// same index from the same unchanged `activeElement`, and it is refused again,
/// for the rest of the session. So each candidate is checked against
/// `activeElement` and the walk continues, at most once round the ring — which
/// is also why the filter above can be best-effort rather than exhaustive.
/// Desktop has the same shape of hole through `focus_element`'s own bail-out,
/// pre-existing and not specific to trapping.
pub(super) fn handle_trapped_tab(browser_doc: &web_sys::Document, shift: bool) -> bool {
    let Some(root) = trap_root(browser_doc) else {
        return false;
    };
    move_tab(
        browser_doc,
        &root,
        deep_active_element(browser_doc),
        shift,
        true,
    )
}

/// Tab or Shift+Tab out of a read-only rich-text editor (#833), from the
/// editor's `container` — its place in the page — not from the hidden capture
/// textarea that holds the browser's focus at the end of `<body>`, where the
/// browser's own Tab would leave the page and its Shift+Tab land on the page's
/// last control. Returns whether the key was consumed.
///
/// Inside a live focus trap this is the trap's Tab, wrapping within it. With
/// none, the walk is over the whole document and does **not** wrap: past the
/// last stop (or before the first) nothing is moved and this answers `false`.
/// Forward, the caller leaves the key to the browser, whose own Tab from the
/// capture textarea then leaves the page as from a last control — native.
/// Backward it must not: the browser's Shift+Tab from the capture textarea
/// goes to the page's *last* control, a wrap, where a native
/// `<textarea readonly>` that is the first stop sends the focus to the
/// document (measured with trusted keys in Chrome 155). So the caller blurs the
/// capture textarea and consumes the key instead (`editor_input`'s Tab arm).
pub(crate) fn tab_from_editor(
    browser_doc: &web_sys::Document,
    container: &web_sys::Element,
    shift: bool,
) -> bool {
    let start = Some(container.clone());
    if let Some(root) = trap_root_from(browser_doc, start.clone()) {
        return move_tab(browser_doc, &root, start, shift, true);
    }
    let Some(root) = browser_doc.document_element() else {
        return false;
    };
    move_tab(browser_doc, &root, start, shift, false)
}

/// Move the focus one Tab stop on from `start` within `root`: the arithmetic
/// of desktop's `handle_tab`, with the browser verifying each move (see
/// [`handle_trapped_tab`]). `wrap` is a trap's: round the ring, and the key
/// consumed even when nothing takes the focus. Without it the walk stops at
/// either end and answers `false` there, leaving the key to the browser.
fn move_tab(
    browser_doc: &web_sys::Document,
    root: &web_sys::Element,
    start: Option<web_sys::Element>,
    shift: bool,
    wrap: bool,
) -> bool {
    let tree = trap_focusables(root);
    let n = tree.len();
    if n == 0 {
        return wrap;
    }
    // The Tab sequence (issue #435): positive `tabindex` ascending, then `0`,
    // ties in tree order — a stable sort of the tree-ordered set. The browser
    // orders Tab this way itself, but inside a trap this function moves focus,
    // so it has to order the ring the same way desktop's `tab_sequence` does.
    // `tabIndex` is `-1` for a `data-oninput` control with no attribute, which
    // sorts with the zeros, as desktop gives it `0`.
    let mut items = tree.clone();
    items.sort_by_key(|el| match el.tab_index() {
        t if t > 0 => (0u8, t),
        _ => (1u8, 0),
    });
    let seq_pos = |el: &web_sys::HtmlElement| items.iter().position(|i| i.is_same_node(Some(el)));

    let active = start;
    let current = active.as_ref().and_then(|a| {
        items
            .iter()
            .position(|el| el.is_same_node(Some(a.unchecked_ref())))
    });
    // A focused element inside the trap that is not a stop (`tabindex="-1"`):
    // how many stops precede it in tree order. Tab resumes at the next stop
    // after it in tree order, Shift+Tab at the previous — desktop's rule,
    // measured in Chrome 153.
    let rank = match (&current, &active) {
        (None, Some(a)) if root.contains(Some(a.unchecked_ref())) => Some(
            tree.iter()
                .filter(|el| {
                    a.compare_document_position(el.unchecked_ref())
                        & web_sys::Node::DOCUMENT_POSITION_PRECEDING
                        != 0
                })
                .count(),
        ),
        _ => None,
    };
    // Identical arithmetic to desktop's `handle_tab`, including where focus
    // starts outside the trap: Tab enters at the first stop, Shift+Tab at the
    // last.
    // `None` is "past the end" — reachable only without `wrap`.
    let first = match (current, shift) {
        (Some(i), false) if i + 1 < n => Some(i + 1),
        (Some(_), false) => wrap.then_some(0),
        (Some(i), true) => i.checked_sub(1).or(wrap.then_some(n - 1)),
        (None, false) => match rank {
            Some(r) if r < n => Some(seq_pos(&tree[r]).unwrap_or(0)),
            Some(_) => wrap.then(|| items.iter().position(|el| el.tab_index() <= 0).unwrap_or(0)),
            None => Some(0),
        },
        (None, true) => match rank {
            Some(r) if r > 0 => Some(seq_pos(&tree[r - 1]).unwrap_or(n - 1)),
            Some(_) if !wrap => None,
            _ => Some(n - 1),
        },
    };
    let Some(first) = first else {
        return false;
    };
    // Round the ring with `wrap`; otherwise only up to the end it walks to.
    let steps = match (wrap, shift) {
        (true, _) => n,
        (false, true) => first + 1,
        (false, false) => n - first,
    };

    for step in 0..steps {
        // Forward walks up the ring, Shift+Tab down it. `n - step` keeps the
        // subtraction non-negative without a signed cast; `step < n`, so this
        // never wraps twice.
        let idx = if shift {
            (first + n - step) % n
        } else {
            (first + step) % n
        };
        let _ = items[idx].focus();
        if focus_landed_on(browser_doc, &items[idx]) {
            return true;
        }
    }
    // Nothing in the trap would take focus. Same answer as the empty trap:
    // consume the key rather than let Tab out of the overlay. Without a trap,
    // nothing ahead took it: the browser's Tab is left to run.
    wrap
}
