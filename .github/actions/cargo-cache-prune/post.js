'use strict';
// Post step, after rust-cache's post step has saved (post steps run in the
// reverse order of their main steps): once an entry main.js did not record
// exists, delete every entry of the family on the ref but the newest
// (action.yml, `decide` in prune.js).

const p = require('./prune.js');

(async () => {
  const recorded = process.env.STATE_before;
  if (!recorded) {
    console.log('the main step recorded no entries (its warning says why); none deleted');
    return;
  }
  try {
    const ctx = p.context();
    const { fresh, keep, stale } = p.decide(JSON.parse(recorded), await p.list(ctx));
    if (fresh.length === 0) {
      console.log(`no entry under ${ctx.prefix} on ${ctx.ref} was saved since the job started; none deleted`);
      return;
    }
    for (const e of fresh) console.log(`saved since the job started: ${e.key} on ${ctx.ref} (${p.mb(e.size)})`);
    console.log(`kept ${keep.key} on ${ctx.ref} (${p.mb(keep.size)}), the newest`);
    if (stale.length === 0) console.log('no superseded entry to delete');
    for (const e of stale) {
      try {
        await p.remove(ctx, e);
        console.log(`deleted ${e.key} on ${ctx.ref} (${p.mb(e.size)})`);
      } catch (err) {
        p.warn(`could not delete the cargo cache ${e.key} on ${ctx.ref}: ${err.message}`);
      }
    }
  } catch (err) {
    p.warn(`could not list the cargo caches; none deleted: ${err.message}`);
  }
})();
