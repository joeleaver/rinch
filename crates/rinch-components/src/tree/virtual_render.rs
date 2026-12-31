//! Windowed rendering ([`Tree::virtualize`]): the tree is its own scroll
//! container, and only the rows near its view are in the DOM.
//!
//! The rows are flat, not nested: every row drawn ([`Flat`]) is a box of the
//! same height, absolutely positioned at `row index × row_height` inside one
//! box as tall as all of them (`.rinch-tree__window`). So any subset of the
//! rows can be drawn and each sits where it would in the full list: the
//! rows around the view ([`span`]), and the rows that must stay whatever the
//! scroll ([`drawn_rows`]): the tree's Tab stop (the keyboard's cursor row,
//! which keeps the keyboard when it is scrolled away) and the row a drag
//! started from (the drag's source, which hears its end).
//!
//! A row's indent and guides are drawn from its depth alone (the guide of
//! each ancestor, all of them expanded, runs through it), and its level,
//! position and set size are written on it (`aria-level`, `aria-posinset`,
//! `aria-setsize`), since its siblings are not all in the DOM.

use super::*;
use rinch_core::reactive::{ElementBounds, Memo, flush_pending_effects};

/// One windowed tree's state, shared by its rows.
pub(super) struct VirtualState {
    pub(super) row_height: f32,
    pub(super) overscan: usize,
    /// How far the tree is scrolled: its last scroll event, or the scroll
    /// the tree made itself ([`reveal_row`]). Every scroll that moves the
    /// tree fires its scroll event, a programmatic one too (a scroll into
    /// view, an app's `set_scroll_top`); the tree's own reveal sets this as
    /// well, so the row it scrolls to is drawn before the reveal returns,
    /// where the event comes after the frame's layout.
    pub(super) scroll: Signal<f32>,
    /// The data as last read, which the rows are flattened from.
    data: Signal<Rc<Vec<TreeNodeData>>>,
    /// The rows drawn, once the tree is wired.
    flat: Cell<Option<Memo<Flat>>>,
    /// The tree's own box, as laid out.
    bounds: Cell<Option<Signal<ElementBounds>>>,
    /// The row a drag started from, drawn wherever it is until the drag ends.
    pub(super) source: Signal<Option<String>>,
    /// The tree (its scroll container) and the box holding the rows.
    container: RefCell<Option<NodeHandle>>,
    window: RefCell<Option<NodeHandle>>,
}

impl VirtualState {
    pub(super) fn new(row_height: f32, overscan: usize) -> Self {
        Self {
            row_height: usable_row_height(row_height),
            overscan,
            scroll: Signal::new(0.0),
            data: Signal::new(Rc::new(Vec::new())),
            flat: Cell::new(None),
            bounds: Cell::new(None),
            source: Signal::new(None),
            container: RefCell::new(None),
            window: RefCell::new(None),
        }
    }

    /// Where the first row sits in the tree's scrolled content: below the
    /// tree's own padding, if the app gave it some. Measured from the tree's
    /// padding box, where its scroll offsets start, not its border box: the
    /// window's box in the tree's padding-box frame (`layout_box_in`, which
    /// the tree's `position: relative` makes it the window's offset parent
    /// for), so a border on the tree moves nothing. 0 on a host with no
    /// geometry.
    fn origin(&self) -> f32 {
        let container = self.container.borrow().clone();
        let window = self.window.borrow().clone();
        match (container, window) {
            (Some(container), Some(window)) => window
                .layout_box_in(&container)
                .map_or(0.0, |bounds| bounds.y),
            _ => 0.0,
        }
    }

    /// The height of the tree's view: what it shows of its content when laid
    /// out, else its box; 0 before it has been laid out.
    fn view(&self) -> f32 {
        let client = self
            .container
            .borrow()
            .as_ref()
            .map_or(0.0, |c| c.client_height() as f32);
        if client > 0.0 {
            return client;
        }
        self.bounds
            .get()
            .map_or(0.0, |b| untracked(|| b.get().height))
    }

