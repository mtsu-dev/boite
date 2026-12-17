import { afterAll, beforeAll, expect, test } from 'bun:test';
import { mkdirSync } from 'node:fs';
import { join } from 'node:path';
import { openBot } from './lib/bots.ts';
import { BrowserPage, freePort } from './lib/cdp.ts';
import { startUi } from './lib/ui.ts';

/*
 * A mochi's request for access to this machine, waiting, open and closed, at
 * desktop and small phone widths on the fake client, which stands in for
 * BoiteOS on `?host=1` (docs/internals/host-access.md), and the switch in its
 * settings.
 */
const ARTIFACTS = join(import.meta.dir, '.artifacts', 'host-access');
const DESKTOP = { width: 1280, height: 800, deviceScaleFactor: 1, mobile: false };
const SMALL_PHONE = { width: 360, height: 640, deviceScaleFactor: 1, mobile: true };
const URL_PATH = '/?fake=1&host=1';

let page: BrowserPage;
let server: { close(): Promise<void> };
let port: number;
beforeAll(async () => {
  mkdirSync(ARTIFACTS, { recursive: true });
  port = await freePort();
  server = await startUi(port);
  page = await BrowserPage.launch({ url: `http://127.0.0.1:${port}${URL_PATH}` });
  await page.waitFor(`document.querySelector('[data-testid="sidebar-mochis-add"], [data-testid="mobile-agents"]')`);
}, 60000);
afterAll(async () => { await page?.close(); await server?.close(); }, 30_000);

async function capture(name: string) {
  // The fake's seeded contact request floats over the chat's corner and is not this card's.
  await page.evaluate(`document.querySelector('[data-testid="contact-request-dismiss"]')?.click()`);
  await page.settleAnimations();
  await page.screenshot(join(ARTIFACTS, name));
}

const visible = (selector: string) => `[...document.querySelectorAll('${selector}')].find(node => node.getBoundingClientRect().width > 0)`;

/** The card on screen in a state: its buttons whole in the window and taking a click, and nothing wider than the window. */
const card = (state: string) => `(() => {
  const card = ${visible(`[data-testid="host-access-card"][data-state="${state}"]`)};
  if (!card) return null;
  const hit = (selector) => {
    const button = card.querySelector(selector);
    if (!button) return false;
    const box = button.getBoundingClientRect();
    const at = document.elementFromPoint(box.x + box.width / 2, box.y + box.height / 2);
    return box.height > 0 && box.top >= 0 && box.bottom <= innerHeight + 0.5 && box.left >= 0 && box.right <= innerWidth + 0.5 && button.contains(at);
  };
  return { refuse: hit('[data-testid="host-access-refuse"]'), allow: hit('[data-testid="host-access-allow"]'), close: hit('[data-testid="host-access-close"]'),
    allowFocused: document.activeElement === card.querySelector('[data-testid="host-access-allow"]'),
    commands: card.querySelectorAll('[data-testid="host-access-command"]').length, changed: card.querySelectorAll('[data-testid="host-access-changed"] li').length,
    fits: document.documentElement.scrollWidth <= innerWidth };
})()`;

async function keeper(): Promise<string> {
  return page.evaluate<string>(`(async () => {
    const snapshot = await window.__boiteTest.workspace.active.client.call('agents.snapshot', {});
    return snapshot.profiles.find(p => p.name === 'Keeper').id;
  })()`);
}

async function phone() {
  await page.send('Emulation.setDeviceMetricsOverride', SMALL_PHONE);
  // A desk the wide layout opened beside the chat covers it on a phone.
  await page.evaluate(`document.querySelector('[data-testid="panel-close"]')?.click()`);
  await page.waitFor(`!document.querySelector('[data-testid="panel-close"]')?.getBoundingClientRect().width`);
}

