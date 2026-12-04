import { afterAll, beforeAll, expect, test } from 'bun:test';
import { mkdirSync } from 'node:fs';
import { join } from 'node:path';
import { openBot, railAdd } from './lib/bots.ts';
import { BrowserPage, freePort } from './lib/cdp.ts';
import { startUi } from './lib/ui.ts';

/*
 * A mochi's decision card in its conversation, and its rights in three lists
 * in its settings, at desktop and phone widths on the fake client
 * (docs/internals/mochis.md, Decision cards and Rights).
 */
const ARTIFACTS = join(import.meta.dir, '.artifacts', 'decision-cards');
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
  await page.waitFor(`document.querySelector('[data-testid="rail-add"], [data-testid="nav-agents"], [data-testid="mobile-agents"]')`);
}, 60000);
afterAll(async () => { await page?.close(); await server?.close(); }, 30_000);

async function capture(name: string) {
  await page.settleAnimations();
  await page.screenshot(join(ARTIFACTS, name));
}

const LINES = [
  'git push origin fix/login-redirect-after-session-expiry',
  'one commit: fix the login redirect that loses the page you were on',
  'the test that covers the redirect, in auth/session.test.ts',
  'the changelog line under Unreleased, Fixed',
  'the CI run this push starts on the branch',
  'nothing to main, no tag, no release',
];

/** Whether the visible pending card's three buttons stand whole in the window and take a click, and its lines. */
const reach = `(() => {
  const card = [...document.querySelectorAll('[data-testid="decision-card"][data-state="pending"]')].find(c => c.getBoundingClientRect().width > 0);
  if (!card) return null;
  const hit = (selector) => {
    const button = card.querySelector(selector), box = button.getBoundingClientRect();
    const at = document.elementFromPoint(box.x + box.width / 2, box.y + box.height / 2);
    return box.height > 0 && box.top >= 0 && box.bottom <= innerHeight + 0.5 && box.left >= 0 && box.right <= innerWidth + 0.5 && button.contains(at);
  };
  return { later: hit('[data-testid="decision-later"]'), review: hit('[data-testid="decision-review"]'), go: hit('[data-testid="decision-go"]'),
    lines: card.querySelectorAll('[data-testid="decision-lines"] li').length, fits: document.documentElement.scrollWidth <= innerWidth };
})()`;
const WHOLE = { later: true, review: true, go: true, lines: 6, fits: true };

test('a decision card with six lines keeps Not yet, Review and Go on screen from the desktop to a phone with its keyboard up, and Not yet folds it', async () => {
  await page.send('Emulation.setDeviceMetricsOverride', { ...DESKTOP, height: 760 });
  const ids = await page.evaluate<{ agent: string; thread: string }>(`(async () => {
    const store = window.__boiteTest.workspace.active;
    const snapshot = await store.client.call('agents.snapshot', {});
    const mira = snapshot.profiles.find(p => p.name === 'Mira');
    const threadId = snapshot.sessions.find(s => s.agentId === mira.id).threadId;
    await store.client.call('questions.ask', { threadId, text: 'Push the login fix to its branch?', decision: { lines: ${JSON.stringify(LINES)}, notDone: 'no pull request, no merge, nothing deployed', review: { kind: 'diff' } } });
    return { agent: mira.id, thread: threadId };
  })()`);
  await openBot(page, ids.agent);
  await page.waitFor(`${reach} !== null`);
  await page.settleAnimations();
  expect(await page.evaluate(reach)).toEqual(WHOLE);
  await capture('open-desktop.png');

  for (const [name, metrics] of [['phone', PHONE], ['small-phone', { ...PHONE, width: 360, height: 640 }], ['keyboard-phone', { ...PHONE, height: 520 }]] as const) {
    await page.send('Emulation.setDeviceMetricsOverride', metrics);
    if (name === 'phone') {
      // A desk the wide layout opened beside the chat covers it on a phone.
      await page.evaluate(`document.querySelector('[data-testid="panel-close"]')?.click()`);
      await page.waitFor(`!document.querySelector('[data-testid="panel-close"]')?.getBoundingClientRect().width`);
    }
    await page.waitFor(`${reach} !== null`);
    await page.settleAnimations();
    await capture(`open-${name}.png`);
    expect([name, await page.evaluate(reach)]).toEqual([name, WHOLE]);
  }

  await page.send('Emulation.setDeviceMetricsOverride', PHONE);
  await page.evaluate(`[...document.querySelectorAll('[data-testid="decision-card"][data-state="pending"] [data-testid="decision-later"]')].find(b => b.getBoundingClientRect().width > 0).click()`);
  await page.waitFor(`[...document.querySelectorAll('[data-testid="decision-card"][data-outcome="later"]')].some(c => c.getBoundingClientRect().width > 0)`);
  expect(await page.evaluate(`!!document.querySelector('[data-testid="decision-card"][data-state="pending"]')`)).toBe(false);
  await page.evaluate(`[...document.querySelectorAll('[data-testid="decision-card"][data-outcome="later"]')].find(c => c.getBoundingClientRect().width > 0).scrollIntoView({ block: 'center' })`);
  await capture('folded-phone.png');
  await page.send('Emulation.setDeviceMetricsOverride', DESKTOP);
  await page.waitFor(`[...document.querySelectorAll('[data-testid="decision-card"][data-outcome="later"]')].some(c => c.getBoundingClientRect().width > 0)`);
  await page.evaluate(`[...document.querySelectorAll('[data-testid="decision-card"][data-outcome="later"]')].find(c => c.getBoundingClientRect().width > 0).scrollIntoView({ block: 'center' })`);
  await capture('folded-desktop.png');
  // The mochi heard it: nothing goes, and the same card is held back.
  await page.waitFor(`window.__boiteTest.workspace.active.openThread?.messages.some(m => m.role === 'user' && m.parts.some(p => p.type === 'text' && p.text.includes('): nothing goes.')))`);
}, 90000);

