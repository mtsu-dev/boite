import { afterAll, beforeAll, expect, test } from 'bun:test';
import { writeFileSync } from 'node:fs';
import { join } from 'node:path';
import { DEFAULT_DELEGATION_CONFIG } from '../../packages/contracts/src/index.ts';
import { connect, type CoreClient } from '../../packages/core/src/client.ts';
import { BrowserPage } from './lib/cdp.ts';
import { pairingUrlOf, startCore, type RunningCore } from './lib/core.ts';

const RULES = 'Review as a stranger: no house style.';
let core: RunningCore;
let page: BrowserPage;
let owner: CoreClient;
let threadId: string;

const settledAnimations = 'document.getAnimations().every(a => a.playState !== "running" || a.effect?.getTiming().iterations === Infinity || a.timeline !== document.timeline)';

beforeAll(async () => {
  core = await startCore(); owner = await connect(core.url, core.token);
  const project = await owner.call('projects.add', { path: core.dataDir, name: 'Context modes' });
  const account = (await owner.call('accounts.list', {})).find(a => a.providerId === 'echo')!;
  const thread = await owner.call('threads.create', { projectId: project.id, providerId: 'echo', accountId: account.id, model: 'echo', title: 'Benchmark the parser' });
  threadId = thread.id;
  await owner.call('delegation.configure', { threadId, config: { ...DEFAULT_DELEGATION_CONFIG, enabled: true } });
  page = await BrowserPage.launch({ url: pairingUrlOf(core) });
  await page.click(`[data-testid="thread-row"][data-thread-id="${threadId}"]`);
}, 60_000);
afterAll(async () => { await page?.close(); owner?.close(); await core?.stop(); }, 30_000);

/** The Subagents panel through the header's panel door, then its switcher (the door names the open panel). */
async function openSubagents(): Promise<void> {
  if (!await page.evaluate(`!!document.querySelector('[data-testid=panel-add]')`)) await page.click('[data-testid=panel-toggle]');
  await page.waitFor(`document.querySelector('[data-testid=panel-add]')`);
  if (await page.evaluate(`!!document.querySelector('[data-testid=delegation-member]')`)) return;
  await page.click('[data-testid=panel-add]');
  await page.waitFor(`document.querySelector('[data-testid=panel-add-menu] [data-value=agents]')`);
  await page.click('[data-testid=panel-add-menu] [data-value=agents]');
}

