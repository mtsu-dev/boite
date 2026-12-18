import { afterAll, beforeAll, expect, test } from 'bun:test';
import { mkdirSync, writeFileSync } from 'node:fs';
import { join } from 'node:path';
import type { CoreClient } from '../../packages/core/src/client.ts';
import { VIEW_EXAMPLE } from '../../packages/core/src/view-example.ts';
import { startTestCore, waitFor, type TestCore } from '../../packages/core/test/harness.ts';
import { BrowserPage } from './lib/cdp.ts';
import { mintPairing } from './lib/core.ts';
import { mobileAction, screensSettled } from './lib/mobile.ts';
import { ensureProductionUi } from './lib/prod-ui.ts';

/*
 * Keep the screen on while the open conversation works, on a paired phone and a
 * real core: the hold follows the turn, the page going to the background and
 * back, the connection dropping and returning, and a device that refuses, as
 * one under battery saver does. The browser's Screen Wake Lock stands in for
 * the phone's: it counts requests and refuses on demand, and the page is hidden
 * and shown as Android does when the app leaves the front.
 */

const ARTIFACTS = join(import.meta.dir, '.artifacts');
const id = (name: string) => `[data-testid="${name}"]`;

/** Runs before the page: a wake lock that records, a visibility the test sets, and the page's sockets to close. */
const DEVICE = `(() => {
  const wake = window.__wake = { requests: 0, releases: 0, held: 0, refuse: false };
  const sentinels = new Set();
  const letGo = (sentinel) => {
    if (!sentinels.delete(sentinel)) return;
    wake.held = sentinels.size;
    sentinel.dispatchEvent(new Event('release'));
  };
  Object.defineProperty(navigator, 'wakeLock', { configurable: true, value: { request: async (type) => {
    wake.requests++;
    if (type !== 'screen' || wake.refuse || document.hidden) throw new DOMException('Battery saver is on', 'NotAllowedError');
    const sentinel = new EventTarget();
    sentinel.type = 'screen';
    sentinel.release = async () => { if (sentinels.has(sentinel)) wake.releases++; letGo(sentinel); };
    sentinels.add(sentinel);
    wake.held = sentinels.size;
    return sentinel;
  } } });
  let hidden = false;
  Object.defineProperty(Document.prototype, 'hidden', { configurable: true, get: () => hidden });
  Object.defineProperty(Document.prototype, 'visibilityState', { configurable: true, get: () => hidden ? 'hidden' : 'visible' });
  window.__setHidden = (next) => {
    hidden = next;
    // A browser lets every screen lock go when the page hides.
    if (next) for (const sentinel of [...sentinels]) letGo(sentinel);
    document.dispatchEvent(new Event('visibilitychange'));
  };
  const Native = WebSocket;
  window.__sockets = [];
  // Offline, a new socket reaches nothing, as with the phone's network down.
  window.WebSocket = class extends Native { constructor(url, ...rest) { super(window.__offline ? 'ws://127.0.0.1:9/' : url, ...rest); window.__sockets.push(this); } };
  try { localStorage.setItem('boite.keepScreenOn', 'on'); } catch {}
})()`;

let harness: TestCore;
let owner: CoreClient;
let accountId = '';
let projectId = '';
let projectPath = '';

beforeAll(async () => {
  ensureProductionUi();
  harness = await startTestCore();
  owner = await harness.connect();
  accountId = (await owner.call('accounts.list', {})).find(account => account.providerId === 'echo')!.id;
  projectPath = join(harness.dataDir, 'release-notes');
  mkdirSync(projectPath, { recursive: true });
  projectId = (await owner.call('projects.add', { path: projectPath })).id;
}, 120_000);

afterAll(async () => {
  owner?.close();
  await harness?.stop();
}, 30_000);

const wake = (page: BrowserPage) => page.evaluate<{ requests: number; releases: number; held: number }>('({ ...window.__wake })');
const turnRuns = (threadId: string) => harness.core.journal.listTurns(threadId).some(turn => turn.status === 'running' || turn.status === 'queued');