    /// The height rows are drawn for: the tree's whole box as laid out, a
    /// browser's classic horizontal scrollbar included. The rows bring that
    /// bar themselves, so rows drawn only for what it leaves could come and
    /// go with it for ever (#4021). [`Self::view`] is what is really shown.
    fn drawn_height(&self) -> f32 {
        let laid_out = self
            .container
            .borrow()
            .as_ref()
            .and_then(|c| c.layout_size())
            .map_or(0.0, |(_, height)| height);
        if laid_out > 0.0 {
            laid_out
        } else {
            self.view()
        }
    }

    /// Scroll so the row of `value` is in view, moving as little as possible.
    fn reveal(&self, value: &str) {
        let Some(flat) = self.flat.get() else { return };
        let Some(row) = untracked(|| flat.get()).position(value) else {
            return;
        };
        let Some(container) = self.container.borrow().clone() else {
            return;
        };
        let origin = self.origin();
        let scroll = untracked(|| self.scroll.get());
        let next = reveal_scroll(row, self.row_height, scroll - origin, self.view()) + origin;
        if (next - scroll).abs() >= 0.5 {
            container.set_scroll_top(next as f64);
            self.scroll.set(next);
        }
    }
}

/// Scroll a windowed tree so the row of `value` is in its view, which draws
/// it, and answer its box (any tree: the box when the row is drawn). The
/// rows are drawn by the time this returns unless it is called from inside
/// an effect, where nothing else runs until it ends.
pub(super) fn reveal_row(config: &Rc<TreeConfig>, value: &str) -> Option<NodeHandle> {
    if let Some(virt) = &config.virt {
        virt.reveal(value);
        flush_pending_effects();
    }
    config.drag.rows.borrow().get(value).cloned()
}

/// The data the rows were drawn from changed: keep it for a drag and the
/// keyboard, and move the cursor off a row the data dropped
/// ([`data_changed`]).
pub(super) fn note_data(config: &Rc<TreeConfig>, tree_state: UseTreeReturn, data: &[TreeNodeData]) {
    let old = std::mem::replace(&mut *config.drag.data.borrow_mut(), data.to_vec());
    config.drag.shape.borrow_mut().take();
    if config.keyboard {
        untracked(|| data_changed(config, tree_state, &old));
    }
}

