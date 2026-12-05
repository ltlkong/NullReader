// A session's localStorage, put into each document of the main frame that
// belongs to one of its origins, before the document's own scripts (in the
// engine's isolated world, which shares the document's storage). An entry
// the document already holds (an earlier document of the step set it) is
// left as it is. What it could not set it keeps in `__nrLocalStorage`, which the
// engine reads back.
((all) => {
  if (window !== window.top) return;
  const report = { failed: [] };
  globalThis.__nrLocalStorage = report;
  const mine = Object.hasOwn(all, location.origin) ? all[location.origin] : null;
  if (!mine) return;
  let storage;
  try {
    storage = window.localStorage;
  } catch (e) {
    report.failed.push({ key: null, why: String(e) });
    return;
  }
  for (const [key, value] of Object.entries(mine)) {
    try {
      if (storage.getItem(key) === null) storage.setItem(key, value);
      if (storage.getItem(key) === null) report.failed.push({ key, why: 'not kept' });
    } catch (e) {
      report.failed.push({ key, why: String(e) });
    }
  }
})
