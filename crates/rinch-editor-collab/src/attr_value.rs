//! Attr values on the wire: a model [`AttrValue`] as a yrs [`Any`], and back.
//!
//! Node attrs live in a yrs map under the node's `attrs` key ([`write_attrs`],
//! [`reconcile_attrs`], [`read_attrs`]); a mark's attrs, and an inline atom's, are the
//! value of its formatting attribute ([`encode_mark_value`], [`decode_mark_value`]).
//! Values stay typed: a string is a string, a bool a bool, an integer a number.
//!
//! ## Integers, and the one whose bytes are shared
//!
//! yrs 0.28 writes an integer by magnitude, as lib0 does: within ±(2³¹ − 1) with lib0's
//! integer tag, beyond that as a float32 or float64 when the float holds it exactly, and
//! as a 64-bit bigint otherwise. The float test is a saturating cast
//! (`(n as f32) as i64 == n`), and `2⁶³ as i64` saturates to `i64::MAX`, so `i64::MAX`
//! goes out as the float32 2⁶³.
//!
//! Reading, [`number_to_i64`] takes a float as an integer when it is whole and
//! −2⁶³ ≤ f < 2⁶³, **and also when it is exactly 2⁶³, which it reads as `i64::MAX`**:
//! that is how yrs itself encodes `i64::MAX`, so this is the only reading under which
//! every `i64` round-trips through the bytes
//! (`integer_attrs_round_trip_through_the_bytes_at_every_magnitude`). A foreign writer
//! that means the float 2⁶³, a number one past every `i64`, writes the very same bytes;
//! nothing in them can tell the two apart, so that case is ambiguous by construction,
//! and the projection resolves it the way yrs's own encoding requires (#3335). Every
//! other float outside the range, a fraction, NaN and the infinities are still refused
//! (a node attr is skipped, a mark's value fails loud).
//!
//! Nothing is refused on the way out: every `i64` can be written.

use std::collections::HashMap;
use std::sync::Arc;

use yrs::{Any, Map, MapPrelim, MapRef, Number, Out, ReadTxn, TransactionMut};

use rinch_editor_core::{AttrValue, Attrs};

use crate::error::{CollabError, Result};
use crate::projection::ATTRS;

/// 2⁶³: the first float above every `i64`. −2⁶³ is `i64::MIN` exactly.
const TWO_POW_63: f64 = 9_223_372_036_854_775_808.0;

/// A yrs number as an integer attr: an integer, a whole float inside `i64`'s range
/// (−2⁶³ ≤ f < 2⁶³), or the float 2⁶³ exactly, which is how yrs writes `i64::MAX` and
/// so reads as `i64::MAX` (see the module docs). `None` for a fraction, NaN, an
/// infinity and every other float outside the range.
///
/// Not `Number::as_i64`: its float check is a saturating cast, so it reads every float
/// above the range as `i64::MAX`, and every one below as `i64::MIN`.
pub(crate) fn number_to_i64(n: Number) -> Option<i64> {
    match n {
        Number::Int(i) => Some(i),
        // yrs's encoding of `i64::MAX`.
        Number::Float(f) if f == TWO_POW_63 => Some(i64::MAX),
        // Both ends are powers of two, which a float holds, so the range check is exact.
        // NaN and the infinities fail it.
        Number::Float(f) => {
            (f.fract() == 0.0 && (-TWO_POW_63..TWO_POW_63).contains(&f)).then_some(f as i64)
        }
    }
}

/// Write a model attr set into a yrs map. Values stay **typed** — an integer is an
/// integer, not a stringified one.
pub(crate) fn write_attrs(txn: &mut TransactionMut, obj: &MapRef, attrs: &Attrs) {
    for (k, v) in attrs.iter() {
        // `attr_to_any` yields `None` for `AttrValue::Null`, which means "explicitly
        // absent" — storing it would be indistinguishable from a cleared key on
        // read-back.
        if let Some(any) = attr_to_any(v) {
            obj.insert(txn, k.to_string(), any);
        }
    }
}

