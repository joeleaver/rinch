'use strict';
// `node --test .github/actions/cargo-cache-prune/prune.test.js` (the `fmt` check
// runs it).

const test = require('node:test');
const assert = require('node:assert/strict');
const { prefixFor, inFamily, decide } = require('./prune.js');

const REF = 'refs/heads/develop';
const PREFIX = prefixFor('test-deps-opt1', 'Linux');
const old1 = { id: 1, key: `${PREFIX}x64-0a1b-2c3d`, size: 1 };
const old2 = { id: 2, key: `${PREFIX}x64-0a1b-4e5f`, size: 1 };
const saved = { id: 3, key: `${PREFIX}x64-0a1b-6789`, size: 1 };

test('the recorded entries go once a newer one is stored', () => {
  assert.deepEqual(decide([old1, old2], [old1, old2, saved]), { fresh: [saved], stale: [old1, old2] });
});

test('no newer entry, nothing goes: a skipped or failed save keeps the old cache', () => {
  assert.deepEqual(decide([old1], [old1]), { fresh: [], stale: [] });
  // An exact hit: the entry the job restored is the one it would have saved.
  assert.deepEqual(decide([saved], [saved]), { fresh: [], stale: [] });
});

test('the first save on a ref deletes nothing', () => {
  assert.deepEqual(decide([], [saved]), { fresh: [saved], stale: [] });
});

test('an entry already gone is not deleted again', () => {
  assert.deepEqual(decide([old1, old2], [old2, saved]), { fresh: [saved], stale: [old2] });
});

test('an entry another run saved meanwhile is never deleted', () => {
  const other = { id: 4, key: `${PREFIX}x64-0a1b-aaaa`, size: 1 };
  assert.deepEqual(decide([old1], [old1, other, saved]), { fresh: [other, saved], stale: [old1] });
});

test('the family is this shared key on this ref, nothing that shares its prefix', () => {
  const e = (key, ref = REF) => ({ key, ref });
  assert.ok(inFamily(e(`${PREFIX}X64-0a1b-2c3d`), PREFIX, REF));
  assert.ok(!inFamily(e(`${PREFIX}X64-0a1b-2c3d`, 'refs/heads/main'), PREFIX, REF));
  // `test-deps-opt1-…` must not match a `test-` family's prefix.
  const testPrefix = prefixFor('test', 'Linux');
  assert.ok(!inFamily(e(`v0-rust-test-deps-opt1-Linux-X64-0a1b-2c3d`), testPrefix, REF));
  assert.ok(!inFamily(e(`v0-rust-test-Linux-gpu-X64-0a1b-2c3d`), testPrefix, REF));
  assert.ok(inFamily(e(`v0-rust-test-Linux-X64-0a1b-2c3d`), testPrefix, REF));
});