test('a phone keeps its screen on while the open conversation works, and lets it go in the background, offline, at rest and when refused', async () => {
  const thread = await owner.call('threads.create', { projectId, providerId: 'echo', accountId, title: 'Ship the release notes' });
  const page = await BrowserPage.launch({ url: 'about:blank', windowSize: { width: 1280, height: 900 } });
  try {
    await page.send('Page.addScriptToEvaluateOnNewDocument', { source: DEVICE });
    await page.send('Emulation.setDeviceMetricsOverride', { width: 390, height: 844, deviceScaleFactor: 2, mobile: true });
    await page.send('Emulation.setTouchEmulationEnabled', { enabled: true, maxTouchPoints: 5 });
    await page.navigate(await mintPairing(harness));
    await page.waitFor(`document.querySelector('${id('status-connection')}')?.dataset.state === 'ready'`, 30_000);
    await mobileAction(page, 'mobile-conversations');
    await page.waitFor(screensSettled);
    await page.click(id(`mobile-thread-${thread.id}`));
    await page.waitFor(screensSettled);
    // The conversation at rest holds nothing.
    expect(await wake(page)).toMatchObject({ requests: 0, held: 0 });

    await owner.call('turns.start', { threadId: thread.id, prompt: 'Draft the notes [sleep:60000]' });
    await page.waitFor('window.__wake.held === 1');
    // The turn's stream of events asks for nothing more.
    await Bun.sleep(1_000);
    expect(await wake(page)).toMatchObject({ requests: 1, held: 1 });

    // The app leaves the front: the browser lets go, nothing asks while hidden; back in front, one new hold.
    await page.evaluate('window.__setHidden(true)');
    await Bun.sleep(300);
    expect(await wake(page)).toMatchObject({ requests: 1, held: 0 });
    await page.evaluate('window.__setHidden(false)');
    await page.waitFor('window.__wake.held === 1');
    expect((await wake(page)).requests).toBe(2);

    // The thread list covers the conversation: given back; the conversation shown again: held again.
    await page.click(id('mobile-back'));
    await page.waitFor('window.__wake.held === 0');
    await page.waitFor(screensSettled);
    await page.click(id(`mobile-thread-${thread.id}`));
    await page.waitFor('window.__wake.held === 1');
    // The panel covers the conversation on a phone: given back; closed: held again.
    await page.click(id('panel-toggle'));
    await page.waitFor(`document.querySelector('${id('right-panel')}')`);
    await page.waitFor('window.__wake.held === 0');
    await page.click(id('panel-close'));
    await page.waitFor(`!document.querySelector('${id('right-panel')}')`);
    await page.waitFor('window.__wake.held === 1');
    // A dialog over the conversation waits on the user: given back; shut with Back: held again.
    await page.click(id('thread-menu-trigger'));
    await page.waitFor(`document.querySelector('${id('thread-menu-trigger-menu')}')`);
    await page.click(`${id('thread-menu-trigger-menu')} [data-value=export-thread]`);
    await page.waitFor(`document.querySelector('${id('thread-export-dialog')}')?.open`);
    await page.waitFor('window.__wake.held === 0');
    await page.evaluate('history.back()');
    await page.waitFor(`!document.querySelector('${id('thread-export-dialog')}')`);
    await page.waitFor('window.__wake.held === 1');
    // Linked threads, picked in the panel: the panel shuts and its dialog takes the screen, nothing is held behind it.
    await page.click(id('panel-toggle'));
    await page.waitFor(`document.querySelector('${id('panel-add')}')`);
    await page.waitFor('window.__wake.held === 0');
    const covered = (await wake(page)).requests;
    await page.click(id('panel-add'));
    await page.waitFor(`document.querySelector('${id('panel-add-menu')}:not(.closing) [data-value="coordination"]')`);
    await page.click(`${id('panel-add-menu')}:not(.closing) [data-value="coordination"]`);
    await page.waitFor(`document.querySelector('${id('coordination-dialog')}')?.open && !document.querySelector('${id('right-panel')}')`);
    await Bun.sleep(500);
    expect(await wake(page)).toMatchObject({ requests: covered, held: 0 });
    await page.evaluate('history.back()');
    await page.waitFor(`!document.querySelector('${id('coordination-dialog')}')`);
    await page.waitFor('window.__wake.held === 1');
    // Move to project: its picker waits on the user, the same.
    await page.click(id('thread-menu-trigger'));
    const menu = `${id('thread-menu-trigger-menu')}:not(.closing)`;
    // On a desktop the group opens beside its row.
    const move = `${menu} [data-value=move], ${id('menu-cascade')} [data-value=move]`;
    await page.waitFor(`document.querySelector('${move}, ${menu} [data-value=more]')`);
    if (!await page.evaluate<boolean>(`!!document.querySelector('${move}')`)) await page.click(`${menu} [data-value=more]`);
    await page.waitFor(`document.querySelector('${move}')`);
    await page.click(move);
    await page.waitFor(`document.querySelector('${id('move-project-menu')}')`);
    await page.waitFor('window.__wake.held === 0');
    await page.send('Input.dispatchKeyEvent', { type: 'keyDown', key: 'Escape', code: 'Escape', windowsVirtualKeyCode: 27 });
    await page.send('Input.dispatchKeyEvent', { type: 'keyUp', key: 'Escape', code: 'Escape', windowsVirtualKeyCode: 27 });
    await page.waitFor(`!document.querySelector('${id('move-project-menu')}')`);
    await page.waitFor('window.__wake.held === 1');
    // The search palette, from a keyboard: it covers the conversation, the same.
    await page.send('Input.dispatchKeyEvent', { type: 'keyDown', key: 'k', code: 'KeyK', modifiers: 2, windowsVirtualKeyCode: 75 });
    await page.send('Input.dispatchKeyEvent', { type: 'keyUp', key: 'k', code: 'KeyK', modifiers: 2, windowsVirtualKeyCode: 75 });
    await page.waitFor(`document.querySelector('${id('palette-input')}')`);
    await page.waitFor('window.__wake.held === 0');
    await page.send('Input.dispatchKeyEvent', { type: 'keyDown', key: 'Escape', code: 'Escape', windowsVirtualKeyCode: 27 });
    await page.send('Input.dispatchKeyEvent', { type: 'keyUp', key: 'Escape', code: 'Escape', windowsVirtualKeyCode: 27 });
    await page.waitFor(`!document.querySelector('${id('palette-input')}')`);
    await page.waitFor('window.__wake.held === 1');

    // The connection drops: given back at once; it returns with the turn still running: held again.
    const before = await wake(page);
    await page.evaluate('window.__sockets.forEach(socket => socket.close())');
    await page.waitFor('window.__wake.held === 0');
    await page.waitFor(`document.querySelector('${id('status-connection')}')?.dataset.state === 'ready'`, 30_000);
    await page.waitFor('window.__wake.held === 1');
    expect((await wake(page)).releases).toBe(before.releases + 1);

    // Battery saver: the device refuses. The switch says so, and nothing asks again while the work goes on.
    const asked = (await wake(page)).requests;
    await page.evaluate('window.__wake.refuse = true; window.__setHidden(true)');
    await page.waitFor('window.__wake.held === 0');
    await page.evaluate('window.__setHidden(false)');
    await page.waitFor(`window.__wake.requests === ${asked + 1}`);
    const refused = await wake(page);
    expect(refused.held).toBe(0);
    await Bun.sleep(1_500);
    expect((await wake(page)).requests).toBe(refused.requests);
    await mobileAction(page, 'mobile-settings');
    await page.click(`${id('mobile-settings-home')} ${id('settings-tab-general')}`);
    await page.waitFor(screensSettled);
    await page.click(id('mobile-settings-conversations'));
    await page.waitFor(screensSettled);
    await page.waitFor(`document.querySelector('${id('setting-keep-screen-on')}')?.checked === true && document.querySelector('${id('keep-screen-on-notice')}')`);
    expect(await page.text(id('keep-screen-on-notice'))).toContain('battery saver');
    await page.evaluate(`document.getElementById(document.querySelector('${id('setting-keep-screen-on')}').id)?.closest('.setting-field')?.scrollIntoView({ block: 'center' })`);
    await page.screenshot(join(ARTIFACTS, 'keep-screen-on-phone-refused.png'));

    // Battery saver off, back to the conversation: one request, held until the turn ends.
    await page.evaluate('window.__wake.refuse = false');
    await mobileAction(page, 'mobile-conversations');
    await page.waitFor(screensSettled);
    await page.click(id(`mobile-thread-${thread.id}`));
    await page.waitFor('window.__wake.held === 1');
    await owner.call('turns.stop', { threadId: thread.id });
    await waitFor(() => !turnRuns(thread.id), 15_000);
    await page.waitFor('window.__wake.held === 0');

    // Switched off, the next turn holds nothing.
    await page.evaluate(`localStorage.removeItem('boite.keepScreenOn'); window.dispatchEvent(new StorageEvent('storage', { key: 'boite.keepScreenOn' }))`);
    const off = await wake(page);
    await owner.call('turns.start', { threadId: thread.id, prompt: 'Once more [sleep:60000]' });
    await waitFor(() => turnRuns(thread.id), 15_000);
    await page.waitFor(`document.querySelector('${id('composer-stop')}')`);
    expect((await wake(page)).requests).toBe(off.requests);
    await owner.call('turns.stop', { threadId: thread.id });
    await waitFor(() => !turnRuns(thread.id), 15_000);
  } finally {
    await page.close();
  }
}, 120_000);

