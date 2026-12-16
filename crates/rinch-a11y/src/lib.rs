//! The desktop accessibility tree (#2737).
//!
//! A [`RinchDocument`](rinch_dom::RinchDocument) in, an
//! [`accesskit::TreeUpdate`] out. [`A11yTree`] derives one AccessKit node per
//! DOM node that can carry meaning (roles from tags and `role`, names from
//! text, `aria-label`, `aria-labelledby`, `<label>` and `alt`, states,
//! bounds), and keeps the tree in step from the document's change recorder
//! (`rinch_dom::A11yChanges`), so a turn re-sends only what changed. The
//! rich-text editors' own trees (`rinch_editor_core::a11y`) are merged in
//! under their containers ([`A11yTree::set_editor`]).
//!
//! The crate is pure: it knows no platform and no event loop. The rinch shell
//! owns the platform adapter, turns the recorder on when assistive technology
//! activates a window, and calls [`A11yTree::update`] once per turn. With no
//! assistive technology there is no `A11yTree` and the recorder is `None`, so
//! nothing here runs.
//!
//! The design is `docs/design/accessibility-tree.md`; the internals are on
//! `docs/internals/accessibility.md`.

mod actions;
mod derive;
mod disabled;
mod editor;
mod ids;
mod live;
mod name;
mod place;
mod role;
mod states;
mod text;
mod tree;

pub use actions::click_is_live;
pub use ids::{ROOT, dom_node};
pub use tree::A11yTree;