test('Keeper\'s request waits over the composer, runs its commands once allowed and leaves a receipt once closed, on a desktop and a small phone', async () => {
  await page.send('Emulation.setDeviceMetricsOverride', DESKTOP);
  await openBot(page, await keeper());
  await page.waitFor(`${card('pending')} !== null`);
  expect(await page.evaluate(card('pending'))).toEqual({ refuse: true, allow: true, close: false, allowFocused: false, commands: 0, changed: 0, fits: true });
  expect(await page.evaluate(`${visible('[data-testid="host-access-docked"]')}?.dataset.state`)).toBe('pending');
  await capture('pending-desktop.png');
  await phone();
  await page.waitFor(`${card('pending')} !== null`);
  expect(await page.evaluate(card('pending'))).toEqual({ refuse: true, allow: true, close: false, allowFocused: false, commands: 0, changed: 0, fits: true });
  await capture('pending-small-phone.png');

  // The core's state when BoiteOS refused a withdrawal: still waiting, with the error near the top.
  await page.evaluate(`(async () => {
    const client = window.__boiteTest.workspace.active.client;
    const { access: [card] } = await client.call('host.list', {});
    client.emitHostUpdate({ threadId: card.threadId, requestId: card.requestId, status: 'pending', grant: null, withdrawError: 'host access: the machine refused: the request table is locked' });
  })()`);
  await page.waitFor(`!!${visible('[data-testid="host-access-withdraw-error"]')}`);
  expect(await page.evaluate(card('pending'))).toEqual({ refuse: true, allow: true, close: false, allowFocused: false, commands: 0, changed: 0, fits: true });
  await capture('withdraw-unconfirmed-small-phone.png');
  await page.send('Emulation.setDeviceMetricsOverride', DESKTOP);
  await page.waitFor(`!!${visible('[data-testid="host-access-withdraw-error"]')}`);
  expect(await page.evaluate(card('pending'))).toEqual({ refuse: true, allow: true, close: false, allowFocused: false, commands: 0, changed: 0, fits: true });
  await capture('withdraw-unconfirmed-desktop.png');

  await page.send('Emulation.setDeviceMetricsOverride', DESKTOP);
  await page.waitFor(`${card('pending')} !== null`);
  await page.evaluate(`${visible('[data-testid="host-access-minutes-30"]')}.click()`);
  await page.evaluate(`${visible('[data-testid="host-access-allow"]')}.click()`);
  // The three scripted commands, each with its exit.
  await page.waitFor(`${visible('[data-testid="host-access-card"][data-state="open"]')}?.querySelectorAll('[data-testid="host-access-command"][data-code]').length === 3`);
  expect(await page.evaluate(`${visible('[data-testid="host-access-left"]')}.textContent`)).toMatch(/^(29m \d\ds|30m 00s) left$/);
  await page.evaluate(`${visible('[data-testid="host-access-command"][data-n="3"] button')}.click()`);
  await page.waitFor(`!!${visible('[data-testid="host-access-tail"]')}`);
  expect(await page.evaluate(card('open'))).toEqual({ refuse: false, allow: false, close: true, allowFocused: false, commands: 3, changed: 0, fits: true });
  await capture('open-desktop.png');
  await phone();
  await page.waitFor(`${card('open')} !== null`);
  expect(await page.evaluate(card('open'))).toEqual({ refuse: false, allow: false, close: true, allowFocused: false, commands: 3, changed: 0, fits: true });
  await capture('open-small-phone.png');

  // The core's answer when BoiteOS refuses the revoke: not closed, the card still open with the reason.
  await page.evaluate(`(() => {
    const client = window.__boiteTest.workspace.active.client;
    const call = client.call.bind(client);
    window.__hostCall = call;
    client.call = async (method, params) => {
      if (method !== 'host.close') return call(method, params);
      const { access } = await call('host.status', { threadId: params.threadId });
      const reason = 'host access: the machine refused: the grant table is locked';
      return { closed: false, reason, access: { ...access, grant: { ...access.grant, closeError: reason } } };
    };
  })()`);
  await page.evaluate(`${visible('[data-testid="host-access-close"]')}.click()`);
  await page.waitFor(`!!${visible('[data-testid="host-access-close-error"]')}`);
  expect(await page.evaluate(`${visible('[data-testid="host-access-close-error"]')}.textContent`)).toContain('Could not confirm the close');
  expect(await page.evaluate(card('open'))).toEqual({ refuse: false, allow: false, close: true, allowFocused: false, commands: 3, changed: 0, fits: true });
  await capture('close-unconfirmed-small-phone.png');
  await page.send('Emulation.setDeviceMetricsOverride', DESKTOP);
  await page.waitFor(`!!${visible('[data-testid="host-access-close-error"]')}`);
  expect(await page.evaluate(card('open'))).toEqual({ refuse: false, allow: false, close: true, allowFocused: false, commands: 3, changed: 0, fits: true });
  await capture('close-unconfirmed-desktop.png');
  await page.evaluate(`window.__boiteTest.workspace.active.client.call = window.__hostCall`);
  await phone();
  await page.waitFor(`${card('open')} !== null`);

  // Attempts that never got an exit and a command the card shortened, as the core marks them.
  await page.evaluate(`(async () => {
    const client = window.__boiteTest.workspace.active.client;
    const { access: [card] } = await client.call('host.list', {});
    const at = Date.now();
    client.emitHostUpdate({ threadId: card.threadId, requestId: card.requestId, status: 'open', grant: { ...card.grant, commands: [
      ...card.grant.commands,
      { n: 4, argv: ['sh', '-c', 'find /var/log -name "*.gz" -mtime +30 -delete && ' + 'x'.repeat(3900)], argvCut: true, cwd: '/', atUnixMs: at, noExit: 'not_started' },
      { n: 5, argv: ['du', '-sh', '/var/log'], cwd: '/', atUnixMs: at, noExit: 'unknown' },
      { n: 6, argv: ['df', '-h', '/'], cwd: '/', atUnixMs: at },
    ] } });
  })()`);
  await page.waitFor(`${visible('[data-testid="host-access-card"][data-state="open"]')}?.querySelectorAll('[data-testid="host-access-command"]').length === 6`);
  const marks = `[...${visible('[data-testid="host-access-card"][data-state="open"]')}.querySelectorAll('[data-testid="host-access-command"]')].slice(3).map(row => [row.querySelector('[data-testid="host-access-exit"]').textContent, !!row.querySelector('[data-testid="host-access-argv-cut"]')])`;
  expect(await page.evaluate(marks)).toEqual([['Not started', true], ['No result', false], ['Running', false]]);
  expect(await page.evaluate(card('open'))).toEqual({ refuse: false, allow: false, close: true, allowFocused: false, commands: 6, changed: 0, fits: true });
  // On a phone the card scrolls under the composer's cap: bring the new rows up.
  await page.evaluate(`${visible('[data-testid="host-access-command"][data-n="5"]')}.scrollIntoView({ block: 'center' })`);
  await capture('not-started-small-phone.png');
  await page.send('Emulation.setDeviceMetricsOverride', DESKTOP);
  await page.waitFor(`${card('open')} !== null`);
  expect(await page.evaluate(card('open'))).toEqual({ refuse: false, allow: false, close: true, allowFocused: false, commands: 6, changed: 0, fits: true });
  await capture('not-started-desktop.png');
  await phone();
  await page.waitFor(`${card('open')} !== null`);

  await page.evaluate(`${visible('[data-testid="host-access-close"]')}.click()`);
  await page.waitFor(`${card('closed')} !== null && !${visible('[data-testid="host-access-card"][data-state="open"]')}`);
  await page.evaluate(`${visible('[data-testid="host-access-card"][data-state="closed"]')}.scrollIntoView({ block: 'center' })`);
  expect(await page.evaluate(card('closed'))).toEqual({ refuse: false, allow: false, close: false, allowFocused: false, commands: 0, changed: 1, fits: true });
  expect(await page.evaluate(`${visible('[data-testid="host-access-counts"]')}.textContent`)).toBe('3 commands, 1 failed');
  await capture('closed-small-phone.png');
  await page.send('Emulation.setDeviceMetricsOverride', DESKTOP);
  await page.waitFor(`${card('closed')} !== null`);
  await page.evaluate(`${visible('[data-testid="host-access-card"][data-state="closed"]')}.scrollIntoView({ block: 'center' })`);
  expect(await page.evaluate(card('closed'))).toEqual({ refuse: false, allow: false, close: false, allowFocused: false, commands: 0, changed: 1, fits: true });
  await capture('closed-desktop.png');
}, 120000);

