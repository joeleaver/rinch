//! [`ViewDesc::diff_stretch_keyed`]: a changed stretch of children holding a
//! node view, matched by node identity. Recursive through
//! [`ViewDesc::update`], so its frame is kept small the same way (#3439, see
//! `tree.rs`): the loop holds only what the call into the level below needs,
//! and [`Keyed`]'s steps do the rest.

use super::tree::DiffPlan;
use super::*;

/// The state of one keyed diff, outside the recursive frame.
struct Keyed {
    /// Whether each old descriptor's node is a view's node that stands more
    /// than once among the old or the new children (`twice_keys`).
    twice: Vec<bool>,
    /// Where the placed children go (see [`Keyed::begin`]).
    anchor: Option<NodeHandle>,
    /// The stretch's old descriptors, each taken once.
    old: Vec<Option<ViewDesc>>,
    /// Whether each old descriptor is reserved for the new child that is its
    /// node, or for the kept node it was, and is never patched over another.
    reserved: Vec<bool>,
    retired: Vec<ViewDesc>,
    placed: Vec<ViewDesc>,
}

impl ViewDesc {
    /// [`Self::diff_children`]'s changed stretch `old[start..old_end]` →
    /// `new[start..new_end]`, matched by node identity: a new child that is the
    /// same `Rc` as an old one anywhere in the stretch takes that descriptor
    /// (its host is moved, a view in it stays mounted); any other is patched
    /// over the old descriptor at its own index, if that one is free and
    /// [`Self::update`] accepts it, or built. The old descriptors nobody took
    /// are retired.
    pub(super) fn diff_stretch_keyed(&mut self, new: &Node, cx: &mut Cx, plan: &DiffPlan) {
        // No descriptor is held in this frame: each candidate is pushed onto
        // `placed` and patched there, and retired from there if it does not
        // take the patch.
        let mut st = Keyed::begin(self, new, cx, plan);
        for j in plan.start..plan.new_end {
            let child = new.child(j);
            let at = plan.new_at[j];
            if st.take_same(j, child, cx, plan) {
                continue;
            }
            if let Some(old_pos) = st.place_kept(at, cx, plan) {
                if st.patch_last(child, cx, at, old_pos) {
                    continue;
                }
                st.retire_last();
            }
            if st.place_free(j, plan) {
                if st.patch_last(child, cx, at, plan.old_at[j]) {
                    continue;
                }
                st.retire_last();
            }
            ViewDesc::build_into(child, cx, &mut st.placed, None);
        }
        st.finish(self, cx, plan.start);
    }
}

impl Keyed {
    /// Take the stretch's old descriptors out of `desc`.
    fn begin(desc: &mut ViewDesc, new: &Node, cx: &Cx, plan: &DiffPlan) -> Keyed {
        let (start, old_end, new_end) = (plan.start, plan.old_end, plan.new_end);
        // Whether a view's node stands more than once among the old or the new
        // children (`twice_keys`, read before the drain): then `same_ref` alone does
        // not say which copy is which, and its descriptor goes where the remote
        // mapping carries it.
        let twice: Vec<bool> = desc.children[start..old_end]
            .iter()
            .map(|o| o.has_view && plan.twice.contains(&node_key(&o.node)))
            .collect();
        // Where the placed children go: before the unchanged suffix, or right
        // after the stretch. Asked before anything in the stretch is retired or
        // moved, so it names a node that stays where it is.
        let anchor = if desc.node.is_textblock() {
            None
        } else {
            desc.block_end_anchor(old_end)
        };
        let old: Vec<Option<ViewDesc>> = desc.children.drain(start..old_end).map(Some).collect();
        // An old descriptor some new child is the same node as is that child's,
        // and is never patched over another.
        // So is one a kept node was before the transaction (the same node with
        // other attributes, wherever it stands now).
        let reserved: Vec<bool> = old
            .iter()
            .map(|o| {
                o.as_ref().is_some_and(|o| {
                    (start..new_end).any(|j| o.node.same_ref(new.child(j)))
                        || cx.kept.iter().any(|k| k.old.same_ref(&o.node))
                })
            })
            .collect();
        Keyed {
            twice,
            anchor,
            old,
            reserved,
            retired: Vec::new(),
            placed: Vec::with_capacity(new_end - start),
        }
    }

    /// Place the old descriptor that is new child `j`'s node, if one is.
    fn take_same(&mut self, j: usize, child: &Node, cx: &Cx, plan: &DiffPlan) -> bool {
        let (start, at) = (plan.start, plan.new_at[j]);
        let same = (0..self.old.len()).find(|&k| {
            self.old[k].as_ref().is_some_and(|o| {
                o.node.same_ref(child)
                    && cx.same_place(
                        self.twice[k],
                        plan.old_at[start + k],
                        plan.old_at[start + k + 1],
                        at,
                    )
            })
        });
        let Some(k) = same else {
            return false;
        };
        self.placed.extend(self.old[k].take());
        true
    }

    /// The same node with other attributes, moved within the stretch (a block
    /// inserted before it in the same transaction): the one that stood where
    /// the transaction's `SetNodeAttrStep` found it, placed, and where it stood.
    fn place_kept(&mut self, at: usize, cx: &Cx, plan: &DiffPlan) -> Option<usize> {
        let start = plan.start;
        let kept = cx.kept.iter().find(|k| k.pos == at)?;
        let k = (0..self.old.len()).find(|&k| {
            self.old[k].as_ref().is_some_and(|o| {
                o.node.same_ref(&kept.old) && plan.old_at[start + k] == kept.old_pos
            })
        })?;
        self.placed.push(self.old[k].take()?);
        Some(plan.old_at[start + k])
    }

    /// Place the old descriptor at new child `j`'s own index, if nothing
    /// reserved it.
    fn place_free(&mut self, j: usize, plan: &DiffPlan) -> bool {
        let i = j - plan.start;
        if self.reserved.get(i) != Some(&false) {
            return false;
        }
        let Some(desc) = self.old.get_mut(i).and_then(Option::take) else {
            return false;
        };
        self.placed.push(desc);
        true
    }

    /// Patch the descriptor placed last to `child` ([`ViewDesc::update`]).
    fn patch_last(&mut self, child: &Node, cx: &mut Cx, at: usize, old_at: usize) -> bool {
        let last = self.placed.last_mut().expect("a descriptor was placed");
        last.update(child, cx, at, old_at)
    }

    /// Retire the descriptor placed last, which did not take its patch.
    fn retire_last(&mut self) {
        self.retired.extend(self.placed.pop());
    }

    /// Retire what nobody took, and put the placed descriptors in `desc` at
    /// `start`.
    fn finish(self, desc: &mut ViewDesc, cx: &mut Cx, start: usize) {
        let Keyed {
            anchor,
            old,
            mut retired,
            placed,
            ..
        } = self;
        retired.extend(old.into_iter().flatten());
        let inline = desc.node.is_textblock();
        for gone in retired {
            if inline {
                desc.deferred.push(gone);
            } else {
                retire(gone, cx, None);
            }
        }
        // Place them in order before `anchor`; a kept host is moved, not
        // rebuilt. A textblock places its inline children by
        // `regroup_inline`, which the caller runs.
        if !inline {
            for placed in &placed {
                match &anchor {
                    Some(next) => desc.dom.insert_before(&placed.dom, next),
                    None => desc.dom.append_child(&placed.dom),
                }
            }
        }
        desc.children.splice(start..start, placed);
    }
}
