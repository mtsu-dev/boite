/** What the benches of a cut read in the page: `bench/cuts.ts` in a browser, `bench/startup.ts --crash` in the desktop app. */
const id = (name: string) => `[data-testid="${name}"]`;

/** Everything the page is asked during one cut. `window.__cut` lives until the next one. */
export const WATCH = `(() => {
  const status = () => document.querySelector('${id('status-connection')}')?.dataset.state;
  const field = () => document.querySelector('${id('composer-input')}');
  const send = () => document.querySelector('${id('composer-send')}');
  const box = document.querySelector('${id('timeline')}').getBoundingClientRect();
  const read = [...document.querySelectorAll('${id('timeline')} [data-mid]')].find(node => node.getBoundingClientRect().bottom > box.top + 60);
  const at = read?.getBoundingClientRect().top ?? 0;
  const name = (node) => {
    const named = node.closest?.('[data-testid]');
    return (named?.dataset.testid ?? '?') + (named === node ? '' : ' ' + node.tagName.toLowerCase() + '.' + String(node.getAttribute?.('class') ?? '').split(' ').filter(c => !c.startsWith('svelte-'))[0]);
  };
  const cut = window.__cut = { from: performance.now(), changes: 0, said: [], ready: null, lost: null, live: null, seen: null, wanted: null, moved: 0, words: [], longest: 0, open: null };
  // The clock's own ticks are the page at rest, not the cut.
  const clock = (node) => !!node.closest?.('time, .elapsed, [data-ticks]');
  const note = (what) => { cut.changes += 1; if (cut.said.length < 200) cut.said.push(Math.round(performance.now() - cut.from) + ' ' + what); };
  const watcher = new MutationObserver((records) => {
    for (const record of records) {
      const node = record.target.nodeType === 1 ? record.target : record.target.parentElement;
      if (!node || clock(node)) continue;
      if (record.type === 'attributes') {
        const now = node.getAttribute(record.attributeName);
        if (now !== record.oldValue) note(name(node) + ' ' + record.attributeName + ': ' + String(record.oldValue).slice(0, 60) + ' > ' + String(now).slice(0, 60));
      } else if (record.type === 'characterData') { if (record.target.data !== record.oldValue) note(name(node) + ' text: ' + record.target.data.slice(0, 80)); }
      else {
        for (const one of record.addedNodes) if (one.nodeType === 1 || one.data?.trim()) note(name(node) + ' + ' + (one.dataset?.testid ?? '') + ' ' + (one.textContent ?? '').trim().slice(0, 80));
        for (const one of record.removedNodes) if (one.nodeType === 1 || one.data?.trim()) note(name(node) + ' - ' + (one.dataset?.testid ?? '') + ' ' + (one.textContent ?? '').trim().slice(0, 80));
      }
    }
  });
  watcher.observe(document.body, { subtree: true, childList: true, characterData: true, characterDataOldValue: true, attributes: true, attributeOldValue: true });
  const long = new PerformanceObserver((list) => { for (const entry of list.getEntries()) cut.longest = Math.max(cut.longest, Math.round(entry.duration)); });
  long.observe({ entryTypes: ['longtask'] });
  cut.stop = () => { watcher.disconnect(); long.disconnect(); cut.stopped = true; };
  const frame = () => {
    if (cut.stopped) return;
    const now = performance.now(), state = status();
    if (state !== 'ready') { cut.lost ??= now; cut.ready = null; cut.live = null; }
    else if (cut.lost !== null) {
      cut.ready ??= now;
      if (send() && !send().disabled && field()?.value) cut.live ??= now;
    }
    if (cut.seen === null && cut.wanted && [...document.querySelectorAll('${id('timeline')} [data-mid]')].some(node => node.textContent.includes(cut.wanted))) cut.seen = now;
    if (read?.isConnected) cut.moved = Math.max(cut.moved, Math.round(Math.abs(read.getBoundingClientRect().top - at)));
    else if (read) cut.moved = 9999;
    requestAnimationFrame(frame);
  };
  requestAnimationFrame(frame);
  return read?.dataset.mid ?? null;
})()`;

export interface Cut {
  changes: number; said: string[]; lost: number | null; ready: number | null; live: number | null; seen: number | null; moved: number; longest: number;
}
