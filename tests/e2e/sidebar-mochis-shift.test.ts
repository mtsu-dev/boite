import { expect, test } from 'bun:test';
import { join } from 'node:path';
import { BrowserPage, freePort } from './lib/cdp';
import { startUi } from './lib/ui';

/**
 * The Mochis category heads the desktop's list. A mochi whose turn ends folds under "N more at rest", one that starts
 * work comes out: the project cards under the category stay where they are on screen, with the engine's scroll
 * anchoring (Chromium) and without (WebKit, mimicked). What the user does in the category opens under the hand.
 */

const state = 'globalThis.__boiteTest.workspace.active';
const id = (name: string) => `[data-testid="${name}"]`;
const list = `document.querySelector('${id('sidebar')} .scroll')`;
const firstCard = `document.querySelector('${id('sidebar')} ${id('project')}')`;
const card = (agent: string) => `document.querySelector('${id('sidebar')} ${id('sidebar-mochi')}[data-agent-id="${agent}"]')`;
const named = (name: string) => `[...document.querySelectorAll('${id('sidebar')} ${id('sidebar-mochi')}')].find(head => head.querySelector('.name')?.textContent === ${JSON.stringify(name)})`;
const toggle = `document.querySelector('${id('sidebar')} ${id('sidebar-mochis-toggle')}')`;
const resting = `document.querySelector('${id('sidebar')} ${id('sidebar-mochis-resting')}')`;
/** Where an element stands in the list's viewport. */
const top = (element: string) => `(${element}.getBoundingClientRect().top - ${list}.getBoundingClientRect().top)`;
const frames = 'new Promise(done => requestAnimationFrame(() => requestAnimationFrame(done)))';

/**
 * WebKit's engines (macOS, Linux) have no scroll anchoring: the page says it has none, and nothing anchors.
 */
const NO_ANCHORING = `(() => {
  const supports = CSS.supports.bind(CSS);
  CSS.supports = (...args) => String(args[0]).includes('overflow-anchor') ? false : supports(...args);
  const sheet = () => { const style = document.createElement('style'); style.textContent = '* { overflow-anchor: none !important; }'; document.head.append(style); };
  if (document.head) sheet(); else document.addEventListener('DOMContentLoaded', sheet);
})()`;

type Crowd = { ember: string; dune: string; threads: Record<string, string> };
type Place = { scrollTop: number; first: number };

/** Where the list rests once a gesture is over: the same offset two reads 150 ms apart. */
async function rest(page: BrowserPage): Promise<number> {
  let last = -1;
  for (let read = 0; read < 40; read += 1) {
    const now = await page.evaluate<number>(`new Promise(done => setTimeout(() => done(${list}.scrollTop), 150))`);
    if (now === last) return now;
    last = now;
  }
  throw new Error(`the list never came to rest, last at ${last}`);
}

/**
 * The demo's mochis and five more at rest, Ember at work: past the fourth card at rest the others fold under
 * "N more at rest", so when Ember's turn ends its card folds away too, and when Dune (folded) starts one it comes
 * out. Six more projects make the list long enough to scroll past the category.
 */
async function crowd(page: BrowserPage): Promise<Crowd> {
  await page.waitFor(`${state}?.booted && document.querySelector('${id('sidebar')} ${id('sidebar-mochi')}')`);
  const made = await page.evaluate<Crowd>(`(async () => {
    const s = ${state};
    const selection = { providerId: 'echo', accountId: 'a-echo', model: 'echo-1', effort: null, permissionMode: 'default' };
    const ids = {};
    for (let i = 0; i < 6; i++) {
      const project = await s.client.call('projects.add', { path: '/workspace/scroll/project-' + i });
      for (let j = 0; j < 2; j++) await s.client.call('threads.create', { projectId: project.id, title: 'Conversation ' + i + '.' + j, providerId: 'echo', accountId: 'a-echo', model: 'echo-1', permissionMode: 'default' });
    }
    for (const name of ['Atlas', 'Bramble', 'Cobalt', 'Dune', 'Ember']) {
      const agent = await s.client.call('agents.profile.save', { value: { name, domain: 'Keeps watch', instructions: '', avatar: '', status: 'active', projectIds: [], selection } });
      ids[name] = agent.id;
    }
    const snapshot = await s.client.call('agents.snapshot', {});
    const threads = Object.fromEntries(snapshot.sessions.map(session => [session.agentId, session.threadId]));
    return { ember: ids.Ember, dune: ids.Dune, threads };
  })()`);
  // Their first turns end on their own; then Ember starts one that runs until it is stopped.
  const idle = (agent: string) => `${state}.threads.find(t => t.id === ${JSON.stringify(made.threads[agent])})?.status === 'idle'`;
  await page.waitFor(`${idle(made.ember)} && ${idle(made.dune)}`);
  await work(page, made, made.ember);
  await page.waitFor(`document.querySelector('${id('sidebar')} ${id('sidebar-mochis-resting')}')`);
  await page.settleAnimations();
  return made;
}

