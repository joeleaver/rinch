//! What tells a mark rinch wrote from one the document wrote (the user
//! sheet's, [`MARK`](crate::user_sheet::MARK)).
//!
//! A mark is written into the document before the cleaning, and counts only
//! after it. Each mark rinch writes is **sealed**, and the cleaning, in the
//! parse whose result is kept, opens the sealed ones and drops every other.
//! So a mark is accepted only if rinch wrote it.
//!
//! The seal is a hash (SHA-256, cut to 128 bits) of the whole document, which
//! a document can't contain of itself, however escaped. It needs no random numbers, so cleaning gives the same result
//! each time, on every platform.
//!
//! A sealed mark also names the element it was written on, and opens on no
//! other. A mark may land on another element of the same kind. That gives a
//! document nothing: it could have written there whatever the rule matched.

use sha2::{Digest, Sha256};

/// Seals the marks of one document, and opens them again.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Seal(String);

impl Seal {
    /// The seal for `document`, the text the marks are about to be written
    /// into.
    pub(crate) fn of(document: &str) -> Self {
        let hash = Sha256::digest(document.as_bytes());
        Self(hash[..16].iter().map(|b| format!("{b:02x}")).collect())
    }

    /// `mark`, sealed, for an `element` (its local name).
    pub(crate) fn close(&self, element: &str, mark: &str) -> String {
        format!("{} {element} {mark}", self.0)
    }

    /// The mark in `value`, found on an `element`, if this seal closed it
    /// for one.
    pub(crate) fn open<'a>(&self, element: &str, value: &'a str) -> Option<&'a str> {
        value
            .strip_prefix(self.0.as_str())?
            .strip_prefix(' ')?
            .strip_prefix(element)?
            .strip_prefix(' ')
    }
}

#[cfg(test)]
mod tests {
    use super::Seal;

    #[test]
    fn only_its_own_mark_on_the_same_kind_of_element_opens() {
        let seal = Seal::of("<p>a</p>");
        let closed = seal.close("p", "0 2");
        assert_eq!(seal.open("p", &closed), Some("0 2"));
        assert_eq!(seal.open("pre", &closed), None);
        assert_eq!(seal.open("p", &seal.close("pre", "0")), None);
        assert_eq!(Seal::of("<p>b</p>").open("p", &closed), None);
        for forged in ["", "0", " p 0", "p 0"] {
            assert_eq!(seal.open("p", forged), None, "{forged:?}");
        }
    }
}
