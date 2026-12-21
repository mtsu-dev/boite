import { expect, test } from 'bun:test';
import { join } from 'node:path';
import { BrowserPage } from './lib/cdp';
import { mobileAction } from './lib/mobile';
import { suiteUi } from './lib/suite-ui.ts';

const ui = suiteUi();

/**
 * A project card's rows sit in a disclosure fold (app.css), a grid. Its column
 * once sized to the widest line that does not wrap, such as a done thread's
 * title, cut with an ellipsis, so one long title scrolled the whole thread list
 * sideways under a horizontal scrollbar. The line here stands for that title.
 */
test('a long line that does not wrap inside a project card leaves the thread list without a sideways scroll', async () => {
  let page: BrowserPage | undefined;
  try {
    page = await BrowserPage.launch({ url: `${ui.origin}/?fake=1`, windowSize: { width: 1300, height: 850 } });
    await page.waitFor(`document.querySelector('[data-testid=project] .disclosure-fold > div')`);
    await page.evaluate(`(() => {
      const line = document.createElement('div');
      line.style.cssText = 'display: flex';
      line.innerHTML = '<span style="min-width: 0; overflow: hidden; text-overflow: ellipsis; white-space: nowrap">' + 'Automatiser la recherche '.repeat(20) + '</span>';
      document.querySelector('[data-testid=project] .disclosure-fold > div').prepend(line);
    })()`);
    const list = await page.evaluate<{ client: number; scroll: number }>(`(() => {
      const scroll = document.querySelector('[data-testid=sidebar] .scroll');
      return { client: scroll.clientWidth, scroll: scroll.scrollWidth };
    })()`);
    await page.screenshot(join(import.meta.dir, '.artifacts', 'sidebar-overflow.png'));
    expect(list.scroll).toBe(list.client);
  } finally {
    await page?.close();
  }
});

test('the mochis scroll with the threads under them, and the scroll leaves the list header clear', async () => {
  let page: BrowserPage | undefined;
  try {
    page = await BrowserPage.launch({ url: `${ui.origin}/?fake=1&agents=1&working=20`, windowSize: { width: 1100, height: 520 } });
    const mochis = `document.querySelector('[data-testid=sidebar] [data-testid=sidebar-mochis]')`;
    const threads = `document.querySelector('[data-testid=sidebar] .scroll')`;
    const header = `document.querySelector('[data-testid=sidebar] .views')`;
    await page.waitFor(`${mochis}?.querySelector('[data-testid=sidebar-mochi]') && ${threads}?.scrollHeight > ${threads}?.clientHeight`);
    // The list's head, the mochis, sits in the threads' one scroll: no box of its own squeezes them.
    expect(await page.evaluate(`${threads}.contains(${mochis})`)).toBe(true);
    // A busy mochi's live line keeps its elapsed time beside the step it names, on one line.
    const lines = await page.evaluate<{ height: number; line: number }[]>(`[...${mochis}.querySelectorAll('[data-testid=sidebar-mochi-live]')].filter(line => line.querySelector('.live-time [data-testid=agent-elapsed]'))
      .map(line => ({ height: line.getBoundingClientRect().height, line: parseFloat(getComputedStyle(line).lineHeight) }))`);
    expect(lines.length).toBeGreaterThan(0);
    for (const { height, line } of lines) expect(height).toBeLessThan(line * 1.25);
    await page.evaluate(`globalThis.__boiteTest.setTheme('dark')`);
    await page.evaluate(`${threads}.scrollTop = 140`);
    await page.waitFor(`${threads}.classList.contains('scrolled')`);
    await page.settleAnimations();
    await page.screenshot(join(import.meta.dir, '.artifacts', 'sidebar-scroll-top.png'));
    expect(await page.evaluate(`({ line: getComputedStyle(${header}).borderBottomColor, sideways: ${threads}.scrollWidth > ${threads}.clientWidth })`)).toEqual({
      line: 'rgba(0, 0, 0, 0)', sideways: false,
    });
  } finally {
    await page?.close();
  }
}, 60_000);

const state = 'globalThis.__boiteTest.workspace.active';
const id = (name: string) => `[data-testid="${name}"]`;

