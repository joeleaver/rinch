//! The stack of open elements: opening one, and finding one in scope.

use super::*;

impl<'a> HtmlFragmentParser<'a> {
    /// Open an element.
    pub(in crate::serialize::html_tree) fn open(
        &mut self,
        tag: String,
        attributes: Vec<(String, String)>,
    ) {
        if matches!(tag.as_str(), "svg" | "math") {
            self.foreign += 1;
        }
        let at = self.stack.len();
        if at >= MAX_DEPTH && self.flat_dropped.is_none() {
            if crate::serialize::html::is_dropped(&tag) {
                self.flat_dropped = Some(at);
            } else if is_flat_block(&tag) {
                self.end_flat_part();
                self.flat_blocks.push(at);
            }
        }
        debug_assert!(
            !(is_special(&tag) || is_foreign(&tag)) || SCOPE_NAMES.contains(&tag.as_str()),
            "<{tag}> is missing from SCOPE_NAMES"
        );
        match self.open_at.get_mut(&tag) {
            Some(indices) => indices.push(at),
            None => {
                self.open_at.insert(tag.clone(), vec![at]);
            }
        }
        self.next_id += 1;
        self.stack.push(Open {
            id: self.next_id,
            tag,
            attributes,
            children: Vec::new(),
            split: false,
        });
    }

    /// The innermost open element named `name`.
    pub(in crate::serialize::html_tree) fn last_open(&self, name: &str) -> Option<usize> {
        step();
        self.open_at.get(name)?.last().copied()
    }

    /// The innermost open element whose name `accepts` accepts, among the
    /// names that matter to implied and misnested end tags
    /// ([`SCOPE_NAMES`]).
    pub(in crate::serialize::html_tree) fn nearest_scope(
        &self,
        accepts: impl Fn(&str) -> bool,
    ) -> Option<usize> {
        SCOPE_NAMES
            .iter()
            .filter(|name| accepts(name))
            .filter_map(|name| self.last_open(name))
            .max()
    }

    /// Add an element with no end tag to read.
    pub(in crate::serialize::html_tree) fn push_closed(
        &mut self,
        tag: String,
        attributes: Vec<(String, String)>,
        text: String,
    ) {
        let children = if text.is_empty() {
            Vec::new()
        } else {
            vec![ParsedNode::Text(text)]
        };
        self.siblings().push(ParsedNode::Element {
            tag,
            attributes,
            children,
            holds_block: false,
        });
    }

    /// A block starts inside the innermost flattened block: what that one
    /// has read so far is a part of its own, in front of the new block.
    fn end_flat_part(&mut self) {
        let Some(&at) = self.flat_blocks.last() else {
            return;
        };
        let open = &mut self.stack[at];
        open.split = true;
        if open.children.is_empty() {
            return;
        }
        let children = std::mem::take(&mut open.children);
        // The block's attributes go with its first part that holds anything,
        // and are moved there: a copy for every part would cost the
        // attributes once for every block inside the block.
        let whitespace =
            matches!(children.as_slice(), [ParsedNode::Text(text)] if text.trim().is_empty());
        let attributes = if whitespace {
            Vec::new()
        } else {
            std::mem::take(&mut open.attributes)
        };
        let tag = open.tag.clone();
        self.push_flat(tag, attributes, children, true);
    }

    /// Hand a flattened block (or a part of one) to the element at the limit.
    /// Nothing for an empty part; whitespace between two blocks stays that.
    pub(in crate::serialize::html_tree) fn push_flat(
        &mut self,
        tag: String,
        attributes: Vec<(String, String)>,
        mut children: Vec<ParsedNode>,
        part: bool,
    ) {
        let into = &mut self.stack[MAX_DEPTH - 1].children;
        if part {
            match children.as_mut_slice() {
                [] => return,
                [ParsedNode::Text(text)] if text.trim().is_empty() => {
                    if let Some(ParsedNode::Text(last)) = into.last_mut() {
                        last.push_str(text);
                    } else {
                        into.append(&mut children);
                    }
                    return;
                }
                _ => {}
            }
        }
        let bytes: usize = attributes.iter().map(|(k, v)| k.len() + v.len()).sum();
        steps((bytes / 64) as u64);
        into.push(ParsedNode::Element {
            tag,
            attributes,
            children,
            holds_block: false,
        });
    }

    /// Whether the element `entry` stands for is still open.
    pub(in crate::serialize::html_tree) fn is_open(&self, entry: &Active) -> bool {
        match entry {
            Active::Marker => true,
            Active::Element { id, at, .. } => self
                .stack
                .get(*at)
                .is_some_and(|open| open.id == *id && !open.tag.is_empty()),
        }
    }
}