/// Bring a node's existing `attrs` map in step with `target` by **per-key**
/// insert/remove on the same map object — never by replacing the object (see the
/// caller, [`reconcile_node`](crate::projection::reconcile_node), for why replacing loses concurrent peer edits).
///
/// `current` is the attr set already read back from the node (so the caller's
/// changed-at-all check and this diff agree on what the CRDT holds). Keys the target
/// no longer carries — or carries as [`AttrValue::Null`], which [`write_attrs`] never
/// stores — are removed; keys whose value differs are written; equal keys are left
/// untouched, keeping their CRDT history out of the transaction entirely.
pub(crate) fn reconcile_attrs(
    txn: &mut TransactionMut,
    node: &MapRef,
    current: &Attrs,
    target: &Attrs,
) {
    let obj = match node.get(txn, ATTRS) {
        Some(Out::YMap(m)) => m,
        // Every projected node is written with an attrs map (`write_node`), but a
        // missing/foreign one is recoverable: install a fresh map, and the loop below
        // fills it (nothing to remove — `current` is empty for a non-map entry).
        _ => node.insert(txn, ATTRS, MapPrelim::default()),
    };
    // Remove stale keys. Collected first: the iteration holds a read borrow of the
    // transaction. Iterating the live map (not `current`) also sweeps keys a foreign
    // writer left in shapes `read_attrs` skips.
    let stale: Vec<String> = obj
        .iter(txn)
        .map(|(k, _)| k.to_string())
        .filter(|k| target.get(k).is_none_or(|v| attr_to_any(v).is_none()))
        .collect();
    for k in &stale {
        obj.remove(txn, k);
    }
    // Write only the keys whose value actually changed.
    for (k, v) in target.iter() {
        if let Some(any) = attr_to_any(v)
            && current.get(k) != Some(v)
        {
            obj.insert(txn, k.to_string(), any);
        }
    }
}

/// Read a yrs map back into a model attr set. Values yrs cannot have come from
/// [`write_attrs`] (a nested shared type, a buffer) are skipped rather than guessed at.
pub(crate) fn read_attrs<T: ReadTxn>(txn: &T, obj: &MapRef) -> Attrs {
    let mut out: Vec<(&str, AttrValue)> = Vec::new();
    for (key, value) in obj.iter(txn) {
        if let Out::Any(any) = value
            && let Some(v) = any_to_attr(&any)
        {
            out.push((key, v));
        }
    }
    Attrs::from_iter(out)
}

/// One model attr value as a yrs [`Any`]. `None` for [`AttrValue::Null`], which is not
/// stored at all.
pub(crate) fn attr_to_any(v: &AttrValue) -> Option<Any> {
    match v {
        AttrValue::Str(s) => Some(Any::String(s.as_ref().into())),
        // yrs picks the wire encoding by magnitude (lib0's integer tag for most); a
        // reader gets an integer back either way, and `any_to_attr` also accepts a
        // whole float, which is how yrs before 0.28 reads that tag.
        AttrValue::Int(i) => Some(Any::Number(Number::Int(*i))),
        AttrValue::Bool(b) => Some(Any::Bool(*b)),
        AttrValue::Null => None,
    }
}

/// One yrs [`Any`] as a model attr value, or `None` for a shape the projection never
/// writes.
///
/// Integers are accepted however they arrive: as an integer, or as a whole float (what
/// a yrs before 0.28, or another writer, may have stored). Matching only the kind we
/// write would silently drop attributes that came from elsewhere. The range is
/// [`number_to_i64`]'s, which reads the float 2⁶³ as `i64::MAX` (yrs's encoding of it)
/// and refuses every other number outside `i64`.
pub(crate) fn any_to_attr(v: &Any) -> Option<AttrValue> {
    match v {
        Any::String(s) => Some(AttrValue::from(s.to_string())),
        Any::Number(n) => number_to_i64(*n).map(AttrValue::Int),
        Any::Bool(b) => Some(AttrValue::Bool(*b)),
        _ => None,
    }
}

/// Encode a mark's attrs as its yrs formatting-attribute **value**.
///
/// Two encodings, mirrored by [`decode_mark_value`]: `true` for an attr-less mark
/// (bold, italic) and a `Map` of typed values for an attr-bearing one (a link's
/// `href`). yrs formatting attributes carry structured values, so — unlike automerge,
/// whose marks held a single scalar — no JSON-string indirection is needed.
pub(crate) fn encode_mark_value(attrs: &Attrs) -> Any {
    if attrs.is_empty() {
        return Any::Bool(true);
    }
    let mut map: HashMap<String, Any> = HashMap::new();
    for (k, v) in attrs.iter() {
        map.insert(k.to_string(), attr_to_any(v).unwrap_or(Any::Null));
    }
    Any::Map(Arc::new(map))
}

