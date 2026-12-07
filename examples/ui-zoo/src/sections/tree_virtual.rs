//! The Tree section's windowed demo: a thousand open rows, of which only
//! those near the view are in the document (`Tree::virtualize`).

use rinch::prelude::*;
use std::rc::Rc;

/// Ten folders of 99 files each, every folder open: 1,000 rows.
fn big_data() -> Vec<TreeNodeData> {
    (0..10)
        .map(|f| {
            TreeNodeData::new(format!("folder-{f}"), format!("Folder {f}")).with_children(
                (0..99)
                    .map(|i| {
                        TreeNodeData::new(format!("folder-{f}/file-{i}"), format!("file-{i}.rs"))
                    })
                    .collect(),
            )
        })
        .collect()
}

/// The open state of the windowed demo: every folder expanded.
pub(super) fn virtual_tree_state() -> UseTreeReturn {
    UseTreeReturn::new(UseTreeOptions {
        initial_expanded: get_tree_expanded_state(&big_data(), &["*"]),
        multiple: true,
        ..Default::default()
    })
}

/// Demo: a windowed tree of 1,000 rows in a 360px box, with the keyboard,
/// selection, guides and dragging on.
#[component]
pub(super) fn virtual_tree_demo(tree: UseTreeReturn) -> NodeHandle {
    let data = Signal::new(big_data());
    rsx! {
        Tree {
            data_source: Some(Rc::new(move || data.get())),
            tree: Some(tree),
            virtualize: true,
            keyboard: true,
            select_on_click: true,
            guides: true,
            draggable: true,
            style: "height: 360px",
        }
    }
}