const lists = `(() => {
  const box = document.querySelector('[data-testid="agent-rights"]');
  if (!box || box.getBoundingClientRect().width === 0) return null;
  const at = (list) => document.querySelector('[data-testid="agent-rights-' + list + '"]').getBoundingClientRect();
  const [alone, ask, never] = ['alone', 'ask', 'never'].map(at);
  return { never: never.top >= Math.max(alone.bottom, ask.bottom), fits: document.documentElement.scrollWidth <= innerWidth && never.right <= innerWidth + 0.5,
    lines: ['alone', 'ask', 'never'].map(list => document.querySelector('[data-testid="agent-rights-' + list + '-lines"]').value.split('\\n').filter(Boolean).length),
    propose: !!document.querySelector('[data-testid="agent-rights-propose"]') };
})()`;

test('a new mochi starts from the proposed lists, Never set apart; one made before them shows none and Start from the proposed lists', async () => {
  await page.navigate(`http://127.0.0.1:${port}/?fake=1&agents=1`);
  await page.send('Emulation.setDeviceMetricsOverride', DESKTOP);
  await railAdd(page, 'bot');
  await page.waitFor(`${lists} !== null`);
  await page.evaluate(`document.querySelector('[data-testid="agent-rights"]').scrollIntoView({ block: 'center' })`);
  expect(await page.evaluate(lists)).toEqual({ never: true, fits: true, lines: [4, 6, 3], propose: false });
  await capture('rights-new-desktop.png');
  await page.send('Emulation.setDeviceMetricsOverride', PHONE);
  await page.waitFor(`${lists} !== null`);
  await page.evaluate(`document.querySelector('[data-testid="agent-rights"]').scrollIntoView({ block: 'center' })`);
  expect(await page.evaluate(lists)).toEqual({ never: true, fits: true, lines: [4, 6, 3], propose: false });
  await capture('rights-new-phone.png');

  await page.send('Emulation.setDeviceMetricsOverride', DESKTOP);
  const agent = await page.evaluate<string>(`(async () => {
    const store = window.__boiteTest.workspace.active;
    const saved = await store.client.call('agents.profile.save', { value: { name: 'Older', domain: 'Made before the lists', instructions: '', avatar: '', status: 'active', rights: null,
      selection: { providerId: 'echo', accountId: 'a-echo', model: 'echo-1', effort: null, permissionMode: 'default' } } });
    store.showAgents(saved.id, 'settings');
    return saved.id;
  })()`);
  await page.waitFor(`${lists} !== null && !!document.querySelector('[data-testid="agent-rights-empty"]')`);
  await page.evaluate(`document.querySelector('[data-testid="agent-rights"]').scrollIntoView({ block: 'center' })`);
  expect(await page.evaluate(lists)).toEqual({ never: true, fits: true, lines: [0, 0, 0], propose: true });
  await capture('rights-existing-desktop.png');
  await page.send('Emulation.setDeviceMetricsOverride', PHONE);
  // A desk the wide layout opened beside the settings covers them on a phone.
  await page.evaluate(`document.querySelector('[data-testid="panel-close"]')?.click()`);
  await page.waitFor(`!document.querySelector('[data-testid="panel-close"]')?.getBoundingClientRect().width`);
  await page.waitFor(`${lists} !== null`);
  await page.evaluate(`document.querySelector('[data-testid="agent-rights"]').scrollIntoView({ block: 'center' })`);
  expect(await page.evaluate(lists)).toEqual({ never: true, fits: true, lines: [0, 0, 0], propose: true });
  // The button takes a tap where it is drawn, not under another pane.
  expect(await page.evaluate(`(() => { const button = document.querySelector('[data-testid="agent-rights-propose"]'), box = button.getBoundingClientRect(); return button.contains(document.elementFromPoint(box.x + box.width / 2, box.y + box.height / 2)); })()`)).toBe(true);
  await capture('rights-existing-phone.png');
  await page.click('[data-testid="agent-rights-propose"]');
  await page.waitFor(`${lists}?.lines.join() === '4,6,3'`);
  expect(await page.evaluate(`window.__boiteTest.workspace.active.client.call('agents.snapshot', {}).then(s => s.profiles.find(p => p.id === ${JSON.stringify(agent)}).rights.never.length)`)).toBe(3);
  await page.evaluate(`document.querySelector('[data-testid="agent-rights"]').scrollIntoView({ block: 'center' })`);
  await capture('rights-started-phone.png');
}, 90000);
