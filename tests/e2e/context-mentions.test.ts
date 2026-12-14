import { afterAll, beforeAll, expect, test } from 'bun:test';
import { join } from 'node:path';
import { mkdirSync, writeFileSync } from 'node:fs';
import { BrowserPage, freePort } from './lib/cdp';
import { startDevUi } from './lib/ui.ts';

/*
 * A file or a conversation given to the message box with a real mouse drag in
 * Chromium, where layout and `elementFromPoint` are the browser's own, and on a
 * phone from the row's menu. Captures and the drop timing go to `.artifacts/`.
 */

let server: { close(): Promise<void> };
let page: BrowserPage;
const artifacts = join(import.meta.dir, '.artifacts');
const id = (name: string) => `[data-testid="${name}"]`;
const INPUT = id('composer-input');

async function capture(name: string) {
  await page.settleAnimations();
  await page.screenshot(join(artifacts, name));
}

async function onStore(code: string) {
  await page.evaluate(`import('/src/lib/store.svelte.ts').then(async ({ store }) => { ${code} })`);
}

async function phone(on: boolean) {
  await page.send('Emulation.setDeviceMetricsOverride', on
    ? { width: 390, height: 844, deviceScaleFactor: 1, mobile: true }
    : { width: 1310, height: 820, deviceScaleFactor: 1, mobile: false });
  await page.send('Emulation.setTouchEmulationEnabled', { enabled: on, maxTouchPoints: 1 });
}

/**
 * A finger resting on `selector` past the long press, then lifted. The panel's
 * sheet still sliding in would move the row from under a finger placed on its
 * first position, so the press waits for it to settle and for the row to be
 * what the point hits.
 */
async function holdFinger(selector: string) {
  await page.settleAnimations();
  const at = await centre(selector);
  await page.waitFor(`!!document.elementFromPoint(${at.x}, ${at.y})?.closest(${JSON.stringify(selector)})`);
  await page.send('Input.dispatchTouchEvent', { type: 'touchStart', touchPoints: [{ ...at, id: 1 }] });
  await page.waitFor(`document.querySelector('${id('context-menu')}')`);
  await page.send('Input.dispatchTouchEvent', { type: 'touchEnd', touchPoints: [] });
}

async function centre(selector: string): Promise<{ x: number; y: number }> {
  return page.evaluate<{ x: number; y: number }>(`(() => {
    const box = document.querySelector(${JSON.stringify(selector)}).getBoundingClientRect();
    return { x: Math.round(box.x + box.width / 2), y: Math.round(box.y + box.height / 2) };
  })()`);
}

async function mouse(type: 'mousePressed' | 'mouseMoved' | 'mouseReleased', at: { x: number; y: number }) {
  await page.send('Input.dispatchMouseEvent', { type, ...at, button: 'left', buttons: type === 'mouseReleased' ? 0 : 1, clickCount: type === 'mouseMoved' ? 0 : 1 });
}

/** Presses on `from`, travels in steps to the box and stops over it, the button still down. */
async function dragToBox(from: string): Promise<{ x: number; y: number }> {
  await page.settleAnimations();
  const start = await centre(from);
  const end = await centre(INPUT);
  await mouse('mousePressed', start);
  for (let step = 1; step <= 8; step++) {
    await mouse('mouseMoved', { x: Math.round(start.x + (end.x - start.x) * step / 8), y: Math.round(start.y + (end.y - start.y) * step / 8) });
  }
  return end;
}

/**
 * Lets go and returns the time in the page from the pointer's release to the
 * first frame whose box holds `want`.
 */
async function dropTimed(at: { x: number; y: number }, want: string): Promise<number> {
  await page.evaluate(`(() => {
    window.__drop = { t0: 0, t1: 0 };
    addEventListener('pointerup', () => {
      window.__drop.t0 = performance.now();
      const field = document.querySelector(${JSON.stringify(INPUT)});
      const look = () => field.value.includes(${JSON.stringify(want)}) ? (window.__drop.t1 = performance.now()) : requestAnimationFrame(look);
      requestAnimationFrame(look);
    }, { capture: true, once: true });
  })()`);
  await mouse('mouseReleased', at);
  await page.waitFor(`window.__drop.t1 > 0`);
  return page.evaluate<number>(`window.__drop.t1 - window.__drop.t0`);
}

