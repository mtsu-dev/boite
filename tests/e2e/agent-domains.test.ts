import { afterAll, beforeAll, expect, test } from 'bun:test';
import { mkdirSync } from 'node:fs';
import { join } from 'node:path';
import { findChromium } from '../../packages/core/src/browser/chromium.ts';
import { makeAgent, scripted } from '../../packages/core/test/agent-fixture.ts';
import { startTestCore, type TestCore } from '../../packages/core/test/harness.ts';
import { openSidebarBot, sidebarBot } from './lib/bots.ts';
import { BrowserPage } from './lib/cdp.ts';
import { screensSettled } from './lib/mobile.ts';
import { ensureProductionUi } from './lib/prod-ui.ts';

/**
 * A merged mochi's settings over a real core, in the production UI in a hidden
 * Chromium, dark and in French: one card per old mochi under Identity, one of
 * them open in place, the common rules with Boite's merge text folded, and the
 * projects folded to their chips then unfolded, on a wide window and a phone.
 * A mochi never merged shows none of it.
 */
const ARTIFACTS = join(import.meta.dir, '.artifacts', 'agent-domains');
const DESKTOP = { width: 1440, height: 900, deviceScaleFactor: 1, mobile: false };
const PHONE = { width: 390, height: 844, deviceScaleFactor: 1, mobile: true };
const real = findChromium().path ? test : test.skip;
const id = (name: string) => `[data-testid="${name}"]`;
const sheet = id('agent-sheet');

let harness: TestCore;
let owner: Awaited<ReturnType<TestCore['connect']>>;
let page: BrowserPage;
let quick: ReturnType<typeof scripted> | undefined;

async function capture(name: string) {
  await page.settleAnimations();
  await page.screenshot(join(ARTIFACTS, name));
}

/** Scrolls the settings so `selector` sits at the top of the sheet. */
async function scrollTo(selector: string) {
  await page.evaluate(`document.querySelector('${sheet} ${selector}').scrollIntoView({ block: 'start' })`);
}

/** Opens a mochi's settings from its entry in the sidebar, on the wide window. */
async function openSettings(agentId: string) {
  if (await page.evaluate(`!!document.querySelector('${sheet}')`)) {
    await page.click(id('agent-sheet-close'));
    await page.waitFor(`!document.querySelector('${sheet}')`);
  }
  await openSidebarBot(page, agentId);
  await page.waitFor(`document.querySelector('${sidebarBot(agentId)}')?.dataset.state === 'idle'`, 20_000);
  await page.click('.agent-head-identity');
  await page.waitFor(`document.querySelector('${sheet} ${id('agent-editor')}')`);
}

/** Switches the viewport and waits for the phone's slides to rest and the sheet to fit it. */
async function viewport(metrics: typeof DESKTOP) {
  await page.send('Emulation.setDeviceMetricsOverride', metrics);
  await page.waitFor(`innerWidth === ${metrics.width} && document.querySelector('${sheet}')?.getBoundingClientRect().width > 0 && ${screensSettled}`);
  expect(await page.evaluate(`(() => { const box = document.querySelector('${sheet}').getBoundingClientRect(); return box.left >= 0 && box.right <= innerWidth; })()`)).toBe(true);
  expect(await page.evaluate(`[...document.querySelectorAll('${sheet} *')].every(el => el.getBoundingClientRect().right <= innerWidth + 0.5)`)).toBe(true);
  // Nothing covers it: what sits at its centre, named when it is not the sheet.
  expect(await page.evaluate(`(() => { const box = document.querySelector('${sheet}').getBoundingClientRect(); const top = document.elementFromPoint(box.left + box.width / 2, box.top + box.height / 2); return top?.closest('${sheet}') ? null : top?.outerHTML.slice(0, 200) ?? 'nothing'; })()`)).toBeNull();
}

beforeAll(() => ensureProductionUi(), 120_000);
afterAll(async () => { quick?.restore(); await page?.close(); await harness?.stop(); }, 60_000);

