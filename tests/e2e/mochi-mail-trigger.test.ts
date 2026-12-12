import { afterAll, beforeAll, expect, test } from 'bun:test';
import { mkdirSync } from 'node:fs';
import { join } from 'node:path';
import { thrown } from '../../packages/core/test/settle.ts';
import { openBot } from './lib/bots.ts';
import { BrowserPage, freePort } from './lib/cdp.ts';
import { startUi } from './lib/ui.ts';

/*
 * A mochi sets up its own Mail trigger on the fake client, from its own
 * conversation (docs/internals/mochis.md, Mail trigger): its plan card, the
 * owner's Go, the Gmail connector it installs and the client file it hands
 * over, the access card whose Connect opens Google's page for the connector,
 * the trigger the Go covers, then a mail that wakes it. The fake connector
 * signs in by itself and reaches no provider.
 * Captures at desktop and phone widths: the plan card, the trigger card, the
 * Mail form, and its sort when the models could not be listed.
 */
const ARTIFACTS = join(import.meta.dir, '.artifacts', 'mochi-mail-trigger');
const DESKTOP = { width: 1280, height: 800, deviceScaleFactor: 1, mobile: false };
const PHONE = { width: 390, height: 844, deviceScaleFactor: 1, mobile: true };

let page: BrowserPage;
let server: { close(): Promise<void> };
let port: number;
beforeAll(async () => {
  mkdirSync(ARTIFACTS, { recursive: true });
  port = await freePort();
  server = await startUi(port);
  page = await BrowserPage.launch({ url: `http://127.0.0.1:${port}/?fake=1&agents=1` });
  await page.waitFor(`document.querySelector('[data-testid="sidebar-mochis-add"], [data-testid="mobile-agents"]')`);
}, 60000);
afterAll(async () => { await page?.close(); await server?.close(); }, 30_000);

async function capture(name: string) {
  await page.settleAnimations();
  await page.screenshot(join(ARTIFACTS, name));
}

/** The mochi's own command, as `boite mochi …` sends it from its conversation. */
const mochi = (method: string, params: Record<string, unknown>) => page.evaluate(`window.__boiteTest.workspace.active.client.call(${JSON.stringify(method)}, ${JSON.stringify(params)})`);
const visible = (selector: string) => `[...document.querySelectorAll(${JSON.stringify(selector)})].find(node => node.getBoundingClientRect().width > 0)`;
/** Whether the element stands whole in the window and takes a click where it is drawn, the page no wider than the window. */
const reachable = (selector: string) => `(() => {
  const node = ${visible(selector)};
  if (!node) return false;
  const box = node.getBoundingClientRect(), at = document.elementFromPoint(box.x + box.width / 2, box.y + box.height / 2);
  return box.top >= 0 && box.bottom <= innerHeight + 0.5 && box.left >= 0 && box.right <= innerWidth + 0.5 && node.contains(at) && document.documentElement.scrollWidth <= innerWidth;
})()`;
const TRIGGER = { name: 'Mail that matters', prompt: 'Tell me when a mail is important or a good opportunity, in one line.', filter: 'no-bulk', cooldownSeconds: 60 };

