import { afterAll, beforeAll, expect, test } from 'bun:test';
import { join } from 'node:path';
import { BrowserPage, freePort } from './lib/cdp.ts';
import { startUi } from './lib/ui.ts';

let server: { close(): Promise<void> };
let page: BrowserPage;
const id = (name: string) => `[data-testid="${name}"]`;

beforeAll(async () => {
  const port = await freePort();
  server = await startUi(port);
  page = await BrowserPage.launch({ url: `http://127.0.0.1:${port}/?fake=1&machines=1&agents=1&contactNotice=0`, windowSize: { width: 1440, height: 1000 } });
}, 60_000);

afterAll(async () => { await page?.close(); await server?.close(); }, 30_000);

test('a mochi\'s settings hold no project picker on desktop and phone: it reaches every active project, drafts aside', async () => {
  await page.waitFor(`window.__boiteTest?.workspace.machines.length === 2 && window.__boiteTest.workspace.primary.group?.cores.length === 2`);
  await page.evaluate(`(async () => {
    window.__boiteTest.setTheme('dark');
    const w = window.__boiteTest.workspace;
    const host = w.machines.find(m => m.store === w.primary);
    const snapshot = await host.store.client.call('agents.snapshot', {});
    const bot = snapshot.profiles.find(p => p.name === 'Mira');
    window.__projectBot = bot.id;
    w.showAgents(host.store, bot.id, 'settings');
  })()`);
  await page.waitFor(`document.querySelector('${id('agent-runtime')}')`);
  const saved = `(async () => {
    const snapshot = await window.__boiteTest.workspace.primary.client.call('agents.snapshot', {});
    return snapshot.profiles.find(p => p.id === window.__projectBot).projectIds ?? [];
  })()`;
  expect(await page.evaluate<string[]>(saved)).toEqual([]);
  for (const width of [1440, 390]) {
    if (width === 390) await page.send('Emulation.setDeviceMetricsOverride', { width: 390, height: 844, deviceScaleFactor: 1, mobile: true });
    await page.settleAnimations();
    expect(await page.evaluate(`document.querySelectorAll('[data-testid^="agent-project"], [data-testid="agent-event-wakes"]').length`)).toBe(0);
    expect(await page.evaluate('document.documentElement.scrollWidth <= innerWidth')).toBe(true);
    await page.screenshot(join(import.meta.dir, '.artifacts', width === 390 ? 'bot-projects-phone.png' : 'bot-projects-desktop.png'));
  }
}, 30_000);
