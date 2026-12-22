import { afterAll, beforeAll, expect, test } from 'bun:test';
import { join } from 'node:path';
import { BrowserPage, freePort } from './lib/cdp.ts';
import { startUi } from './lib/ui.ts';

let page: BrowserPage;
let server: { close(): Promise<void> };
beforeAll(async () => {
  const port = await freePort();
  server = await startUi(port);
  page = await BrowserPage.launch({ url: `http://127.0.0.1:${port}/?fake=1` });
  await page.waitFor(`window.__boiteTest?.workspace.active.connection === 'ready'`);
}, 60000);
afterAll(async () => { await page?.close(); await server?.close(); }, 30_000);

async function capture(name: string) {
  await page.settleAnimations();
  await page.screenshot(join(import.meta.dir, '.artifacts', name));
}

test('only a direct handoff puts a mochi in the thread menu on desktop and phone', async () => {
  await page.send('Emulation.setDeviceMetricsOverride', { width: 1280, height: 900, deviceScaleFactor: 1, mobile: false });
  // A historical project assignment alone leaves the menu empty.
  const ids = await page.evaluate(`(async () => {
    const store = window.__boiteTest.workspace.active;
    const first = (await store.client.call('agents.snapshot', {})).profiles.find(agent => agent.status === 'active');
    const agent = first?.projectIds?.includes('p-boite') ? first
      : await store.client.call('agents.profile.save', { value: first ? { ...first, projectIds: [...(first.projectIds ?? []), 'p-boite'] }
        : { name: 'Mira', domain: 'Looks after boite', instructions: '', avatar: '', status: 'active', projectIds: ['p-boite'],
          selection: { providerId: 'claude', accountId: 'a-claude-main', model: null, effort: null, permissionMode: 'default' } } });
    const thread = store.threads.find(t => t.projectId === 'p-boite' && !t.archived && !t.agentSessionId && !t.parentThreadId);
    if (store.openThread?.id !== thread.id) await window.__boiteTest.workspace.select(store, thread.id);
    return { agent: agent.id, name: agent.name, thread: thread.id };
  })()`) as { agent: string; name: string; thread: string };
  // The header no longer carries a chip: the bot heads the title menu's named group, its row keeping the chip's id.
  const menu = '[data-testid="thread-menu-trigger-menu"]';
  // A phone swaps the group in place; a desktop opens it beside its row.
  const chip = `${menu} [data-value="thread-entrusted-chip"], [data-testid="menu-cascade"] [data-value="thread-entrusted-chip"]`;
  const closeMenu = async () => {
    // A desktop's first Escape closes the group's panel, the second the menu.
    for (let i = 0; i < 2 && await page.evaluate<boolean>(`!!document.querySelector('${menu}:not(.closing)')`); i++) {
      await page.send('Input.dispatchKeyEvent', { type: 'keyDown', key: 'Escape', code: 'Escape', windowsVirtualKeyCode: 27 });
      await page.send('Input.dispatchKeyEvent', { type: 'keyUp', key: 'Escape', code: 'Escape', windowsVirtualKeyCode: 27 });
    }
    await page.waitFor(`!document.querySelector('${menu}')`);
  };
  const openGroup = async () => {
    const deadline = Date.now() + 10_000;
    while (true) {
      await page.waitFor(`document.querySelector('[data-testid="thread-menu-trigger"]')?.getBoundingClientRect().width > 0`);
      await page.click('[data-testid="thread-menu-trigger"]');
      await page.waitFor(`document.querySelector('${menu} [data-value="more"]')`);
      await page.click(`${menu} [data-value="more"]`);
      if (await page.evaluate(`document.querySelector('${chip}')?.getBoundingClientRect().width > 0`)) return;
      if (Date.now() >= deadline) throw new Error('resident agent row did not appear in thread menu');
      await closeMenu();
      await Bun.sleep(250);
    }
  };
  await page.waitFor(`document.querySelector('[data-testid="thread-menu-trigger"]')?.getBoundingClientRect().width > 0`);
  await page.click('[data-testid="thread-menu-trigger"]');
  await page.waitFor(`document.querySelector('${menu} [data-value="more"]')`);
  await page.click(`${menu} [data-value="more"]`);
  expect(await page.evaluate(`document.querySelector('[data-value="thread-resident-chip"], [data-value="thread-entrusted-chip"]') === null`)).toBe(true);
  await closeMenu();
  await page.evaluate(`window.__boiteTest.workspace.active.client.call('agents.entrust', ${JSON.stringify({ threadId: ids.thread, agentId: ids.agent })})`);
  await openGroup();
  // The row shows what it does, with the bot's name; the sentence stays in its tooltip.
  expect(await page.evaluate(`document.querySelector('${chip}').title`)).toBe(`Handled by ${ids.name}`);
  expect((await page.text(chip)).trim()).toBe(`Open ${ids.name}`);
  await capture('resident-agent-desktop.png');
  await closeMenu();

  await page.send('Emulation.setDeviceMetricsOverride', { width: 390, height: 844, deviceScaleFactor: 1, mobile: true });
  await openGroup();
  await capture('resident-agent-header-phone.png');
  expect(await page.evaluate(`document.documentElement.scrollWidth <= innerWidth`)).toBe(true);
  await closeMenu();

  // The row opens the agent's conversation on the Agents page.
  await page.send('Emulation.setDeviceMetricsOverride', { width: 1280, height: 900, deviceScaleFactor: 1, mobile: false });
  await openGroup();
  await page.click(chip);
  await page.waitFor(`window.__boiteTest.workspace.active.page === 'agents' && document.querySelector('[data-testid="agent-header"]')?.textContent.includes(${JSON.stringify(ids.name)})`);
}, 60000);