test('a mochi installs a Mail trigger with two cards the owner answers, and the next mail wakes it', async () => {
  await page.send('Emulation.setDeviceMetricsOverride', DESKTOP);
  // Google's page opens in the user's browser: here only its address is kept.
  await page.evaluate(`window.open = (url) => { (window.__opened ??= []).push(String(url)); return null; }`);
  const ids = await page.evaluate<{ agent: string; thread: string }>(`(async () => {
    const store = window.__boiteTest.workspace.active;
    const snapshot = await store.client.call('agents.snapshot', {});
    const mira = snapshot.profiles.find(p => p.name === 'Mira');
    return { agent: mira.id, thread: snapshot.sessions.find(s => s.agentId === mira.id).threadId };
  })()`);
  const threadId = ids.thread;

  // 1. The plan card: composed from the plan, Go covers exactly it.
  const planned = await mochi('agents.mail.plan', { threadId, ...TRIGGER }) as { questionId: string; mailbox: { id: string }; client: string };
  expect(planned.client).toBe('create');
  const mailboxId = planned.mailbox.id;
  await openBot(page, ids.agent);
  const plan = '[data-testid="decision-card"][data-state="pending"]';
  await page.waitFor(`${reachable(`${plan} [data-testid="decision-go"]`)}`);
  expect(await page.evaluate(`${visible(plan)}.querySelector('[data-testid="decision-title"]').textContent`)).toBe('Set up a Mail trigger');
  expect(await page.evaluate(`${visible(plan)}.querySelectorAll('[data-testid="decision-lines"] li').length`)).toBe(6);
  // Before the Go, no trigger and no access card.
  expect(await thrown(mochi('agents.trigger.save', { threadId, value: { agentId: ids.agent, name: TRIGGER.name, prompt: TRIGGER.prompt, enabled: true, cooldownSeconds: 60, source: { kind: 'mail', mailboxId, filter: 'no-bulk' } } }))).toThrow('Go');
  expect(await thrown(mochi('agents.mail.access', { threadId, mailboxId }))).toThrow('Go');
  await capture('plan-card-desktop.png');
  await page.send('Emulation.setDeviceMetricsOverride', PHONE);
  await page.evaluate(`document.querySelector('[data-testid="panel-close"]')?.click()`);
  await page.waitFor(`!document.querySelector('[data-testid="panel-close"]')?.getBoundingClientRect().width`);
  await page.waitFor(`${reachable(`${plan} [data-testid="decision-go"]`)}`);
  await capture('plan-card-phone.png');
  await page.evaluate(`${visible(`${plan} [data-testid="decision-go"]`)}.click()`);
  await page.waitFor(`!${visible(plan)}`);

  // 2. The Gmail connector and the redirect address its client needs, then the client file its browser downloaded, once, then the access card.
  const asked = await mochi('agents.mail.client', { threadId, mailboxId }) as { mailbox: { connector: string; hasClient: boolean }; redirectUri: string };
  expect(asked.mailbox).toMatchObject({ connector: 'Gmail', hasClient: false });
  expect(asked.redirectUri).toMatch(/^http:\/\/127\.0\.0\.1:\d+\/callback$/);
  const kept = await mochi('agents.mail.client', { threadId, mailboxId, downloadId: 'download-1' }) as { mailbox: { hasClient: boolean } };
  expect(kept.mailbox.hasClient).toBe(true);
  expect(await thrown(mochi('agents.mail.client', { threadId, mailboxId, downloadId: 'download-2' }))).toThrow('once');
  await mochi('agents.mail.access', { threadId, mailboxId });
  const access = '[data-testid="mail-access-card"][data-state="pending"]';
  await page.waitFor(`${reachable(`${access} [data-testid="mail-access-connect"]`)}`);
  await capture('access-card-phone.png');
  await page.send('Emulation.setDeviceMetricsOverride', DESKTOP);
  await page.waitFor(`${reachable(`${access} [data-testid="mail-access-connect"]`)}`);
  await capture('access-card-desktop.png');
  await page.evaluate(`${visible(`${access} [data-testid="mail-access-connect"]`)}.click()`);
  await page.waitFor(`window.__opened?.length === 1`);
  expect(await page.evaluate<string>(`window.__opened[0]`)).toContain('scope=https%3A%2F%2Fwww.googleapis.com%2Fauth%2Fgmail.readonly');
  // The connector's sign-in settles the card with its name; the mochi reads it.
  await page.waitFor(`!!document.querySelector('[data-testid="mail-access-card"][data-outcome="connected"]')`);
  expect(await page.evaluate<string>(`document.querySelector('[data-testid="mail-access-card"][data-outcome="connected"]').textContent`)).toContain('Gmail');

  // 3. The trigger its Go covers, once.
  const saved = await mochi('agents.trigger.save', { threadId, value: { agentId: ids.agent, name: TRIGGER.name, prompt: TRIGGER.prompt, enabled: true, cooldownSeconds: 60, source: { kind: 'mail', mailboxId, filter: 'no-bulk' } } }) as { trigger: { id: string } };
  expect(await thrown(mochi('agents.trigger.save', { threadId, value: { agentId: ids.agent, name: 'Second', prompt: TRIGGER.prompt, enabled: true, cooldownSeconds: 60, source: { kind: 'mail', mailboxId, filter: 'all' } } }))).toThrow('once per Go');

  // 4. A mail arrives and wakes it, quoted as data.
  const fired = `window.__boiteTest.workspace.active.client.call('agents.snapshot', {}).then(s => s.triggers.find(t => t.id === ${JSON.stringify(saved.trigger.id)}))`;
  await page.waitFor(`${fired}.then(t => t.lastOutcome === 'fired' && t.lastFiredAt !== null)`, 20_000);
  expect(await page.evaluate<boolean>(`window.__boiteTest.workspace.active.client.call('threads.get', { threadId: ${JSON.stringify(threadId)} }).then(t => JSON.stringify(t.messages).includes('Quote for a new website'))`)).toBe(true);

  // 5. Its trigger card and its Mail form in its settings.
  await page.evaluate(`window.__boiteTest.workspace.active.showAgents(${JSON.stringify(ids.agent)}, 'settings')`);
  const card = `[data-testid="trigger-${saved.trigger.id}"]`;
  await page.waitFor(`!!${visible(card)}`);
  await page.evaluate(`${visible(card)}.scrollIntoView({ block: 'center' })`);
  expect(await page.evaluate<string>(`${visible(card)}.textContent`)).toContain('Mail · Gmail, read-only');
  await capture('trigger-card-desktop.png');
  await page.evaluate(`${visible(`${card} [data-testid="trigger-edit"]`)}.click()`);
  await page.waitFor(`!!${visible('[data-testid="trigger-mailbox"]')}`);
  await page.evaluate(`${visible('[data-testid="trigger-form"]')}.scrollIntoView({ block: 'center' })`);
  expect(await page.evaluate<string>(`${visible('[data-testid="trigger-mailbox"]')}.textContent`)).toBe('Gmail, read-only');
  expect(await page.evaluate<boolean>(reachable('[data-testid="trigger-mail-disconnect"]'))).toBe(true);
  await capture('mail-form-desktop.png');

  await page.send('Emulation.setDeviceMetricsOverride', PHONE);
  await page.evaluate(`document.querySelector('[data-testid="panel-close"]')?.click()`);
  await page.waitFor(`!document.querySelector('[data-testid="panel-close"]')?.getBoundingClientRect().width`);
  await page.waitFor(`!!${visible('[data-testid="trigger-mailbox"]')}`);
  await page.evaluate(`${visible('[data-testid="trigger-mail-filter"]')}.scrollIntoView({ block: 'center' })`);
  expect(await page.evaluate<boolean>(reachable('[data-testid="trigger-mail-disconnect"]'))).toBe(true);
  expect(await page.evaluate<boolean>(reachable('[data-testid="trigger-mail-filter"]'))).toBe(true);
  await capture('mail-form-phone.png');
  await page.evaluate(`${visible('[data-testid="trigger-form"] .agent-actions button.ghost')}.click()`);
  await page.waitFor(`!!${visible(card)}`);
  await page.evaluate(`${visible(card)}.scrollIntoView({ block: 'center' })`);
  expect(await page.evaluate<boolean>(reachable(`${card} [data-testid="trigger-test"]`))).toBe(true);
  await capture('trigger-card-phone.png');

  // 6. The sort's models are asked for once: when that fails, the field waits for Try again.
  await page.evaluate(`(() => {
    const client = window.__boiteTest.workspace.active.client, call = client.call.bind(client);
    window.__modelsAsked = 0;
    client.call = (method, params) => method === 'agents.mail.models' ? (window.__modelsAsked++, Promise.reject(new Error('the models are out of reach'))) : call(method, params);
    window.__restoreCall = () => { client.call = call; };
  })()`);
  await page.evaluate(`${visible(`${card} [data-testid="trigger-edit"]`)}.click()`);
  await page.waitFor(`!!${visible('[data-testid="trigger-mail-sort"]')}`);
  await page.evaluate(`${visible('[data-testid="trigger-mail-sort"]')}.click()`);
  const sortRows = '[data-testid="trigger-mail-sort-menu"] [role=menuitemradio]';
  await page.waitFor(`!!${visible(sortRows)}`);
  await page.evaluate(`[...document.querySelectorAll(${JSON.stringify(sortRows)})].find(row => row.textContent.includes('A small model sorts first')).click()`);
  const retry = '[data-testid="trigger-mail-models-retry"]';
  await page.waitFor(`!!${visible(retry)}`);
  await page.evaluate(`${visible(retry)}.scrollIntoView({ block: 'center' })`);
  expect(await page.evaluate<boolean>(reachable(retry))).toBe(true);
  await capture('mail-sort-failed-phone.png');
  await page.send('Emulation.setDeviceMetricsOverride', DESKTOP);
  await page.waitFor(`!!${visible(retry)}`);
  await page.evaluate(`${visible(retry)}.scrollIntoView({ block: 'center' })`);
  expect(await page.evaluate<boolean>(reachable(retry))).toBe(true);
  await capture('mail-sort-failed-desktop.png');
  expect(await page.evaluate<number>('window.__modelsAsked')).toBe(1);
  await page.evaluate('window.__restoreCall()');
  await page.evaluate(`${visible(retry)}.click()`);
  await page.waitFor(`!!${visible('[data-testid="trigger-mail-sort-model"]')}`);
}, 90000);