/** The buttons of the message box under the drag's hint: the hint must leave them in sight. */
function buttonsUnderHint(hint: string): Promise<string[]> {
  return page.evaluate<string[]>(`(() => {
    const h = document.querySelector('${id(hint)}').getBoundingClientRect();
    return [...document.querySelectorAll('${id('composer')} button')].filter(button => {
      const b = button.getBoundingClientRect();
      return b.width > 0 && b.left < h.right && b.right > h.left && b.top < h.bottom && b.bottom > h.top;
    }).map(button => button.getAttribute('aria-label') ?? button.textContent.trim());
  })()`);
}

beforeAll(async () => {
  mkdirSync(artifacts, { recursive: true });
  const port = await freePort();
  server = await startDevUi(port);
  page = await BrowserPage.launch({ url: `http://127.0.0.1:${port}/?fake=1&open=recent&contactNotice=0`, windowSize: { width: 1310, height: 820 } });
  await page.waitFor(`document.querySelector('${id('timeline')}')`);
  await onStore(`await store.open('t-trace');`);
  await page.waitFor(`document.querySelector('${INPUT}')`);
}, 90_000);

afterAll(async () => { await page?.close(); await server?.close(); }, 30_000);

test('the menu key on a focused file of the tree offers Add to message', async () => {
  await onStore(`store.editComposerText('t-trace', ''); store.panel.closeAll(); store.panel.openFiles();`);
  const row = `${id('files-row')}[data-path="README.md"]`;
  await page.waitFor(`document.querySelector('${row}')`);
  await page.evaluate(`document.querySelector('${row}').focus()`);
  const shiftF10 = { key: 'F10', code: 'F10', windowsVirtualKeyCode: 121, modifiers: 8 };
  await page.send('Input.dispatchKeyEvent', { type: 'rawKeyDown', ...shiftF10 });
  await page.send('Input.dispatchKeyEvent', { type: 'keyUp', ...shiftF10 });
  await page.waitFor(`document.querySelector('${id('context-menu')} [data-value="add-to-message"]')`);
  await page.click(`${id('context-menu')} [data-value="add-to-message"]`);
  await page.waitFor(`document.querySelector('${INPUT}').value === '@README.md '`);
}, 30_000);

test('a file of the tree dragged onto the message box becomes its @ mention', async () => {
  await onStore(`store.panel.closeAll(); store.panel.openFiles();`);
  const row = `${id('files-row')}[data-path="README.md"]`;
  await page.waitFor(`document.querySelector('${row}')`);
  const timings: number[] = [];
  for (let round = 0; round < 10; round++) {
    await onStore(`store.editComposerText('t-trace', '');`);
    await page.waitFor(`document.querySelector('${INPUT}').value === ''`);
    const end = await dragToBox(row);
    await page.waitFor(`document.querySelector('${id('composer')}').dataset.mention === 'armed'`);
    if (round === 0) {
      expect(await buttonsUnderHint('mention-drag-hint')).toEqual([]);
      await capture('mention-file-drag-desktop.png');
    }
    timings.push(await dropTimed(end, '@README.md'));
    expect(await page.evaluate(`document.querySelector('${INPUT}').value`)).toBe('@README.md ');
    await page.waitFor(`document.querySelector('${id('composer')}').dataset.mention === undefined`);
  }
  // The tree keeps its place: the drag opened nothing.
  expect(await page.evaluate(`document.querySelector('${id('file-panel')}') === null`)).toBe(true);
  await capture('mention-file-dropped-desktop.png');
  timings.sort((a, b) => a - b);
  const result = { date: new Date().toISOString(), drops: timings.length, medianMs: timings[timings.length >> 1]!, maxMs: timings[timings.length - 1]!, timings };
  writeFileSync(join(artifacts, 'mention-drop.json'), JSON.stringify(result, null, 2));
  console.log(`Drop to mention: median ${result.medianMs.toFixed(1)} ms, max ${result.maxMs.toFixed(1)} ms over ${result.drops} drops`);
}, 60_000);

