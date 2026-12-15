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
// those listed now. The recorded ones go only if an entry that was not
// recorded now exists: that is the save this job (or a run beside it on the
// same ref) has just made. Otherwise nothing goes, whatever is listed, so the
// ref always keeps its newest entry.
function decide(before, now) {
  const recorded = new Set(before.map((e) => e.id));
  const fresh = now.filter((e) => !recorded.has(e.id));
  if (fresh.length === 0) return { fresh, stale: [] };
  const current = new Set(now.map((e) => e.id));
  return { fresh, stale: before.filter((e) => current.has(e.id)) };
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

// This ref's entries of the family, as `{id, key, size}`.
async function list(ctx) {
  const out = [];
  for (let page = 1; ; page++) {
    const q = new URLSearchParams({ ref: ctx.ref, key: ctx.prefix, per_page: '100', page: String(page) });
    const body = await request(ctx, `${ctx.api}?${q}`, 'GET');
    for (const e of body.actions_caches) {
      if (inFamily(e, ctx.prefix, ctx.ref)) out.push({ id: e.id, key: e.key, size: e.size_in_bytes });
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
