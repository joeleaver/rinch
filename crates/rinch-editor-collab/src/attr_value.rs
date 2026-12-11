//! Attr values on the wire: a model [`AttrValue`] as a yrs [`Any`], and back.
//!
//! Node attrs live in a yrs map under the node's `attrs` key ([`write_attrs`],
//! [`reconcile_attrs`], [`read_attrs`]); a mark's attrs, and an inline atom's, are the
//! value of its formatting attribute ([`encode_mark_value`], [`decode_mark_value`]).
//! Values stay typed: a string is a string, a bool a bool, an integer a number.
//!
//! ## Integers, and the one that cannot travel
//!
//! yrs 0.28 writes an integer by magnitude, as lib0 does: within ±(2³¹ − 1) with lib0's
//! integer tag, beyond that as a float32 or float64 when the float holds it exactly, and
//! as a 64-bit bigint otherwise. Every `i64` reads back exactly but one. The float test
//! is a saturating cast (`(n as f32) as i64 == n`), and `2⁶³ as i64` saturates to
//! `i64::MAX`, so `i64::MAX` goes out as the float32 2⁶³: the same bytes a foreign writer
//! produces for the float 2⁶³, a number one past every `i64`.
//!
//! The bytes cannot say which was meant, so the projection takes neither (#3335):
//!
//! * **Reading**, a float is an integer only if it is whole and inside `i64`'s range,
//!   −2⁶³ ≤ f < 2⁶³ ([`number_to_i64`]). The float 2⁶³ is refused like any other number
//!   outside it (a node attr is skipped, a mark's value fails loud), never read as
//!   `i64::MAX`. `Number::Int(i64::MAX)`, which only a writer in this process holds
//!   before it is encoded, is refused too, so a value reads the same before and after
//!   the bytes.
//! * **Writing**, an `i64::MAX` attr is refused before anything is written
//!   ([`check_attrs`], called by `read_node`, `read_block` and `read_model_table`, which
//!   validate a model change before its write transaction opens). The local change fails
//!   with [`CollabError::Unsupported`] rather than sending a number that every peer, this
//!   one included once it reloads, would refuse.
//!
//! Every other `i64` travels exactly
//! (`integer_attrs_round_trip_through_the_bytes_at_every_magnitude`).

use std::collections::HashMap;
use std::sync::Arc;

use yrs::{Any, Map, MapPrelim, MapRef, Number, Out, ReadTxn, TransactionMut};

use rinch_editor_core::{AttrValue, Attrs};

use crate::error::{CollabError, Result};
use crate::projection::ATTRS;

/// 2⁶³: the first float above every `i64`. −2⁶³ is `i64::MIN` exactly.
const TWO_POW_63: f64 = 9_223_372_036_854_775_808.0;

/// A yrs number as an integer attr: an integer, or a whole float inside `i64`'s range
/// (−2⁶³ ≤ f < 2⁶³). `None` for a fraction, NaN, an infinity, anything outside the
/// range, and `i64::MAX` itself, which yrs cannot carry (see the module docs).
///
/// Not `Number::as_i64`: its float check is a saturating cast, so it reads the float
/// 2⁶³ as `i64::MAX`.
pub(crate) fn number_to_i64(n: Number) -> Option<i64> {
    match n {
        Number::Int(i) => (i != i64::MAX).then_some(i),
        // Both ends are powers of two, which a float holds, so the range check is exact.
        // NaN and the infinities fail it.
        Number::Float(f) => {
            (f.fract() == 0.0 && (-TWO_POW_63..TWO_POW_63).contains(&f)).then_some(f as i64)
        }
    }
}

/// Refuse a model attr set the CRDT cannot carry: today only an integer equal to
/// `i64::MAX` (see the module docs). `owner` names what holds the attrs, for the
/// error; it is called only when there is one.
pub(crate) fn check_attrs(attrs: &Attrs, owner: impl FnOnce() -> String) -> Result<()> {
    match attrs.iter().find(|(_, v)| **v == AttrValue::Int(i64::MAX)) {
        None => Ok(()),
        Some((k, _)) => Err(CollabError::unsupported(format!(
            "attr `{k}` of {} is i64::MAX, which yrs writes as the float 2^63, so it \
             cannot travel (every other integer can)",
            owner()
        ))),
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
/// [`number_to_i64`]'s, which refuses the one number at the edge that would read off
/// by one.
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
    /// floats or a bigint. `i64::MAX` is the one exception, refused on both sides
    /// (`i64_max_is_refused_on_both_sides`).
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

    /// The float 2^63 is one past every `i64`, so it is not an integer attr: not read as
    /// `i64::MAX`, which `Number::as_i64`'s saturating cast made of it (#3335). Its
    /// neighbours inside the range still read.
    #[test]
    fn the_float_two_pow_63_is_refused() {
        let two_pow_63 = Any::Number(Number::Float(TWO_POW_63));
        assert_eq!(any_to_attr(&two_pow_63), None);
        let mark = Any::Map(Arc::new(HashMap::from([("n".to_string(), two_pow_63)])));
        assert!(matches!(
            decode_mark_value(&mark),
            Err(CollabError::Schema(_))
        ));
        // The largest float below 2^63, and -2^63 (`i64::MIN`), are integers.
        assert_eq!(
            any_to_attr(&Any::Number(Number::Float(TWO_POW_63 - 1024.0))),
            Some(AttrValue::Int(i64::MAX - 1023))
        );
        assert_eq!(
            any_to_attr(&Any::Number(Number::Float(-TWO_POW_63))),
            Some(AttrValue::Int(i64::MIN))
        );
        for f in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY, 2.0 * TWO_POW_63] {
            assert_eq!(any_to_attr(&Any::Number(Number::Float(f))), None, "{f}");
        }
    }

    /// yrs 0.28 sends `i64::MAX` as the float 2^63, the bytes of a number no `i64`
    /// holds, so it reads back refused; and the projection refuses to write it, so a
    /// model holding one fails loud instead of sending what no peer can read.
    #[test]
    fn i64_max_is_refused_on_both_sides() {
        let sent = [Any::Number(Number::Int(i64::MAX))];
        let got = through_the_bytes(&sent);
        assert_eq!(
            got[0],
            Any::Number(Number::Float(TWO_POW_63)),
            "yrs's encoding"
        );
        assert_eq!(any_to_attr(&got[0]), None);
        // Before the bytes too, so a value reads the same on both sides of them.
        assert_eq!(any_to_attr(&sent[0]), None);

        let attrs = Attrs::new().with("n", AttrValue::Int(i64::MAX));
        let err = check_attrs(&attrs, || "a test".to_string()).unwrap_err();
        assert!(matches!(err, CollabError::Unsupported(_)), "{err:?}");
        let fine = Attrs::new().with("n", AttrValue::Int(i64::MAX - 1));
        assert!(check_attrs(&fine, || unreachable!()).is_ok());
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
