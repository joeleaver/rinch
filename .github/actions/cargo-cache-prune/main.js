'use strict';
// Main step, before rust-cache restores: record this ref's entries of the
// family, for post.js to delete once a newer one exists (action.yml).

const p = require('./prune.js');

(async () => {
  try {
    const ctx = p.context();
    const before = await p.list(ctx);
    p.saveState('before', JSON.stringify(before));
    if (before.length === 0) {
      console.log(`no entry under ${ctx.prefix} on ${ctx.ref} yet`);
    }
    for (const e of before) console.log(`recorded ${e.key} on ${ctx.ref} (${p.mb(e.size)})`);
  } catch (err) {
    // No record: the post step then deletes nothing.
    p.warn(`could not list the cargo caches; none will be deleted: ${err.message}`);
  }
})();