test('a page of the chat opened full screen hides the conversation: the hold is given back until it closes', async () => {
  const thread = await owner.call('threads.create', { projectId, providerId: 'echo', accountId, permissionMode: 'default', title: 'How a pendulum swings' });
  mkdirSync(join(projectPath, '.boite', 'views'), { recursive: true });
  writeFileSync(join(projectPath, '.boite', 'views', 'pendulum.html'), VIEW_EXAMPLE);
  const page = await BrowserPage.launch({ url: 'about:blank', windowSize: { width: 1280, height: 900 } });
  try {
    await page.send('Page.addScriptToEvaluateOnNewDocument', { source: DEVICE });
    await page.send('Emulation.setDeviceMetricsOverride', { width: 390, height: 844, deviceScaleFactor: 2, mobile: true });
    await page.navigate(await mintPairing(harness));
    await page.waitFor(`document.querySelector('${id('status-connection')}')?.dataset.state === 'ready'`, 30_000);
    await mobileAction(page, 'mobile-conversations');
    await page.waitFor(screensSettled);
    await page.click(id(`mobile-thread-${thread.id}`));
    await page.waitFor(screensSettled);

    // An earlier answer published a page, drawn in the chat once that turn ended.
    await owner.call('turns.start', { threadId: thread.id, prompt: 'A pendulum trades height for speed.\n\n[permission]Drag the sliders.' });
    await page.waitFor(`document.querySelector('${id('permission-card')}')`);
    await owner.call('artifacts.view', { threadId: thread.id, path: '.boite/views/pendulum.html' });
    const [permission] = await owner.call('permissions.list', { threadId: thread.id });
    await owner.call('permissions.answer', { requestId: permission!.id, decision: 'allow' });
    await waitFor(() => !turnRuns(thread.id), 15_000);
    await page.waitFor(`document.querySelector('${id('inline-view')}')?.dataset.ready === 'true'`, 30_000);

    await owner.call('turns.start', { threadId: thread.id, prompt: 'Now the period [sleep:60000]' });
    await page.waitFor('window.__wake.held === 1');
    await page.screenshot(join(ARTIFACTS, 'keep-screen-on-phone-working.png'));
    // The page takes the whole screen: the conversation is out of sight, the screen may sleep.
    await page.evaluate(`document.querySelector('${id('inline-view-expand')}').click()`);
    await page.waitFor(`document.querySelector('${id('inline-view-stage')}').matches(':popover-open')`);
    await page.waitFor('window.__wake.held === 0');
    await page.screenshot(join(ARTIFACTS, 'keep-screen-on-phone-full-view.png'));
    // Closed with the turn still running: the conversation is back in sight, held again.
    await page.evaluate(`document.querySelector('${id('inline-view-collapse')}').click()`);
    await page.waitFor(`!document.querySelector('${id('inline-view-stage')}').matches(':popover-open')`);
    await page.waitFor('window.__wake.held === 1');
    await owner.call('turns.stop', { threadId: thread.id });
    await waitFor(() => !turnRuns(thread.id), 15_000);
    await page.waitFor('window.__wake.held === 0');
  } finally {
    await page.close();
  }
}, 120_000);

