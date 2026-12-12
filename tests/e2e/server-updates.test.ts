import { afterAll, afterEach, beforeAll, beforeEach, expect, test } from 'bun:test';
import { join } from 'node:path';
import { BrowserPage, freePort } from './lib/cdp';
import { startUi } from './lib/ui';

let server: { close(): Promise<void> };
let page: BrowserPage;
let base: string;
const id = (name: string) => `[data-testid="${name}"]`;
// Builder's row in the machine list, and its Boite release in the updates card above it.
const row = `${id('machine-card')}[data-machine-id="http://builder.test"]`;
// Builder's line in the Updates tab, under what only that machine answers.
const updateRow = `${id('machine-updates-row')}[data-machine-id="http://builder.test"]`;
const builderLabel = 'Builder';
const part = `${id('updates-other')}[data-part="boite"]`;
const captureDir = process.env.BOITE_SERVER_UPDATE_CAPTURES ?? join(import.meta.dir, '.artifacts');

beforeAll(async () => { const port = await freePort(); base = `http://127.0.0.1:${port}`; server = await startUi(port); }, 90_000);
beforeEach(async () => { page = await BrowserPage.launch({ url: `${base}/?fake=1&machines=1&open=recent` }); }, 30_000);
afterEach(async () => { await page?.close(); }, 15_000);
afterAll(async () => { await server?.close(); }, 30_000);

async function size(width: number) {
  await page.send('Emulation.setDeviceMetricsOverride', { width, height: 900, deviceScaleFactor: 1, mobile: width < 720 });
}
async function machines() {
  await page.waitFor(`window.__boiteTest?.workspace.machines.length === 2`);
  // Settings is also reached through the visible menu below; this opens its page after a reload.
  await page.evaluate(`window.__boiteTest.workspace.active.showSettings('machines')`);
  await page.waitFor(`document.querySelector('${row} ${id('machine-updates-state')}')`);
}
/** Machines opens on its list; the release card stands in the Updates tab beside it. */
async function tab(name: 'machines' | 'updates') {
  await page.click(id(`machines-tab-${name}`));
  await page.waitFor(`document.querySelector('${id(`machines-panel-${name}`)}')`);
}
async function capture(name: string) {
  await page.settleAnimations();
  expect(await page.evaluate('document.documentElement.scrollWidth <= innerWidth')).toBe(true);
  await page.screenshot(join(captureDir, `server-update-${name}.png`));
}
const state = () => page.evaluate<string>(`document.querySelector('${row} ${id('machine-updates-state')}')?.dataset.state ?? ''`);
const builderPart = () => page.evaluate<string>(`[...document.querySelectorAll('${part}')].find(item => item.textContent.includes('${builderLabel}'))?.textContent ?? ''`);
/** Update starts every pending part at once, with no confirmation, and Builder's server can be stopped while it downloads or waits. */
async function updateAndCancel(prefix: string) {
  expect(await page.evaluate(`document.querySelector('${id('updates-run-all')}').disabled`)).toBe(false);
  await page.click(id('updates-run-all'));
  await page.waitFor(`document.querySelector('${id('server-update-cancel')}') && !document.querySelector('${id('server-update-cancel')}').disabled`);
  expect(await page.evaluate(`document.querySelector('${id('confirm-dialog')}') === null`)).toBe(true);
  expect(await page.evaluate(`window.__boiteTest.workspace.machines.find(machine => machine.id === 'http://builder.test').store.serverUpdater.snapshot.phase`)).toMatch(/^(downloading|waiting)$/);
  await capture(`running-${prefix}`);
  await page.click(id('server-update-cancel'));
  await page.waitFor(`window.__boiteTest.workspace.machines.find(machine => machine.id === 'http://builder.test').store.serverUpdater.snapshot.phase === 'available'`);
  await page.waitFor(`document.querySelector('${id('server-update-cancel')}') === null`);
  expect(await builderPart()).toContain('2.0.0-beta.2');
}

