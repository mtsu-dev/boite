import { afterAll, beforeAll, expect, test } from 'bun:test';
import { join } from 'node:path';
import { BrowserPage, freePort } from './lib/cdp';
import { openSteps } from './lib/steps.ts';
import { startUi } from './lib/ui.ts';

// A finished reasoning step reaches the page as its title and first words; the
// rest loads on open. The fake seeds `t-reasoning` behind `&reasoning=1`.
let server: { close(): Promise<void> };
let page: BrowserPage;
const PHONE = { width: 390, height: 844, deviceScaleFactor: 1, mobile: true };
const DESKTOP = { width: 1300, height: 850, deviceScaleFactor: 1, mobile: false };
const LAST_LINE = 'An odd count means the closing one is gone.';

beforeAll(async () => {
  const port = await freePort();
  server = await startUi(port);
  // The contact request loads independently and could arrive after the capture dismissed the other notices.
  page = await BrowserPage.launch({ url: `http://127.0.0.1:${port}/?fake=1&reasoning=1&contactNotice=0`, windowSize: { width: 1300, height: 850 } });
  await page.waitFor(`globalThis.__boiteTest?.workspace?.active?.client`);
}, 90000);
afterAll(async () => { await page?.close(); await server?.close(); }, 30_000);

// The seed's notices say nothing of reasoning; a phone layout mounts its own copy.
const notices = `[...document.querySelectorAll('.toast-slot .dismiss, .notify-corner .dismiss')]`;
async function capture(name: string) {
  await page.evaluate(`(() => { for (const button of ${notices}) button.click(); const step = document.querySelector('[data-testid="thinking-part"]'); step.style.scrollMarginTop = '80px'; step.scrollIntoView({ block: 'start' }); return null; })()`);
  await page.waitFor(`${notices}.length === 0`);
  await page.settleAnimations();
  await page.screenshot(join(import.meta.dir, '.artifacts', name + '.png'));
}

/** Opens the seeded thread afresh, with messages.thinking held until `__release()`. */
async function openHeld() {
  await page.evaluate(`(async () => {
    const store = globalThis.__boiteTest.workspace.active;
    const client = store.client;
    const call = client.__call ?? client.call.bind(client);
    client.__call = call;
    let release;
    globalThis.__held = new Promise(resolve => { release = resolve; });
    globalThis.__release = () => release();
    client.call = async (method, params) => {
      if (method === 'messages.thinking') await globalThis.__held;
      return call(method, params);
    };
    await store.open('t-reasoning');
  })()`);
  await page.waitFor(`globalThis.__boiteTest.workspace.active.openThread?.id === 't-reasoning'`);
  await openSteps(page);
  await page.waitFor(`document.querySelector('[data-testid="thinking-label"]')`);
}

const labels = `[...document.querySelectorAll('[data-testid="thinking-label"]')].map(label => label.textContent)`;
const deferredParts = `globalThis.__boiteTest.workspace.active.openThread.messages.flatMap(m => m.parts).filter(p => p.type === 'thinking' && p.textDeferred).length`;

async function walk(width: 'desktop' | 'phone') {
  await openHeld();
  // The long step is labelled from its whole text; the short one came whole.
  expect(await page.evaluate(labels)).toEqual(['Checking the fence', 'Only the HTML path needs the trim']);
  expect(await page.evaluate(deferredParts)).toBe(1);
  await capture(`reasoning-folded-${width}`);
  await page.click('[data-testid="thinking-toggle"]');
  await page.waitFor(`document.querySelector('[data-testid="thinking-loading"]')`);
  expect(await page.evaluate(`document.querySelector('[data-testid="thinking-loading"]').textContent`)).toBe('Loading the rest of the reasoning');
  await capture(`reasoning-loading-${width}`);
  await page.evaluate(`globalThis.__release()`);
  await page.waitFor(`document.querySelector('[data-testid="thinking-text"]')?.textContent.includes(${JSON.stringify(LAST_LINE)})`);
  expect(await page.evaluate(`document.querySelector('[data-testid="thinking-loading"]') === null`)).toBe(true);
  expect(await page.evaluate(deferredParts)).toBe(0);
  expect(await page.evaluate(labels)).toEqual(['Checking the fence', 'Only the HTML path needs the trim']);
  await capture(`reasoning-open-${width}`);
}

test('a deferred reasoning step shows its title folded and loads its text on open, desktop and phone', async () => {
  await walk('desktop');
  // Leave the thread so the phone pass reads a fresh page with previews again.
  await page.evaluate(`globalThis.__boiteTest.workspace.active.close?.()`);
  await page.send('Emulation.setDeviceMetricsOverride', PHONE);
  await page.send('Emulation.setTouchEmulationEnabled', { enabled: true });
  await page.reload();
  await page.waitFor(`globalThis.__boiteTest?.workspace?.active?.client`);
  await walk('phone');
  await page.send('Emulation.setDeviceMetricsOverride', DESKTOP);
  await page.send('Emulation.setTouchEmulationEnabled', { enabled: false });
}, 90000);
