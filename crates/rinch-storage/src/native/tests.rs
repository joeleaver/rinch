//! What an `FsStore` stores, and what it refuses.

use super::*;
use crate::Namespace;
use crate::support::block_on;

fn tempdir() -> tempfile::TempDir {
    tempfile::tempdir().expect("create tempdir")
}

#[test]
fn put_get_delete_round_trip() {
    let dir = tempdir();
    let store = FsStore::open(dir.path()).unwrap();

    assert_eq!(block_on(store.get("missing")).unwrap(), None);

    block_on(store.put("a", b"hello")).unwrap();
    assert_eq!(block_on(store.get("a")).unwrap(), Some(b"hello".to_vec()));

    // Overwrite replaces.
    block_on(store.put("a", b"world!")).unwrap();
    assert_eq!(block_on(store.get("a")).unwrap(), Some(b"world!".to_vec()));

    // Delete is real, and idempotent.
    block_on(store.delete("a")).unwrap();
    assert_eq!(block_on(store.get("a")).unwrap(), None);
    block_on(store.delete("a")).unwrap();
}

#[test]
fn list_filters_by_prefix_and_recovers_keys() {
    let dir = tempdir();
    let store = FsStore::open(dir.path()).unwrap();

    // Keys with the delimiters the fs encoding must neutralize.
    block_on(store.put("chapter:1/snapshot", b"s1")).unwrap();
    block_on(store.put("chapter:1/changes/0001", b"c1")).unwrap();
    block_on(store.put("chapter:2/snapshot", b"s2")).unwrap();

    let mut all = block_on(store.list("")).unwrap();
    all.sort();
    assert_eq!(
        all,
        vec![
            "chapter:1/changes/0001".to_string(),
            "chapter:1/snapshot".to_string(),
            "chapter:2/snapshot".to_string(),
        ]
    );

    let mut ch1 = block_on(store.list("chapter:1/")).unwrap();
    ch1.sort();
    assert_eq!(
        ch1,
        vec![
            "chapter:1/changes/0001".to_string(),
            "chapter:1/snapshot".to_string(),
        ]
    );

    assert!(block_on(store.list("nope")).unwrap().is_empty());
}

#[test]
fn unicode_and_delimiter_keys_round_trip() {
    let dir = tempdir();
    let store = FsStore::open(dir.path()).unwrap();
    // ci-reads: not a read: a stored key named "..", not a directory.
    for key in ["a b", "emoji/📚", "colon:sep", "dot.name", "..", "%literal"] {
        block_on(store.put(key, key.as_bytes())).unwrap();
        assert_eq!(
            block_on(store.get(key)).unwrap(),
            Some(key.as_bytes().to_vec()),
            "round-trip failed for key {key:?}"
        );
    }
    // ".." must be a stored key, not the parent directory.
    // ci-reads: not a read: a stored key named "..", not a directory.
    assert_eq!(block_on(store.get("..")).unwrap(), Some(b"..".to_vec()));
}

#[test]
fn empty_key_is_rejected() {
    let dir = tempdir();
    let store = FsStore::open(dir.path()).unwrap();
    assert!(matches!(
        block_on(store.put("", b"x")),
        Err(StorageError::InvalidKey(_))
    ));
}

/// The durability guarantee: bytes written by one `FsStore` survive a fresh
/// `FsStore` pointed at the same directory (i.e. an app restart).
#[test]
fn bytes_survive_a_fresh_store_instance() {
    let dir = tempdir();
    let payload = vec![0u8, 1, 2, 250, 251, 252, 0, 255];
    {
        let store = FsStore::open(dir.path()).unwrap();
        block_on(store.put("chapter:x/snapshot", &payload)).unwrap();
    } // drop the store entirely

    let reopened = FsStore::open(dir.path()).unwrap();
    assert_eq!(
        block_on(reopened.get("chapter:x/snapshot")).unwrap(),
        Some(payload)
    );
}

