//! A start tag: where the element goes and what it closes first.

use super::*;

impl<'a> HtmlFragmentParser<'a> {
    /// At `<` followed by a letter.
    pub(in crate::serialize::html_tree) fn start_tag(&mut self) {
        self.pos += 1;
        let tag = self.tag_name();
        let Some((attributes, self_closing)) = self.attributes() else {
            return;
        };
        if self.in_head && !is_head_content(&tag) {
            self.in_head = false;
        }
        self.after_document_tag = matches!(tag.as_str(), "html" | "head" | "body");
        match tag.as_str() {
            // Their content is the document's; the tags say nothing.
            "html" | "body" => return,
            "head" => {
                self.in_head = true;
                return;
            }
            "meta" | "link" | "base" | "basefont" | "bgsound" => return,
            "script" | "style" | "title" | "iframe" | "noscript" | "noembed" | "noframes"
            | "template" => {
                if !self_closing || tag != "template" {
                    self.raw_text(&tag);
                }
                return;
            }
            "textarea" => {
                let text = decode_entities(self.raw_text(&tag));
                let attributes = self.filter(attributes);
                self.push_closed(tag, attributes, text);
                return;
            }
            "plaintext" => {
                // Everything after it is text.
                let text = self.input[self.pos..].to_string();
                self.pos = self.input.len();
                self.append_text(&text);
                return;
            }
            _ => {}
        }
        if self.foreign > 0 && ends_foreign_content(&tag) {
            self.end_foreign_content();
        }
        self.imply_end_tags(&tag);
        let attributes = self.filter(attributes);
        if tag == "a" {
            // A second `<a>` ends the first, wherever it is.
            if let Some(i) = self.active_named("a") {
                let id = self.active_id(i);
                self.end_element("a");
                self.active
                    .retain(|entry| !matches!(entry, Active::Element { id: e, .. } if *e == id));
            }
        }
        if reconstructs(&tag) {
            self.reconstruct();
        }
        if self_closing || is_void_tag(&tag) {
            self.push_closed(tag, attributes, String::new());
            return;
        }
        let formatting = is_formatting(&tag);
        let marker = is_marker(&tag);
        let kept = formatting.then(|| attributes.clone());
        self.open(tag.clone(), attributes);
        if let Some(attributes) = kept {
            self.push_active(tag, attributes);
        } else if marker {
            self.active.push(Active::Marker);
        }
    }

    /// An HTML start tag inside an `<svg>` or `<math>`: the element ends
    /// there, unless the tag is inside a part of it that holds HTML.
    fn end_foreign_content(&mut self) {
        for i in (0..self.stack.len()).rev().take(MAX_SCAN) {
            step();
            match self.stack[i].tag.as_str() {
                "svg" | "math" => {
                    self.close_to(i);
                    return;
                }
                open if is_foreign(open) => return,
                _ => {}
            }
        }
        if self.stack.len() > MAX_SCAN
            && let Some(i) = self.nearest_scope(is_foreign)
            && matches!(self.stack[i].tag.as_str(), "svg" | "math")
        {
            self.close_to(i);
        }
    }
}
