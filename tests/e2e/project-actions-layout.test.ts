import { afterAll, beforeAll, expect, test } from 'bun:test';
import { join } from 'node:path';
import { BrowserPage, freePort } from './lib/cdp.ts';
import { startUi } from './lib/ui.ts';

let server: { close(): Promise<void> };
let page: BrowserPage;
let url: string;
const captures = process.env.BOITE_E2E_CAPTURE_DIR ?? join(import.meta.dir, '.artifacts');
const id = (name: string) => `[data-testid="${name}"]`;
async function settled() {
  await page.evaluate(`Promise.all([document.fonts.ready, ...document.getAnimations().filter(a => a.effect?.getTiming().iterations !== Infinity).map(a => a.finished.catch(() => {}))])`);
}
beforeAll(async () => {
  const port = await freePort();
  server = await startUi(port);
  url = `http://127.0.0.1:${port}/?fake=1&open=recent&machines=1`;
  page = await BrowserPage.launch({ url, experiments: ['resident-agents'], windowSize: { width: 1440, height: 900 } });
  await page.waitFor(`document.querySelectorAll('${id('project')}').length === 4`);
}, 60000);
afterAll(async () => { await page?.close(); await server?.close(); });

test('the project card reveals its quick action and creates a draft on the owning machine', async () => {
  await settled();
  const card = `${id('project')}[data-machine-id="http://builder.test"][data-project-id="p-notes"]`;
  expect(await page.evaluate(`getComputedStyle(document.querySelector('${card} ${id('project-new-thread')}')).opacity`)).toBe('0');
  const point = await page.evaluate<{ x: number; y: number }>(`(() => { const r = document.querySelector('${card}').getBoundingClientRect(); return { x: r.x + 15, y: r.bottom - 10 }; })()`);
  await page.send('Input.dispatchMouseEvent', { type: 'mouseMoved', ...point });
  await page.waitFor(`getComputedStyle(document.querySelector('${card} ${id('project-new-thread')}')).opacity === '1'`);
  await page.screenshot(join(captures, 'project-plus-desktop.png'));
  await page.click(`${card} ${id('project-new-thread')}`);
  await page.waitFor(`globalThis.__boiteTest.workspace.active.machineId === 'http://builder.test' && globalThis.__boiteTest.workspace.active.draft?.projectId === 'p-notes'`);
  expect(await page.evaluate(`document.querySelector('${card} ${id('project-row')}').getAttribute('aria-expanded')`)).toBe('true');
});

test('sidebar folding and reopening move the chat continuously without compressing the project list', async () => {
  await page.navigate(url);
  await page.waitFor(`document.querySelector('${id('sidebar')}')`);
  await settled();
  const sample = async (collapsed: boolean) => page.evaluate<{ width: number; content: number; x: number }[]>(`new Promise(resolve => {
    const rows = [], sidebar = document.querySelector('${id('sidebar')}'), content = sidebar.querySelector('.sidebar-content'), main = document.querySelector('.body > main');
    const start = performance.now();
    function tick() { rows.push({ width: sidebar.getBoundingClientRect().width, content: content.getBoundingClientRect().width, x: main.getBoundingClientRect().x }); if (performance.now() - start < 500) requestAnimationFrame(tick); else resolve(rows); }
    tick(); globalThis.__boiteTest.workspace.active.sidebarCollapsed = ${collapsed};
  })`);
  const close = await sample(true);
  const width = close[0]!.width;
  expect(close.at(-1)!.width).toBe(0);
  expect(close.some(r => r.width > 1 && r.width < width - 1)).toBe(true);
  expect(close.every(r => r.content === width)).toBe(true);
  expect(close.at(-1)!.x).toBe(8);
  await page.screenshot(join(captures, 'sidebar-collapsed.png'));
  const open = await sample(false);
  expect(open.at(-1)!.width).toBe(width);
  expect(open.some(r => r.width > 1 && r.width < width - 1)).toBe(true);
  expect(open.at(-1)!.x).toBe(close[0]!.x);
  await page.evaluate(`document.documentElement.dataset.motion = 'reduced'; globalThis.__boiteTest.workspace.active.sidebarCollapsed = true`);
  await page.waitFor(`document.querySelector('${id('sidebar')}').getBoundingClientRect().width === 0`);
  await page.evaluate(`globalThis.__boiteTest.workspace.active.sidebarCollapsed = false; delete document.documentElement.dataset.motion`);
});

test('Agents shares the chat frame after resizing and stays usable on a phone', async () => {
  await page.evaluate(`globalThis.__boiteTest.workspace.active.setSidebarWidth(368)`);
  await settled();
  const chat = await page.evaluate<{ x: number; y: number; width: number; height: number }>(`document.querySelector('.body > main').getBoundingClientRect().toJSON()`);
  await page.click(id('nav-agents'));
  await page.waitFor(`document.querySelector('${id('agents-empty')}')`);
  await settled();
  const agents = await page.evaluate<typeof chat>(`document.querySelector('.agents-main').getBoundingClientRect().toJSON()`);
  expect(agents.x).toBe(chat.x);
  expect(agents.y).toBe(chat.y);
  expect(agents.width).toBe(chat.width);
  expect(agents.height).toBe(chat.height);
  await page.screenshot(join(captures, 'agents-frame-desktop.png'));
  await page.send('Emulation.setDeviceMetricsOverride', { width: 390, height: 844, deviceScaleFactor: 1, mobile: true });
  await page.screenshot(join(captures, 'agents-frame-phone.png'));
  expect(await page.evaluate(`document.documentElement.scrollWidth <= innerWidth`)).toBe(true);
  await page.click(id('mobile-conversations'));
  await page.waitFor(`document.querySelector('${id('mobile-project-group')}')`);
  await settled();
  await page.screenshot(join(captures, 'project-plus-phone.png'));
  const card = `${id('mobile-project-group')}[data-machine-id="http://builder.test"][data-project-id="p-notes"]`;
  await page.click(`${card} ${id('project-new-thread')}`);
  await page.waitFor(`globalThis.__boiteTest.workspace.active.machineId === 'http://builder.test' && globalThis.__boiteTest.workspace.active.draft?.projectId === 'p-notes' && !document.querySelector('${id('mobile-list')}')`);
  expect(page.errors()).toEqual([]);
});
