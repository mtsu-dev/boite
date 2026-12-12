import { afterAll, beforeAll, expect, test } from 'bun:test';
import { mkdirSync, writeFileSync } from 'node:fs';
import { join } from 'node:path';
import { findChromium } from '../../packages/core/src/browser/chromium.ts';
import { makeAgent, scripted } from '../../packages/core/test/agent-fixture.ts';
import { startTestCore, type TestCore } from '../../packages/core/test/harness.ts';
import { openSidebarBot, rightClick, sidebarBot, sidebarDrawn } from './lib/bots.ts';
import { BrowserPage } from './lib/cdp.ts';
import { screensSettled } from './lib/mobile.ts';
import { ensureProductionUi } from './lib/prod-ui.ts';

/**
 * Merging mochis over a real core, in the production UI in a hidden Chromium,
 * dark: a mochi's menu opens the merge screen, two mochis become one, the new
 * one shows in the sidebar and the old ones' conversations in the archives,
 * then the merged mochi's menu undoes it. A phone does the same from a long
 * press on its Mochis screen, and undoes it from the screen itself.
 */
const ARTIFACTS = join(import.meta.dir, '.artifacts', 'agent-merge');
const DESKTOP = { width: 1440, height: 900, deviceScaleFactor: 1, mobile: false };
const PHONE = { width: 390, height: 844, deviceScaleFactor: 1, mobile: true };
const real = findChromium().path ? test : test.skip;
const id = (name: string) => `[data-testid="${name}"]`;
const menu = id('context-menu');
const items = `[...document.querySelectorAll('${menu} [data-value]')].map(item => item.dataset.value)`;
const row = (agentId: string) => `${id('merge-row')}[data-agent-id="${agentId}"]`;
/** `strings.agents.merge.undoBlocked.busy`, as the English screen shows it. */
const BUSY = 'It is at work or waits for you. Undo it once it is done.';

let harness: TestCore;
let owner: Awaited<ReturnType<TestCore['connect']>>;
let page: BrowserPage;
let intro: ReturnType<typeof scripted> | undefined;

const snapshot = () => owner.call('agents.snapshot', {});
const statuses = async () => Object.fromEntries((await snapshot()).profiles.map(profile => [profile.id, profile.status]));

/** Polls the core until `test` holds, for 20 seconds at most. */
async function until(test: () => Promise<boolean>, what: string) {
  for (const deadline = Date.now() + 20_000; !await test();) {
    if (Date.now() > deadline) throw new Error(`timed out waiting for ${what}`);
    await Bun.sleep(50);
  }
}

async function capture(name: string) {
  await page.settleAnimations();
  await page.screenshot(join(ARTIFACTS, name));
}

/** The done screen's Undo: greyed with the reason while the merged mochi works, or ready with none. */
async function waitUndo(enabled: boolean) {
  const button = `document.querySelector('${id('merge-undo')}')`;
  const why = `document.querySelector('${id('merge-undo-why')}')`;
  await page.waitFor(enabled ? `${button} && !${button}.disabled && !${why}` : `${button}?.disabled && ${why}?.textContent === ${JSON.stringify(BUSY)}`, 20_000);
}

beforeAll(() => ensureProductionUi(), 120_000);
afterAll(async () => { intro?.restore(); await page?.close(); await harness?.stop(); }, 60_000);

