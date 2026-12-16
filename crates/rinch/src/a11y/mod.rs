//! A window's accessibility bridge (`docs/design/accessibility-tree.md`,
//! sections 3.3, 4.1 and 5; `docs/internals/accessibility.md`).
//!
//! Each [`ShellWindow`](crate::shell) with an OS window owns a [`WindowA11y`]:
//! the platform adapter and, while an assistive technology listens, the
//! window's [`A11yTree`] and the document's change recorder. Until the
//! adapter activates, a window costs one adapter and nothing per frame: the
//! recorder is `None` and [`WindowA11y::sync`] returns at once.
//!
//! Activation runs on the adapter's thread. It sets `needs_full` and queues
//! [`RinchNativeEvent::A11yActivate`] for this window; the main thread then
//! installs the recorder and the tree ([`WindowA11y::activate`]), and the
//! next sync sends the full tree. The update is built inside the adapter's
//! `update_if_active` closure, which runs under the lock activation takes, so
//! an AT that leaves and comes back before the main thread hears of it still
//! gets a full tree first.

mod adapter;

#[cfg(test)]
pub(crate) use adapter::WindowBounds;

use std::collections::{HashMap, HashSet};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use accesskit::{Action, ActionData, ActionRequest, TreeUpdate};
use rinch_a11y::A11yTree;
use rinch_dom::NodeTree;

use crate::app::{FocusTarget, RinchApp};

/// What an assistive technology's action asks the shell to do, to one DOM
/// node (design 4.2). Each is the path the same action takes from the
/// keyboard: `crate::app::a11y_actions` and the shell's key path.
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum A11yStep {
    /// Applied already (an editor's selection); render again.
    Done,
    /// Focus it, with the focus ring.
    Focus(u64),
    /// Focus it if it takes focus, then activate it as Enter does.
    Click(u64),
    /// Focus it, then press `ArrowUp` (`up`) or `ArrowDown`.
    Step { node: u64, up: bool },
    /// Replace a text field's value as typing would.
    SetValue(u64, String),
    /// Scroll it into view.
    ScrollIntoView(u64),
}

/// The window's adapter, and its tree while an assistive technology listens.
pub(crate) struct WindowA11y {
    adapter: adapter::Adapter,
    /// Set by the adapter's activation (on its thread): the next update must
    /// be the whole tree.
    needs_full: Arc<AtomicBool>,
    active: Option<Active>,
    /// Whether the window moved or was resized since the adapter last had
    /// its screen bounds (#3706). While no assistive technology listens
    /// they are not read (an X11 round trip each, and nobody to use them):
    /// a move only sets this, and [`Self::activate`] sends them.
    bounds_stale: bool,
}

/// What a window keeps while an assistive technology listens.
struct Active {
    /// The document the tree was built from (`RinchApp::doc_key`).
    doc_key: u64,
    tree: A11yTree,
    /// Each editor's `(doc, selection)` last handed to the tree, by
    /// container, so an editor's tree is derived again only when it moved.
    editors: HashMap<u64, (rinch_editor_core::Node, rinch_editor_core::Selection)>,
}

impl WindowA11y {
    /// The bridge of the window whose handle id is `window`
    /// ([`crate::WindowHandle`]): the adapter's events are sent to it.
    pub(crate) fn new(window: u64) -> Self {
        let needs_full = Arc::new(AtomicBool::new(false));
        Self {
            adapter: adapter::Adapter::new(window, Arc::clone(&needs_full)),
            needs_full,
            active: None,
            bounds_stale: true,
        }
    }

    /// A bridge with an assistive technology attached and its first tree
    /// sent, for the shell's tests.
    #[cfg(test)]
    pub(crate) fn attached_for_tests(window: u64, app: &RinchApp) -> Self {
        let mut a11y = Self::new(window);
        a11y.adapter.attach();
        a11y.activate(app, None);
        a11y.sync(app, "Window", 1.0);
        a11y.adapter.sent.clear();
        a11y
    }

