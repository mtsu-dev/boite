import { afterAll, beforeAll, expect, test } from 'bun:test';
import { join } from 'node:path';
import { BrowserPage, freePort } from './lib/cdp.ts';
import { startUi } from './lib/ui.ts';

// The agent's browser runs on the machine of the conversation and every client
// watches it the same way: here the fake core's agent opens a page in the
// background, and the owner can reveal the panel when ready.
let server: { close(): Promise<void> };
let page: BrowserPage;
const id = (name: string) => `[data-testid="${name}"]`;
const artifacts = join(import.meta.dir, '.artifacts');
const store = 'globalThis.__boiteTest.workspace.active';

/** A phone reaches the agent browser through the header's Panels door, then the panel's own switcher. */
async function openPhoneBrowser(page: BrowserPage) {
  await page.click(id('panel-toggle'));
  await page.click(id('panel-add'));
  await page.click(`${id('panel-add-menu')} [data-value="agent-browser"]`);
}

async function capture(name: string) {
  await page.settleAnimations();
  await page.screenshot(join(artifacts, name));
}
/** What the agent's page says it received, through the agent's own snapshot. */
async function pageText(): Promise<string> {
  return page.evaluate<string>(`${store}.client.call('browser.command', { threadId: 't-trace', action: { kind: 'snapshot' } }).then(reply => reply.value.text)`);
}
/** A real pointer press and release in the middle of the shown frame. */
async function tapFrame() {
  const tapPoint = `(() => {
    const frame = document.querySelector('${id('remote-browser-frame')}');
    const button = frame?.closest('button');
    if (!button || button.disabled || frame.width <= 100) return null;
    const rect = frame.getBoundingClientRect();
    const x = rect.x + rect.width / 2;
    const y = rect.y + rect.height / 3;
    return button.contains(document.elementFromPoint(x, y)) ? { x, y } : null;
  })()`;
  // The bitmap can be ready before the panel accepts input at these coordinates.
  await page.waitFor(tapPoint);
  const at = await page.evaluate<{ x: number; y: number } | null>(tapPoint);
  if (!at) throw new Error('the browser frame moved out of reach before the tap');
  for (const type of ['mousePressed', 'mouseReleased'] as const) await page.send('Input.dispatchMouseEvent', { type, ...at, button: 'left', clickCount: 1 });
}
async function size(width: number, height: number) {
  await page.send('Emulation.setDeviceMetricsOverride', { width, height, deviceScaleFactor: 1, mobile: width < 720 });
}

beforeAll(async () => {
  const port = await freePort();
  server = await startUi(port);
  page = await BrowserPage.launch({ url: `http://127.0.0.1:${port}/?fake=1&open=recent&contactNotice=0`, windowSize: { width: 1280, height: 900 } });
  await size(1280, 900);
  await page.waitFor(`document.querySelector('[data-thread-id="t-trace"]')`);
  await page.click('[data-thread-id="t-trace"]');
  await page.waitFor(`${store}.openThread?.id === 't-trace'`);
}, 90_000);
afterAll(async () => { await page?.close(); await server?.close(); }, 30_000);

