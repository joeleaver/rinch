//! The name a mark's formatting attribute has in a block's yrs `Text`.
//!
//! A yrs text holds one value per attribute name, so a mark written under its type's
//! name can be on a char once. That is right for every mark that is on a text once
//! (bold, a link, a size: two peers setting it at the same time are in conflict and one
//! wins) and wrong for one that may be there several times
//! ([`MarkSpec::may_repeat`](rinch_editor_core::MarkSpec::may_repeat): two comments that
//! overlap), where the second would take the place of the first. Such a mark is written
//! under a key of its own:
//!
//! ```text
//! @mark:<hash of its attributes>:<mark type name>
//! ```
//!
//! This is y-prosemirror's answer (`comment--<hash>`) with three differences:
//!
//! * The key begins with the prefix the projection reserves
//!   ([`RESERVED_PREFIX`](crate::projection::RESERVED_PREFIX)), so no mark type's name can
//!   look like one, and a build from before these keys refuses the document as an unknown
//!   mark type rather than misreading it.
//! * The hash is taken over an encoding of the attributes written down here
//!   ([`attrs_hash`]), not over their JSON, whose order and number format are the
//!   writer's.
//! * **A reader takes nothing from the hash.** The attribute's value holds the attributes,
//!   as it does for every mark, so a key another version hashed differently still reads,
//!   and one mark under two keys (or under its plain name, as a build from before wrote
//!   it) is read as one.
//!
//! A mark that changes its attributes changes its key: two peers who change the same
//! comment mark at the same time leave both versions on the text. State that changes
//! belongs in the app's own store, under the id the mark carries.

use sha2::{Digest, Sha256};

use rinch_editor_core::{AttrValue, Attrs, Mark};

/// What every key begins with. A change to it, or to [`attrs_hash`], changes the wire
/// format.
const KEY_PREFIX: &str = "@mark:";

/// How many bytes of the SHA-256 a key carries. Enough that no two marks of a document
/// meet by accident or by a peer's design.
const HASH_BYTES: usize = 16;

/// Whether `mark`, among the marks `on` its text, is written under a key of its own: its
/// type may repeat, or the text holds two of a type that says it does not (a saved
/// document, or a peer whose schema says otherwise), which one name would make one. The
/// built-in types say neither and always keep their names.
pub(crate) fn is_keyed(mark: &Mark, on: &[Mark]) -> bool {
    let spec = mark.typ.spec();
    spec.may_repeat()
        || (spec.excludes_mark(mark.type_name())
            && on.iter().filter(|m| m.same_type(mark)).count() > 1)
}

/// The key of a mark of type `name` with `attrs`.
pub(crate) fn mark_key(name: &str, attrs: &Attrs) -> String {
    format!("{KEY_PREFIX}{}:{name}", attrs_hash(attrs))
}

/// The mark type a formatting attribute's name stands for, and whether it is a key
/// ([`mark_key`]). Any hash is accepted. A name that begins like a key and is none is
/// returned whole, and is then refused as the unknown mark type it is.
pub(crate) fn parse_key(key: &str) -> (&str, bool) {
    key.strip_prefix(KEY_PREFIX)
        .and_then(|rest| rest.split_once(':'))
        .filter(|(hash, name)| !hash.is_empty() && !name.is_empty())
        .map_or((key, false), |(_, name)| (name, true))
}

/// The first [`HASH_BYTES`] of the SHA-256 of `attrs`, in lower-case hex.
///
/// Hashed, for each attribute in the byte order of its name: the name, then one byte for
/// the kind of value (0 null, 1 bool, 2 integer, 3 string) and the value: a byte 0 or 1,
/// eight bytes little-endian, or a string. A string is its length in bytes (eight bytes
/// little-endian) and its UTF-8. Nothing depends on the platform.
fn attrs_hash(attrs: &Attrs) -> String {
    fn string(hash: &mut Sha256, s: &str) {
        hash.update((s.len() as u64).to_le_bytes());
        hash.update(s.as_bytes());
    }
    let mut hash = Sha256::new();
    for (name, value) in attrs.iter() {
        string(&mut hash, name);
        match value {
            AttrValue::Null => hash.update([0]),
            AttrValue::Bool(b) => hash.update([1, u8::from(*b)]),
            AttrValue::Int(i) => {
                hash.update([2]);
                hash.update(i.to_le_bytes());
            }
            AttrValue::Str(s) => {
                hash.update([3]);
                string(&mut hash, s);
            }
        }
    }
    hash.finalize()[..HASH_BYTES]
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The keys are stored in documents: a change of any of these strings is a change of
    /// the wire format. The hashes were computed apart from this code, from the encoding
    /// [`attrs_hash`] describes.
    #[test]
    fn keys_are_what_they_were() {
        let one = Attrs::from_iter([("id", AttrValue::from("1"))]);
        let all = Attrs::from_iter([
            ("s", AttrValue::from("é|\n")),
            ("n", AttrValue::Null),
            ("i", AttrValue::Int(-2)),
            ("b", AttrValue::Bool(true)),
        ]);
        assert_eq!(
            mark_key("comment", &one),
            "@mark:e6573fb86da67adfe7d1a26ff408f99e:comment"
        );
        assert_eq!(
            mark_key("comment", &all),
            "@mark:68cc19a4a17d8e069b98349bd9a54bc7:comment"
        );
        assert_eq!(
            mark_key("comment", &Attrs::new()),
            "@mark:e3b0c44298fc1c149afbf4c8996fb924:comment"
        );
    }

    #[test]
    fn a_key_reads_as_its_type_whatever_its_hash() {
        let key = mark_key("a:b", &Attrs::new());
        assert_eq!(parse_key(&key), ("a:b", true));
        assert_eq!(parse_key("@mark:another-hash:comment"), ("comment", true));
        for name in [
            "comment", "@atom", "@mark:", "@mark:x", "@mark::x", "@mark:x:",
        ] {
            assert_eq!(parse_key(name), (name, false));
        }
    }

    /// Attributes that a careless encoding would run together.
    #[test]
    fn different_attributes_have_different_keys() {
        let sets = [
            vec![("a", AttrValue::from("bc"))],
            vec![("ab", AttrValue::from("c"))],
            vec![("a", AttrValue::from("1"))],
            vec![("a", AttrValue::Int(1))],
            vec![("a", AttrValue::Bool(true))],
            vec![("a", AttrValue::Null)],
            vec![("a", AttrValue::from(""))],
            vec![],
        ];
        let keys: std::collections::BTreeSet<String> = sets
            .iter()
            .map(|s| mark_key("m", &Attrs::from_iter(s.clone())))
            .collect();
        assert_eq!(keys.len(), sets.len());
    }
}
