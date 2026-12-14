import { afterAll, beforeAll, expect, test } from 'bun:test';
import { join } from 'node:path';
import { BrowserPage, freePort } from './lib/cdp';
import { startDevUi } from './lib/ui.ts';

let server: { close(): Promise<void> };
let page: BrowserPage;
const id = (name: string) => `[data-testid="${name}"]`;

async function capture(name: string) {
  await page.settleAnimations();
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
      : { width: 1440, height: 900, deviceScaleFactor: 1, mobile: false },
  );
}

async function gesture(selector: string, dx = 0, dy = 0) {
  const { x, y } = await page.evaluate<{ x: number; y: number }>(`(() => {
    const rect = document.querySelector('${selector}').getBoundingClientRect();
    return { x: Math.round(rect.left + rect.width * .55), y: Math.round(rect.top + rect.height * .45) };
  })()`);
  const mouse = (type: string, x: number, y: number, buttons: number) =>
    page.send('Input.dispatchMouseEvent', { type, x, y, button: 'left', buttons, clickCount: 1 });
  await mouse('mousePressed', x, y, 1);
  if (dx || dy) {
    await mouse('mouseMoved', x + dx / 2, y + dy / 2, 1);
    await mouse('mouseMoved', x + dx, y + dy, 1);
  }
  await mouse('mouseReleased', x + dx, y + dy, 0);
}

async function exerciseCanvas() {
  const transform = "document.querySelector('.canvas-world').style.transform";
  const shield = '[data-frame-id="desktop"] .shield';
  const tools = '[role=toolbar].tools button';
  await gesture('[data-frame-id="mobile"] .shield');
  await page.waitFor(`document.querySelector('[data-frame-id="mobile"].selected')`);
  await page.click(tools + ':nth-child(2)');
  const before = await page.evaluate(transform);
  await gesture(shield, 36, 12);
  await page.waitFor(`${transform} !== '${before}'`);
  const pct = "document.querySelector('.zoom-bar .zpct').textContent";
  const zoom = await page.evaluate(pct);
  await page.click('.zoom-bar button:nth-child(3)');
  await page.waitFor(`${pct} !== '${zoom}'`);
  await gesture(id('design-minimap') + ' svg', 7, 4);
  await page.click('.zoom-bar button:nth-of-type(4)');
  await page.waitFor(`${pct} === '${zoom}'`);
  await page.click(id('design-tool-pin'));
  await gesture(shield);
  const form = id('design-pin-form');
  await page.waitFor(`document.querySelector('${form} input')`);
  await page.click(form + ' button[type=button]');
  await page.click(tools + ':nth-child(5)');
  await gesture(shield, 46, 22);
  await page.waitFor(`document.querySelector('.stroke-line.active') && document.querySelector('${form} input')`);
  await page.click(form + ' button[type=button]');
  await page.click(id('design-tool-edit'));
  await page.waitFor(`!document.querySelector('${shield}')`);
  await gesture('[data-frame-id="desktop"] iframe');
  await page.waitFor(`document.querySelector('${id('design-inspector')} .el-sel')?.textContent`);
  await capture('design-inspector-desktop.png');
  await page.click(id('design-tool-select'));
}

beforeAll(async () => {
  const port = await freePort();
  server = await startDevUi(port);
  page = await BrowserPage.launch({
    url: `http://127.0.0.1:${port}/?fake=1&open=recent&contactNotice=0`,
    windowSize: { width: 1440, height: 900 },
    experiments: ['design'],
  });
  await page.waitFor(`document.querySelector('${id('timeline')}')`);
  await onStore(`await store.open('t-trace');`);
  await page.waitFor(`document.querySelector('${id('panel-toggle')}')`);
}, 90_000);

afterAll(async () => {
  await page?.close();
  await server?.close();
}, 30_000);