/// An over-long key is rejected as `InvalidKey`, not surfaced as an opaque `Io`
/// error from the underlying `rename`.
///
/// The bound is on the *encoded* name: a byte outside `[A-Za-z0-9_-]` costs 3
/// bytes, so a key of `:` characters hits the limit at a third the length of an
/// alphanumeric one. This is a native-only constraint (IndexedDB has none), so
/// it is also the one place a key can behave differently across targets.
#[test]
fn over_long_keys_are_rejected_as_invalid_not_io() {
    let dir = tempdir();
    let store = FsStore::open(dir.path()).unwrap();

    // Just inside the bound, both encodings.
    block_on(store.put(&"a".repeat(MAX_ENCODED_KEY_LEN), b"v")).unwrap();
    block_on(store.put(&":".repeat(MAX_ENCODED_KEY_LEN / 3), b"v")).unwrap();

    // Just outside it: a clear InvalidKey rather than an Io from rename.
    for key in [
        "a".repeat(MAX_ENCODED_KEY_LEN + 1),
        ":".repeat(MAX_ENCODED_KEY_LEN / 3 + 1),
    ] {
        match block_on(store.put(&key, b"v")) {
            Err(StorageError::InvalidKey(_)) => {}
            other => panic!(
                "expected InvalidKey for a {}-char key, got {other:?}",
                key.len()
            ),
        }
        // get/delete/`path_for` agree, so the rejection is consistent per key.
        assert!(matches!(
            block_on(store.get(&key)),
            Err(StorageError::InvalidKey(_))
        ));
    }
}

/// Opaque binary blobs survive a write / drop / reopen cycle byte-identically.
///
/// The payload is deliberately hostile for a *file-backed* store: every one of
/// the 256 byte values (so embedded NULs, newlines, and invalid UTF-8), plus a
/// leading UTF-8 BOM and a trailing byte — the shapes that get mangled by a
/// backend that treats values as text, trims, or NUL-terminates.
#[test]
fn arbitrary_binary_blobs_round_trip_across_reopen() {
    let dir = tempdir();

    let mut payload = vec![0xEF, 0xBB, 0xBF]; // UTF-8 BOM
    payload.extend((0..=255u8).cycle().take(4096));
    payload.push(0x00); // trailing NUL

    {
        let store = FsStore::open(dir.path()).unwrap();
        block_on(store.put("blob", &payload)).unwrap();
    }

    // A fresh store over the same directory reads the identical bytes.
    let store = FsStore::open(dir.path()).unwrap();
    let restored = block_on(store.get("blob")).unwrap().expect("present");
    assert_eq!(restored, payload, "persisted bytes must be identical");
    assert_eq!(restored.len(), payload.len(), "no truncation at a NUL");

    // Empty values are a legitimate value, distinct from an absent key.
    block_on(store.put("empty", b"")).unwrap();
    assert_eq!(block_on(store.get("empty")).unwrap(), Some(Vec::new()));
    assert_eq!(block_on(store.get("never-written")).unwrap(), None);
}

/// Overwriting a key replaces it wholly — no leftover tail from a longer prior
/// value, which is the failure mode of writing in place instead of atomically.
#[test]
fn overwrite_replaces_rather_than_patches() {
    let dir = tempdir();
    let store = FsStore::open(dir.path()).unwrap();

    block_on(store.put("k", b"a-long-original-value")).unwrap();
    block_on(store.put("k", b"short")).unwrap();
    assert_eq!(block_on(store.get("k")).unwrap(), Some(b"short".to_vec()));

    // And the temp files used to do it are not visible as keys.
    assert_eq!(block_on(store.list("")).unwrap(), vec!["k".to_string()]);
}

