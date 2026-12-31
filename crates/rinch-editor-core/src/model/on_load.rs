//! What a stored document's forbidden content becomes on its way into an editor
//! (#3973, #3988).
//!
//! An older document can hold inline content its schema forbids: a bold word, a
//! `hard_break` or a picture in a code block, which commands used to leave
//! there, or what an app has since stopped allowing in a block. Peers of a shared
//! document read none of it in such a block (#1227), so an editor that kept it
//! would show what no peer does and lose it with the first update.
//!
//! - A **mark** is cleared and a `hard_break` in code becomes `"\n"`
//!   ([`cleared`]): no text is lost and no position moves.
//! - A **picture**, or any other inline atom, moves out of the block, which is
//!   split around it ([`Mover`]).
//!
//! The HTML reader puts what it reads through the same move ([`move_out`]), so a
//! `<pre>` with a picture in it is the same document from HTML as from JSON.
//!
//! Any other forbidden node (a paragraph right in a list, a list item in no
//! list) stays where it is: peers read it as it is too, and a step beside it
//! applies (`transform/faults.rs`).

use super::{Attrs, Fragment, Node, NodeType};
use crate::schema::Schema;
use crate::schema::content_match::MatchState;

/// `doc` with nothing inline where its block does not take it, as far as the
/// schema has another place for it. A document with nothing to change is returned
/// as it is ([`Node::same_ref`]).
pub(crate) fn clear_forbidden(schema: &Schema, doc: &Node) -> Node {
    let doc = cleared(schema, doc).unwrap_or_else(|| doc.clone());
    let mut mover = Mover {
        schema,
        above: Vec::new(),
        behind: Vec::new(),
    };
    mover.content(&doc).unwrap_or(doc)
}

/// `blocks` read from markup, as they would stand in a document, with every inline
/// atom out of the textblocks that do not take it ([`Mover`]). One with no place to
/// go is dropped: what is read is valid content.
pub(crate) fn move_out(schema: &Schema, blocks: Vec<Node>) -> Vec<Node> {
    fn dropped(node: &Node) -> Node {
        if node.is_leaf() {
            return node.clone();
        }
        let children = node.content().children().iter();
        let kept = children.filter(|c| !is_stray(node.node_type(), c));
        node.copy_with_content(Fragment::from_array(kept.map(dropped).collect()))
    }
    let content = Fragment::from_children(blocks);
    let moved = schema.node_type("doc").and_then(|typ| {
        let doc = Node::new_branch(typ.clone(), Attrs::new(), content.clone());
        let mut mover = Mover {
            schema,
            above: Vec::new(),
            behind: Vec::new(),
        };
        mover.content(&doc)
    });
    let content = moved.map_or(content, |doc| doc.content().clone());
    content.children().iter().map(dropped).collect()
}

/// `content` of a pasted slice, what is inside each of its nodes [`cleared`].
/// Nothing moves: the slice may be open in the block that holds a picture.
pub(crate) fn clear_inside(schema: &Schema, content: &Fragment) -> Fragment {
    let mut out = content.clone();
    for (i, node) in content.children().iter().enumerate() {
        if let Some(new) = cleared(schema, node) {
            out = out.replace_child(i, new);
        }
    }
    out
}

/// `parent` with its content cleared, or `None` when nothing in it needed it:
/// without the marks its nodes' parents do not allow, and with each `hard_break`
/// in a [`code`](crate::NodeSpec::code) block that takes none as the line break
/// `"\n"`. That is what `Transform::clear_incompatible` does on a retype and the
/// collaboration read does with a shared document (#1227).
fn cleared(schema: &Schema, parent: &Node) -> Option<Node> {
    let children = parent.content().children();
    let mut out: Option<Vec<Node>> = None;
    for (i, child) in children.iter().enumerate() {
        if let Some(new) = cleared_child(schema, parent, child) {
            out.get_or_insert_with(|| children[..i].to_vec()).push(new);
        } else if let Some(out) = out.as_mut() {
            out.push(child.clone());
        }
    }
    // Runs that differed only in a cleared mark are one text node.
    out.map(|children| parent.copy_with_content(Fragment::from_array(children)))
}

