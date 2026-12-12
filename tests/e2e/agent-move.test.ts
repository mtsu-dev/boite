import { afterAll, beforeAll, expect, test } from 'bun:test';
import { mkdirSync, writeFileSync } from 'node:fs';
import { join } from 'node:path';
import { connect, type CoreClient } from '../../packages/core/src/client.ts';
import { rightClick, sidebarBot, sidebarDrawn } from './lib/bots.ts';
import { BrowserPage, freePort } from './lib/cdp.ts';
import { startCore, type RunningCore } from './lib/core.ts';
import { startUi } from './lib/ui.ts';

/*
 * The Move window over two real cores of one group, dark, desktop then phone:
 * it counts the work folder that stays on the mochi's machine and the routines
 * whose command to check on the other one. Cancelled, nothing moves.
 */

const ARTIFACTS = join(import.meta.dir, '.artifacts', 'agent-move');
const DESKTOP = { width: 1440, height: 900, deviceScaleFactor: 1, mobile: false };
const PHONE = { width: 390, height: 844, deviceScaleFactor: 1, mobile: true };
const id = (name: string) => `[data-testid="${name}"]`;
const menu = id('context-menu');

let server: { close(): Promise<void> };
let page: BrowserPage;
let url: string;
const cores: RunningCore[] = [];
const clients: CoreClient[] = [];

async function capture(name: string) {
  await page.settleAnimations();
  await page.screenshot(join(ARTIFACTS, name));
}

beforeAll(async () => {
  mkdirSync(ARTIFACTS, { recursive: true });
  const port = await freePort();
  server = await startUi(port);
  url = `http://127.0.0.1:${port}`;
  page = await BrowserPage.launch({ url: `${url}/?fake=1` });
}, 30_000);
afterAll(async () => {
  for (const client of clients) client.close();
  await page?.close();
  await server?.close();
  for (const core of cores) await core.stop();
}, 30_000);

test('the Move window names the work folder that stays, its files and size, and the routines whose command to check on the other machine', async () => {
  const desk = await startCore({ env: { BOITE_MACHINE_NAME: 'Desk' } });
  cores.push(desk);
  const laptop = await startCore({ env: { BOITE_MACHINE_NAME: 'Laptop' } });
  cores.push(laptop);
  const a = await connect(desk.url, desk.token);
  clients.push(a);
  const b = await connect(laptop.url, laptop.token);
  clients.push(b);
  await Promise.all([a.call('settings.set', { browserOrigins: [url] }), b.call('settings.set', { browserOrigins: [url] })]);
  await a.call('group.create', { name: 'Home' });
  const joined = await b.call('group.join', { invite: (await a.call('group.invite', {})).invite });

  // A paused mochi on the desk: nothing runs. Its work folder holds 40 notes of 2 KB; two of its three routines run a command, one of them off.
  const account = (await a.call('accounts.list', {})).find(entry => entry.providerId === 'echo')!;
  const mochi = await a.call('agents.profile.save', { value: {
    name: 'Iris', domain: 'Release notes', instructions: '', avatar: '', status: 'paused', projectIds: [],
    selection: { providerId: 'echo', accountId: account.id, model: 'echo', effort: null, permissionMode: 'default' },
  } });
  const folder = join(desk.dataDir, 'agent-workspaces', mochi.id, `agent-${mochi.id}`, 'drafts');
  mkdirSync(folder, { recursive: true });
  for (let n = 0; n < 40; n++) writeFileSync(join(folder, `note-${n}.md`), 'x'.repeat(2048));
  const routine = (name: string, check: string | null, enabled = true) => a.call('agents.routine.save', { value: {
    agentId: mochi.id, name, prompt: `Do ${name}.`, schedule: { kind: 'interval', everyMinutes: 60 }, enabled, check, nextAt: null, lastTurnId: null, lastScheduledAt: null,
  } });
  await routine('Nightly build', 'git status --short');
  await routine('Digest', null);
  await routine('Weekly check', 'git log -1', false);
  const preview = await a.call('agents.move.preview', { agentId: mochi.id, machine: joined.self });
  expect(preview.problem).toBeNull();
  expect(preview.left.workFolder).toMatchObject({ files: 40, bytes: 40 * 2048, more: false });
  expect(preview.left.checks).toEqual(['Nightly build', 'Weekly check']);

  await page.send('Emulation.setEmulatedMedia', { features: [{ name: 'prefers-color-scheme', value: 'dark' }] });
  await page.send('Emulation.setDeviceMetricsOverride', DESKTOP);
  await page.evaluate('localStorage.clear()');
  await page.navigate(`${url}/?core=${encodeURIComponent(desk.url)}&token=${encodeURIComponent(desk.token)}`);
  await page.waitFor(`document.querySelector('${id('confirm-ok')}')`);
  await page.click(id('confirm-ok'));
  await page.waitFor(`globalThis.__boiteTest.workspace.machines.filter(machine => machine.store.connection === 'ready').length === 2`, 30_000);

  // Its menu, Move to a machine, then Laptop: the window counts what goes and what stays.
  await page.waitFor(sidebarDrawn(sidebarBot(mochi.id)), 15_000);
  await rightClick(page, sidebarBot(mochi.id));
  await page.waitFor(`document.querySelector('${menu} [data-value="move"]')`);
  await page.click(`${menu} [data-value="move"]`);
  const target = `${menu} [data-value]:not(:disabled)`;
  await page.waitFor(`document.querySelector('${target}')?.textContent.includes('Laptop')`, 15_000);
  await page.click(target);
  await page.waitFor(`document.querySelector('#confirm-body')?.textContent.includes('work folder')`, 15_000);
  const body = await page.text('#confirm-body');
  expect(body).toContain('Does not follow: its work folder (40 files, 80 kB).');
  expect(body).toContain('2 routines run a command: check them on Laptop (you).');
  // Both machines run the same system: no word of it.
  expect(body).not.toContain(' runs ');
  await capture('window-desktop.png');

  await page.send('Emulation.setDeviceMetricsOverride', PHONE);
  await page.waitFor(`(() => { const card = document.querySelector('${id('confirm-dialog')}')?.getBoundingClientRect(); return !!card && card.left >= 0 && card.right <= innerWidth; })()`);
  expect(await page.evaluate(`document.documentElement.scrollWidth <= innerWidth`)).toBe(true);
  await capture('window-phone.png');

  await page.click(id('confirm-cancel'));
  await page.waitFor(`!document.querySelector('${id('confirm-dialog')}')`);
  // Nothing moved: the mochi and its folder stay on the desk.
  expect((await a.call('agents.snapshot', {})).profiles.find(profile => profile.id === mochi.id)?.status).toBe('paused');
  expect((await b.call('agents.snapshot', {})).profiles.some(profile => profile.id === mochi.id)).toBe(false);
  expect((await a.call('agents.move.preview', { agentId: mochi.id })).left.workFolder?.files).toBe(40);
  expect(page.errors()).toEqual([]);
}, 120_000);
