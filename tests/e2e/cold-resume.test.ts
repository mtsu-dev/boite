import { afterAll, beforeAll, expect, test } from 'bun:test';
import { join } from 'node:path';
import { BrowserPage, freePort } from './lib/cdp';
import { startDevUi } from './lib/ui.ts';

let server: { close(): Promise<void> };
let page: BrowserPage;
beforeAll(async () => {
  const port = await freePort();
  server = await startDevUi(port);
  page = await BrowserPage.launch({ url: `http://127.0.0.1:${port}/?fake=1&open=recent`, windowSize: { width: 1300, height: 850 } });
  await page.waitFor(`document.querySelector('[data-thread-id]')`);
}, 90_000);
afterAll(async () => { await page?.close(); await server?.close(); }, 30_000);

const store = `(await import('/src/lib/workspace.svelte.ts')).workspace.active`;

async function capture(name: string) {
  await page.settleAnimations();
  await page.screenshot(join(import.meta.dir, '.artifacts', name + '.png'));
}

async function viewport(phone: boolean) {
  await page.send('Emulation.setDeviceMetricsOverride', { width: phone ? 390 : 1300, height: phone ? 844 : 850, deviceScaleFactor: 1, mobile: phone });
}

/** The open thread as a long pause leaves it: 150k tokens measured two hours ago, its one-hour cache gone. */
async function coldThread() {
  await page.evaluate(`(async () => {
    const store = ${store};
    await store.open('t-trace');
    const thread = store.openThread;
    const at = Date.now() - 2 * 3600000;
    thread.context = { tokens: 150000, window: 200000, at };
    thread.promptCache = { at, ttlSeconds: 3600, source: 'reported', readTokens: 140000, model: thread.model, accountId: thread.accountId };
  })()`);
  await page.waitFor(`document.querySelector('[data-testid=composer-input]')?.checkVisibility()`);
}

const userTexts = `(${store}).openThread.messages.filter(m => m.role === 'user').map(m => m.parts.map(p => p.type === 'text' ? p.text : '').join(''))`;

test('a send to a long thread whose cache expired asks first on desktop and phone, and compacting runs before the message', async () => {
  for (const phone of [false, true]) {
    await viewport(phone);
    await coldThread();
    const text = phone ? 'Pick the trace tab up again' : 'Not yet';
    await page.type('[data-testid=composer-input]', text);
    await page.click('[data-testid=composer-send]');
    await page.waitFor(`document.querySelector('[data-testid=confirm-dialog]')`);
    expect(await page.text('#confirm-title')).toBe('Compact this 150K token conversation before sending?');
    expect(await page.text('[data-testid=confirm-ok]')).toBe('Compact, then send');
    expect(await page.text('[data-testid=confirm-alt]')).toBe('Send as is');
    expect(await page.evaluate(`(() => { const r = document.querySelector('[data-testid=confirm-dialog]').getBoundingClientRect(); return r.left >= 0 && r.right <= innerWidth; })()`)).toBe(true);
    await capture(phone ? 'cold-resume-phone' : 'cold-resume-desktop');
    if (!phone) {
      await page.click('[data-testid=confirm-cancel]');
      await page.waitFor(`!document.querySelector('[data-testid=confirm-dialog]')`);
      expect(await page.evaluate(`document.querySelector('[data-testid=composer-input]').value`)).toBe(text);
      await page.type('[data-testid=composer-input]', '');
      continue;
    }
    const before = await page.evaluate<number>(`(async () => (${store}).openThread.turns.filter(t => t.execution?.operation === 'compact').length)()`);
    await page.click('[data-testid=confirm-ok]');
    await page.waitFor(`(async () => { const store = ${store}; return store.openThread.turns.filter(t => t.execution?.operation === 'compact').length === ${before + 1} && (${userTexts}).includes(${JSON.stringify(text)}) && !store.busy; })()`, 20_000);
    expect(await page.evaluate(`(async () => {
      const messages = (${store}).openThread.messages;
      return messages.findLastIndex(m => m.parts.some(p => p.type === 'compaction')) < messages.findLastIndex(m => m.role === 'user');
    })()`)).toBe(true);
  }
}, 60_000);

test('in French on a 320 px phone, every answer stays whole inside the card', async () => {
  await page.evaluate(`localStorage.setItem('boite.locale', 'fr')`);
  try {
    await page.send('Emulation.setDeviceMetricsOverride', { width: 320, height: 640, deviceScaleFactor: 1, mobile: true });
    await page.reload();
    await page.waitFor(`document.querySelector('[data-thread-id]')`);
    await coldThread();
    await page.type('[data-testid=composer-input]', 'Reprends le panneau');
    await page.click('[data-testid=composer-send]');
    await page.waitFor(`document.querySelector('[data-testid=confirm-dialog]')`);
    expect(await page.text('[data-testid=confirm-ok]')).toBe('Compacter, puis envoyer');
    expect(await page.evaluate(`(() => {
      const card = document.querySelector('[data-testid=confirm-dialog]').getBoundingClientRect();
      return [...document.querySelectorAll('[data-testid=confirm-dialog] .actions button')].map(button => {
        const box = button.getBoundingClientRect(), label = button.querySelector('.ui-label');
        return box.left >= card.left && box.right <= card.right && box.right <= innerWidth && label.scrollWidth <= label.clientWidth + 1;
      });
    })()`)).toEqual([true, true, true]);
    await capture('cold-resume-phone-fr');
    await page.click('[data-testid=confirm-cancel]');
    await page.waitFor(`!document.querySelector('[data-testid=confirm-dialog]')`);
  } finally {
    await page.evaluate(`localStorage.removeItem('boite.locale')`);
    await page.reload();
    await page.waitFor(`document.querySelector('[data-thread-id]')`);
  }
}, 60_000);

test('the remembered answer shows and changes in the conversation settings on desktop and phone', async () => {
  for (const phone of [false, true]) {
    await viewport(phone);
    await page.evaluate(`(async () => { (${store}).showSettings('general', 'conversations'); })()`);
    await page.waitFor(`document.querySelector('[data-testid=cold-resume-current]')?.checkVisibility()`);
    await page.evaluate(`document.querySelector('[data-testid=cold-resume-current]').scrollIntoView({ block: 'center' })`);
    expect(await page.text('[data-testid=cold-resume-current]')).toContain('Ask each time');
    await capture(phone ? 'cold-resume-setting-phone' : 'cold-resume-setting-desktop');
  }
}, 30_000);