test('an agent page stays in the background until shown, and a tap reaches the page', async () => {
  await page.evaluate(`${store}.client.call('browser.command', { threadId: 't-trace', action: { kind: 'open', url: 'https://example.com/docs' } })`);
  await page.waitFor(`document.querySelector('${id('chat')} ${id('agent-browser-background')}')?.textContent.includes('example.com')`);
  expect(await page.evaluate(`document.querySelectorAll('${id('agent-browser-background')}').length`)).toBe(1);
  expect(await page.evaluate<number>(`document.querySelectorAll('${id('remote-browser-frame')}').length`)).toBe(0);
  await capture('agent-browser-background-desktop.png');

  await page.click(id('agent-browser-background'));
  await page.waitFor(`document.querySelector('${id('remote-browser-frame')}')?.width > 100`);
  expect(await page.evaluate<string>(`document.querySelector('${id('remote-browser-address')}').value`)).toBe('https://example.com/docs');
  await page.waitFor(`document.querySelector('${id('agent-browser-cookies')}').dataset.profile === 'default'`);
  await tapFrame();
  await page.waitFor(`${store}.client.call('browser.command', { threadId: 't-trace', action: { kind: 'snapshot' } }).then(reply => reply.value.text.includes('Taps: 1'))`);
  // The next frame draws the tap the page took.
  await Bun.sleep(1200);
  await capture('agent-browser-live-desktop.png');
  // The owner opens a tab from the strip, on a new tab page, and leaves it without opening anything.
  const loaded = `document.querySelector('${id('remote-browser-frame')}')?.width > 100`;
  for (const [width, height, name] of [[390, 844, 'phone'], [1280, 900, 'desktop']] as const) {
    await size(width, height);
    await page.click(id('agent-browser-new'));
    await page.waitFor(`document.activeElement === document.querySelector('${id('agent-browser-start-address')}')`);
    await capture(`agent-browser-new-tab-${name}.png`);
    await page.click(id('agent-browser-draft-close'));
    await page.waitFor(loaded);
  }
  // A page entered there opens as a tab of its own, live at once.
  await page.click(id('agent-browser-new'));
  await page.waitFor(`document.activeElement === document.querySelector('${id('agent-browser-start-address')}')`);
  await page.evaluate(`(() => { const field = document.querySelector('${id('agent-browser-start-address')}'); field.value = 'shop.example/cart'; field.dispatchEvent(new Event('input', { bubbles: true })); document.querySelector('${id('agent-browser-start')}').requestSubmit(); })()`);
  await page.waitFor(`document.querySelectorAll('${id('agent-browser-tab')}').length === 2 && document.querySelector('${id('remote-browser-address')}')?.value === 'https://shop.example/cart'`);
  await page.waitFor(loaded);
  // Its × closes it; the agent's page comes back.
  await page.evaluate(`document.querySelector('.tab.selected ${id('agent-browser-close')}').click()`);
  await page.waitFor(`document.querySelectorAll('${id('agent-browser-tab')}').length === 1 && document.querySelector('${id('remote-browser-address')}')?.value === 'https://example.com/docs'`);
  await page.waitFor(loaded);

  // Hide covers it again on this client; the phone width shows the same cover.
  await page.click(id('agent-browser-hide'));
  await page.waitFor(`document.querySelector('${id('agent-browser-cover')}')`);
  await size(390, 844);
  await page.waitFor(`document.querySelector('${id('agent-browser-show')}')?.getBoundingClientRect().width > 0`);
  await capture('agent-browser-cover-phone.png');
  await page.click(id('agent-browser-show'));
  await page.waitFor(`document.querySelector('${id('remote-browser-frame')}')?.width > 100`);
  await tapFrame();
  await page.waitFor(`${store}.client.call('browser.command', { threadId: 't-trace', action: { kind: 'snapshot' } }).then(reply => reply.value.text.includes('Taps: 2'))`);
  expect(await pageText()).toContain('Taps: 2');
  await Bun.sleep(1200);
  await capture('agent-browser-live-phone.png');
  await size(1280, 900);
}, 60_000);

test('a tap on a list of the page opens its options over the frame, and a pick reaches the page', async () => {
  const loaded = `document.querySelector('${id('remote-browser-frame')}')?.width > 100`;
  for (const [width, height, name, label] of [[1280, 900, 'desktop', 'Large'], [390, 844, 'phone', 'Medium']] as const) {
    await size(width, height);
    await page.waitFor(loaded);
    // The fake page's list spans 40..280 × 396..460 CSS pixels of a page drawn at half size.
    await page.waitFor(`(() => { const r = document.querySelector('${id('remote-browser-frame')}').getBoundingClientRect(); return r.width > 200; })()`);
    await Bun.sleep(800);
    const at = await page.evaluate<{ x: number; y: number }>(`(() => { const img = document.querySelector('${id('remote-browser-frame')}'), r = img.getBoundingClientRect(), scale = r.width / (img.width * 2); return { x: r.x + 100 * scale, y: r.y + 420 * scale }; })()`);
    for (const type of ['mousePressed', 'mouseReleased'] as const) await page.send('Input.dispatchMouseEvent', { type, ...at, button: 'left', clickCount: 1 });
    await page.waitFor(`document.querySelectorAll('${id('remote-browser-picker')} [role=option]').length === 4`);
    expect(await page.evaluate<string[]>(`[...document.querySelectorAll('${id('remote-browser-picker')} [role=option]')].map(row => row.textContent + (row.disabled ? ' (off)' : ''))`)).toEqual(['Small', 'Medium', 'Large', 'Huge (off)']);
    await capture(`agent-browser-select-${name}.png`);
    await page.evaluate(`[...document.querySelectorAll('${id('remote-browser-picker')} [role=option]')].find(row => row.textContent === '${label}').click()`);
    await page.waitFor(`!document.querySelector('${id('remote-browser-picker')}')`);
    await page.waitFor(`${store}.client.call('browser.command', { threadId: 't-trace', action: { kind: 'snapshot' } }).then(reply => reply.value.text.includes('combobox [ref=e3]: "${label}"'))`);
  }
  await Bun.sleep(1200);
  await capture('agent-browser-select-chosen-phone.png');
  await size(1280, 900);
}, 60_000);