    /// What the real adapter's activation does on its thread, or the
    /// assistive technology leaving it (`on == false`), for the shell's
    /// tests: the test then delivers `A11yActivate`/`A11yDeactivate` itself.
    #[cfg(test)]
    pub(crate) fn set_listening_for_tests(&mut self, on: bool) {
        if on {
            self.adapter.attach();
        } else {
            self.adapter.active = false;
        }
    }

    /// An assistive technology attached: record the document's changes and
    /// build its tree. The next [`Self::sync`] sends the whole tree. If
    /// `window` moved since its bounds were last sent (or they never were),
    /// they are read and sent now.
    pub(crate) fn activate(&mut self, app: &RinchApp, window: Option<&dyn winit::window::Window>) {
        if self.bounds_stale
            && let Some(window) = window
        {
            self.send_window_bounds(window);
        }
        let doc_key = app.doc_key();
        let Some(doc) = app.doc.as_ref() else { return };
        let mut doc = doc.borrow_mut();
        self.active = Some(Active::new(doc_key, &mut doc.tree));
        self.needs_full.store(true, Ordering::Release);
    }

    /// The assistive technology left: drop the tree and the recorder, and
    /// the window costs nothing per frame again.
    pub(crate) fn deactivate(&mut self, app: &RinchApp) {
        if self.active.take().is_some()
            && let Some(doc) = app.doc.as_ref()
        {
            doc.borrow_mut().tree.disable_a11y_changes();
        }
    }

    /// Tell the adapter whether the window has the OS focus.
    pub(crate) fn set_window_focused(&mut self, focused: bool) {
        self.adapter.set_window_focused(focused);
    }

    /// `window` was moved or resized (`Moved`, `SurfaceResized`,
    /// `ScaleFactorChanged`). While an assistive technology listens its
    /// screen bounds are sent at once; otherwise they are only marked stale,
    /// and [`Self::activate`] sends them (#3706).
    pub(crate) fn window_moved(&mut self, window: &dyn winit::window::Window) {
        if self.active.is_some() {
            self.send_window_bounds(window);
        } else {
            self.bounds_stale = true;
        }
    }

    /// Tell the adapter where `window` is on the screen, so AT-SPI's screen
    /// coordinates are the page's plus the surface's origin. Where the
    /// position cannot be known ([`adapter::WindowBounds::of`]: Wayland,
    /// popups) the origin sent is zero, with the real sizes.
    fn send_window_bounds(&mut self, window: &dyn winit::window::Window) {
        self.adapter
            .set_root_window_bounds(adapter::WindowBounds::of(window));
        self.bounds_stale = false;
    }

    /// The fake adapter's record, for the shell's tests: the last window
    /// focus it was told, and every bounds it was sent.
    #[cfg(test)]
    pub(crate) fn adapter_record(&self) -> (Option<bool>, &[adapter::WindowBounds]) {
        (self.adapter.window_focused, &self.adapter.bounds)
    }

    /// Send what changed this turn, after layout. Nothing while no assistive
    /// technology listens.
    pub(crate) fn sync(&mut self, app: &RinchApp, title: &str, scale: f64) {
        let Some(active) = self.active.as_mut() else {
            return;
        };
        // Before the document is borrowed: `doc_key` borrows it too.
        let doc_key = app.doc_key();
        let Some(doc) = app.doc.as_ref() else { return };
        let mut doc = doc.borrow_mut();
        if active.doc_key != doc_key {
            // The window's document was replaced: start again on the new one.
            *active = Active::new(doc_key, &mut doc.tree);
            self.needs_full.store(true, Ordering::Release);
        }
        active.tree.set_title(title);
        active.tree.set_scale_factor(scale);
        active.sync_editors();
        let focus = focus_node(app);

        let full = self.needs_full.load(Ordering::Acquire);
        let increment = if full {
            None
        } else {
            active.tree.update(&mut doc.tree, focus)
        };
        if !full && increment.is_none() {
            return;
        }
        let needs_full = &self.needs_full;
        let tree = &mut active.tree;
        let nodes: &NodeTree = &doc.tree;
        self.adapter.update_if_active(|| -> TreeUpdate {
            // Under the adapter's lock: an activation since `full` was read
            // has set the flag again, and is answered with the whole tree.
            match increment {
                Some(update) if !needs_full.swap(false, Ordering::AcqRel) => update,
                _ => {
                    needs_full.store(false, Ordering::Release);
                    tree.full_update(nodes, focus)
                }
            }
        });
    }