/// Draw a windowed tree's rows into `container` (the `ul.rinch-tree`).
pub(super) fn render_windowed(
    __scope: &mut RenderScope,
    container: &NodeHandle,
    collection: Rc<dyn Fn() -> Vec<TreeNodeData>>,
    tree_state: UseTreeReturn,
    config: &Rc<TreeConfig>,
) {
    let virt = config
        .virt
        .as_ref()
        .expect("a windowed tree has its window state");
    container.add_class("rinch-tree--virtual");
    let scroll = virt.scroll;
    let on_scroll = __scope.register_scroll_handler(move |ev| scroll.set(ev.scroll_top as f32));
    container.set_attribute("data-onscroll", &on_scroll.0.to_string());

    let window = rinch_macros::rsx! { li { class: "rinch-tree__window" } };
    window.set_attribute("role", "none");
    container.append_child(&window);
    *virt.container.borrow_mut() = Some(container.clone());
    *virt.window.borrow_mut() = Some(window.clone());
    let bounds = container.bounds_signal();
    virt.bounds.set(Some(bounds));
    // Shown again, the tree may be where no scroll event said: Firefox tells
    // none for a tree held to a range that got shorter while it was hidden.
    let shown = container.clone();
    __scope.create_effect(move || {
        bounds.get();
        if shown.client_height() > 0.0 {
            scroll.set_if_changed(shown.scroll_top() as f32);
        }
    });

    // The data, read again whenever its source changes.
    let data = virt.data;
    let cfg = Rc::downgrade(config);
    __scope.create_effect(move || {
        let read = collection();
        untracked(|| {
            if let Some(cfg) = cfg.upgrade() {
                note_data(&cfg, tree_state, &read);
            }
            data.set(Rc::new(read));
        });
    });
    let expanded = tree_state.expanded;
    let flat = Memo::new(move || expanded.with(|open| Flat::of(data.get(), open)));
    virt.flat.set(Some(flat));

    // The box holding the rows is as tall as all of them.
    let row_height = virt.row_height;
    {
        let window = window.clone();
        __scope.create_effect(move || {
            let height = flat.get().len() as f32 * row_height;
            window.set_style("height", &format!("{height}px"));
        });
    }

    // Which rows are drawn: those near the view, and the pinned ones.
    let overscan = virt.overscan;
    let source = virt.source;
    let keyboard = config.keyboard;
    let cfg = Rc::downgrade(config);
    let drawn = Memo::new(move || {
        let flat = flat.get();
        let view = bounds.get().height;
        let scroll = scroll.get();
        let cursor = tree_state.cursor.get();
        let source = source.get();
        let (origin, view) = cfg.upgrade().map_or((0.0, view), |cfg| {
            let virt = cfg.virt.as_ref().expect("window state");
            (virt.origin(), view.max(virt.drawn_height()))
        });
        let span = span(flat.len(), row_height, scroll - origin, view, overscan);
        let mut pinned = Vec::new();
        // The Tab stop: the cursor row while it is shown, else the first row
        // (`refresh_stop`).
        if keyboard {
            let stop = cursor
                .and_then(|c| flat.position(&c))
                .or((flat.len() > 0).then_some(0));
            pinned.extend(stop);
        }
        pinned.extend(source.and_then(|s| flat.position(&s)));
        (flat.clone(), drawn_rows(span, &pinned))
    });

    let cfg = config.clone();
    for_each_dom_typed(
        __scope,
        &window,
        move || {
            let (flat, rows) = drawn.get();
            rows.iter()
                .map(|&row| flat.window_row(row))
                .collect::<Vec<_>>()
        },
        |row: &WindowRow| row.node().value.clone(),
        move |row: WindowRow, __scope: &mut RenderScope| {
            render_windowed_row(__scope, &row, flat, tree_state, &cfg)
        },
    );
}

/// One row of a windowed tree: its box at its place in the rows, its guides,
/// and its content.
fn render_windowed_row(
    __scope: &mut RenderScope,
    row: &WindowRow,
    flat: Memo<Flat>,
    tree_state: UseTreeReturn,
    config: &Rc<TreeConfig>,
) -> NodeHandle {
    let node = row.node();
    let depth = row.depth;
    let row_height = config.virt.as_ref().map_or(0.0, |v| v.row_height);

    let wrapper = rinch_macros::rsx! { div { class: "rinch-tree__node" } };
    wrapper.set_attribute("role", "none");
    wrapper.set_attribute("data-value", &node.value);
    wrapper.set_style("height", &format!("{row_height}px"));
    // The guide of each ancestor runs down its children, this row among them.
    if config.guides {
        for level in 0..depth {
            let guide = rinch_macros::rsx! { div { class: "rinch-tree__guide" } };
            guide.set_attribute(
                "style",
                &format!(
                    "left: calc(var(--tree-level-offset) * {level} + var(--tree-guide-offset))"
                ),
            );
            wrapper.append_child(&guide);
        }
    }
    let content = render_row_content(__scope, node, depth, tree_state, config);
    wrapper.append_child(&content);

    // Where the row sits, and its place among its siblings, follow the rows:
    // a row added or opened above it moves it down without drawing it again.
    let value = node.value.clone();
    let placed = Cell::new(None);
    let at = wrapper.clone();
    __scope.create_effect(move || {
        let flat = flat.get();
        let Some(index) = flat.position(&value) else {
            return;
        };
        let row = &flat.rows[index];
        let place = (index, row.posinset, row.setsize);
        if placed.replace(Some(place)) == Some(place) {
            return;
        }
        at.set_style("top", &format!("{}px", index as f32 * row_height));
        content.set_attribute("aria-posinset", &row.posinset.to_string());
        content.set_attribute("aria-setsize", &row.setsize.to_string());
    });
    wrapper
}
