import { afterAll, beforeAll, expect, test } from 'bun:test';
import { join } from 'node:path';
import { BrowserPage, freePort } from './lib/cdp.ts';
import { startUi } from './lib/ui.ts';

let server: { close(): Promise<void> };
let page: BrowserPage;
let url: string;
const id = (name: string) => `[data-testid="${name}"]`;
const store = 'globalThis.__boiteTest.store';
/** Page-side: the project ids each category draws, the No category fold last, as `name:id,id`. */
const layout = () => page.evaluate<string[]>(`Array.from(document.querySelectorAll('${id('category-projects')}, ${id('loose-projects')}'))
  .map(s => (s.dataset.categoryName ?? '') + ':' + Array.from(s.querySelectorAll('${id('project')}')).map(p => p.dataset.projectId).join(','))`);

beforeAll(async () => {
  const port = await freePort();
  server = await startUi(port);
  url = `http://127.0.0.1:${port}/?fake=1&contactNotice=0`;
  page = await BrowserPage.launch({ url, windowSize: { width: 1300, height: 900 } });
  await page.evaluate(`(() => {
    localStorage.setItem('boite.experiments', JSON.stringify(['project-categories']));
    localStorage.setItem('boite.project-view.v1', JSON.stringify({ order: 'manual' }));
    localStorage.setItem('boite.thread-view', 'projects');
    localStorage.setItem('boite.onboarding', JSON.stringify({ version: 8, at: Date.now() }));
  })()`);
  await page.navigate(url);
  await page.waitFor(`document.querySelectorAll('${id('project')}').length === 2`);
}, 30_000);
afterAll(async () => { await page?.close(); await server?.close(); }, 30_000);

/** A real mouse drag of a project's header onto a point: past the threshold, then released there. */
async function dragProject(projectId: string, to: string, shot?: string): Promise<void> {
  // The list slides its cards to their new places first: aim at where they rest.
  await page.settleAnimations();
  const points = await page.evaluate<{ from: { x: number; y: number }; to: { x: number; y: number } }>(`(() => {
    const a = document.querySelector('${id('project')}[data-project-id="${projectId}"] ${id('project-row')}').getBoundingClientRect();
    return { from: { x: a.left + a.width / 2, y: a.top + a.height / 2 }, to: (${to})() };
  })()`);
  await page.send('Input.dispatchMouseEvent', { type: 'mousePressed', ...points.from, button: 'left', buttons: 1, clickCount: 1 });
  await page.send('Input.dispatchMouseEvent', { type: 'mouseMoved', x: points.from.x, y: points.from.y + 12, button: 'left', buttons: 1 });
  await page.send('Input.dispatchMouseEvent', { type: 'mouseMoved', ...points.to, button: 'left', buttons: 1 });
  await page.waitFor(`document.documentElement.classList.contains('project-dragging')`);
  await page.send('Input.dispatchMouseEvent', { type: 'mouseMoved', x: points.to.x, y: points.to.y + 1, button: 'left', buttons: 1 });
  if (shot) await page.screenshot(join(import.meta.dir, '.artifacts', shot));
  await page.send('Input.dispatchMouseEvent', { type: 'mouseReleased', ...points.to, button: 'left', buttons: 0, clickCount: 1 });
  await page.waitFor(`!document.documentElement.classList.contains('project-dragging')`);
}
/** Page-side: the middle of a point inside the element `selector` names, `at` of its height down. */
const inside = (selector: string, at: number) => `() => { const b = document.querySelector('${selector}').getBoundingClientRect(); return { x: b.left + b.width / 2, y: b.top + b.height * ${at} }; }`;