test('a conversation of the thread list dragged onto the box becomes @ and its id, and does not move', async () => {
  await onStore(`store.editComposerText('t-trace', 'compare with');`);
  const other = await page.evaluate<string>(`[...document.querySelectorAll('${id('thread-row')}')].map(row => row.dataset.threadId).find(id => id && id !== 't-trace')`);
  const row = `${id('thread-row')}[data-thread-id="${other}"]`;
  const before = await page.evaluate<string>(`import('/src/lib/store.svelte.ts').then(({ store }) => store.threads.find(t => t.id === ${JSON.stringify(other)}).projectId)`);
  const end = await dragToBox(row);
  await page.waitFor(`document.querySelector('${id('composer')}').dataset.mention === 'armed'`);
  await page.waitFor(`document.querySelector('${id('thread-drag-hint')}')?.textContent.includes('Add to message')`);
  expect(await buttonsUnderHint('thread-drag-hint')).toEqual([]);
  await capture('mention-thread-drag-desktop.png');
  await dropTimed(end, `@${other}`);
  // The id with the conversation's title beside it, so the message reads without the list.
  const title = await page.evaluate<string>(`import('/src/lib/store.svelte.ts').then(({ store }) => store.threads.find(t => t.id === ${JSON.stringify(other)}).title)`);
  expect(await page.evaluate(`document.querySelector('${INPUT}').value`)).toBe(`compare with @${other} (${title}) `);
  expect(await page.evaluate(`import('/src/lib/store.svelte.ts').then(({ store }) => [store.openThread.id, store.threads.find(t => t.id === ${JSON.stringify(other)}).projectId])`)).toEqual(['t-trace', before]);
}, 30_000);

test('in a narrow window, the panel lying over the chat lets a drag reach the box and steps aside for it', async () => {
  await page.send('Emulation.setDeviceMetricsOverride', { width: 900, height: 820, deviceScaleFactor: 1, mobile: false });
  try {
    await onStore(`store.editComposerText('t-trace', ''); store.panel.closeAll(); store.panel.openFiles();`);
    const row = `${id('files-row')}[data-path="README.md"]`;
    await page.waitFor(`document.querySelector('${row}') && document.querySelector('.panel.over')`);
    await page.settleAnimations();
    // The part of the box the panel leaves in sight, under its dimmed veil.
    const end = await page.evaluate<{ x: number; y: number }>(`(() => {
      const box = document.querySelector('${INPUT}').getBoundingClientRect();
      return { x: Math.round(box.left + 40), y: Math.round(box.top + box.height / 2) };
    })()`);
    const start = await centre(row);
    await mouse('mousePressed', start);
    for (let step = 1; step <= 8; step++) await mouse('mouseMoved', { x: Math.round(start.x + (end.x - start.x) * step / 8), y: Math.round(start.y + (end.y - start.y) * step / 8) });
    await page.waitFor(`document.querySelector('${id('composer')}').dataset.mention === 'armed'`);
    await mouse('mouseReleased', end);
    await page.waitFor(`document.querySelector('${INPUT}').value === '@README.md '`);
    await page.waitFor(`import('/src/lib/store.svelte.ts').then(({ store }) => !store.panel.state.isOpen)`);
  } finally {
    await onStore(`store.panel.closeAll();`);
    await phone(false);
  }
}, 30_000);

test('on a phone, a file of the panel joins the message from its menu and the panel steps aside', async () => {
  await phone(true);
  try {
    await onStore(`store.editComposerText('t-trace', 'read');`);
    await onStore(`store.panel.closeAll(); store.panel.openFiles();`);
    const row = `${id('files-row')}[data-path="docs"]`;
    await page.waitFor(`document.querySelector('${row}')`);
    await holdFinger(row);
    await page.waitFor(`document.querySelector('${id('context-menu')} [data-value="add-to-message"]')`);
    await capture('mention-menu-phone.png');
    await page.click(`${id('context-menu')} [data-value="add-to-message"]`);
    await page.waitFor(`document.querySelector('${INPUT}')?.value === 'read @docs '`);
    await page.waitFor(`import('/src/lib/store.svelte.ts').then(({ store }) => !store.panel.state.isOpen)`);
    await capture('mention-added-phone.png');
  } finally {
    await phone(false);
  }
}, 30_000);