fn cleared_child(schema: &Schema, parent: &Node, child: &Node) -> Option<Node> {
    let typ = parent.node_type();
    let content = typ.content_match();
    let line_break = (typ.spec().code
        && child.type_name() == "hard_break"
        && !content.accepts("hard_break")
        && content.accepts("text"))
    .then(|| schema.text("\n").ok())
    .flatten();
    let new = line_break.or_else(|| cleared(schema, child));
    // The marks of an atom that moves are asked of the block it moves to.
    let marks = match is_stray(typ, child) && new.is_none() {
        true => None,
        false => allowed_marks(typ, child),
    };
    match (new, marks) {
        (None, None) => None,
        (new, Some(marks)) => Some(new.as_ref().unwrap_or(child).with_marks(marks)),
        (new, None) => new,
    }
}

/// The marks of `child` that `typ` allows, or `None` when it allows them all.
fn allowed_marks(typ: &NodeType, child: &Node) -> Option<Vec<super::Mark>> {
    let allowed = &typ.spec().marks;
    let ok = |m: &&super::Mark| allowed.allows(m.type_name());
    (!child.marks().iter().all(|m| ok(&m)))
        .then(|| child.marks().iter().filter(ok).cloned().collect())
}

/// Whether `child` is an inline atom that a textblock of type `typ` does not take.
pub(crate) fn is_stray(typ: &NodeType, child: &Node) -> bool {
    !child.is_text()
        && child.is_inline()
        && child.is_leaf()
        && typ.is_textblock()
        && !typ.content_match().accepts(child.type_name())
}

/// Moves the inline atoms out of the textblocks that do not take them, each into
/// a textblock that does (a paragraph where there is one), in reading order: the
/// block is split around them. Where the block's parent takes no such textblock
/// there, they go right behind the nearest node around the block whose own parent
/// does. Where nothing around it does, they stay.
struct Mover<'a> {
    schema: &'a Schema,
    /// The nodes around the one looked at, outermost first.
    above: Vec<Level>,
    /// Blocks on their way out, each with the depth of the node it goes into.
    behind: Vec<(usize, Node)>,
}

/// A node the walk is in.
struct Level {
    node: Node,
    /// The child the walk is in.
    index: usize,
    /// How far the node's content expression is after its first children, and how
    /// many those are. It moves on with the walk, so that a document of nothing but
    /// blocks to split is not matched from its start for each.
    reached: (usize, MatchState),
}

