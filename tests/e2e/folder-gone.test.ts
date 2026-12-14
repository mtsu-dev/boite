import { afterAll, beforeAll, expect, test } from 'bun:test';
import { join } from 'node:path';
import { BrowserPage, freePort } from './lib/cdp.ts';
import { startDevUi } from './lib/ui.ts';

/*
 * A project whose folder was deleted outside the app, on the fake client: the
 * sidebar marks it, the open thread's composer gives way to the recovery card
 * with its ways out, at desktop and phone widths; the project's menu removes it.
 */

let server: { close(): Promise<void> };
let page: BrowserPage;

async function capture(name: string) {
  await page.settleAnimations();
  await page.screenshot(join(import.meta.dir, '.artifacts', name));
}

beforeAll(async () => {
  const port = await freePort();
  server = await startDevUi(port);
  page = await BrowserPage.launch({ url: `http://127.0.0.1:${port}/?fake=1&open=recent` });
  await page.waitFor(`document.querySelector('[data-testid=composer-picker]')`);
}, 60_000);

afterAll(async () => { await page?.close(); await server?.close(); }, 30_000);

test('a project whose folder is gone is marked, its thread offers the recovery card, and the project is removable', async () => {
  expect(await page.evaluate(`document.querySelector('[data-testid=folder-recovery]') === null && document.querySelector('[data-testid=project-missing]') === null`)).toBe(true);
  const projectId = await page.evaluate<string>(`import('/src/lib/workspace.svelte.ts').then(async ({ workspace }) => {
    const store = workspace.active;
    const project = store.openProject;
    store.client.loseFolder(project.path);
    await store.refreshProjects();
    return project.id;
  })`);
  await page.waitFor(`document.querySelector('[data-testid=folder-recovery]') && document.querySelector('[data-project-id="${projectId}"] [data-testid=project-missing]')`);
  expect(await page.evaluate(`document.querySelectorAll('[data-testid=project-missing]').length`)).toBe(1);
  // One card in the composer's place; the why, with the path, sits behind its "i".
  expect(await page.evaluate(`document.querySelector('[data-testid=folder-recovery]').textContent`)).toContain("This conversation's folder is gone");
  expect(await page.evaluate(`document.querySelector('[data-testid=folder-recovery-info]').dataset.tipText`)).toContain('does not exist any more');
  // The project's folder is gone too: no worktree can be made from it.
  expect(await page.evaluate(`document.querySelector('[data-testid=folder-recovery-worktree]').disabled`)).toBe(true);
  await capture('folder-gone-desktop.png');

  await page.send('Emulation.setDeviceMetricsOverride', { width: 390, height: 844, deviceScaleFactor: 1, mobile: true });
  await page.waitFor(`document.querySelector('[data-testid=folder-recovery]')?.getBoundingClientRect().width > 0`);
  const bounds = await page.evaluate<{ left: number; right: number }>(`(() => { const r = document.querySelector('[data-testid=folder-recovery]').getBoundingClientRect(); return { left: r.left, right: r.right }; })()`);
  expect(bounds.left).toBeGreaterThanOrEqual(0);
  expect(bounds.right).toBeLessThanOrEqual(390);
  await capture('folder-gone-phone.png');
  await page.send('Emulation.setDeviceMetricsOverride', { width: 1440, height: 900, deviceScaleFactor: 1, mobile: false });

  // Checking again asks the core: the folder is still gone, so the card stays and says so.
  await page.click('[data-testid=folder-recovery-check]');
  await page.waitFor(`document.querySelector('[data-testid=folder-recovery-check]')?.disabled === false`);
  expect(await page.evaluate(`document.querySelector('[data-testid=folder-recovery]').textContent`)).toContain('Still not found.');

  // Removing the project stays in its menu, under Manage project.
  await page.click(`[data-project-id="${projectId}"] [data-testid=project-menu]`);
  await page.click('[data-testid=context-menu] [data-value=manage]');
  await page.waitFor(`document.querySelector('[data-testid=context-menu] [data-value=remove]')`);
  await page.click('[data-testid=context-menu] [data-value=remove]');
  await page.waitFor(`document.querySelector('[data-testid=confirm-ok]')`);
  await page.click('[data-testid=confirm-ok]');
  await page.waitFor(`!document.querySelector('[data-project-id="${projectId}"]') && !document.querySelector('[data-testid=folder-recovery]')`);
}, 30_000);