/** The mochi starts a turn that runs until it is stopped; its card shows it at work. */
async function work(page: BrowserPage, made: Crowd, agent: string): Promise<void> {
  await page.evaluate(`${state}.client.call('turns.start', { threadId: ${JSON.stringify(made.threads[agent])}, prompt: 'Draft the weekly summary [sleep:600000]' })`);
  await page.waitFor(`${card(agent)}?.dataset.state === 'working'`);
}

/** Its turn ends: one more mochi at rest, past the fourth, so its card folds away. */
async function finish(page: BrowserPage, made: Crowd, agent: string): Promise<void> {
  await page.evaluate(`${state}.client.call('turns.stop', { threadId: ${JSON.stringify(made.threads[agent])} })`);
  await page.waitFor(`!${card(agent)}`);
  await page.evaluate(frames);
}

/** The mouse wheel scrolls the list over its middle, a step at a time, until `done` holds. */
async function wheel(page: BrowserPage, deltaY: number, done: string): Promise<void> {
  const at = await page.evaluate<{ x: number; y: number }>(`(() => { const r = ${list}.getBoundingClientRect(); return { x: r.left + r.width / 2, y: r.top + r.height / 2 }; })()`);
  for (let step = 0; step < 30; step += 1) {
    if (await page.evaluate<boolean>(done)) return;
    await page.send('Input.dispatchMouseEvent', { type: 'mouseWheel', x: at.x, y: at.y, deltaX: 0, deltaY });
    await rest(page);
  }
  throw new Error(`the wheel never brought the list to ${done}`);
}

/** The first project card at the top, then the wheel back up until `element` shows whole, the project cards below it. */
async function bring(page: BrowserPage, element: string): Promise<void> {
  await page.evaluate(`${firstCard}.scrollIntoView({ block: 'start' })`);
  await rest(page);
  await wheel(page, -120, `${top(element)} >= 0`);
}

async function place(page: BrowserPage): Promise<Place> {
  return page.evaluate<Place>(`({ scrollTop: ${list}.scrollTop, first: ${top(firstCard)} })`);
}

/** A real click: the pointer goes over the element's visible middle, presses and lets go. */
async function press(page: BrowserPage, element: string): Promise<void> {
  const at = await page.evaluate<{ x: number; y: number }>(`(() => { const r = ${element}.getBoundingClientRect(), box = ${list}.getBoundingClientRect(); const from = Math.max(r.top, box.top), to = Math.min(r.bottom, box.bottom); return { x: r.left + r.width / 2, y: (from + to) / 2 }; })()`);
  await page.send('Input.dispatchMouseEvent', { type: 'mouseMoved', ...at });
  await page.send('Input.dispatchMouseEvent', { type: 'mousePressed', ...at, button: 'left', buttons: 1, clickCount: 1 });
  await page.send('Input.dispatchMouseEvent', { type: 'mouseReleased', ...at, button: 'left', buttons: 0, clickCount: 1 });
}

/** One page of the fake client with the crowded category, anchoring or, as WebKit, not. */
async function withList(run: (page: BrowserPage, made: Crowd) => Promise<void>, anchoring = true): Promise<void> {
  const port = await freePort();
  const server = await startUi(port);
  let page: BrowserPage | undefined;
  try {
    page = await BrowserPage.launch({ url: `http://127.0.0.1:${port}/?fake=1&agents=1`, windowSize: { width: 1100, height: 900 } });
    if (!anchoring) {
      await page.send('Page.addScriptToEvaluateOnNewDocument', { source: NO_ANCHORING });
      await page.reload();
      expect(await page.evaluate<boolean>(`CSS.supports('overflow-anchor', 'none')`)).toBe(false);
    }
    await run(page, await crowd(page));
    expect(page.errors()).toEqual([]);
  } finally {
    await page?.close();
    await server.close();
  }
}