test('a turn that ends while the phone is offline asks for nothing once it is back, on the status it last heard', async () => {
  const thread = await owner.call('threads.create', { projectId, providerId: 'echo', accountId, title: 'Check the changelog' });
  const page = await BrowserPage.launch({ url: 'about:blank', windowSize: { width: 1280, height: 900 } });
  try {
    await page.send('Page.addScriptToEvaluateOnNewDocument', { source: DEVICE });
    await page.send('Emulation.setDeviceMetricsOverride', { width: 390, height: 844, deviceScaleFactor: 2, mobile: true });
    await page.navigate(await mintPairing(harness));
    await page.waitFor(`document.querySelector('${id('status-connection')}')?.dataset.state === 'ready'`, 30_000);
    await mobileAction(page, 'mobile-conversations');
    await page.waitFor(screensSettled);
    await page.click(id(`mobile-thread-${thread.id}`));
    await page.waitFor(screensSettled);
    await owner.call('turns.start', { threadId: thread.id, prompt: 'Read it through [sleep:60000]' });
    await page.waitFor('window.__wake.held === 1');

    // The network goes, and the turn ends meanwhile: the phone last heard it running.
    await page.evaluate('window.__offline = true; window.__sockets.forEach(socket => socket.close())');
    await page.waitFor('window.__wake.held === 0');
    const offline = await wake(page);
    await owner.call('turns.stop', { threadId: thread.id });
    await waitFor(() => !turnRuns(thread.id), 15_000);
    await page.evaluate('window.__offline = false');
    await page.waitFor(`document.querySelector('${id('status-connection')}')?.dataset.state === 'ready'`, 30_000);
    // Caught up: the open conversation shows the turn over, its Stop gone.
    await page.waitFor(`!document.querySelector('${id('composer-stop')}')`, 15_000);
    await Bun.sleep(300);
    expect(await wake(page)).toMatchObject({ requests: offline.requests, held: 0 });
  } finally {
    await page.close();
  }
}, 120_000);