test('design canvas renders seeded artboards on desktop and switches to carousel on phone', async () => {
  await onStore(`store.panel.closeAll(); (await import('/src/lib/right-panel.svelte.ts')).rightPanel.width = 880;`);
  await page.click(id('panel-toggle'));
  await page.waitFor(`document.querySelector('${id('launch-design')}')`);
  await page.click(id('launch-design'));
  await page.waitFor(`document.querySelectorAll('${id('design-artboard')}').length === 2`);
  await page.waitFor(`document.querySelector('${id('design-minimap')}') !== null`);
  // Let camera fit-all settle and iframes paint.
  await new Promise((r) => setTimeout(r, 400));
  await page.click(id('panel-maximize'));
  await page.waitFor(`document.querySelector('${id('design-canvas')}').clientWidth > 700`);
  await capture('design-desktop.png');
  expect(await page.evaluate('document.documentElement.scrollWidth <= innerWidth')).toBe(true);

  await exerciseCanvas();

  // Open import modal and capture
  await page.click(id('design-import-btn'));
  await page.waitFor(`document.querySelector('${id('design-import-dialog')}') !== null`);
  await capture('design-import-desktop.png');
  await page.evaluate(`document.querySelector('${id('design-import-dialog')} .close-btn')?.click()`);
  await page.waitFor(`document.querySelector('${id('design-import-dialog')}') === null`);

  await page.click(id('panel-maximize'));
  await page.waitFor(`document.querySelector('${id('composer-send')}')`);
  const tabs = `${id('design-inspector')} [role=tab]`;
  if (!await page.evaluate(`!!document.querySelector('${tabs}')`)) await page.click(id('design-inspector-toggle'));
  await page.click(`${tabs}:nth-child(3)`);
  await page.click(id('design-send-pins'));
  await page.click(id('design-send-pins'));
  await page.waitFor(`document.querySelectorAll('${id('composer-design-pin')}').length === 1`);
  await page.click(id('composer-design-pin-open'));
  await page.waitFor(`document.querySelector('${id('composer-pin-preview')}')`);
  await capture('design-preview.png');
  await page.click(id('composer-pin-close'));
  await page.click(id('composer-design-pin-remove'));
  await page.waitFor(`!document.querySelector('${id('composer-design-pin')}')`);
  await page.click(id('design-send-pins'));
  await page.waitFor(`document.querySelector('${id('composer-send')}')?.disabled === false`);
  await page.click(id('composer-send'));
  await page.waitFor(`document.querySelector('${id('design-pin-part')}')`);
  await capture('design-sent.png');
  await onStore('store.panel.closeAll();');
  await page.click(id('design-pin-part'));
  await page.waitFor(`document.querySelector('${id('design-artboard')}')`);
  await page.evaluate(`window.__boiteTest.setLocaleSetting('fr')`);
  await page.waitFor(`document.querySelector('${id('design-tool-pin')}').title === 'Poser une épingle (P)'`);
  await capture('design-desktop-fr.png');
  // Phone width -> carousel
  await phone(true);
  await page.waitFor(`document.querySelector('${id('design-carousel')}') !== null`);
  await new Promise((r) => setTimeout(r, 300));
  await capture('design-phone-fr.png');
  await page.send('Emulation.setTouchEmulationEnabled', { enabled: true });
  for (const [type, x] of [['touchStart', 285], ['touchMove', 95], ['touchEnd', 0]] as const) {
    await page.send('Input.dispatchTouchEvent', { type, touchPoints: x ? [{ x, y: 310 }] : [] });
  }
  await page.waitFor(`document.querySelector('${id('design-carousel')} iframe')?.title === 'Mobile Review'`);
  await page.evaluate(`window.__boiteTest.setLocaleSetting('en')`);
  await capture('design-phone.png');
  expect(await page.evaluate('document.documentElement.scrollWidth <= innerWidth')).toBe(true);

  await phone(false);
  await onStore(`store.panel.closeAll();`);
}, 60_000);