const shot = (page: BrowserPage, name: string) => page.screenshot(join(import.meta.dir, '.artifacts', `${name}.png`));

async function shrinks(page: BrowserPage, made: Crowd, capture: boolean): Promise<void> {
  await bring(page, card(made.ember));
  const before = await place(page);
  expect(before.scrollTop).toBeGreaterThan(0);
  if (capture) await shot(page, 'sidebar-mochis-turn-ends-before-desktop');
  await finish(page, made, made.ember);
  const after = await place(page);
  if (capture) await shot(page, 'sidebar-mochis-turn-ends-after-desktop');
  expect(Math.abs(after.first - before.first)).toBeLessThan(1);
  // The category gave up a card's height above them.
  expect(before.scrollTop - after.scrollTop).toBeGreaterThan(40);
}

/** Dune comes out among the cards at work, under Nova's: Nova shows at the top, the project cards below. */
async function grows(page: BrowserPage, made: Crowd): Promise<void> {
  await bring(page, named('Nova'));
  const before = await place(page);
  expect(before.scrollTop).toBeGreaterThan(0);
  expect(before.first).toBeGreaterThan(0);
  await work(page, made, made.dune);
  await page.evaluate(frames);
  const after = await place(page);
  expect(Math.abs(after.first - before.first)).toBeLessThan(1);
  expect(after.scrollTop - before.scrollTop).toBeGreaterThan(40);
}

test('a turn that ends folds its card away and leaves the project cards where they are', () =>
  withList((page, made) => shrinks(page, made, true)), 60_000);

test('a folded mochi that starts work comes out without moving the project cards; at the top the list keeps its offset', () =>
  withList(async (page, made) => {
    await grows(page, made);
    await wheel(page, -120, `${list}.scrollTop === 0`);
    const before = await place(page);
    await finish(page, made, made.dune);
    const after = await place(page);
    expect(after.scrollTop).toBe(0);
    expect(before.first - after.first).toBeGreaterThan(40);
  }), 60_000);

test('without scroll anchoring, as on WebKit, the project cards stay too', () =>
  withList(async (page, made) => {
    await shrinks(page, made, false);
    await grows(page, made);
  }, false), 60_000);

/** The category's header folds and opens it under the pointer, the list scrolled a little: the header does not move. */
async function folds(page: BrowserPage): Promise<void> {
  await page.evaluate(`${list}.scrollTop = 0`);
  await rest(page);
  await wheel(page, 20, `${list}.scrollTop > 0`);
  expect(await page.evaluate<number>(`${toggle}.getBoundingClientRect().bottom - ${list}.getBoundingClientRect().top`)).toBeGreaterThan(10);
  for (const opened of [false, true]) {
    const before = await page.evaluate<{ scrollTop: number; header: number }>(`({ scrollTop: ${list}.scrollTop, header: ${top(toggle)} })`);
    await press(page, toggle);
    await page.waitFor(`${toggle}.getAttribute('aria-expanded') === '${opened}'`);
    await page.settleAnimations();
    await rest(page);
    const after = await page.evaluate<{ scrollTop: number; header: number }>(`({ scrollTop: ${list}.scrollTop, header: ${top(toggle)} })`);
    expect(after).toEqual(before);
  }
}

/** A card's head opens its conversation, then the line under it unfolds its threads and folds them: neither moves the list. */
async function unfolds(page: BrowserPage): Promise<void> {
  const nova = named('Nova');
  const stack = `${nova}.parentElement.querySelector('${id('sidebar-mochi-stack')}')`;
  const rows = `document.getElementById(${stack}.getAttribute('aria-controls')).getBoundingClientRect().height`;
  const at = () => page.evaluate<{ scrollTop: number; nova: number; stack: number }>(`({ scrollTop: ${list}.scrollTop, nova: ${top(nova)}, stack: ${top(stack)} })`);
  await bring(page, nova);
  const before = await at();
  expect(before.scrollTop).toBeGreaterThan(0);
  const pressed = async (element: string, done: string) => {
    await press(page, element);
    await page.waitFor(done);
    await page.settleAnimations();
    await rest(page);
    expect(await at()).toEqual(before);
  };
  await pressed(nova, `${nova}.getAttribute('aria-current') === 'page'`);
  expect(await page.evaluate<number>(rows)).toBe(0);
  await pressed(stack, `${stack}.getAttribute('aria-expanded') === 'true'`);
  expect(await page.evaluate<number>(rows)).toBeGreaterThan(20);
  await pressed(stack, `${stack}.getAttribute('aria-expanded') === 'false'`);
  expect(await page.evaluate<number>(rows)).toBe(0);
}