/// Decode a mark's yrs formatting value back into model attrs. Fails loud on anything
/// [`encode_mark_value`] could not have produced — a wrong value kind, a non-integer
/// number, a nested collection — rather than silently dropping a peer's corrupted mark
/// attrs (A22).
pub(crate) fn decode_mark_value(value: &Any) -> Result<Attrs> {
    let map = match value {
        // The attr-less encoding — no attributes to decode.
        Any::Bool(_) => return Ok(Attrs::new()),
        Any::Map(map) => map,
        other => {
            return Err(CollabError::schema(format!(
                "mark value must be `true` or a map of attributes, got {other:?}"
            )));
        }
    };
    let mut out: Vec<(&str, AttrValue)> = Vec::with_capacity(map.len());
    for (k, v) in map.iter() {
        out.push((k.as_str(), decode_attr_value(k, v)?));
    }
    Ok(Attrs::from_iter(out))
}

/// One attr value of a mark's (or an atom's) formatting value, decoded as
/// [`decode_mark_value`] decodes each. Fails loud on a value [`attr_to_any`] could not
/// have written.
pub(crate) fn decode_attr_value(k: &str, v: &Any) -> Result<AttrValue> {
    Ok(match v {
        Any::String(s) => AttrValue::from(s.to_string()),
        Any::Bool(b) => AttrValue::Bool(*b),
        Any::Number(n) => match number_to_i64(*n) {
            Some(i) => AttrValue::Int(i),
            None => {
                return Err(CollabError::schema(format!(
                    "non-integer number in mark attr `{k}`: {n:?}"
                )));
            }
        },
        Any::Null | Any::Undefined => AttrValue::Null,
        other => {
            return Err(CollabError::schema(format!(
                "unsupported value in mark attr `{k}`: {other:?}"
            )));
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use yrs::updates::decoder::Decode;
    use yrs::{Doc, StateVector, Transact};

    /// `values` as a peer reads them: written into a map of one document, encoded as an
    /// update and applied to another.
    fn through_the_bytes(values: &[Any]) -> Vec<Any> {
        let doc = Doc::new();
        let map = doc.get_or_insert_map("attrs");
        {
            let mut txn = doc.transact_mut();
            for (k, v) in values.iter().enumerate() {
                map.insert(&mut txn, k.to_string(), v.clone());
            }
        }
        let bytes = doc
            .transact()
            .encode_state_as_update_v1(&StateVector::default());
        let peer = Doc::new();
        let map = peer.get_or_insert_map("attrs");
        peer.transact_mut()
            .apply_update(yrs::Update::decode_v1(&bytes).unwrap())
            .unwrap();
        let txn = peer.transact();
        (0..values.len())
            .map(|k| match map.get(&txn, &k.to_string()) {
                Some(Out::Any(any)) => any,
                other => panic!("attr {k}: {other:?}"),
            })
            .collect()
    }

    /// An integer attr comes back as the same integer through a document's bytes, at every
    /// magnitude: yrs 0.28 writes small ones with lib0's integer tag and larger ones as
    /// floats or a bigint. `i64::MAX` included, which yrs writes as the float 2^63
    /// (`i64_max_round_trips_as_the_float_two_pow_63`).
    #[test]
    fn integer_attrs_round_trip_through_the_bytes_at_every_magnitude() {
        let ints = [
            0,
            5,
            -7,
            i64::from(i32::MAX),
            i64::from(i32::MAX) + 1,
            i64::from(i32::MIN) - 1,
            1 << 53,
            (1 << 53) + 1,
            i64::MAX - 1,
            i64::MAX,
            i64::MIN,
            i64::MIN + 1,
        ];
        let sent: Vec<Any> = ints
            .iter()
            .map(|i| attr_to_any(&AttrValue::Int(*i)).unwrap())
            .collect();
        for (any, i) in through_the_bytes(&sent).iter().zip(ints) {
            assert_eq!(any_to_attr(any), Some(AttrValue::Int(i)), "{i}");
        }
    }

    /// The float 2^63 reads as `i64::MAX`, yrs's encoding of it, in a node attr and in a
    /// mark's value alike. Every other float outside `i64`'s range is still refused, a
    /// node attr skipped and a mark's value failing loud (#3335), and the floats just
    /// inside the range read as themselves.
    #[test]
    fn only_the_float_two_pow_63_past_the_range_reads_as_an_integer() {
        let two_pow_63 = Any::Number(Number::Float(TWO_POW_63));
        assert_eq!(any_to_attr(&two_pow_63), Some(AttrValue::Int(i64::MAX)));
        let mark = Any::Map(Arc::new(HashMap::from([("n".to_string(), two_pow_63)])));
        assert_eq!(
            decode_mark_value(&mark).unwrap().get("n"),
            Some(&AttrValue::Int(i64::MAX))
        );
        // The largest float below 2^63, and -2^63 (`i64::MIN`), are integers.
        assert_eq!(
            any_to_attr(&Any::Number(Number::Float(TWO_POW_63 - 1024.0))),
            Some(AttrValue::Int(i64::MAX - 1023))
        );
        assert_eq!(
            any_to_attr(&Any::Number(Number::Float(-TWO_POW_63))),
            Some(AttrValue::Int(i64::MIN))
        );
        // The next float above 2^63, the next below -2^63, and the non-finite ones.
        let past = [
            f64::from_bits(TWO_POW_63.to_bits() + 1),
            f64::from_bits((-TWO_POW_63).to_bits() + 1),
            2.0 * TWO_POW_63,
            -2.0 * TWO_POW_63,
            f64::NAN,
            f64::INFINITY,
            f64::NEG_INFINITY,
        ];
        for f in past {
            let any = Any::Number(Number::Float(f));
            assert_eq!(any_to_attr(&any), None, "{f}");
            let mark = Any::Map(Arc::new(HashMap::from([("n".to_string(), any)])));
            assert!(
                matches!(decode_mark_value(&mark), Err(CollabError::Schema(_))),
                "{f}"
            );
        }
    }

    /// yrs 0.28 sends `i64::MAX` as the float 2^63, and it reads back as `i64::MAX`, the
    /// same value it reads as before the bytes.
    #[test]
    fn i64_max_round_trips_as_the_float_two_pow_63() {
        let sent = [attr_to_any(&AttrValue::Int(i64::MAX)).unwrap()];
        assert_eq!(sent[0], Any::Number(Number::Int(i64::MAX)));
        assert_eq!(any_to_attr(&sent[0]), Some(AttrValue::Int(i64::MAX)));
        let got = through_the_bytes(&sent);
        assert_eq!(
            got[0],
            Any::Number(Number::Float(TWO_POW_63)),
            "yrs's encoding"
        );
        assert_eq!(any_to_attr(&got[0]), Some(AttrValue::Int(i64::MAX)));
    }

    /// A whole float is an integer attr: how yrs 0.27 reads lib0's integer tag, so how a
    /// peer still on it writes back an integer it read.
    #[test]
    fn a_whole_float_reads_as_an_integer_attr() {
        assert_eq!(
            any_to_attr(&Any::Number(Number::Float(5.0))),
            Some(AttrValue::Int(5))
        );
        assert_eq!(any_to_attr(&Any::Number(Number::Float(5.5))), None);
        let attrs = decode_mark_value(&Any::Map(Arc::new(HashMap::from([(
            "n".to_string(),
            Any::Number(Number::Float(-3.0)),
        )]))))
        .unwrap();
        assert_eq!(attrs.get("n"), Some(&AttrValue::Int(-3)));
    }

    #[test]
    fn decode_mark_value_fails_loud_on_corruption() {
        // attr-less encoding decodes to empty attrs
        assert!(decode_mark_value(&Any::Bool(true)).unwrap().is_empty());
        // valid attr map decodes
        let attrs = decode_mark_value(&encode_mark_value(
            &Attrs::new().with("href", AttrValue::from("x")),
        ))
        .unwrap();
        assert_eq!(attrs.get_str("href"), Some("x"));
        // malformed values fail loud rather than silently dropping the attrs
        assert!(decode_mark_value(&Any::String("not a map".into())).is_err()); // wrong kind
        assert!(decode_mark_value(&Any::Array(Arc::from([Any::Bool(true)]))).is_err()); // not a map
        assert!(
            decode_mark_value(&Any::Map(Arc::new(HashMap::from([(
                "n".to_string(),
                Any::Number(Number::Float(1.5))
            )]))))
            .is_err()
        ); // non-integer
        assert!(decode_mark_value(&Any::Number(Number::Int(5))).is_err()); // wrong kind
    }
}
