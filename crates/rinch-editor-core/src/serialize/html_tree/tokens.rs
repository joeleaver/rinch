//! The tokenizer's parts: comments, tag names, attributes and raw text.

use super::*;

/// Keep only the safe, schema-relevant attributes and an app's data
/// attributes ([`is_app_data_attr`](crate::schema::is_app_data_attr), which
/// the reader keeps on a node whose schema opts in) — drops `on*` event
/// handlers, every data attribute rinch reserves and everything else. The
/// one `id` kept is Google Docs' `docs-internal-guid-…`, which says the
/// markup is a Docs copy ([`crate::serialize::html_sources`]).
pub(in crate::serialize::html_tree) fn filter_attributes(
    attrs: Vec<(String, String)>,
) -> Vec<(String, String)> {
    attrs
        .into_iter()
        .filter(|(name, value)| {
            crate::schema::is_app_data_attr(name)
                || (name == "id" && crate::serialize::html_sources::is_docs_guid(value))
                || name == crate::serialize::html::CLIPBOARD_MARK
                || matches!(
                    name.as_str(),
                    "href"
                        | "src"
                        | "alt"
                        | "title"
                        | "target"
                        | "start"
                        | "style"
                        | "class"
                        | "colspan"
                        | "rowspan"
                        | "width"
                        | crate::serialize::html::TASK_TYPE
                        | crate::serialize::html::PM_TYPE
                        | crate::serialize::html::TASK_CHECKED
                )
        })
        .collect()
}

impl<'a> HtmlFragmentParser<'a> {
    /// At `<!`: a comment, or a declaration (`<!DOCTYPE html>`,
    /// `<![endif]>`), which ends at the next `>`.
    pub(in crate::serialize::html_tree) fn comment(&mut self) {
        let bytes = self.input.as_bytes();
        if !bytes[self.pos..].starts_with(b"<!--") {
            self.skip_past(b'>');
            return;
        }
        self.pos += 4;
        // `<!-->` and `<!--->` are whole comments.
        if bytes[self.pos..].starts_with(b">") {
            self.pos += 1;
            return;
        }
        if bytes[self.pos..].starts_with(b"->") {
            self.pos += 2;
            return;
        }
        while self.pos < bytes.len() {
            if bytes[self.pos] == b'-' {
                let rest = &bytes[self.pos..];
                if rest.starts_with(b"-->") {
                    self.pos += 3;
                    return;
                }
                if rest.starts_with(b"--!>") {
                    self.pos += 4;
                    return;
                }
            }
            self.pos += 1;
        }
    }

    pub(in crate::serialize::html_tree) fn skip_past(&mut self, byte: u8) {
        let bytes = self.input.as_bytes();
        while self.pos < bytes.len() && bytes[self.pos] != byte {
            self.pos += 1;
        }
        if self.pos < bytes.len() {
            self.pos += 1;
        }
    }

    /// The tag name at `pos`: everything up to whitespace, `/` or `>`.
    pub(in crate::serialize::html_tree) fn tag_name(&mut self) -> String {
        let start = self.pos;
        let bytes = self.input.as_bytes();
        while self.pos < bytes.len()
            && !bytes[self.pos].is_ascii_whitespace()
            && bytes[self.pos] != b'/'
            && bytes[self.pos] != b'>'
        {
            self.pos += 1;
        }
        self.input[start..self.pos].to_ascii_lowercase()
    }

    /// The attributes of the tag being read, up to and past its `>`, and
    /// whether the tag ends in `/>`. `None` when the input ends first: a tag
    /// with no end is no tag.
    pub(in crate::serialize::html_tree) fn attributes(
        &mut self,
    ) -> Option<(Vec<(String, String)>, bool)> {
        let bytes = self.input.as_bytes();
        let mut attrs = Vec::new();
        let mut slash = false;
        loop {
            while self.pos < bytes.len() && bytes[self.pos].is_ascii_whitespace() {
                self.pos += 1;
            }
            match bytes.get(self.pos) {
                None => return None,
                Some(b'>') => {
                    self.pos += 1;
                    return Some((attrs, slash));
                }
                Some(b'/') => {
                    self.pos += 1;
                    slash = true;
                    continue;
                }
                Some(_) => {}
            }
            slash = false;
            let name_start = self.pos;
            // A name may start with `=`.
            self.pos += 1;
            while self.pos < bytes.len()
                && !bytes[self.pos].is_ascii_whitespace()
                && !matches!(bytes[self.pos], b'=' | b'>' | b'/')
            {
                self.pos += 1;
            }
            // `pos` is at an ASCII byte or the end, and so was `name_start`.
            let name = self.input[name_start..self.pos].to_ascii_lowercase();
            while self.pos < bytes.len() && bytes[self.pos].is_ascii_whitespace() {
                self.pos += 1;
            }
            if bytes.get(self.pos) != Some(&b'=') {
                attrs.push((name, String::new()));
                continue;
            }
            self.pos += 1;
            while self.pos < bytes.len() && bytes[self.pos].is_ascii_whitespace() {
                self.pos += 1;
            }
            let value = match bytes.get(self.pos) {
                Some(&quote @ (b'"' | b'\'')) => {
                    self.pos += 1;
                    let start = self.pos;
                    while self.pos < bytes.len() && bytes[self.pos] != quote {
                        self.pos += 1;
                    }
                    let value = &self.input[start..self.pos];
                    if self.pos < bytes.len() {
                        self.pos += 1;
                    }
                    value
                }
                _ => {
                    let start = self.pos;
                    while self.pos < bytes.len()
                        && !bytes[self.pos].is_ascii_whitespace()
                        && bytes[self.pos] != b'>'
                    {
                        self.pos += 1;
                    }
                    &self.input[start..self.pos]
                }
            };
            attrs.push((name, decode_attribute(value)));
        }
    }

    pub(in crate::serialize::html_tree) fn filter(
        &self,
        attributes: Vec<(String, String)>,
    ) -> Vec<(String, String)> {
        if self.all_attributes {
            attributes
        } else {
            filter_attributes(attributes)
        }
    }

    /// The text up to the end tag of `tag` (or the end of the input), which
    /// is skipped too.
    pub(in crate::serialize::html_tree) fn raw_text(&mut self, tag: &str) -> &'a str {
        let bytes = self.input.as_bytes();
        let start = self.pos;
        let name = tag.as_bytes();
        while self.pos < bytes.len() {
            if bytes[self.pos] == b'<'
                && bytes.get(self.pos + 1) == Some(&b'/')
                && bytes[self.pos + 2..]
                    .get(..name.len())
                    .is_some_and(|b| b.eq_ignore_ascii_case(name))
                && bytes
                    .get(self.pos + 2 + name.len())
                    .is_none_or(|b| b.is_ascii_whitespace() || matches!(b, b'>' | b'/'))
            {
                // `pos` is at a `<`: a char boundary.
                let text = &self.input[start..self.pos];
                self.skip_past(b'>');
                return text;
            }
            self.pos += 1;
        }
        &self.input[start..]
    }
}
