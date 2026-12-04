import { afterAll, beforeAll, expect, test } from 'bun:test';
import { join } from 'node:path';
import { BrowserPage, freePort } from './lib/cdp.ts';
import { startUi } from './lib/ui.ts';
import { openSidebarBot } from './lib/bots.ts';

let server: { close(): Promise<void> };
let page: BrowserPage;
const id = (name: string) => `[data-testid="${name}"]`;
const visible = (name: string, within = '') => `document.querySelector('${within} ${id(name)}')?.checkVisibility()`;
const capture = async (name: string) => {
  await page.settleAnimations();
  await page.screenshot(join(import.meta.dir, '.artifacts', `bot-desk-${name}.png`));
};

beforeAll(async () => {
  const port = await freePort();
  server = await startUi(port);
  page = await BrowserPage.launch({ url: `http://127.0.0.1:${port}/?fake=1&agents=1`, windowSize: { width: 1440, height: 900 } });
  await page.waitFor(`window.__boiteTest?.workspace.active.connection === 'ready'`);
  const agentId = await page.evaluate<string>(`(async () => {
    window.__boiteTest.setTheme('dark');
    const store = window.__boiteTest.workspace.active;
    return (await store.client.call('agents.snapshot', {})).profiles.find(p => p.name === 'Nova').id;
  })()`);
  await openSidebarBot(page, agentId, 30_000);
  await page.waitFor(`document.querySelector('${id('mochi-tab-activity')}')`);
}, 120_000);
afterAll(async () => { await page?.close(); await server?.close(); }, 60_000);

/**
 * Shows the mochi's panel on `tab`: on a desktop, the icon of the conversation's
 * head for it; on a phone, the panels' door, then the panel's own tab.
 */
async function showTab(tab: 'activity' | 'card', phone: boolean) {
  if (phone) {
    const door = id('agent-desk-toggle');
    // A first visit may open the desk before its lazy panel mounts: the door already says so, and a click would close it.
    if (await page.evaluate(`document.querySelector('${door}')?.getAttribute('aria-pressed') === 'false'`)) await page.click(door);
    const button = `${id('mochi-panel-tab')}[data-tab="${tab}"]`;
    await page.waitFor(`document.querySelector('${button}')?.checkVisibility()`);
    await page.click(button);
    await page.waitFor(`document.querySelector('${button}').getAttribute('aria-selected') === 'true'`);
  } else {
    const button = id(`mochi-tab-${tab}`);
    if (await page.evaluate(`document.querySelector('${button}').getAttribute('aria-pressed') !== 'true'`)) await page.click(button);
    await page.waitFor(`document.querySelector('${button}').getAttribute('aria-pressed') === 'true'`);
  }
  await page.waitFor(`${visible('agent-desk')} && document.querySelector('${id('mochi-panel-body')}')?.dataset.tab === '${tab}'`);
  await page.settleAnimations();
}

test("the mochi's panel shows its Activity and its Info in tabs, without overflowing on desktop or phone", async () => {
  for (const width of [1440, 390]) {
    const phone = width === 390;
    await page.send('Emulation.setDeviceMetricsOverride', { width, height: 900, deviceScaleFactor: 1, mobile: phone });
    await page.waitFor(`innerWidth === ${width} && document.querySelector('${id(phone ? 'agent-desk-toggle' : 'mochi-tab-card')}')`);
    await page.settleAnimations();
    for (const tab of ['card', 'activity'] as const) {
      await showTab(tab, phone);
      // A desktop's conversation head holds the tabs as three icons; a phone's panel draws them itself.
      expect(await page.evaluate(`!!document.querySelector('${id('agent-desk')} [role=tablist]')`)).toBe(phone);
      // Info: who it is, then its routines and memory. Activity: what it does now, its steps folded under it, then
      // the threads it handles.
      const parts = tab === 'card' ? ['desk-ident', 'desk-schedule', 'desk-memory'] : ['desk-now', 'desk-work', 'bot-handling'];
      for (const part of parts) expect(await page.evaluate(visible(part, id('agent-desk')))).toBe(true);
      if (tab === 'activity') expect(await page.evaluate(visible('desk-steps'))).toBe(false);
      await capture(`${tab}-${width}`);
      // The panel and every card stay inside it, including their text. The cards are flat sections: a row's hover
      // ground and a head's icon bleed past a card's text edge on purpose (one inset for the panel), so each card's
      // box is measured against the panel's, and its titles, notes and Now line must not overflow.
      const layout = await page.evaluate<{ inside: boolean; overflow: number; cards: number[] }>(`(() => {
        const desk = document.querySelector('${id('agent-desk')}');
        const box = desk.getBoundingClientRect();
        const left = box.left + desk.clientLeft, right = left + desk.clientWidth;
        const past = card => { const r = card.getBoundingClientRect();
          return Math.max(r.right - right, left - r.left, ...[...card.querySelectorAll('.desk-card-title, .desk-notes li, .desk-now-line')].map(node => node.scrollWidth - node.clientWidth)); };
        return { inside: box.width > 0 && box.left >= 0 && box.right <= innerWidth + 1,
          overflow: desk.scrollWidth - desk.clientWidth,
          cards: [...desk.querySelectorAll('.desk-card')].map(card => Math.ceil(past(card))) };
      })()`);
      expect(layout.inside).toBe(true);
      expect(layout.overflow).toBeLessThanOrEqual(0);
      expect(layout.cards.length).toBeGreaterThan(1);
      expect(layout.cards.filter(overflow => overflow > 0)).toEqual([]);
    }
    // The steps of the running turn unfold under Now.
    await page.click(`${id('desk-activity')} > summary`);
    await page.waitFor(visible('desk-steps'));
    await capture(`activity-steps-${width}`);
    await page.click(`${id('desk-activity')} > summary`);
    await page.waitFor(`!(${visible('desk-steps')})`);
  }
}, 60_000);