test('a device the agent opens shows the same cover naming the machine, and Show starts its frames', async () => {
  for (const [width, height, name] of [[1280, 900, 'desktop'], [390, 844, 'phone']] as const) {
    await size(width, height);
    await page.evaluate(`${store}.client.call('devices.list', { threadId: 't-trace' }).then(list => ${store}.client.call('devices.open', { threadId: 't-trace', deviceId: list.devices.find(device => device.platform === 'android').id }))`);
    if (name === 'desktop') {
      // The page tapped above still has the keyboard: the device waits as a marked tab, and the page stays.
      await page.waitFor(`document.querySelector('.page-keys') && document.querySelector('.tab.asked')`);
      expect(await page.evaluate<boolean>(`document.querySelector('${id('remote-browser-frame')}')?.getBoundingClientRect().width > 0 && !document.querySelector('${id('device-cover-text')}')`)).toBe(true);
      await capture('device-waits-desktop.png');
      await page.click('.tab.asked');
      await page.waitFor(`!document.querySelector('.tab.asked')`);
    }
    await page.waitFor(`document.querySelector('${id('device-cover-text')}')?.getBoundingClientRect().width > 0`, 15_000);
    expect(await page.text(id('device-cover-text'))).toMatch(/^This agent controls a device on .+/);
    expect(await page.evaluate<number>(`document.querySelectorAll('${id('device-frame')}').length`)).toBe(0);
    await capture(`device-cover-${name}.png`);
    await page.click(id('device-show'));
    await page.waitFor(`document.querySelector('${id('device-frame')}')?.complete && document.querySelector('${id('device-frame')}').naturalWidth > 100`, 15_000);
    await capture(`device-live-${name}.png`);
    await page.click(id('device-hide'));
    await page.waitFor(`document.querySelector('${id('device-cover')}')`);
  }
  await size(1280, 900);
}, 60_000);

test('with the live stream on in Settings > Experiments, Show plays the device as video on a canvas', async () => {
  await page.click('[data-testid=nav-settings]');
  await page.click('[data-testid=settings-tab-experiments]');
  await page.waitFor(`document.querySelector('${id('experiment-device-stream')}')?.disabled === false`);
  expect(await page.evaluate<boolean>(`document.querySelector('${id('experiment-device-stream')}').checked`)).toBe(false);
  await page.click(id('experiment-device-stream'));
  await page.waitFor(`${store}.settings?.deviceStream === true`);
  await page.evaluate(`document.querySelector('#settings-device-stream').scrollIntoView({ block: 'center' })`);
  await capture('device-stream-settings-desktop.png');
  await page.click('[data-testid=settings-back]');
  // Back on the thread's chat: its row may be gone, the docked panel takes the list's column on a desktop.
  await page.waitFor(`${store}.page === 'chat' && ${store}.openThread?.id === 't-trace' && !!document.querySelector('[data-testid=chat]')`);
  for (const [width, height, name] of [[1280, 900, 'desktop'], [390, 844, 'phone']] as const) {
    await size(width, height);
    await page.evaluate(`${store}.client.call('devices.list', { threadId: 't-trace' }).then(list => ${store}.client.call('devices.open', { threadId: 't-trace', deviceId: list.devices.find(device => device.platform === 'android').id }))`);
    await page.waitFor(`document.querySelector('${id('device-show')}')?.getBoundingClientRect().width > 0`, 15_000);
    await page.click(id('device-show'));
    // The fake core streams 72×160 H.264 frames; the browser's own VideoDecoder draws them.
    await page.waitFor(`(() => { const canvas = document.querySelector('${id('device-stream')}'); return !!canvas && !canvas.hidden && canvas.width === 72 && canvas.height === 160; })()`, 15_000);
    expect(await page.evaluate<number>(`document.querySelectorAll('${id('device-frame')}').length`)).toBe(0);
    await Bun.sleep(500);
    await capture(`device-stream-${name}.png`);
    await page.click(id('device-hide'));
    await page.waitFor(`document.querySelector('${id('device-cover')}')`);
  }
  await page.evaluate(`${store}.saveSettings({ deviceStream: false })`);
  await size(1280, 900);
}, 60_000);