/**
 * A list like the one where the bug showed: working grouping on, notes left with only its running thread so it heads
 * the Working section with its row and timer out, and six more projects so the list outgrows the window.
 */
async function busyList(page: BrowserPage, root: string, phone: boolean): Promise<void> {
  await page.waitFor(`${state}?.booted`);
  await page.evaluate(`localStorage.setItem('boite.recent.v1', JSON.stringify({ groupWorking: true, groupOtherProjects: true }))`);
  await page.reload();
  await page.waitFor(`${state}?.booted && ${state}.threads.some(t => t.id === 't-working-3' && t.projectId === 'p-notes')`);
  await page.evaluate(`(async () => {
    const s = ${state};
    await globalThis.__boiteTest.workspace.select(s, s.threads.find(t => t.projectId === 'p-boite' && t.status !== 'running').id);
    await s.client.call('threads.archive', { threadId: 't-descriptors' });
    for (let i = 0; i < 6; i++) {
      const project = await s.client.call('projects.add', { path: '/workspace/scroll/project-' + i });
      for (let j = 0; j < 2; j++) await s.client.call('threads.create', { projectId: project.id, title: 'Conversation ' + i + '.' + j, providerId: 'echo', accountId: 'a-echo', model: 'echo-1', permissionMode: 'default' });
    }
  })()`);
  if (phone) await mobileAction(page, 'mobile-conversations');
  await page.waitFor(`document.querySelectorAll('${root} ${id('project-working-toggle')}').length >= 2`);
  // Every card's running threads out, notes' and boite's, so a running row with its timer sits near either place a test
  // stops. Only the folds' state is awaited: their rows draw where the list shows them (WindowList), and how far down
  // they sit depends on the Mochis category above.
  const toggles = `[...document.querySelectorAll('${root} ${id('project-working-toggle')}')]`;
  await page.evaluate(`[...document.querySelectorAll('${root} :is(${id('project')}, ${id('mobile-project-group')})')]
    .map(card => card.querySelector('${id('project-working-toggle')}[aria-expanded=false]')).forEach(toggle => toggle?.click())`);
  await page.waitFor(`${toggles}.length >= 2 && ${toggles}.every(toggle => toggle.getAttribute('aria-expanded') !== 'false')`);
  await page.settleAnimations();
}

/** Every running row's timer drawn in the list. */
const timers = (root: string) => `[...document.querySelectorAll('${root} ${id('thread-elapsed')}')].map(timer => timer.textContent).join()`;

/** Where the list rests once a gesture is over: the same offset two reads 150 ms apart. */
async function rest(page: BrowserPage, list: string): Promise<number> {
  let last = -1;
  for (let read = 0; read < 40; read += 1) {
    const now = await page.evaluate<number>(`new Promise(done => setTimeout(() => done(${list}.scrollTop), 150))`);
    if (now === last) return now;
    last = now;
  }
  throw new Error(`the list never came to rest, last at ${last}`);
}

/**
 * The project list stays where a gesture leaves it. It used to snap (scroll-snap proximity) to the top of a card or a
 * row: the open Mochis category, tall with one snap point at its top, left the whole stretch down to the first card
 * close to that card, so a wheel that stopped on the Working header was pulled down onto the card it had just left.
 */