test('a server release shows in the footer and in Machines, and actions target their owning machine', async () => {
  await size(1400);
  await machines();
  // Up to date: the row says so, and nothing of Builder waits in the card.
  await page.waitFor(`document.querySelector('${row} ${id('machine-updates-state')}')?.dataset.state === 'current'`);
  expect(await page.evaluate(`document.querySelector('${id('nav-updates')}') === null`)).toBe(true);
  await tab('updates');
  await page.waitFor(`document.querySelector('${id('app-updates-card')}')`);
  expect(await builderPart()).toBe('');
  // Builder runs the version the card heads with: its row does not repeat it, the head says it once.
  expect(await page.evaluate(`window.__boiteTest.workspace.machines.find(machine => machine.id === 'http://builder.test').store.core.version`)).toBe('2.0.0-beta.1');
  expect(await page.text(id('updates-version'))).toContain('2.0.0-beta.1');
  await tab('machines');
  expect(await page.evaluate(`document.querySelector('${row} ${id('machine-version')}') === null`)).toBe(true);
  await capture('current-desktop');
  await page.navigate(`${base}/?fake=1&machines=1&open=recent&serverUpdate=available`);
  await page.waitFor(`document.querySelector('${id('nav-settings')}') && window.__boiteTest?.workspace.machines.length === 2`);
  await page.waitFor(`document.querySelector('${id('nav-updates')}')`);
  const active = await page.evaluate('window.__boiteTest.workspace.active.machineId');
  await page.click(id('nav-settings'));
  await page.waitFor(`document.querySelector('${id('settings-tab-machines')}')`);
  await page.click(id('settings-tab-machines'));
  await page.waitFor(`document.querySelector('${row} ${id('machine-updates-state')}')?.dataset.state === 'available'`);
  // The row's state leads to the Updates tab, where the offer stands.
  await page.click(`${row} ${id('machine-updates-state')}`);
  await page.waitFor(`document.querySelector('${id('machines-panel-updates')}')`);
  await page.waitFor(`[...document.querySelectorAll('${part}')].some(item => item.textContent.includes('${builderLabel}'))`);
  expect(await page.evaluate('window.__boiteTest.workspace.active.machineId')).toBe(active);
  const offer = await builderPart();
  expect(offer).toContain('2.0.0-beta.1');
  expect(offer).toContain('2.0.0-beta.2');
  await capture('available-desktop');
  await updateAndCancel('desktop');
  await tab('machines');
  expect(await state()).toBe('available');
  // Other machines keep their own offer and cannot inherit Builder's install or cancel.
  expect(await page.evaluate(`window.__boiteTest.workspace.machines.find(machine => machine.id !== 'http://builder.test').store.serverUpdater.snapshot.phase`)).toBe('available');
}, 45_000);

test('an Android server offers and cancels its update on desktop and phone', async () => {
  for (const [width, label] of [[1400, 'desktop'], [390, 'phone']] as const) {
    // Load first, then resize: narrowing a page that shows Settings moves its overlay through history asynchronously,
    // and a navigation issued meanwhile is taken back to the previous page.
    await page.navigate(`${base}/?fake=1&machines=1&open=recent&serverMode=android&serverUpdate=idle`);
    await size(width);
    await page.waitFor(`window.__boiteTest?.workspace.machines.length === 2`);
    await page.evaluate(`window.__boiteTest.workspace.active.showSettings('machines')`);
    await page.waitFor(`document.querySelector('${row}')`);
    await page.waitFor(`window.__boiteTest.workspace.machines.find(machine => machine.id === 'http://builder.test').store.harnessUpdates.some(agent => agent.checkedAt !== null)`);
    expect(await state()).toBe('');
    await page.waitFor(`!window.__boiteTest.workspace.machines.find(machine => machine.id === 'http://builder.test').store.serverUpdater.busy`);
    await page.evaluate(`(() => { const updater = window.__boiteTest.workspace.machines.find(machine => machine.id === 'http://builder.test').store.serverUpdater;
      updater.apply({ ...updater.snapshot, phase: 'error', error: 'Android server controller does not support managed updates; run boite-server update in Termux once' }); })()`);
    await page.waitFor(`document.querySelector('${row} ${id('machine-updates-state')}')?.dataset.state === 'failed'`);
    // The error shows once, under Builder's line in the Updates tab, and not again in the Boite card above it.
    await tab('updates');
    await page.waitFor(`document.querySelector('${updateRow} ${id('machine-update-failure')}')?.textContent.includes('run boite-server update in Termux once')`);
    expect(await page.evaluate(`document.querySelector('${id('app-updates-card')}').textContent.includes('run boite-server update in Termux once')`)).toBe(false);
    await capture(`android-check-error-${label}`);
    await page.navigate(`${base}/?fake=1&machines=1&open=recent&serverMode=android&serverUpdate=available`);
    await machines();
    await page.waitFor(`document.querySelector('${row} ${id('machine-updates-state')}')?.dataset.state === 'available'`);
    expect(await page.evaluate(`window.__boiteTest.workspace.machines.find(machine => machine.id === 'http://builder.test').store.serverUpdater.snapshot.mode`)).toBe('android');
    await tab('updates');
    expect(await builderPart()).toContain('2.0.0-beta.2');
    await capture(`android-available-${label}`);
    await updateAndCancel(`android-${label}`);
  }
}, 45_000);

test('the phone can update and cancel its server without overflowing the screen', async () => {
  await size(390);
  await page.navigate(`${base}/?fake=1&machines=1&open=recent&serverUpdate=available`);
  await machines();
  await tab('updates');
  await page.waitFor(`[...document.querySelectorAll('${part}')].some(item => item.textContent.includes('${builderLabel}'))`);
  await capture('available-phone');
  await page.click(id('updates-run-all'));
  await page.waitFor(`document.querySelector('${id('server-update-cancel')}') && !document.querySelector('${id('server-update-cancel')}').disabled`);
  // The cancel stays on screen beside Builder's row.
  expect(await page.evaluate(`document.querySelector('${id('server-update-cancel')}').getBoundingClientRect().right <= innerWidth`)).toBe(true);
  await capture('running-phone');
  await page.click(id('server-update-cancel'));
  await page.waitFor(`window.__boiteTest.workspace.machines.find(machine => machine.id === 'http://builder.test').store.serverUpdater.snapshot.phase === 'available'`);
  await page.waitFor(`document.querySelector('${id('server-update-cancel')}') === null`);
  expect(await builderPart()).toContain('2.0.0-beta.2');
}, 45_000);
