import { expect, test } from 'bun:test';
import { join } from 'node:path';
import { BrowserPage, freePort } from './lib/cdp.ts';
import { startDevUi } from './lib/ui.ts';

test('summary instructions keep their label above a full-width editor on desktop and phone', async () => {
  const port = await freePort();
  const server = await startDevUi(port);
  const page = await BrowserPage.launch({ url: `http://127.0.0.1:${port}/?fake=1&open=recent`, windowSize: { width: 1400, height: 1000 } });
  try {
    await page.waitFor('document.querySelector("[data-testid=nav-settings]")');
    await page.click('[data-testid=nav-settings]');
    await page.click('[data-testid=settings-tab-advanced]');
    for (const [width, height, mobile] of [[1400, 1000, false], [390, 844, true]] as const) {
      await page.send('Emulation.setDeviceMetricsOverride', { width, height, deviceScaleFactor: 1, mobile });
      // The phone's Advanced page carries the compaction card itself, with no row to open first.
      if (mobile) await page.waitFor('document.querySelector("[data-testid=mobile-settings-advanced] [data-testid=compaction-summary]")');
      await page.waitFor('document.querySelector("[data-testid=compaction-summary]")');
      await page.settleAnimations();
      const layout = await page.evaluate<{ labelAbove: boolean; fullWidth: boolean; fits: boolean }>(`(() => {
        const editor = document.querySelector('[data-testid=compaction-summary]');
        const box = editor.getBoundingClientRect();
        const label = document.querySelector('label[for="' + editor.id + '"]').getBoundingClientRect();
        const parent = editor.parentElement.getBoundingClientRect();
        return { labelAbove: label.bottom <= box.top, fullWidth: Math.abs(parent.width - box.width) <= 2, fits: document.documentElement.scrollWidth <= innerWidth };
      })()`);
      expect(layout).toEqual({ labelAbove: true, fullWidth: true, fits: true });
      await page.screenshot(join(import.meta.dir, '.artifacts', `compaction-summary-${mobile ? 'phone' : 'desktop'}-verified.png`));
    }
  } finally { await page.close(); await server.close(); }
}, 60_000);

test('the shortest cache sits beside the smallest context on desktop and phone, an hour by default', async () => {
  const port = await freePort();
  const server = await startDevUi(port);
  const page = await BrowserPage.launch({ url: `http://127.0.0.1:${port}/?fake=1&open=recent`, windowSize: { width: 1400, height: 1000 } });
  try {
    await page.waitFor('document.querySelector("[data-testid=nav-settings]")');
    await page.click('[data-testid=nav-settings]');
    await page.click('[data-testid=settings-tab-advanced]');
    for (const [width, height, mobile] of [[1400, 1000, false], [390, 844, true]] as const) {
      await page.send('Emulation.setDeviceMetricsOverride', { width, height, deviceScaleFactor: 1, mobile });
      await page.waitFor('document.querySelector("[data-testid=auto-compact-min-cache]")');
      await page.evaluate<null>('(() => { document.querySelector("[data-testid=auto-compact-floor]").scrollIntoView({ block: "center" }); return null; })()');
      await page.settleAnimations();
      const layout = await page.evaluate<{ after: boolean; picked: string[]; fits: boolean }>(`(() => {
        const floor = document.querySelector('[data-testid=auto-compact-floor]');
        const life = document.querySelector('[data-testid=auto-compact-min-cache]');
        const chips = [...life.querySelectorAll('button')];
        return {
          after: floor.nextElementSibling === life,
          picked: chips.filter(chip => chip.getAttribute('aria-pressed') === 'true').map(chip => chip.textContent),
          fits: chips.every(chip => chip.getBoundingClientRect().right <= life.getBoundingClientRect().right) && document.documentElement.scrollWidth <= innerWidth,
        };
      })()`);
      expect(layout).toEqual({ after: true, picked: ['1 h'], fits: true });
      await page.screenshot(join(import.meta.dir, '.artifacts', `auto-compact-min-cache-${mobile ? 'phone' : 'desktop'}.png`));
    }
  } finally { await page.close(); await server.close(); }
}, 60_000);