real('a mochi\'s menu merges two mochis into one: the new one in the sidebar, the old ones in the archives, and the undo brings them back', async () => {
  harness = await startTestCore();
  owner = await harness.connect();
  const ada = await makeAgent(harness, owner, { name: 'Ada', domain: 'The website and its quotes' });
  const bea = await makeAgent(harness, owner, { name: 'Bea', domain: 'The games on Steam' });
  const cy = await makeAgent(harness, owner, { name: 'Cy', domain: 'Bills and reminders' });
  // Ada's work folder holds 25 pages of 4 KB, and one of her routines runs a command there: the screen counts both, and they stay.
  const pages = join(harness.dataDir, 'agent-workspaces', ada.agent.id, `agent-${ada.agent.id}`, 'pages');
  mkdirSync(pages, { recursive: true });
  for (let n = 0; n < 25; n++) writeFileSync(join(pages, `page-${n}.html`), 'x'.repeat(4096));
  await owner.call('agents.routine.save', { value: { agentId: ada.agent.id, name: 'Quotes check', prompt: 'Check the quotes page.', schedule: { kind: 'interval', everyMinutes: 60 }, enabled: true, check: 'git status --short', nextAt: null, lastTurnId: null, lastScheduledAt: null } });
  // A merged mochi's first turn is held until the test lets it end.
  intro = scripted(ctx => ({ text: 'Noted.', hold: ctx.prompt.includes('You were just made by merging') }));
  page = await BrowserPage.launch({ url: `${harness.url}/?token=${harness.token}`, windowSize: { width: DESKTOP.width, height: DESKTOP.height } });
  await page.send('Emulation.setEmulatedMedia', { features: [{ name: 'prefers-color-scheme', value: 'dark' }] });
  await page.send('Emulation.setDeviceMetricsOverride', DESKTOP);
  await page.navigate(`${harness.url}/?token=${harness.token}`);
  await page.waitFor(`document.querySelector('[data-testid=status-connection]')?.dataset.state === 'ready'`, 30_000);

  // The menu: Merge into one… beside the owner's other actions.
  await page.waitFor(sidebarDrawn(sidebarBot(ada.agent.id)));
  await rightClick(page, sidebarBot(ada.agent.id));
  await page.waitFor(`document.querySelector('${menu} [data-value="merge"]')`);
  expect(await page.evaluate(items)).toEqual(['open', 'rename', 'pin', 'edit', 'merge', 'pause', 'copy', 'archive']);
  await capture('menu-desktop.png');
  await page.click(`${menu} [data-value="merge"]`);

  // The screen: Ada checked, the others free, nothing to merge until a second one is checked.
  await page.waitFor(`document.querySelector('${row(ada.agent.id)} input')?.checked && document.querySelector('${row(cy.agent.id)}')`, 15_000);
  expect(await page.evaluate(`document.querySelector('${id('merge-submit')}').disabled`)).toBe(true);
  await page.click(`${row(bea.agent.id)} input`);
  await page.waitFor(`document.querySelector('${id('merge-plan')}') && !document.querySelector('${id('merge-submit')}').disabled`);
  await page.type(id('merge-name'), 'Atelier');
  expect(await page.text(id('merge-tally'))).toContain('→');
  const work = await page.text(id('merge-work'));
  for (const part of ['Work folders', '25 files, 100 kB stay in their folders; Atelier starts in an empty one', '1 routine runs a command: check it']) expect(work).toContain(part);
  await capture('screen-desktop.png');
  await page.click(id('merge-submit'));
  await page.waitFor(`document.querySelector('${id('merge-done-name')}')?.textContent === 'Atelier'`, 15_000);
  // Its first turn runs at once: Undo waits for it, greyed with the reason, then comes back.
  await waitUndo(false);
  await capture('done-busy-desktop.png');
  intro.release();
  await waitUndo(true);
  await capture('done-desktop.png');
  const merged = (await snapshot()).profiles.find(profile => profile.name === 'Atelier' && profile.status !== 'archived')!;
  expect(await statuses()).toMatchObject({ [ada.agent.id]: 'archived', [bea.agent.id]: 'archived', [cy.agent.id]: 'active', [merged.id]: 'active' });

  // The sidebar: the merged one in, the old ones out.
  await page.click(id('merge-dialog-close'));
  await page.waitFor(`!document.querySelector('${id('merge-dialog')}')`);
  await page.waitFor(`${sidebarDrawn(sidebarBot(merged.id))} && !document.querySelector('${sidebarBot(ada.agent.id)}') && !document.querySelector('${sidebarBot(bea.agent.id)}')`);
  await capture('sidebar-desktop.png');

  // The archives: the old ones' conversations, readable.
  await page.click(id('nav-settings'));
  await page.click(id('settings-tab-general'));
  await page.click(id('archived-show'));
  const archived = (threadId: string) => `${id('archived-list')} [data-thread-id="${threadId}"]`;
  await page.waitFor(`document.querySelector('${archived(ada.threadId)}') && document.querySelector('${archived(bea.threadId)}')`);
  await page.evaluate(`document.querySelector('${archived(ada.threadId)}').scrollIntoView({ block: 'center' })`);
  await capture('archives-desktop.png');
  await page.click(id('settings-back'));

  // Later, from the merged mochi's menu: Undo the merge asks, then brings them back.
  await openSidebarBot(page, merged.id);
  await until(async () => (await snapshot()).status.find(entry => entry.agentId === merged.id)?.merged?.undo === null, 'the merge to be undoable');
  await page.waitFor(`document.querySelector('${sidebarBot(merged.id)}')?.dataset.state === 'idle'`, 20_000);
  await rightClick(page, sidebarBot(merged.id));
  await page.waitFor(`document.querySelector('${menu} [data-value="merge-undo"]')`);
  expect(await page.evaluate(`document.querySelector('${menu} [data-value="merge-undo"]').disabled`)).toBe(false);
  await capture('undo-menu-desktop.png');
  await page.click(`${menu} [data-value="merge-undo"]`);
  await page.waitFor(`document.querySelector('${id('confirm-ok')}')`);
  await page.click(id('confirm-ok'));
  await page.waitFor(`${sidebarDrawn(sidebarBot(ada.agent.id))} && ${sidebarDrawn(sidebarBot(bea.agent.id))} && !document.querySelector('${sidebarBot(merged.id)}')`, 15_000);
  expect(await statuses()).toMatchObject({ [ada.agent.id]: 'active', [bea.agent.id]: 'active', [merged.id]: 'archived' });
  await capture('after-undo-desktop.png');

  // A phone: a long press on its Mochis screen, the screen in one column, then the undo from the screen itself.
  await page.send('Emulation.setDeviceMetricsOverride', PHONE);
  await page.send('Emulation.setTouchEmulationEnabled', { enabled: true, maxTouchPoints: 5 });
  try {
    const entry = id(`agent-entry-${cy.agent.id}`);
    // The panel opened beside Atelier on the wide window would cover the phone's list.
    await page.evaluate(`document.querySelector('${id('right-panel')} ${id('panel-close')}')?.click()`);
    await page.waitFor(`!(document.querySelector('${id('right-panel')}')?.getBoundingClientRect().width > 0)`);
    // The archived Atelier is still on screen: its arrow leads to the phone's Mochis list.
    await page.waitFor(`document.querySelector('${id('agent-back')}')?.getClientRects().length > 0`);
    await page.click(id('agent-back'));
    await page.waitFor(`document.querySelector('.agents-rail')?.getBoundingClientRect().width === ${PHONE.width} && document.querySelector('${entry}')?.getBoundingClientRect().width > 0 && ${screensSettled}`);
    await page.settleAnimations();
    const at = await page.evaluate<{ x: number; y: number }>(`(() => { const r = document.querySelector('${entry}').getBoundingClientRect(); return { x: Math.round(r.left + r.width / 2), y: Math.round(r.top + r.height / 2) }; })()`);
    // The finger lands on the row, not on something drawn over it.
    expect(await page.evaluate(`(() => { const hit = document.elementFromPoint(${at.x}, ${at.y}); return document.querySelector('${entry}').contains(hit) || hit?.outerHTML.slice(0, 160); })()`)).toBe(true);
    await page.send('Input.dispatchTouchEvent', { type: 'touchStart', touchPoints: [{ ...at, id: 1 }] });
    await page.waitFor(`document.querySelector('${menu} [data-value]')`);
    await page.send('Input.dispatchTouchEvent', { type: 'touchEnd', touchPoints: [] });
    expect(await page.evaluate(items)).toContain('merge');
    await capture('menu-phone.png');
    await page.click(`${menu} [data-value="merge"]`);
    await page.waitFor(`document.querySelector('${row(cy.agent.id)} input')?.checked && document.querySelector('${row(ada.agent.id)}')`, 15_000);
    await page.click(`${row(ada.agent.id)} input`);
    await page.waitFor(`document.querySelector('${id('merge-plan')}') && !document.querySelector('${id('merge-submit')}').disabled`);
    // One column, nothing wider than the phone.
    expect(await page.evaluate(`(() => { const d = document.querySelector('${id('merge-dialog')}').getBoundingClientRect(); return d.width <= innerWidth && document.documentElement.scrollWidth <= innerWidth; })()`)).toBe(true);
    expect(await page.text(id('merge-work'))).toContain('25 files, 100 kB stay in their folders; Cy starts in an empty one');
    await capture('screen-phone.png');
    await page.click(id('merge-submit'));
    await page.waitFor(`document.querySelector('${id('merge-done-name')}')?.textContent === 'Cy'`, 15_000);
    await waitUndo(false);
    intro.release();
    await waitUndo(true);
    await capture('done-phone.png');
    const second = (await snapshot()).profiles.find(profile => profile.name === 'Cy' && profile.id !== cy.agent.id && profile.status !== 'archived')!;
    expect(await statuses()).toMatchObject({ [cy.agent.id]: 'archived', [ada.agent.id]: 'archived', [second.id]: 'active' });
    await page.click(id('merge-undo'));
    await page.waitFor(`document.querySelector('${id('merge-plan')}') && document.querySelector('${row(cy.agent.id)} input')?.checked`, 15_000);
    expect(await statuses()).toMatchObject({ [cy.agent.id]: 'active', [ada.agent.id]: 'active', [second.id]: 'archived' });
    await page.click(id('merge-dialog-close'));
    await page.waitFor(`!document.querySelector('${id('merge-dialog')}')`);
  } finally {
    await page.send('Emulation.setTouchEmulationEnabled', { enabled: false });
  }
  expect(page.errors()).toEqual([]);
}, 180_000);