test('the project list stays where a wheel leaves it between the mochis and the first card, while rows redraw', async () => {
  let page: BrowserPage | undefined;
  try {
    page = await BrowserPage.launch({ url: `${ui.origin}/?fake=1&agents=1&working=3`, windowSize: { width: 1100, height: 900 } });
    const root = id('sidebar');
    await busyList(page, root, false);
    const list = `document.querySelector('${root} .scroll')`;
    const card = `document.querySelector('${root} ${id('working-projects')} ${id('project')}')`;
    await page.waitFor(`document.querySelector('${root} ${id('sidebar-mochi')}') && ${list}.scrollHeight - ${list}.clientHeight > ${card}.getBoundingClientRect().top - ${list}.getBoundingClientRect().top + ${list}.scrollTop + 200`);
    // The list as it came back on its own: the first card's top at the list's top.
    await page.evaluate(`${card}.scrollIntoView({ block: 'start' })`);
    const start = await rest(page, list);
    expect(start).toBeGreaterThan(200);
    const box = await page.evaluate<{ x: number; y: number }>(`(() => { const r = ${list}.getBoundingClientRect(); return { x: r.left + r.width / 2, y: r.top + r.height / 2 }; })()`);
    await page.send('Input.dispatchMouseEvent', { type: 'mouseWheel', x: box.x, y: box.y, deltaX: 0, deltaY: -120 });
    const left = await rest(page, list);
    // Where the user brought it: the foot of the Mochis category, the Working header, then the card under them.
    const shown = `(() => {
      const box = ${list}.getBoundingClientRect();
      const mochis = document.querySelector('${root} ${id('sidebar-mochis')}').getBoundingClientRect();
      const header = document.querySelector('${root} ${id('working-projects-toggle')}').getBoundingClientRect();
      return { mochis: mochis.bottom > box.top, header: header.top >= box.top && header.bottom <= box.bottom };
    })()`;
    const timer = timers(root);
    const before = await page.evaluate<string>(timer);
    await page.screenshot(join(import.meta.dir, '.artifacts', 'sidebar-scroll-left.png'));
    // Longer than a row's refresh: the timer redraws every second and the fake core reports progress as often.
    await page.evaluate('new Promise(done => setTimeout(done, 2500))');
    const later = await page.evaluate<number>(`${list}.scrollTop`);
    await page.screenshot(join(import.meta.dir, '.artifacts', 'sidebar-scroll-later.png'));
    expect(await page.evaluate<string>(timer)).not.toBe(before);
    expect({ left, later, shown: await page.evaluate(shown) }).toEqual({ left: start - 120, later: start - 120, shown: { mochis: true, header: true } });
    expect(page.errors()).toEqual([]);
  } finally {
    await page?.close();
  }
}, 60_000);

/**
 * A thread opened from elsewhere (the trail, the palette, a notification) brings its row out from under what covers it:
 * its project's stuck head at the top, the fade at the foot. Both lie inside the scroll box, so a row there is not yet in sight.
 */
test.each(['head', 'foot'] as const)('a thread opened from elsewhere brings its row clear of the %s that covers it', async edge => {
  let page: BrowserPage | undefined;
  try {
    page = await BrowserPage.launch({ url: `${ui.origin}/?fake=1&working=3`, windowSize: { width: 1100, height: 480 } });
    const root = id('sidebar');
    await busyList(page, root, false);
    const list = `document.querySelector('${root} .scroll')`;
    const thread = await page.evaluate<string>(`${state}.threads.find(t => t.title === 'Conversation 3.0').id`);
    const row = `document.querySelector('${root} ${id('thread-row')}[data-thread-id="${thread}"]')`;
    // Its neighbour first: the project is then among the active ones, and opening the thread leaves the card where it is.
    await page.evaluate(`globalThis.__boiteTest.workspace.select(${state}, ${state}.threads.find(t => t.title === 'Conversation 3.1').id)`);
    await page.waitFor(`document.querySelector('${root} ${id('thread-row')}[aria-current]')?.textContent.includes('Conversation 3.1')`);
    await rest(page, list);
    // Rows draw only near the window (WindowList): bring the card in, then slide the row under the edge.
    await page.evaluate(`[...document.querySelectorAll('${root} ${id('project')}')].find(card => card.textContent.includes('project-3')).scrollIntoView({ block: 'center' })`);
    await page.waitFor(row);
    await rest(page, list);
    await page.evaluate(`(() => { const box = ${list}.getBoundingClientRect(), at = ${row}.getBoundingClientRect(); ${list}.scrollTop += ${edge === 'head' ? 'at.top - box.top - 4' : 'at.bottom - box.bottom + 4'}; })()`);
    await rest(page, list);
    const place = `(() => {
      const box = ${list}.getBoundingClientRect(), at = ${row}.getBoundingClientRect();
      const head = ${row}.closest('${id('project')}').querySelector('.head').getBoundingClientRect();
      return { inside: at.top >= box.top && at.bottom <= box.bottom, head: Math.round(at.top - head.bottom), foot: Math.round(box.bottom - at.bottom - at.height) };
    })()`;
    const covered = await page.evaluate<{ inside: boolean; head: number; foot: number }>(place);
    expect(covered.inside).toBe(true);
    expect(covered[edge]).toBeLessThan(-10);
    await page.evaluate(`globalThis.__boiteTest.workspace.select(${state}, ${JSON.stringify(thread)})`);
    await page.waitFor(`${state}.openThread?.id === ${JSON.stringify(thread)}`);
    await rest(page, list);
    await page.screenshot(join(import.meta.dir, '.artifacts', `sidebar-opened-${edge}.png`));
    const clear = await page.evaluate<{ inside: boolean; head: number; foot: number }>(place);
    expect(clear.head).toBeGreaterThanOrEqual(-4);
    expect(clear.foot).toBeGreaterThanOrEqual(-4);
    expect(page.errors()).toEqual([]);
  } finally {
    await page?.close();
  }
}, 60_000);