test('a project dropped among an open category\'s cards joins it, and the projects in none sit under the categories', async () => {
  const added = await page.evaluate<{ id: string }>(`${store}.client.call('projects.add', { path: '/workspace/orchard', name: 'orchard' })`);
  await page.evaluate(`(async () => {
    const s = ${store};
    const focus = await s.addProjectCategory('Focus');
    await s.addProjectCategory('Later');
    await s.setProjectCategory('p-boite', focus.id);
    await s.setProjectCategory(${JSON.stringify(added.id)}, focus.id);
  })()`);
  await page.waitFor(`document.querySelector('${id('loose-projects')}')?.querySelector('[data-project-id="p-notes"]')`);
  const [focus, later, loose] = await layout();
  expect(focus!.split(':')[0]).toBe('Focus');
  expect(focus!.split(':')[1]!.split(',').sort()).toEqual([added.id, 'p-boite'].sort());
  expect(later).toBe('Later:');
  expect(loose).toBe(':p-notes');

  // Dropped on the lower half of a card of the open Focus category: it joins Focus, under that card.
  await dragProject('p-notes', inside(`${id('project')}[data-project-id="p-boite"]`, 0.75));
  await page.waitFor(`document.querySelector('${id('category-projects')}[data-category-name="Focus"] [data-project-id="p-notes"]')`);
  expect(await page.evaluate(`${store}.projects.find(p => p.id === 'p-notes').category`)).toBeString();
  expect((await layout())[0]).toContain('p-boite,p-notes');

  // Dropped on the empty Later category's body, not its name: it joins Later, whose section shows it takes the drop.
  await dragProject('p-notes', inside(`${id('category-projects')}[data-category-name="Later"] ${id('category-empty')}`, 0.5), 'project-categories-drag.png');
  await page.waitFor(`document.querySelector('${id('category-projects')}[data-category-name="Later"] [data-project-id="p-notes"]')`);

  // Dropped under the last card of an open category: it joins that one too.
  await dragProject('p-notes', `() => { const b = document.querySelector('${id('category-projects')}[data-category-name="Focus"] .cards').getBoundingClientRect(); return { x: b.left + b.width / 2, y: b.bottom - 3 }; }`);
  await page.waitFor(`document.querySelector('${id('category-projects')}[data-category-name="Focus"] [data-project-id="p-notes"]')`);
  await page.settleAnimations();
  await page.screenshot(join(import.meta.dir, '.artifacts', 'project-categories-desktop.png'));
}, 30_000);

test('a folded category counts its threads that need the user or work apart from its projects', async () => {
  await page.evaluate(`(async () => {
    const s = ${store};
    await s.setProjectCategory('p-notes', s.projectCategories.find(c => c.name === 'Later').id);
    // The seed's p-boite asks the user twice; p-notes gets to work.
    const notes = s.threadsOf('p-notes').map(t => t.id);
    s.threads = s.threads.map(t => notes.includes(t.id) ? { ...t, status: 'running' } : t);
  })()`);
  await page.waitFor(`document.querySelector('${id('category-projects')}[data-category-name="Later"] [data-project-id="p-notes"]')`);
  for (const name of ['Focus', 'Later']) await page.evaluate(`document.querySelector('${id('category-projects')}[data-category-name="${name}"] ${id('category-projects-toggle')}').click()`);
  const head = (name: string) => `document.querySelector('${id('category-projects')}[data-category-name="${name}"] ${id('category-projects-toggle')}')`;
  await page.waitFor(`${head('Focus')}.querySelector('${id('category-counts')}')?.dataset.state === 'waiting' && ${head('Later')}.querySelector('${id('category-counts')}')?.dataset.state === 'working'`);
  expect(await page.evaluate(`${head('Focus')}.querySelector('.fold-count').textContent`)).toBe('2');
  expect(await page.evaluate(`${head('Focus')}.querySelector('${id('category-counts')}').textContent`)).toBe('Needs you2');
  expect(await page.evaluate(`${head('Later')}.querySelector('${id('category-counts')}').textContent`)).toBe('Working1');
  expect(await page.evaluate(`${head('Later')}.querySelector('.fold-count').textContent`)).toBe('1');
  await page.settleAnimations();
  await page.screenshot(join(import.meta.dir, '.artifacts', 'project-categories-counts.png'));
  await page.evaluate(`delete document.documentElement.dataset.theme`);
  await page.settleAnimations();
  await page.screenshot(join(import.meta.dir, '.artifacts', 'project-categories-counts-dark.png'));
}, 30_000);