test('folding and opening the category keeps its header under the pointer', () => withList(page => folds(page)), 60_000);

test('"N more at rest" opens and folds the cards under it without moving the list', () =>
  withList(async (page, made) => {
    await bring(page, card(made.ember));
    const last = `[...document.querySelectorAll('${id('sidebar')} ${id('sidebar-mochi-card')}')][3]`;
    for (const opened of [true, false]) {
      const before = await page.evaluate<{ scrollTop: number; card: number; count: number }>(`({ scrollTop: ${list}.scrollTop, card: ${top(last)}, count: document.querySelectorAll('${id('sidebar')} ${id('sidebar-mochi-card')}').length })`);
      await press(page, resting);
      await page.waitFor(`${resting}.getAttribute('aria-expanded') === '${opened}'`);
      await page.settleAnimations();
      await rest(page);
      const after = await page.evaluate<{ scrollTop: number; card: number; count: number }>(`({ scrollTop: ${list}.scrollTop, card: ${top(last)}, count: document.querySelectorAll('${id('sidebar')} ${id('sidebar-mochi-card')}').length })`);
      expect(after.count).not.toBe(before.count);
      expect({ scrollTop: after.scrollTop, card: after.card }).toEqual({ scrollTop: before.scrollTop, card: before.card });
      const [above, below] = await page.evaluate<[number, number]>(`(() => {
        const category = document.querySelector('${id('sidebar-mochis-category')}');
        const edge = category.getBoundingClientRect().bottom;
        return [edge - parseFloat(getComputedStyle(category).borderBottomWidth) - ${resting}.getBoundingClientRect().bottom,
          ${firstCard}.getBoundingClientRect().top - edge];
      })()`);
      expect(above).toBeCloseTo(below, 0);
    }
  }), 60_000);

test('a card opens its conversation, and its line its threads under it, without moving the list', () => withList(page => unfolds(page)), 60_000);

test('a card dragged within the category leaves the list where it is', () =>
  withList(async (page, made) => {
    await bring(page, card(made.ember));
    const names = `[...document.querySelectorAll('${id('sidebar')} ${id('sidebar-mochi')} .name')].map(name => name.textContent)`;
    const order = await page.evaluate<string[]>(names);
    const from = order.indexOf('Mira');
    expect(order[from + 2]).toBe('Bramble');
    const before = await place(page);
    const points = await page.evaluate<{ from: { x: number; y: number }; to: { x: number; y: number } }>(`(() => {
      const a = ${named('Mira')}.getBoundingClientRect(), b = ${named('Bramble')}.getBoundingClientRect();
      return { from: { x: a.left + a.width / 2, y: a.top + a.height / 2 }, to: { x: b.left + b.width / 2, y: b.bottom - 4 } };
    })()`);
    await page.send('Input.dispatchMouseEvent', { type: 'mouseMoved', ...points.from });
    await page.send('Input.dispatchMouseEvent', { type: 'mousePressed', ...points.from, button: 'left', buttons: 1, clickCount: 1 });
    await page.send('Input.dispatchMouseEvent', { type: 'mouseMoved', x: points.from.x, y: points.from.y + 12, button: 'left', buttons: 1 });
    await page.send('Input.dispatchMouseEvent', { type: 'mouseMoved', ...points.to, button: 'left', buttons: 1 });
    await page.send('Input.dispatchMouseEvent', { type: 'mouseReleased', ...points.to, button: 'left', buttons: 0, clickCount: 1 });
    await page.waitFor(`${names}.indexOf('Mira') === ${from + 2}`);
    await page.settleAnimations();
    await rest(page);
    const after = await place(page);
    expect(after).toEqual(before);
  }), 60_000);

test('without scroll anchoring, what the user opens in the category opens under the pointer too', () =>
  withList(async page => {
    await folds(page);
    await unfolds(page);
  }, false), 60_000);
