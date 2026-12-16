'use strict';
// `node --test .github/actions/cargo-cache-prune/prune.test.js` (the `fmt` check
// runs it).

const test = require('node:test');
const assert = require('node:assert/strict');
const { prefixFor, inFamily, decide } = require('./prune.js');

const REF = 'refs/heads/develop';
const PREFIX = prefixFor('test-deps-opt1', 'Linux');
const at = (minute) => `2026-12-15T10:${String(minute).padStart(2, '0')}:00Z`;
const old1 = { id: 1, key: `${PREFIX}x64-0a1b-2c3d`, size: 1, created: at(1) };
const old2 = { id: 2, key: `${PREFIX}x64-0a1b-4e5f`, size: 1, created: at(2) };
const saved = { id: 3, key: `${PREFIX}x64-0a1b-6789`, size: 1, created: at(5) };

test('the recorded entries go once a newer one is stored', () => {
  assert.deepEqual(decide([old1, old2], [old1, old2, saved]), { fresh: [saved], keep: saved, stale: [old1, old2] });
});

test('no newer entry, nothing goes: a skipped or failed save keeps the old cache', () => {
  assert.deepEqual(decide([old1], [old1]), { fresh: [], keep: null, stale: [] });
  // An exact hit: the entry the job restored is the one it would have saved.
  assert.deepEqual(decide([saved], [saved]), { fresh: [], keep: null, stale: [] });
  // Several old entries and no save: none goes, even the older one.
  assert.deepEqual(decide([old1, old2], [old1, old2]), { fresh: [], keep: null, stale: [] });
});

test('the first save on a ref deletes nothing', () => {
  assert.deepEqual(decide([], [saved]), { fresh: [saved], keep: saved, stale: [] });
});

test('an entry already gone is not deleted again', () => {
  assert.deepEqual(decide([old1, old2], [old2, saved]), { fresh: [saved], keep: saved, stale: [old2] });
});

// #3643: run B (newer) saved `other` and pruned `old1`; run A (older) saves
// `saved` after that. A's post step finds its recorded entry gone, and must
// still leave one entry, not two.
test('an older run saving after a newer run pruned leaves one entry', () => {
  const other = { id: 4, key: `${PREFIX}x64-0a1b-aaaa`, size: 1, created: at(3) };
  assert.deepEqual(decide([old1], [other, saved]), { fresh: [other, saved], keep: saved, stale: [other] });
});

test('of two fresh entries the one created last stays, whichever this job saved', () => {
  // Another run saved after this job's save, before this post step listed:
  // the other entry is the newest, and this job's own goes.
  const later = { id: 4, key: `${PREFIX}x64-0a1b-bbbb`, size: 1, created: at(7) };
  assert.deepEqual(decide([old1], [old1, saved, later]), { fresh: [saved, later], keep: later, stale: [old1, saved] });
  // The other run's post step, deciding on the same list, keeps the same one.
  assert.deepEqual(decide([old1, saved], [old1, saved, later]).keep, later);
});

test('the creation time decides, not the order listed or the id', () => {
  // A lower id created later (ids are not promised to be in order).
  const a = { id: 9, key: `${PREFIX}x64-0a1b-cccc`, size: 1, created: at(4) };
  const b = { id: 8, key: `${PREFIX}x64-0a1b-dddd`, size: 1, created: at(6) };
  assert.equal(decide([], [b, a]).keep, b);
  assert.equal(decide([], [a, b]).keep, b);
});

test('a tie in the creation time, or none given, goes to the higher id', () => {
  const a = { id: 5, key: `${PREFIX}x64-0a1b-eeee`, size: 1, created: at(4) };
  const b = { id: 6, key: `${PREFIX}x64-0a1b-ffff`, size: 1, created: at(4) };
  assert.equal(decide([], [b, a]).keep, b);
  assert.equal(decide([], [a, b]).keep, b);
  const c = { id: 7, key: `${PREFIX}x64-0a1b-0000`, size: 1 };
  assert.equal(decide([], [c, b]).keep, c);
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