real('a merged mochi\'s settings show one card per old mochi and fold its projects; a mochi never merged shows no domains', async () => {
  mkdirSync(ARTIFACTS, { recursive: true });
  harness = await startTestCore();
  owner = await harness.connect();
  // The merged mochi's first turn ends at once, so its settings are read at rest.
  quick = scripted(() => ({ text: 'Noted.' }));
  const project = async (name: string) => {
    const path = join(harness.dataDir, 'work', name);
    mkdirSync(path, { recursive: true });
    return (await owner.call('projects.add', { path, name })).id;
  };
  const storefront = await project('storefront'), newsletter = await project('newsletter'), arcade = await project('arcade');
  const ledger = await project('ledger'), garden = await project('garden'), notes = await project('notes');
  const lumen = await makeAgent(harness, owner, { name: 'Lumen', domain: 'The shop website and its quotes', projectIds: [storefront, newsletter] });
  const pixel = await makeAgent(harness, owner, { name: 'Pixel', domain: 'The arcade game and its store page', projectIds: [arcade] });
  const tally = await makeAgent(harness, owner, { name: 'Tally', domain: 'Bills, receipts and reminders', projectIds: [ledger] });
  const nova = await makeAgent(harness, owner, { name: 'Nova', domain: 'Looks after the garden planner', projectIds: [garden, notes] });
  harness.core.workforce.routines.morning(lumen.agent.id, '08:30');
  await owner.call('agents.routine.save', { value: {
    agentId: pixel.agent.id, name: 'Weekly build', prompt: 'Build the game and read the crash reports.', schedule: { kind: 'daily', time: '09:00', timezone: 'UTC', days: [1] }, enabled: true,
    nextAt: null, lastTurnId: null, lastScheduledAt: null,
  } });
  const { agentId: atelier } = await owner.call('agents.merge', { agentIds: [lumen.agent.id, pixel.agent.id, tally.agent.id], into: lumen.agent.id, name: 'Atelier' });
  const { domains } = await owner.call('agents.domains.list', { agentId: atelier });
  expect(domains.map(domain => domain.name)).toEqual(['Lumen', 'Pixel', 'Tally']);
  const card = (name: string) => id(`agent-domain-${domains.find(domain => domain.name === name)!.notebook}`);

  page = await BrowserPage.launch({ url: `${harness.url}/?token=${harness.token}`, windowSize: { width: DESKTOP.width, height: DESKTOP.height } });
  await page.send('Emulation.setEmulatedMedia', { features: [{ name: 'prefers-color-scheme', value: 'dark' }] });
  await page.send('Emulation.setDeviceMetricsOverride', DESKTOP);
  // French, and both desks already seen: a mochi's first visit on the wide window opens its desk
  // beside it a moment later (`firstDeskVisit`), which would cover the phone's screen.
  await page.evaluate(`localStorage.setItem('boite.locale', 'fr'); localStorage.setItem('boite:agent-desk-seen', ${JSON.stringify(JSON.stringify([nova.agent.id, atelier]))})`);
  await page.navigate(`${harness.url}/?token=${harness.token}`);
  await page.waitFor(`document.querySelector('[data-testid=status-connection]')?.dataset.state === 'ready' && document.documentElement.lang === 'fr'`, 30_000);

  // A mochi never merged: no Domains, no merge text, its projects folded to their chips.
  await openSettings(nova.agent.id);
  await page.waitFor(`document.querySelector('${sheet} ${id(`agent-project-chip-${garden}`)}') && document.querySelector('${sheet} ${id(`agent-project-chip-${notes}`)}')`);
  expect(await page.evaluate(`!document.querySelector('${sheet} ${id('agent-domains')}') && !document.querySelector('${sheet} ${id('agent-merge-text')}')`)).toBe(true);
  await capture('plain-desktop.png');
  await viewport(PHONE);
  await capture('plain-phone.png');
  await viewport(DESKTOP);

  // The merged mochi: three closed cards under Identity, the role made of their names.
  await openSettings(atelier);
  await page.waitFor(`document.querySelectorAll('${sheet} ${id('agent-domains')} .agent-domain').length === 3`, 15_000);
  expect(await page.evaluate(`document.querySelector('${sheet} ${id('agent-domains')} [data-open="true"]')`)).toBeNull();
  expect(await page.evaluate(`document.querySelector('${sheet} ${card('Pixel')} .agent-domain-from')?.textContent.trim()`)).toBe('ancien Pixel');
  expect(await page.evaluate(`document.querySelector('${sheet} ${id('agent-merge-text')}')?.open`)).toBe(false);

  for (const [metrics, suffix] of [[DESKTOP, 'desktop'], [PHONE, 'phone']] as const) {
    await viewport(metrics);
    await scrollTo(id('agent-domains'));
    await capture(`domains-${suffix}.png`);

    // Modifier opens Pixel's card in place, alone, with its routine and notebook.
    await page.click(`${sheet} ${card('Pixel')} ${id('agent-domain-edit')}`);
    await page.waitFor(`document.querySelector('${sheet} ${card('Pixel')}')?.dataset.open === 'true' && document.querySelectorAll('${sheet} [data-open="true"]').length === 1`);
    expect(await page.evaluate(`document.querySelector('${sheet} ${card('Pixel')} ${id('agent-domain-name')}').value`)).toBe('Pixel');
    expect(await page.evaluate(`[...document.querySelectorAll('${sheet} ${card('Pixel')} ${id('agent-domain-routine')}')].map(chip => chip.textContent.trim())`)).toEqual(['Pixel: Weekly build']);
    await scrollTo(card('Pixel'));
    await capture(`domain-open-${suffix}.png`);
    await page.click(`${sheet} ${card('Pixel')} ${id('agent-domain-cancel')}`);
    await page.waitFor(`!document.querySelector('${sheet} [data-open="true"]')`);

    // Projects folded: the four checked ones as chips; unfolded: all six, filterable.
    await page.waitFor(`document.querySelector('${sheet} ${id('agent-projects-toggle')}')?.getAttribute('aria-expanded') === 'false'`);
    expect(await page.evaluate(`[...document.querySelectorAll('${sheet} [data-testid^="agent-project-chip-"]')].length`)).toBe(4);
    await scrollTo(id('agent-projects'));
    await capture(`projects-folded-${suffix}.png`);
    await page.click(`${sheet} ${id('agent-projects-toggle')}`);
    await page.waitFor(`document.querySelector('${sheet} ${id('agent-projects-toggle')}')?.getAttribute('aria-expanded') === 'true' && document.querySelector('${sheet} ${id(`agent-project-${garden}`)}')`);
    expect(await page.evaluate(`document.querySelector('${sheet} ${id(`agent-project-${arcade}`)}').checked && !document.querySelector('${sheet} ${id(`agent-project-${garden}`)}').checked`)).toBe(true);
    await scrollTo(id('agent-projects'));
    await capture(`projects-open-${suffix}.png`);
    await page.click(`${sheet} ${id('agent-projects-toggle')}`);
    await page.waitFor(`document.querySelector('${sheet} ${id('agent-projects-toggle')}')?.getAttribute('aria-expanded') === 'false'`);
  }
  // The narrowest phone: an open card and the unfolded list still fit 330 px.
  const NARROW = { ...PHONE, width: 330 };
  await viewport(NARROW);
  await page.click(`${sheet} ${card('Pixel')} ${id('agent-domain-edit')}`);
  await page.click(`${sheet} ${id('agent-projects-toggle')}`);
  await page.waitFor(`document.querySelector('${sheet} ${card('Pixel')}')?.dataset.open === 'true' && document.querySelector('${sheet} ${id('agent-projects-toggle')}')?.getAttribute('aria-expanded') === 'true'`);
  await viewport(NARROW);
  await scrollTo(card('Pixel'));
  await capture('domain-open-330.png');
  await page.click(`${sheet} ${card('Pixel')} ${id('agent-domain-cancel')}`);
  await viewport(DESKTOP);
  // Nothing was saved by looking.
  const after = (await owner.call('agents.snapshot', {})).profiles.find(profile => profile.id === atelier)!;
  expect([...after.projectIds ?? []].sort()).toEqual([storefront, newsletter, arcade, ledger].sort());
}, 120_000);
