'use strict';
// The cache listing, the delete, and the decision between them, for main.js
// and post.js (action.yml says why the action exists and how it is ordered).
// No dependencies: Node's own fetch and the runner's environment files.

const fs = require('node:fs');

// rust-cache's key: `v0-rust-<shared-key>-<OS>-<arch>-<env hash>-<lock hash>`.
function prefixFor(sharedKey, runnerOs) {
  return `v0-rust-${sharedKey}-${runnerOs}-`;
}

// The cache list's `key` filter is a prefix match: keep only keys whose rest
// is exactly `<arch>-<hash>-<hash>`, so no other shared key that happens to
// start with this one's prefix is ever touched (a shared key `a` against a
// shared key `a-Linux-x`, whose keys both start `v0-rust-a-Linux-`).
function inFamily(entry, prefix, ref) {
  if (entry.ref !== ref || !entry.key.startsWith(prefix)) return false;
  return /^[A-Za-z0-9_]+-[0-9a-f]+-[0-9a-f]+$/.test(entry.key.slice(prefix.length));
}

// Which entries to delete, given those the main step recorded (`before`) and
// those listed now. Nothing goes unless an entry that was not recorded
// (`fresh`) now exists: that is the save this job, or a run beside it on the
// same ref, has just made. So a skipped or failed save keeps the old cache.
//
// Once one does, the ref keeps exactly one entry of the family: the one
// created last (`keep`, normally this job's own). Every other listed entry
// goes, the recorded ones and any other fresh one too (#3643). Two runs on
// one ref can overlap (a re-run beside a new run, two promotions' release
// runs): when the older one saved after the newer one had pruned, its post
// step found the entries it recorded already gone and deleted nothing, and
// both new entries stayed until the next manifest change.
//
// Which of two such entries holds the newer commit's dependencies cannot be
// told here: an entry names no commit, and rust-cache does not output the
// key it saved. So the rule is the one a restore follows already: a
// restore-key match takes the entry created last, so deleting the others
// never changes what a fallback restore gets. A run whose manifests matched
// a deleted entry's key exactly restores the kept one instead, rebuilds the
// dependencies that differ, and saves its key again. Two post steps deciding
// at once agree, as both keep the same entry.
function decide(before, now) {
  const recorded = new Set(before.map((e) => e.id));
  const fresh = now.filter((e) => !recorded.has(e.id));
  if (fresh.length === 0) return { fresh, keep: null, stale: [] };
  const keep = now.reduce((a, b) => (newer(b, a) ? b : a));
  return { fresh, keep, stale: now.filter((e) => e.id !== keep.id) };
}

// Whether `a` was created after `b`. The id decides a tie in the timestamps
// (or a timestamp missing), so that every job picks the same entry from the
// same list.
function newer(a, b) {
  const ta = Date.parse(a.created);
  const tb = Date.parse(b.created);
  if (Number.isNaN(ta) || Number.isNaN(tb) || ta === tb) return a.id > b.id;
  return ta > tb;
}

function env(name) {
  const value = process.env[name];
  if (!value) throw new Error(`${name} is not set`);
  return value;
}

function context() {
  const prefix = prefixFor(env('INPUT_SHARED-KEY'), env('RUNNER_OS'));
  return {
    api: `${process.env.GITHUB_API_URL || 'https://api.github.com'}/repos/${env('GITHUB_REPOSITORY')}/actions/caches`,
    token: env('INPUT_TOKEN'),
    ref: env('GITHUB_REF'),
    prefix,
  };
}

async function request(ctx, url, method) {
  const res = await fetch(url, {
    method,
    // A hung call must not hold the job until its timeout: it warns instead.
    signal: AbortSignal.timeout(60_000),
    headers: {
      authorization: `Bearer ${ctx.token}`,
      accept: 'application/vnd.github+json',
      'x-github-api-version': '2022-11-28',
    },
  });
  if (!res.ok) throw new Error(`${method} ${url}: HTTP ${res.status} ${await res.text()}`);
  return method === 'GET' ? res.json() : null;
}

// This ref's entries of the family, as `{id, key, size, created}`.
async function list(ctx) {
  const out = [];
  for (let page = 1; ; page++) {
    const q = new URLSearchParams({ ref: ctx.ref, key: ctx.prefix, per_page: '100', page: String(page) });
    const body = await request(ctx, `${ctx.api}?${q}`, 'GET');
    for (const e of body.actions_caches) {
      if (inFamily(e, ctx.prefix, ctx.ref)) out.push({ id: e.id, key: e.key, size: e.size_in_bytes, created: e.created_at });
    }
    if (body.actions_caches.length < 100) return out;
  }
}

async function remove(ctx, entry) {
  await request(ctx, `${ctx.api}/${entry.id}`, 'DELETE');
}

// The runner's state file: what main.js writes, post.js reads as `STATE_<name>`.
function saveState(name, value) {
  fs.appendFileSync(env('GITHUB_STATE'), `${name}=${value}\n`);
}

function warn(message) {
  console.log(`::warning::${message}`);
}

function mb(bytes) {
  return `${Math.round(bytes / 1e6)} MB`;
}

module.exports = { prefixFor, inFamily, decide, context, list, remove, saveState, warn, mb };