test('the switch shows in a desktop browser too, in French, under In the conversation, and stays off until turned on', async () => {
  const page = await BrowserPage.launch({ url: 'about:blank', locale: 'fr', windowSize: { width: 1280, height: 860 } });
  try {
    await page.send('Page.addScriptToEvaluateOnNewDocument', { source: DEVICE.replace(`try { localStorage.setItem('boite.keepScreenOn', 'on'); } catch {}`, '') });
    await page.navigate(await mintPairing(harness));
    await page.waitFor(`document.querySelector('${id('status-connection')}')?.dataset.state === 'ready'`, 30_000);
    await page.click(id('nav-settings'));
    await page.type(id('settings-search'), 'écran allumé');
    await page.click(id('settings-search-result'));
    await page.waitFor(`document.querySelector('${id('setting-keep-screen-on')}')?.checked === false`);
    await page.click(id('setting-keep-screen-on'));
    await page.waitFor(`document.querySelector('${id('setting-keep-screen-on')}')?.checked === true`);
    expect(await page.evaluate<string | null>(`localStorage.getItem('boite.keepScreenOn')`)).toBe('on');
    expect(await page.evaluate<string>(`document.querySelector('${id('setting-keep-screen-on')}').closest('.setting-field').textContent`)).toContain('Garder l\'écran allumé pendant que la conversation ouverte travaille');
    await page.evaluate(`document.querySelector('${id('setting-keep-screen-on')}').closest('.setting-field').scrollIntoView({ block: 'center' })`);
    // The switch's slide and the search's highlight end before the capture.
    await Bun.sleep(800);
    await page.screenshot(join(ARTIFACTS, 'keep-screen-on-desktop.png'));
  } finally {
    await page.close();
  }
}, 60_000);