test('an agent starts a light child with rules through the CLI, and the list and its conversation say so', async () => {
  // The parent's agent runs the real `boite` command, the way a model would from its shell.
  const done = owner.next('turn.finished', turn => turn.threadId === threadId, 30_000);
  await owner.call('threads.subscribe', { threadId });
  // No quotes in the commands: `cmd /c` on Windows and `sh -c` elsewhere read them differently. The rules come from a
  // file, named by its full path since the fake agent's commands run from the core's own directory.
  const rulesFile = join(core.dataDir, 'rules.md');
  writeFileSync(rulesFile, `${RULES}\n`);
  await owner.call('turns.start', { threadId, prompt: `[spawn:boite delegate spawn /told Count-the-parser-lines --context light --rules-file ${rulesFile} --title Light-count] [spawn:boite delegate spawn /told Count-again --title Plain-count]` });
  expect((await done).status).toBe('done');
  const view = await owner.call('delegation.get', { threadId });
  const light = view.agents.find(agent => agent.thread.title === 'Light-count')!;
  const plain = view.agents.find(agent => agent.thread.title === 'Plain-count')!;
  expect(light.thread.contextMode).toMatchObject({ label: 'light', guides: false, rules: RULES });
  expect(plain.thread.contextMode).toBeUndefined();

  // The generated brief carries the child role even in light mode. Echo returns the prompt: a core that puts the rules
  // and the Boite guide in front of it has them there, and one that gives them apart has its echo say them at `/told`.
  await owner.call('delegation.wait', { threadId, timeoutMs: 15_000 });
  const lightText = (await owner.call('threads.get', { threadId: light.thread.id })).messages.filter(m => m.role === 'assistant').flatMap(m => m.parts).map(p => p.type === 'text' ? p.text : '').join('');
  expect(lightText.split('Rules for this conversation')).toHaveLength(2);
  expect(lightText.split(RULES)).toHaveLength(2);
  expect(lightText).toContain(`You are a Boite subagent of ${threadId}.`);
  expect(lightText.split('You are a Boite subagent of')).toHaveLength(2);
  expect(lightText).toContain('Task from the parent agent, supplied as JSON data:\n');
  // The task comes last, after the rules it is done by.
  expect(lightText).toMatch(/Count-the-parser-lines"?\s*$/);
  expect(lightText).not.toContain('You run in Boite:');
  const plainText = (await owner.call('threads.get', { threadId: plain.thread.id })).messages.filter(m => m.role === 'assistant').flatMap(m => m.parts).map(p => p.type === 'text' ? p.text : '').join('');
  expect(plainText).toContain(`You are a Boite subagent of ${threadId}.`);
  expect(plainText).toContain('You run in Boite:');

  await openSubagents();
  await page.waitFor('document.querySelectorAll("[data-testid=delegation-member]").length === 2');
  const badges = await page.evaluate(`[...document.querySelectorAll('[data-testid=delegation-member]')].map(row => [row.querySelector('.title')?.textContent.trim(), row.querySelector('[data-testid=delegation-member-context]')?.dataset.mode ?? null, row.querySelector('[data-testid=delegation-member-context]')?.textContent.trim() ?? null])`) as [string, string | null, string | null][];
  expect(badges).toContainEqual(['Light-count', 'light', 'Light + rules']);
  expect(badges).toContainEqual(['Plain-count', null, null]);
  expect(await page.evaluate(`document.querySelector('[data-testid=delegation-member-context]').title`)).toContain('Started without: instruction files, Boite and brain guides, MCP servers.');
  await page.waitFor(settledAnimations);
  await page.screenshot(join(import.meta.dir, '.artifacts/context-mode-subagents-desktop.png'));

  // A row opens the subagent in the chat, whose header reads "parent / subagent" and carries the same badge.
  await page.evaluate(`[...document.querySelectorAll('[data-testid=delegation-member]')].find(row => row.textContent.includes('Light-count')).click()`);
  await page.waitFor('!!document.querySelector("[data-testid=thread-context-mode]")');
  // The desktop's crumb in the header; the phone's back arrow (hidden here) carries the same testid.
  expect(await page.text('[data-testid=thread-header] [data-testid=delegation-back-parent]')).toBe('Benchmark the parser');
  expect(await page.text('[data-testid=thread-title]')).toBe('Light-count');
  expect(await page.evaluate('document.querySelector("[data-testid=thread-context-mode]").dataset.mode')).toBe('light');
  // The header badge's detail opens from its icon, by click, tap or keyboard, rather than a hover title.
  await page.click('[data-testid=thread-context-mode-detail]');
  await page.waitFor('!!document.querySelector("[data-testid=thread-context-mode-detail-text]")');
  expect(await page.text('[data-testid=thread-context-mode-detail-text]')).toContain(`Its rules: ${RULES}`);
  await page.waitFor(settledAnimations);
  await page.screenshot(join(import.meta.dir, '.artifacts/context-mode-thread-desktop.png'));
  await page.evaluate(`window.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape' }))`);
  await page.waitFor('!document.querySelector("[data-testid=thread-context-mode-detail-text]")');
  expect(page.errors()).toEqual([]);
}, 60_000);

test('the phone shows the badge in the child header and the Subagents list without overflowing', async () => {
  await page.send('Emulation.setDeviceMetricsOverride', { width: 390, height: 844, deviceScaleFactor: 1, mobile: true });
  await page.waitFor('innerWidth === 390');
  await page.waitFor(`!!document.querySelector('[data-testid=mobile-header] [data-testid=delegation-back-parent]')`);
  await page.waitFor('!!document.querySelector("[data-testid=thread-context-mode]")');
  const chip = await page.evaluate('(() => { const r = document.querySelector("[data-testid=thread-context-mode]").getBoundingClientRect(); return { width: r.width, right: r.right, visible: r.width > 0 && r.height > 0 }; })()') as { width: number; right: number; visible: boolean };
  expect(chip.visible).toBe(true);
  expect(chip.right).toBeLessThanOrEqual(390);
  expect(await page.evaluate('document.documentElement.scrollWidth <= innerWidth')).toBe(true);
  await page.waitFor(settledAnimations);
  await page.screenshot(join(import.meta.dir, '.artifacts/context-mode-thread-phone.png'));
  // A phone goes back to the parent with the header's one arrow.
  await page.evaluate(`document.querySelector('[data-testid=mobile-header] [data-testid=delegation-back-parent]').click()`);
  await page.waitFor(`!document.querySelector("[data-testid=thread-context-mode]")`);
  await openSubagents();
  await page.waitFor('!!document.querySelector("[data-testid=delegation-member-context]")');
  expect(await page.evaluate('document.documentElement.scrollWidth <= innerWidth')).toBe(true);
  await page.waitFor(settledAnimations);
  await page.screenshot(join(import.meta.dir, '.artifacts/context-mode-subagents-phone.png'));
  expect(page.errors()).toEqual([]);
  await page.send('Emulation.setDeviceMetricsOverride', { width: 1440, height: 900, deviceScaleFactor: 1, mobile: false });
}, 30_000);