    /// What the assistive technology's `request` asks of the page, if it
    /// names a node this tree sent and that node offers the action
    /// (`rinch_a11y`'s `actions.rs`); anything else is dropped. A selection
    /// in an editor is applied here; the rest the shell carries out
    /// ([`A11yStep`]), since a key press needs its event path.
    pub(crate) fn action(&mut self, app: &RinchApp, request: &ActionRequest) -> Option<A11yStep> {
        let active = self.active.as_ref()?;
        // A screen reader moving the caret or the selection in an editor.
        if request.action == Action::SetTextSelection {
            if let Some(ActionData::SetTextSelection(asked)) = &request.data
                && let Some((container, local)) = active.tree.editor_selection(asked)
                && let Some(handle) = crate::editor::editor_for_doc(app.doc_key(), container)
                && let Some(selection) =
                    rinch_editor_core::a11y::accesskit_selection_to_model(&handle.doc(), &local)
            {
                handle.set_selection(selection);
                return Some(A11yStep::Done);
            }
            return None;
        }
        let node = active
            .tree
            .action_target(request.target_node, request.action)?;
        Some(match request.action {
            Action::Focus => A11yStep::Focus(node),
            Action::Click => A11yStep::Click(node),
            Action::Increment => A11yStep::Step { node, up: true },
            Action::Decrement => A11yStep::Step { node, up: false },
            Action::ScrollIntoView => A11yStep::ScrollIntoView(node),
            Action::SetValue => match &request.data {
                Some(ActionData::Value(value)) => A11yStep::SetValue(node, value.to_string()),
                // A platform's numeric value (AT-SPI's `Value`, UIA's
                // `RangeValue`), written as the input would serialize it.
                Some(ActionData::NumericValue(value)) if value.is_finite() => {
                    A11yStep::SetValue(node, rinch_dom::form_control::step::format_number(*value))
                }
                _ => return None,
            },
            _ => return None,
        })
    }
}

impl Active {
    fn new(doc_key: u64, tree: &mut NodeTree) -> Self {
        tree.enable_a11y_changes();
        Self {
            doc_key,
            tree: A11yTree::new(tree),
            editors: HashMap::new(),
        }
    }

    /// Hand the tree each editor of this document whose content or
    /// selection moved since it last received it, and drop the editors that
    /// were unregistered.
    fn sync_editors(&mut self) {
        let mut present = HashSet::new();
        for (doc_key, container, handle) in crate::editor::registry::all_editors() {
            if doc_key != self.doc_key {
                continue;
            }
            present.insert(container);
            let state = handle.state();
            let unchanged = matches!(
                self.editors.get(&container),
                Some((doc, selection)) if doc.same_ref(&state.doc) && *selection == state.selection
            );
            if unchanged {
                continue;
            }
            let update = rinch_editor_core::a11y::build_tree_update(&state);
            self.tree.set_editor(container, &update);
            self.editors
                .insert(container, (state.doc.clone(), state.selection.clone()));
        }
        let tree = &mut self.tree;
        self.editors.retain(|container, _| {
            let keep = present.contains(container);
            if !keep {
                tree.remove_editor(*container);
            }
            keep
        });
    }
}

/// The DOM node holding the keyboard, from the focus arbiter: an editor's
/// container for an editor, `None` (the window) for a render surface or
/// nothing.
fn focus_node(app: &RinchApp) -> Option<u64> {
    match app.focus_target {
        FocusTarget::Input(id)
        | FocusTarget::Select(id)
        | FocusTarget::Node(id)
        | FocusTarget::Editor(id) => Some(id),
        FocusTarget::None | FocusTarget::Surface(_) => None,
    }
}

#[cfg(test)]
mod tests;

#[cfg(all(test, feature = "components", feature = "theme"))]
mod components_tests;