test('a phone chooses between chat and the agent browser without closing its pages or losing the draft', async () => {
  const origin = await page.evaluate<string>('location.origin');
  await size(390, 844);
  await page.evaluate(`localStorage.removeItem('boite:right-panel:v1'); localStorage.setItem('boite.locale', 'fr')`);
  await page.navigate(`${origin}/?fake=1&open=recent`);
  await page.waitFor(`${store}.connection === 'ready' && ${store}.openThread`);
  await page.evaluate(`${store}.open('t-trace')`);
  await page.waitFor(`${store}.openThread?.id === 't-trace' && document.querySelector('[data-testid=composer-input]')`);
  await page.evaluate(`(() => { const field = document.querySelector('[data-testid=composer-input]'); field.value = 'Keep this draft while the agent browses'; field.dispatchEvent(new Event('input', { bubbles: true })); })()`);

  const first = await page.evaluate<string>(`${store}.client.call('browser.command', { threadId: 't-trace', action: { kind: 'open', url: 'https://example.com/docs' } }).then(reply => reply.tabId)`);
  await page.settleAnimations();
  expect(await page.evaluate(`${store}.panelOpen`)).toBe(false);
  expect(await page.evaluate(`document.querySelector('[data-testid=right-panel]') === null`)).toBe(true);
  await capture('agent-browser-chat-phone.png');

  await openPhoneBrowser(page);
  await page.waitFor(`document.querySelector('${id('agent-browser-cover')}')`);
  await page.click(id('agent-browser-show'));
  await page.waitFor(`document.querySelector('${id('remote-browser-frame')}')?.width > 100`);
  await page.settleAnimations();
  // The phone's panel head: one back arrow named for the chat, its touch target 44 px across, the thread's title, then the door.
  expect(await page.evaluate(`document.querySelector('${id('panel-close')}').getAttribute('aria-label')`)).toBe('Revenir à la discussion');
  expect(await page.evaluate(`(() => { const back = document.querySelector('${id('panel-close')}'), title = document.querySelector('${id('panel-thread-title')}'), door = document.querySelector('${id('panel-add')}'); const b = back.getBoundingClientRect(), t = title.getBoundingClientRect(), d = door.getBoundingClientRect(); const x = b.left + b.width / 2, y = b.top + b.height / 2, hit = (px, py) => back.contains(document.elementFromPoint(px, py)); return hit(x, y - 21.5) && hit(x, y + 21.5) && hit(x - 21.5, y) && hit(x + 21.5, y) && b.left >= 0 && b.right <= t.left && t.right <= d.left && d.right <= innerWidth; })()`)).toBe(true);
  await capture('agent-browser-return-phone.png');
  await page.click(id('panel-close'));
  await page.waitFor(`!document.querySelector('${id('right-panel')}')`);
  expect(await page.evaluate(`document.querySelector('[data-testid=composer-input]').value`)).toBe('Keep this draft while the agent browses');
  expect(await page.evaluate(`${store}.client.call('browser.remoteStatus', { threadId: 't-trace' }).then(status => status.live && status.tabs.some(tab => tab.tabId === ${JSON.stringify(first)}))`)).toBe(true);
  expect(await pageText()).toContain('example.com/docs');

  // Opening more tabs leaves the phone on the chat until the agent explicitly shows one.
  const second = await page.evaluate<string>(`${store}.client.call('browser.command', { threadId: 't-trace', action: { kind: 'open', url: 'https://shop.example/cart' } }).then(reply => reply.tabId)`);
  await page.settleAnimations();
  expect(await page.evaluate(`${store}.panelOpen`)).toBe(false);
  await page.evaluate(`${store}.client.call('browser.command', { threadId: 't-trace', tabId: ${JSON.stringify(second)}, action: { kind: 'show' } })`);
  await page.waitFor(`document.querySelectorAll('${id('agent-browser-tab')}').length === 2 && document.querySelector('${id('remote-browser-address')}')?.value === 'https://shop.example/cart'`);
  await page.evaluate('history.back()');
  await page.waitFor(`!document.querySelector('${id('right-panel')}')`);
  expect(await page.evaluate(`${store}.client.call('browser.remoteStatus', { threadId: 't-trace' }).then(status => status.tabs.length)`)).toBe(2);
  expect(await page.evaluate(`document.querySelector('[data-testid=composer-input]').value`)).toBe('Keep this draft while the agent browses');
  expect(page.errors()).toEqual([]);
}, 60_000);
