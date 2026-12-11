import { afterAll, beforeAll, expect, test } from 'bun:test';
import { join } from 'node:path';
import { BrowserPage, freePort } from './lib/cdp';
import { startDevUi } from './lib/ui.ts';

let server: { close(): Promise<void> };
let page: BrowserPage;
const id = (name: string) => `[data-testid="${name}"]`;

async function capture(name: string) {
  await page.evaluate(
    `Promise.all([document.fonts.ready, ...document.getAnimations().filter(a => a.effect?.getTiming().iterations !== Infinity).map(a => a.finished.catch(() => {}))])`,
  );
  await page.screenshot(join(import.meta.dir, '.artifacts', name));
}

async function onStore(code: string) {
  await page.evaluate(`import('/src/lib/store.svelte.ts').then(async ({ store }) => { ${code} })`);
}

async function phone(on: boolean) {
  await page.send(
    'Emulation.setDeviceMetricsOverride',
    on
      ? { width: 390, height: 844, deviceScaleFactor: 1, mobile: true }
      : { width: 1360, height: 820, deviceScaleFactor: 1, mobile: false },
  );
}

beforeAll(async () => {
  const port = await freePort();
  server = await startDevUi(port);
  page = await BrowserPage.launch({
    url: `http://127.0.0.1:${port}/?fake=1&open=recent&long=1`,
    windowSize: { width: 1360, height: 820 },
  });
  await page.waitFor(`document.querySelector('${id('timeline')}')`);
  await onStore(`await store.open('t-trace');`);
  await page.waitFor(`document.querySelector('${id('panel-toggle')}')`);
}, 90_000);

afterAll(async () => {
  await page?.close();
  await server?.close();
}, 15_000);

test('design canvas renders seeded artboards on desktop and switches to carousel on phone', async () => {
  await onStore(`store.panel.closeAll(); store.panel.width = 780; store.panel.openDesign();`);
  await page.waitFor(`document.querySelectorAll('${id('design-artboard')}').length === 2`);
  await page.waitFor(`document.querySelector('${id('design-minimap')}') !== null`);
  // Let camera fit-all settle and iframes paint.
  await new Promise((r) => setTimeout(r, 400));
  await capture('design-desktop.png');
  expect(await page.evaluate('document.documentElement.scrollWidth <= innerWidth')).toBe(true);

  // Open import modal and capture
  await page.click(id('design-import-btn'));
  await page.waitFor(`document.querySelector('${id('design-import-dialog')}') !== null`);
  await capture('design-import-desktop.png');
  await page.evaluate(`document.querySelector('${id('design-import-dialog')} .close-btn')?.click()`);
  await page.waitFor(`document.querySelector('${id('design-import-dialog')}') === null`);

  // Phone width -> carousel
  await phone(true);
  await page.waitFor(`document.querySelector('${id('design-carousel')}') !== null`);
  await new Promise((r) => setTimeout(r, 300));
  await capture('design-phone.png');
  expect(await page.evaluate('document.documentElement.scrollWidth <= innerWidth')).toBe(true);

  await phone(false);
  await onStore(`store.panel.closeAll();`);
}, 60_000);