test('the switch in Keeper\'s settings turns its right to ask off and on', async () => {
  await page.navigate(`http://127.0.0.1:${port}${URL_PATH}`);
  await page.send('Emulation.setDeviceMetricsOverride', DESKTOP);
  await page.waitFor(`document.querySelector('[data-testid="sidebar-mochis-add"], [data-testid="mobile-agents"]')`);
  const id = await keeper();
  await page.evaluate(`window.__boiteTest.workspace.active.showAgents(${JSON.stringify(id)}, 'settings')`);
  const toggle = visible('[data-testid="agent-host-access-switch"]');
  await page.waitFor(`!!${toggle}`);
  const saved = `window.__boiteTest.workspace.active.client.call('agents.snapshot', {}).then(s => s.profiles.find(p => p.id === ${JSON.stringify(id)}).hostAccess === true)`;
  expect(await page.evaluate(`${toggle}.checked`)).toBe(true);
  await page.evaluate(`${toggle}.scrollIntoView({ block: 'center' })`);
  await capture('switch-desktop.png');
  await page.evaluate(`${toggle}.click()`);
  await page.waitFor(`${saved}.then(on => !on)`);
  await page.waitFor(`!${toggle}.checked && !${toggle}.disabled`);
  await page.evaluate(`${toggle}.click()`);
  await page.waitFor(saved);
}, 60000);