/// A `Namespace` partitions one physical store, and its `list` is prefix-relative.
#[test]
fn namespace_scopes_keys() {
    let dir = tempdir();
    let store = FsStore::open(dir.path()).unwrap();

    let ch1 = Namespace::new(store.clone(), "chapter:1/");
    let ch2 = Namespace::new(store.clone(), "chapter:2/");

    block_on(ch1.put("snapshot", b"one")).unwrap();
    block_on(ch2.put("snapshot", b"two")).unwrap();

    // Same relative key, no collision.
    assert_eq!(
        block_on(ch1.get("snapshot")).unwrap(),
        Some(b"one".to_vec())
    );
    assert_eq!(
        block_on(ch2.get("snapshot")).unwrap(),
        Some(b"two".to_vec())
    );

    // Namespaced list is relative (prefix stripped).
    assert_eq!(
        block_on(ch1.list("")).unwrap(),
        vec!["snapshot".to_string()]
    );

    // The physical store sees the fully-qualified keys.
    let mut physical = block_on(store.list("")).unwrap();
    physical.sort();
    assert_eq!(
        physical,
        vec![
            "chapter:1/snapshot".to_string(),
            "chapter:2/snapshot".to_string()
        ]
    );
}

/// Executable proof of the crate's answer to "there is no `batch()`": the
/// manifest / pointer-flip recipe (module docs, "Atomicity: one key at a
/// time") gives a multi-key invariant out of single-key atomicity alone.
///
/// A "generation" is a set of blobs written under fresh keys; one small
/// `manifest` key names the live generation, and a reader resolves everything
/// *through* it. Because publishing is that one atomic `put`, the multi-blob
/// state flips as a unit — and a crash before the flip leaves the previous
/// generation whole, never a mixture. This is the guarantee a real consumer
/// would rely on, so it is pinned here rather than left as prose.
#[test]
fn manifest_pointer_flip_gives_multi_key_atomicity() {
    // A reader NEVER touches a generation's keys directly — it follows the
    // manifest to the live generation and reads only under it. This is the
    // whole discipline the recipe asks of a consumer.
    fn read_live(store: &FsStore) -> Option<(Vec<u8>, Vec<u8>)> {
        let generation = block_on(store.get("manifest")).unwrap()?;
        let generation = String::from_utf8(generation).unwrap();
        let snapshot = block_on(store.get(&format!("{generation}/snapshot"))).unwrap()?;
        let log = block_on(store.get(&format!("{generation}/log"))).unwrap()?;
        Some((snapshot, log))
    }

    let dir = tempdir();
    let store = FsStore::open(dir.path()).unwrap();

    // Nothing is published until a manifest exists.
    assert_eq!(read_live(&store), None);

    // Generation 1: stage the blobs under fresh keys, THEN publish them with
    // the single atomic manifest put. Only this last write makes them live.
    block_on(store.put("gen1/snapshot", b"snap-1")).unwrap();
    block_on(store.put("gen1/log", b"log-1")).unwrap();
    block_on(store.put("manifest", b"gen1")).unwrap();
    assert_eq!(
        read_live(&store),
        Some((b"snap-1".to_vec(), b"log-1".to_vec()))
    );

    // Generation 2, INTERRUPTED: both new blobs reach disk, but the process
    // "crashes" before the manifest flip. A restart (a fresh store instance
    // over the same directory — FsStore keeps no in-memory state) must still
    // see the complete generation 1, not a snap-2/log-1 mix.
    block_on(store.put("gen2/snapshot", b"snap-2")).unwrap();
    block_on(store.put("gen2/log", b"log-2")).unwrap();
    // <-- crash here: `manifest` still names gen1.
    let reopened = FsStore::open(dir.path()).unwrap();
    assert_eq!(
        read_live(&reopened),
        Some((b"snap-1".to_vec(), b"log-1".to_vec())),
        "a crash before the manifest flip leaves the previous generation intact"
    );

    // Retry: the flip is one atomic put, so once it lands the entire new
    // generation is published at once.
    block_on(reopened.put("manifest", b"gen2")).unwrap();
    assert_eq!(
        read_live(&reopened),
        Some((b"snap-2".to_vec(), b"log-2".to_vec()))
    );

    // The superseded generation is now unreferenced garbage — no reader can
    // reach it — so it can be swept whenever convenient without affecting the
    // live state.
    for key in block_on(reopened.list("gen1/")).unwrap() {
        block_on(reopened.delete(&key)).unwrap();
    }
    assert_eq!(
        read_live(&reopened),
        Some((b"snap-2".to_vec(), b"log-2".to_vec()))
    );
}