impl Mover<'_> {
    /// `node` with everything in it moved, or `None` when nothing was.
    fn content(&mut self, node: &Node) -> Option<Node> {
        let depth = self.above.len();
        let mut out: Option<Vec<Node>> = None;
        self.above.push(Level {
            node: node.clone(),
            index: 0,
            reached: (0, node.node_type().content_match().start()),
        });
        for (i, child) in node.content().children().iter().enumerate() {
            if child.is_leaf() {
                if let Some(out) = out.as_mut() {
                    out.push(child.clone());
                }
                continue;
            }
            self.above[depth].index = i;
            let new = match child.is_textblock() {
                true => self.split(child),
                false => self.content(child).map(|new| vec![new]),
            };
            let landing = self.behind.iter().any(|(at, _)| *at == depth);
            if out.is_none() && new.is_none() && !landing {
                continue;
            }
            let out = out.get_or_insert_with(|| node.content().children()[..i].to_vec());
            out.extend(new.unwrap_or_else(|| vec![child.clone()]));
            if landing {
                let (here, further): (Vec<_>, Vec<_>) =
                    self.behind.drain(..).partition(|(at, _)| *at == depth);
                self.behind = further;
                out.extend(here.into_iter().map(|(_, block)| block));
            }
        }
        self.above.pop();
        out.map(|children| node.copy_with_content(Fragment::from_children(children)))
    }

    /// What stands in the place of the textblock `block`, or `None` for itself.
    fn split(&mut self, block: &Node) -> Option<Vec<Node>> {
        let typ = block.node_type();
        let children = block.content().children();
        let strays: Vec<&Node> = children.iter().filter(|c| is_stray(typ, c)).collect();
        if strays.is_empty() {
            return None;
        }
        for depth in (0..self.above.len()).rev() {
            let (parent, index) = (self.above[depth].node.clone(), self.above[depth].index);
            for home in self.homes(&parent, &strays) {
                let wrap = |atoms: &[Node]| {
                    let atoms = atoms
                        .iter()
                        .map(|a| match allowed_marks(&home, a) {
                            Some(marks) => a.with_marks(marks),
                            None => a.clone(),
                        })
                        .collect();
                    self.schema
                        .create_node(home.name(), Attrs::new(), Fragment::from_children(atoms))
                        .ok()
                };
                if depth + 1 == self.above.len() {
                    // Runs of text and of atoms by turns.
                    let pieces: Option<Vec<Node>> = children
                        .chunk_by(|a, b| is_stray(typ, a) == is_stray(typ, b))
                        .map(|run| match is_stray(typ, &run[0]) {
                            true => wrap(run),
                            false => {
                                let run = Fragment::from_children(run.to_vec());
                                Some(block.copy_with_content(run))
                            }
                        })
                        .collect();
                    if let Some(pieces) = pieces
                        && self.above[depth].takes(&pieces)
                    {
                        return Some(pieces);
                    }
                }
                let atoms: Vec<Node> = strays.iter().map(|a| (*a).clone()).collect();
                let Some(moved) = wrap(&atoms) else { continue };
                let stays = parent.child(index).clone();
                if self.above[depth].takes(&[stays, moved.clone()]) {
                    self.behind.push((depth, moved));
                    let rest = children.iter().filter(|c| !is_stray(typ, c)).cloned();
                    let rest = Fragment::from_array(rest.collect());
                    return Some(vec![block.copy_with_content(rest)]);
                }
            }
        }
        None
    }

    /// The textblock types that `parent` and all of `strays` can go together in: a
    /// paragraph first, then by name, code never.
    fn homes(&self, parent: &Node, strays: &[&Node]) -> Vec<NodeType> {
        let mut homes: Vec<NodeType> = self
            .schema
            .nodes
            .keys()
            .filter_map(|name| self.schema.node_type(name))
            .filter(|typ| {
                let content = typ.content_match();
                typ.is_textblock()
                    && !typ.spec().code
                    && parent.node_type().content_match().accepts(typ.name())
                    && strays.iter().all(|s| content.accepts(s.type_name()))
            })
            .cloned()
            .collect();
        homes.sort_by_key(|typ| (typ.name() != "paragraph", typ.name().to_string()));
        homes
    }
}

impl Level {
    /// Whether the node can have `pieces` for the child the walk is in. One whose
    /// children are not valid as they are takes each piece it takes anywhere.
    fn takes(&mut self, pieces: &[Node]) -> bool {
        let content = self.node.node_type().content_match();
        let children = self.node.content().children();
        let after = |state: &MatchState, nodes: &[Node]| {
            let names = nodes.iter().map(Node::type_name);
            names.fold(state.clone(), |state, name| content.advance(&state, name))
        };
        let (seen, state) = &self.reached;
        let before = after(state, &children[*seen..self.index]);
        self.reached = (self.index, before);
        let before = &self.reached.1;
        let child = &children[self.index..=self.index];
        let old = after(before, child);
        let new = after(before, pieces);
        // The rest of the children go on from the same place as before.
        if new == old && !new.is_dead() {
            return true;
        }
        if !old.is_dead() && content.matches_iter(children.iter().map(Node::type_name)) {
            let (before, rest) = (&children[..self.index], &children[self.index + 1..]);
            let all = before.iter().chain(pieces).chain(rest);
            return content.matches_iter(all.map(Node::type_name));
        }
        pieces
            .iter()
            .all(|piece| content.accepts(piece.type_name()))
    }
}
