//! The list of active formatting elements: kept, reconstructed after a
//! block, and forgotten.

use super::*;

/// HTML's formatting elements: the ones whose end tag a browser lets end
/// the element across an open block (the adoption agency algorithm).
pub(in crate::serialize::html_tree) fn is_formatting(tag: &str) -> bool {
    matches!(
        tag,
        "a" | "b"
            | "big"
            | "code"
            | "em"
            | "font"
            | "i"
            | "nobr"
            | "s"
            | "small"
            | "strike"
            | "strong"
            | "tt"
            | "u"
    )
}

/// The elements that put a marker in the list of active formatting
/// elements: what is opened outside one is not opened again inside it.
pub(in crate::serialize::html_tree) fn is_marker(tag: &str) -> bool {
    matches!(
        tag,
        "td" | "th" | "caption" | "applet" | "marquee" | "object"
    )
}

/// The start tags before which a browser opens the closed formatting
/// elements again: every element that is not special, and the few special
/// ones that are inline (`<img>`, `<br>`, …).
pub(in crate::serialize::html_tree) fn reconstructs(tag: &str) -> bool {
    !is_special(tag)
        || matches!(
            tag,
            "applet"
                | "area"
                | "br"
                | "button"
                | "embed"
                | "img"
                | "input"
                | "keygen"
                | "marquee"
                | "object"
                | "select"
                | "wbr"
        )
}

impl<'a> HtmlFragmentParser<'a> {
    /// Remember the formatting element just opened, to open it again if a
    /// block's end closes it.
    pub(in crate::serialize::html_tree) fn push_active(
        &mut self,
        tag: String,
        attributes: Vec<(String, String)>,
    ) {
        let since = self.since_marker();
        // Noah's Ark: of elements alike, the last three.
        let alike: Vec<usize> = (since..self.active.len())
            .filter(|&i| {
                matches!(&self.active[i], Active::Element { tag: t, attributes: a, .. }
                    if *t == tag && *a == attributes)
            })
            .collect();
        steps((self.active.len() - since) as u64);
        if alike.len() >= 3 {
            self.active.remove(alike[0]);
        } else if self.active.len() - since >= MAX_ACTIVE {
            self.active.remove(since);
        }
        let open = self.stack.last().expect("just opened");
        let (id, at) = (open.id, self.stack.len() - 1);
        self.active.push(Active::Element {
            tag,
            attributes,
            id,
            at,
        });
    }

    /// The index in `active` of the first entry after the last marker.
    fn since_marker(&self) -> usize {
        self.active
            .iter()
            .rposition(|entry| matches!(entry, Active::Marker))
            .map_or(0, |i| i + 1)
    }

    /// The last entry since the last marker for an element named `name`.
    pub(in crate::serialize::html_tree) fn active_named(&self, name: &str) -> Option<usize> {
        let since = self.since_marker();
        (since..self.active.len())
            .rev()
            .find(|&i| matches!(&self.active[i], Active::Element { tag, .. } if tag == name))
    }

    pub(in crate::serialize::html_tree) fn active_id(&self, i: usize) -> u64 {
        match &self.active[i] {
            Active::Element { id, .. } => *id,
            Active::Marker => 0,
        }
    }

    /// Forget the entry for the open element at `at`.
    pub(in crate::serialize::html_tree) fn forget_active(&mut self, at: usize) {
        let id = self.stack[at].id;
        if let Some(i) = self
            .active
            .iter()
            .rposition(|entry| matches!(entry, Active::Element { id: e, .. } if *e == id))
        {
            self.active.remove(i);
        }
    }

    /// HTML's "reconstruct the active formatting elements": before inline
    /// content, open again each formatting element that a block's end (or
    /// an implied end tag) closed while its own end tag was still to come.
    /// `<p><b>a</p>b` is two bold lines, as in a browser.
    pub(in crate::serialize::html_tree) fn reconstruct(&mut self) {
        let mut first = self.active.len();
        while first > 0 && !self.is_open(&self.active[first - 1]) {
            first -= 1;
        }
        for i in first..self.active.len() {
            step();
            let Active::Element {
                tag, attributes, ..
            } = &self.active[i]
            else {
                continue;
            };
            let (tag, attributes) = (tag.clone(), attributes.clone());
            self.open(tag, attributes);
            let open = self.stack.last().expect("just opened");
            let (new_id, new_at) = (open.id, self.stack.len() - 1);
            if let Active::Element { id, at, .. } = &mut self.active[i] {
                *id = new_id;
                *at = new_at;
            }
        }
    }
}
