import { afterAll, beforeAll, expect, test } from 'bun:test';
import { join } from 'node:path';
import { BrowserPage, freePort } from './lib/cdp';
import { openSteps } from './lib/steps.ts';
import { still } from './lib/still';
import { startUi } from './lib/ui';

/** What a person holds in an answer while its next words come: words they selected, a fold they opened, a link under the mouse. */

const timeline = `document.querySelector('[data-testid=timeline]')`;
const live = `[...${timeline}.querySelectorAll('.prose.live')].at(-1)`;
let server: { close(): Promise<void> }, page: BrowserPage;

beforeAll(async () => {
  const port = await freePort();
  server = await startUi(port);
  page = await BrowserPage.launch({ url: `http://127.0.0.1:${port}/?fake=1&stream=tokens&contactNotice=0`, windowSize: { width: 1280, height: 844 } });
}, 60_000);
afterAll(async () => { await page?.close(); await server?.close(); }, 30_000);

const at = (rect: string) => page.evaluate<{ x: number; y: number }>(`(() => { const box = ${rect}.getBoundingClientRect(); return { x: box.left + box.width / 2, y: box.top + box.height / 2 }; })()`);
const mouse = (type: 'mousePressed' | 'mouseMoved' | 'mouseReleased', point: { x: number; y: number }, held = type !== 'mouseMoved') => page.send('Input.dispatchMouseEvent', { type, ...point, button: held ? 'left' : 'none', buttons: held && type !== 'mouseReleased' ? 1 : 0, clickCount: 1 });

test('a link pointed at, a fold opened and words selected are still held as the next words come', async () => {
  await page.waitFor('window.__boiteTest?.workspace.active.booted');
  await page.evaluate(`window.__boiteTest.workspace.active.open('t-trace')`);
  await page.waitFor(`document.querySelector('[data-testid=composer-input]') && ${timeline} && !window.__boiteTest.workspace.active.busy`);
  // The fake agent sends the prompt back, sixteen characters at a time.
  const sentence = 'Some **strong words** and `a name` stand in this paragraph, which goes on for a few lines before it ends and the next one begins';
  await page.evaluate(`(() => {
    const input = document.querySelector('[data-testid=composer-input]');
    input.value = ${JSON.stringify(`See [the first page](https://example.com/first) of it.\n\n${`${sentence}, ${sentence}.\n\n`.repeat(60)}`)};
    input.dispatchEvent(new Event('input', { bubbles: true }));
  })()`);
  await page.click('[data-testid=composer-send]');

  // The fold of its reasoning, opened while the answer is written, and a link pointed at with the list let go.
  const long = `${timeline}.textContent.length`;
  await page.waitFor(`${live}?.querySelectorAll('.paragraph').length > 6`, 30_000);
  await openSteps(page);
  // The page lets the list go as it hears the notch. Chrome moves the list then or a frame later, by less than the notch when the answer grew in that frame: a fold measured before the list stands still is off.
  await page.send('Input.dispatchMouseEvent', { type: 'mouseWheel', ...await at(timeline), deltaX: 0, deltaY: -120 });
  await page.waitFor(`document.querySelector('[data-testid=jump-to-latest]')`);
  await page.evaluate(still(`${timeline}.scrollTop`));
  await page.evaluate(`globalThis.__fold = [...${timeline}.querySelectorAll('[data-testid=thinking-toggle]')].at(-1); globalThis.__link = ${live}.querySelector('a[href*=first]'); __link.scrollIntoView({ block: 'center' })`);
  await page.waitFor(`(() => { const box = __fold.getBoundingClientRect(); return box.top > 60 && box.bottom < innerHeight; })()`);
  const fold = await at('__fold');
  await mouse('mousePressed', fold); await mouse('mouseReleased', fold);
  await page.waitFor(`__fold.getAttribute('aria-expanded') === 'true'`);
  await page.settleAnimations();
  await page.evaluate(`__link.scrollIntoView({ block: 'center' })`);
  await mouse('mouseMoved', await at('__link'));
  const held = () => page.evaluate(`({ link: __link.matches(':hover'), top: Math.round(__link.getBoundingClientRect().top), fold: __fold.getAttribute('aria-expanded') })`);
  const pointed = await held();
  const before = await page.evaluate<number>(long);
  await page.waitFor(`${long} > ${before + 1500}`, 30_000);
  await page.screenshot(join(import.meta.dir, '.artifacts', 'answer-hold-link.png'));
  expect(await held()).toEqual(pointed);
  expect(pointed).toMatchObject({ link: true, fold: 'true' });

  // Words dragged over in the paragraph being written, then kept as it completes and others follow.
  await page.evaluate(`document.querySelector('[data-testid=jump-to-latest]')?.click()`);
  const written = `${live}?.querySelector('.draft')`;
  // The list follows its answer until the button is down: with a line more between the aim and the press, the mouse is on the next one, which may have a letter or none. The next paragraph can stand where this one did, with a word or two.
  for (let aimed = false; !aimed;) {
    await page.waitFor(`!document.querySelector('[data-testid=jump-to-latest]') && ${written}?.textContent.length > 90 && ${written}.getBoundingClientRect().bottom < document.querySelector('[data-testid=composer]').getBoundingClientRect().top`, 30_000);
    const box = await page.evaluate<{ x: number; y: number } | null>(`(box => box && { x: box.left, y: box.top })(${written}?.getBoundingClientRect())`);
    if (!box) continue;
    await mouse('mousePressed', { x: box.x + 60, y: box.y + 12 });
    aimed = await page.evaluate<boolean>(`${written}?.getBoundingClientRect().top === ${box.y} && ${written}.textContent.length > 90`);
    if (aimed) await mouse('mouseMoved', { x: box.x + 420, y: box.y + 12 }, true);
    await mouse('mouseReleased', { x: box.x + (aimed ? 420 : 60), y: box.y + 12 });
  }
  const plain = (text: string) => text.replaceAll(/[*`]/g, '');
  const selected = await page.evaluate<string>('getSelection().toString()');
  expect(await page.evaluate(`${live}.contains(getSelection().anchorNode) && ${live}.contains(getSelection().focusNode)`)).toBe(true);
  expect(selected.length).toBeGreaterThan(10);
  const paragraphs = `${timeline}.querySelectorAll('.prose.live .paragraph').length`, had = await page.evaluate<number>(paragraphs);
  await page.waitFor(`${paragraphs} > ${had + 3}`, 30_000);
  expect(plain(await page.evaluate<string>('getSelection().toString()'))).toBe(plain(selected));
  await page.screenshot(join(import.meta.dir, '.artifacts', 'answer-hold-selection.png'));
  const copied = await page.evaluate<string>(`new Promise(done => { document.addEventListener('copy', event => setTimeout(() => done(event.clipboardData.getData('text/plain') || getSelection().toString())), { once: true }); document.execCommand('copy'); })`);
  expect(plain(copied)).toBe(plain(selected));

  // The answer ends: the words are still selected.
  await page.waitFor('!window.__boiteTest.workspace.active.busy', 60_000);
  await page.settleAnimations();
  expect(plain(await page.evaluate<string>('getSelection().toString()'))).toBe(plain(selected));
}, 120_000);