/** The phone's list snapped the same way (MobileNavigation.svelte): a drag that ends between two cards stays there too. */
test('the phone project list stays where a drag leaves it, while rows redraw', async () => {
  let page: BrowserPage | undefined;
  try {
    page = await BrowserPage.launch({ url: `${ui.origin}/?fake=1&working=3`, windowSize: { width: 390, height: 844 } });
    const root = id('mobile-list');
    await busyList(page, root, true);
    const list = `document.querySelector('${root}')`;
    const card = `document.querySelector('${root} ${id('paused-projects')} ${id('mobile-project-group')}')`;
    await page.waitFor(`${card} && ${list}.scrollHeight - ${list}.clientHeight > ${card}.getBoundingClientRect().top - ${list}.getBoundingClientRect().top + ${list}.scrollTop + 200`);
    // The first inactive project's card at the list's top; the drag brings back the Inactive header above it.
    await page.evaluate(`${card}.scrollIntoView({ block: 'start' })`);
    const start = await rest(page, list);
    expect(start).toBeGreaterThan(200);
    const box = await page.evaluate<{ x: number; y: number }>(`(() => { const r = ${list}.getBoundingClientRect(); return { x: Math.round(r.left + r.width / 2), y: Math.round(r.top + r.height / 3) }; })()`);
    await page.send('Emulation.setTouchEmulationEnabled', { enabled: true, maxTouchPoints: 5 });
    // A finger dragged 120 px down in steps, then held still so it lifts without a fling.
    await page.send('Input.dispatchTouchEvent', { type: 'touchStart', touchPoints: [{ ...box, id: 1 }] });
    for (let step = 1; step <= 12; step += 1) {
      await page.send('Input.dispatchTouchEvent', { type: 'touchMove', touchPoints: [{ x: box.x, y: box.y + step * 10, id: 1 }] });
      await page.evaluate('new Promise(done => setTimeout(done, 16))');
    }
    await page.evaluate('new Promise(done => setTimeout(done, 300))');
    await page.send('Input.dispatchTouchEvent', { type: 'touchEnd', touchPoints: [] });
    const left = await rest(page, list);
    const header = `(() => { const box = ${list}.getBoundingClientRect(), r = document.querySelector('${root} ${id('paused-projects-toggle')}').getBoundingClientRect(); return r.top >= box.top && r.bottom <= box.bottom; })()`;
    const timer = timers(root);
    const before = await page.evaluate<string>(timer);
    await page.evaluate('new Promise(done => setTimeout(done, 2500))');
    const later = await page.evaluate<number>(`${list}.scrollTop`);
    await page.screenshot(join(import.meta.dir, '.artifacts', 'mobile-list-scroll-later.png'));
    // A touch drag scrolls by its distance less the touch slop it spends before the list moves (15 px).
    expect(start - left).toBeGreaterThan(90);
    expect(start - left).toBeLessThanOrEqual(120);
    expect({ later, header: await page.evaluate(header) }).toEqual({ later: left, header: true });
    expect(await page.evaluate<string>(timer)).not.toBe(before);
    expect(page.errors()).toEqual([]);
  } finally {
    await page?.close();
  }
}, 60_000);