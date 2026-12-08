//! What an edit or read of the layout tree can refuse.

/// An edit or read the layout tree refused (the cases `TaffyTree`'s
/// `TaffyError` named that rinch can meet).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LayoutError {
    /// `parent` has no child at `child_index`: it has `child_count`.
    ChildIndexOutOfBounds {
        /// The box whose child was asked for.
        parent: taffy::NodeId,
        /// The index asked for.
        child_index: usize,
        /// How many children it has.
        child_count: usize,
    },
    /// The id names no box of the tree.
    NotABox(taffy::NodeId),
}

impl std::fmt::Display for LayoutError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::ChildIndexOutOfBounds {
                parent,
                child_index,
                child_count,
            } => write!(
                f,
                "index {child_index} is past the {child_count} children of {:?}",
                super::LayoutBoxId::of_view_node(*parent)
            ),
            Self::NotABox(node) => write!(
                f,
                "{:?} is not a box of the layout tree",
                super::LayoutBoxId::of_view_node(*node)
            ),
        }
    }
}

impl std::error::Error for LayoutError {}

/// The result of an edit or read of the layout tree.
pub type LayoutResult<T> = Result<T, LayoutError>;
