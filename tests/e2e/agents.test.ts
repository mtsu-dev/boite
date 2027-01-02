import { afterAll, beforeAll, expect, test } from 'bun:test';
import { join } from 'node:path';
import type { AgentProfile, AgentsSnapshot, Turn } from '../../packages/contracts/src/index.ts';
import type { CoreClient } from '../../packages/core/src/client.ts';
import { findChromium } from '../../packages/core/src/browser/chromium.ts';
import { quietAgent, startTestCore, testProject, waitFor, type TestCore } from '../../packages/core/test/harness.ts';
import { BrowserPage } from './lib/cdp.ts';
import { ensureProductionUi } from './lib/prod-ui.ts';
import { openSidebarBot, rightClick, showRestingMochis, sidebarBot } from './lib/bots.ts';

/**
 * The Agents page over a real core: the echo agent answers, the production UI
 * runs in a hidden Chromium. An agent's conversation is its thread, so what
 * a thread does (queue, Stop, the panel's browser) is checked on it, and what
 * an agent adds (its introduction, routines, events, its live step in the
 * list) is checked beside it. The tests run in order on one core and one page.
 */
const ARTIFACTS = join(import.meta.dir, '.artifacts', 'agents');
const DESKTOP = { width: 1440, height: 900, deviceScaleFactor: 1, mobile: false };
const PHONE = { width: 390, height: 844, deviceScaleFactor: 1, mobile: true };
const real = findChromium().path ? test : test.skip;
const id = (name: string) => `[data-testid="${name}"]`;

let harness: TestCore;
let owner: CoreClient;
let page: BrowserPage;
let accountId = '';
let projectThread = '';
let mira: { agent: AgentProfile; threadId: string };
/** The page a sign-in card opens, served for the whole file: the phone opens it again. */
let site: ReturnType<typeof Bun.serve>;

const turns = (threadId: string): Turn[] => harness.core.journal.listTurns(threadId);
const free = (threadId: string) => turns(threadId).every(t => t.status !== 'queued' && t.status !== 'running') && !harness.core.threads.runner.handles.has(threadId);
const snapshot = () => owner.call('agents.snapshot', {}) as Promise<AgentsSnapshot>;

/** `waitFor` on the core, failing with the thread's turns so a timeout says where they stood. */
async function until(threadId: string, predicate: () => boolean, timeoutMs: number) {
  await waitFor(predicate, timeoutMs).catch(error => {
    throw new Error(`${String(error)}; turns: ${JSON.stringify(turns(threadId).map(t => [t.execution?.operation ?? 'user', t.status]))}, thread ${harness.core.journal.getThread(threadId)?.status}`);
  });
}

async function capture(name: string) {
  await page.settleAnimations();
  await page.screenshot(join(ARTIFACTS, name));
}

/**
 * Clicks `target`, then reads where the list and the card beside it stand on
 * every frame, for 400 ms from the first frame that draws `rail` (longer than
 * the fold's slide), so a motion that settles back in place still shows.
 */
async function framesAfter(target: string, rail: string) {
  return page.evaluate<{ rail: number; card: number }[]>(`new Promise((resolve) => {
    const rows = []; let start; const t0 = performance.now();
    const read = () => {
      const now = performance.now(); const list = document.querySelector('${rail}'); const card = document.querySelector('.body main');
      if (list && card) { start ??= now; rows.push({ rail: Math.round(list.getBoundingClientRect().left), card: Math.round(card.getBoundingClientRect().left) }); }
      if (now - t0 < 5000 && (start === undefined || now - start < 400)) requestAnimationFrame(read); else resolve(rows);
    };
    document.querySelector('${target}').click(); requestAnimationFrame(read);
  })`);
}

/** A frame of the agent's browser drawn on screen, in the tab shown. */
const shownFrame = `[...document.querySelectorAll('${id('remote-browser-frame')}')].some(image => image.width > 100 && image.getBoundingClientRect().width > 100)`;

/** Writes in the open conversation's composer and sends it. */
async function send(text: string) {
  await page.type('.agents-main [data-testid="composer-input"]', text);
  await page.click('.agents-main [data-testid="composer-send"]');
}

/** An agent saved by the owner, with its introduction ended. */
async function agentOf(name: string, domain: string): Promise<{ agent: AgentProfile; threadId: string }> {
  let agent = await owner.call('agents.profile.save', { value: { name, domain, instructions: domain, avatar: '', status: 'active', projectIds: [],
    selection: { providerId: 'echo', accountId, model: 'echo', effort: null, permissionMode: 'default' } } });
  agent = await quietAgent(owner, agent);
  const { threadId } = await owner.call('agents.open', { agentId: agent.id });
  await waitFor(() => turns(threadId).length > 0 && free(threadId), 15_000);
  return { agent, threadId };
}

beforeAll(async () => {
  ensureProductionUi();
  harness = await startTestCore();
  owner = await harness.connect();
  accountId = (await owner.call('accounts.list', {})).find(a => a.providerId === 'echo')!.id;
  const project = await testProject(harness, owner);
  projectThread = (await owner.call('threads.create', { projectId: project.id, providerId: 'echo', accountId, title: 'Build the landing page' })).id;
  site = Bun.serve({ hostname: '127.0.0.1', port: 0, fetch: () => new Response('<!doctype html><title>Dashboard</title><h1>Sign in to the dashboard</h1><form><input placeholder="Email"><button>Continue</button></form>', { headers: { 'content-type': 'text/html' } }) });
  page = await BrowserPage.launch({ url: `${harness.url}/?token=${harness.token}`, windowSize: { width: DESKTOP.width, height: DESKTOP.height } });
  await page.send('Emulation.setDeviceMetricsOverride', DESKTOP);
  await page.navigate(`${harness.url}/?token=${harness.token}`);
  await page.waitFor(`document.querySelector('[data-testid=status-connection]')?.dataset.state === 'ready'`, 30_000);
}, 90_000);
afterAll(async () => {
  await page?.close();
  await harness?.stop();
  await site?.stop(true);
}, 30_000);

test('a mochi opens beside the thread list without moving it, and the title bar\'s fold hides the list as on Threads', async () => {
  const layout = `(() => { const r = s => { const b = document.querySelector(s)?.getBoundingClientRect(); return b && [b.left, b.top, b.width, b.height].map(Math.round); };
    return { rail: r('[data-testid="sidebar"]'), card: r('.body main'), fold: !!document.querySelector('[data-testid="sidebar-toggle"]') }; })()`;
  await page.waitFor(`document.querySelector('[data-testid="sidebar"]') && document.querySelector('.body main') && document.querySelector('${id('sidebar-mochis-add')}')`);
  await page.settleAnimations();
  const threads = await page.evaluate<{ rail?: number[]; card?: number[]; fold: boolean }>(layout);
  expect(threads.rail?.[2]).toBeGreaterThan(0);
  // The + beside the Mochis heading opens a new mochi's form on the Mochis page: the card changes its content, nothing moves.
  await page.click(id('sidebar-mochis-add'));
  await page.waitFor(`document.querySelector('${id('context-menu')} [data-value="bot"]')`);
  const switching = await framesAfter(`${id('context-menu')} [data-value="bot"]`, '[data-testid="sidebar"]');
  expect(switching.length).toBeGreaterThan(2);
  await page.waitFor(`document.querySelector('${id('agents-page')}')`);
  await page.settleAnimations();
  // The list stays where it was, at its own width, and the conversation's card keeps its place beside it on every frame.
  const bots = await page.evaluate<{ rail?: number[]; card?: number[]; fold: boolean }>(layout);
  expect(bots).toEqual(threads);
  expect([...new Set(switching.map(f => `${f.rail} ${f.card}`))]).toEqual([`${threads.rail![0]} ${threads.card![0]}`]);
  // The title bar's fold hides the list on the Mochis page as on Threads; unfolding slides it in from the window's edge.
  await page.click(id('sidebar-toggle'));
  await page.waitFor(`getComputedStyle(document.querySelector('[data-testid="sidebar"]')).display === 'none'`);
  const unfolding = await framesAfter(id('sidebar-toggle'), '[data-testid="sidebar"]');
  expect(Math.min(...unfolding.map(f => f.rail))).toBeLessThan(threads.rail![0]!);
  await page.waitFor(`getComputedStyle(document.querySelector('[data-testid="sidebar"]')).display !== 'none'`);
  await page.settleAnimations();
  expect(await page.evaluate(layout)).toEqual(bots);
}, 60_000);
test('a new agent opens its own thread, where its introduction runs', async () => {
  // The sidebar's + left the new mochi's form open on the Mochis page.
  await page.waitFor(`document.querySelector('${id('agents-page')} ${id('agent-name')}')`);
  await page.type(id('agent-name'), 'Mira');
  await page.type(id('agent-instructions'), 'Look after the landing page and tell me when its build breaks.');
  await page.waitFor(`!document.querySelector('${id('agent-save')}').disabled`);
  await page.click(id('agent-save'));
  // Its thread is on screen, under its header, and the introduction is its first turn.
  await page.waitFor(`document.querySelector('${id('agent-header')}')?.textContent.includes('Mira')`);
  const { profiles, sessions } = await snapshot();
  const agent = profiles.find(p => p.name === 'Mira')!;
  const threadId = sessions.find(s => s.agentId === agent.id)!.threadId;
  mira = { agent: await quietAgent(owner, agent), threadId };
  await page.waitFor(`[...document.querySelectorAll('${id('wake-marker')}')].some(m => m.textContent.includes('Just created'))`);
  await waitFor(() => free(threadId), 15_000);
  const intro = turns(threadId);
  expect(intro.map(t => [t.execution?.operation, t.status])).toEqual([['event', 'done']]);
  // Still on the Agents page, with the introduction's answer in the conversation.
  await page.waitFor(`document.querySelector('${id('agents-page')}') && document.querySelector('.agents-main [data-role="assistant"][data-turn="${intro[0]!.id}"]')`);
  await page.waitFor(`document.querySelector('${sidebarBot(agent.id)}')?.getAttribute('aria-current') === 'page'`);
}, 60_000);

test('a message runs as a turn: its sidebar row and the conversation\'s head show its step, the next one queues, Stop ends one', async () => {
  const { agent, threadId } = mira;
  const pin = sidebarBot(agent.id);
  await send('[tool:8000] Check the build of the landing page.');
  // While it works, its entry in the sidebar is a row that says the step it is on, and the conversation's head, in the
  // title bar, says it too.
  await page.waitFor(`document.querySelector('${pin}')?.dataset.state === 'working'`);
  await page.waitFor(`document.querySelector('${pin} ${id('sidebar-mochi-live')}')?.textContent.includes('fake_tool')`);
  await page.waitFor(`document.querySelector('${id('agent-live')}')?.dataset.state === 'working' && document.querySelector('${id('agent-live')}').textContent.includes('fake_tool')`);
  await capture('working-desktop.png');
  await until(threadId, () => turns(threadId).length === 2 && free(threadId), 20_000);
  await page.waitFor(`document.querySelector('${pin}')?.dataset.state !== 'working'`);

  // A message sent while it works waits in the composer's queue, then runs as the next turn.
  await send('[sleep:8000] Read the deploy logs.');
  await until(threadId, () => turns(threadId).at(-1)?.status === 'running', 10_000);
  await send('Then tell me what you found.');
  await page.waitFor(`[...document.querySelectorAll('.agents-main ${id('composer-queued-item')}')].some(i => i.textContent.includes('Then tell me what you found.'))`);
  expect(turns(threadId)).toHaveLength(3);
  await until(threadId, () => turns(threadId).length === 4 && free(threadId), 30_000);
  expect(turns(threadId).map(t => t.status)).toEqual(['done', 'done', 'done', 'done']);
  const opening = harness.core.journal.listMessages(threadId).find(m => m.turnId === turns(threadId)[3]!.id && m.role === 'user');
  expect(opening?.parts).toEqual([expect.objectContaining({ type: 'text', text: 'Then tell me what you found.' })]);
  await page.waitFor(`!document.querySelector('.agents-main ${id('composer-queued-item')}')`);

  // Stop ends a long turn, as in any thread.
  await send('[sleep:60000] Watch the deploy.');
  await until(threadId, () => turns(threadId).at(-1)?.status === 'running', 10_000);
  await page.click(`.agents-main ${id('composer-stop')}`);
  await until(threadId, () => turns(threadId).length === 5 && free(threadId), 10_000);
  expect(turns(threadId).at(-1)!.status).toBe('stopped');
  await page.waitFor(`document.querySelector('${id('agent-live')}')?.dataset.state !== 'working'`);
}, 120_000);

test('Run now on a routine opens a "Routine · <name>" turn, and the panel\'s Info tab lists the routine', async () => {
  const { agent, threadId } = mira;
  const timezone = Intl.DateTimeFormat().resolvedOptions().timeZone;
  const routine = await owner.call('agents.routine.save', { value: { agentId: agent.id, name: 'Morning check', prompt: 'Look at the landing page build.',
    schedule: { kind: 'daily', time: '09:00', timezone }, enabled: true, nextAt: null, lastTurnId: null, lastScheduledAt: null } });
  // The head keeps one live line; the routines are on the panel's Info tab, which its icon opens beside the conversation.
  if (await page.evaluate(`document.querySelector('${id('mochi-tab-card')}')?.getAttribute('aria-pressed') !== 'true'`)) await page.click(id('mochi-tab-card'));
  await page.waitFor(`document.querySelector('${id('desk-schedule')}')?.textContent.includes('Morning check')`);
  await page.click(id('agent-menu'));
  await page.click('[data-value="settings"]');
  await page.waitFor(`document.querySelector('${id(`routine-${routine.id}`)} ${id('routine-run')}')?.disabled === false`);
  await page.click(`${id(`routine-${routine.id}`)} ${id('routine-run')}`);
  await until(threadId, () => free(threadId) && turns(threadId).at(-1)?.execution?.operation === 'routine', 15_000).catch(async error => {
    await page.screenshot(join(ARTIFACTS, 'debug-routine.png'));
    throw error;
  });
  await page.waitFor(`[...document.querySelectorAll('${id('wake-marker')}')].some(m => m.textContent.includes('Routine · Morning check'))`, 15_000);
  const ran = turns(threadId).at(-1)!;
  expect(ran.status).toBe('done');
  await waitFor(() => harness.core.workforce.records.get('routine', routine.id)?.lastTurnId === ran.id, 5_000);
  // The settings stayed open through the run and its snapshot updates; a real Escape, sent where the focus is, closes them.
  expect(await page.evaluate(`!!document.querySelector('.agent-sheet:not(.closing)')`)).toBe(true);
  await page.send('Input.dispatchKeyEvent', { type: 'keyDown', key: 'Escape', code: 'Escape', windowsVirtualKeyCode: 27 });
  await page.send('Input.dispatchKeyEvent', { type: 'keyUp', key: 'Escape', code: 'Escape', windowsVirtualKeyCode: 27 });
  await page.waitFor(`!document.querySelector('.agent-sheet')`);
}, 60_000);

test('a question in a thread on its desk wakes the agent with an event turn', async () => {
  const { agent, threadId } = mira;
  await owner.call('agents.watch', { agentId: agent.id, watchThreadId: projectThread, watched: true });
  const before = turns(threadId).length;
  // The echo agent asks whenever its prompt says question; the card waits for the user.
  await owner.call('turns.start', { threadId: projectThread, prompt: 'Which hero picture do you want? question' });
  await waitFor(() => harness.core.threads.listQuestions(projectThread).length === 1, 10_000);
  // Mira was stopped above: what its desk tells it waits for the user's next message, as its letters do.
  await waitFor(() => harness.core.agentRuntime.facts(agent.id).length > 0, 10_000);
  await owner.call('turns.start', { threadId, prompt: 'Carry on.' });
  // Facts gather for 30 s before one event turn starts.
  await waitFor(() => turns(threadId).length > before + 1 && free(threadId), 60_000);
  const event = turns(threadId).at(-1)!;
  expect(event.execution?.operation).toBe('event');
  expect(event.status).toBe('done');
  await page.waitFor(`[...document.querySelectorAll('${id('wake-marker')}')].some(m => /project event/.test(m.textContent))`, 10_000);
  const { watches } = await snapshot();
  expect(watches.find(w => w.threadId === projectThread)).toMatchObject({ agentId: agent.id, state: 'needs-you', question: expect.objectContaining({ options: ['Short', 'Long'] }) });
}, 90_000);

real('Open on a sign-in card shows the browser in the panel beside the conversation, on the Agents page', async () => {
  // What `boite ask --open` asks from the agent's thread.
  await owner.call('questions.ask', { threadId: mira.threadId, text: 'Sign in to the dashboard so I can read the deploy logs.', options: ['Signed in', 'Skip'], open: `${site.url.href}login` });
  await page.waitFor(`document.querySelector('.agents-main ${id('question-open')}')`, 10_000);
  await page.click(`.agents-main ${id('question-open')}`);
  await page.waitFor(`document.querySelector('${id('right-panel')}')?.getBoundingClientRect().width > 0`, 15_000);
  await page.waitFor(shownFrame, 30_000);
  const last = turns(mira.threadId).at(-1)!.id;
  expect(await page.evaluate(`!!document.querySelector('${id('agents-page')}') && !!document.querySelector('.agents-main [data-turn="${last}"]')`)).toBe(true);
  // The conversation stays beside the panel.
  const boxes = await page.evaluate<{ chat: number; panel: number; chatRight: number; panelLeft: number }>(`(() => {
    const chat = document.querySelector('.agents-chat').getBoundingClientRect(), panel = document.querySelector('${id('right-panel')}').getBoundingClientRect();
    return { chat: chat.width, panel: panel.width, chatRight: chat.right, panelLeft: panel.left };
  })()`);
  expect(boxes.chat).toBeGreaterThan(300);
  expect(boxes.panel).toBeGreaterThan(300);
  expect(boxes.chatRight).toBeLessThanOrEqual(boxes.panelLeft + 1);
  await capture('browser-open-desktop.png');

  // Maximized, the panel covers the conversation, which takes no press and no key until the panel is put back.
  const behind = `(() => { const main = document.querySelector('${id('agents-page')}'); return { inert: main.inert, clip: getComputedStyle(main).clipPath, press: getComputedStyle(main).pointerEvents }; })()`;
  await page.click(`${id('right-panel')} ${id('panel-maximize')}`);
  await page.waitFor(`document.querySelector('${id('panel-maximize')}')?.ariaPressed === 'true'`);
  await page.settleAnimations();
  expect(await page.evaluate<Record<string, unknown>>(behind)).toEqual({ inert: true, clip: 'inset(0px 100% 0px 0px)', press: 'none' });
  await page.click(`${id('right-panel')} ${id('panel-maximize')}`);
  await page.waitFor(`document.querySelector('${id('panel-maximize')}')?.ariaPressed === 'false'`);
  await page.settleAnimations();
  expect(await page.evaluate<Record<string, unknown>>(behind)).toEqual({ inert: false, clip: 'none', press: 'auto' });
}, 90_000);

real('three mochis in the sidebar; a phone shows the list, then the conversation full screen, then its browser', async () => {
  const nova = await agentOf('Nova', 'Runs the UI tests');
  const iris = await agentOf('Iris', 'Watches the deploys');
  // An agent whose introduction ended rests in the sidebar: a face, with no live line.
  const started = Date.now();
  await page.waitFor(`document.querySelector('${sidebarBot(iris.agent.id)}')?.dataset.state === 'idle'`, 20_000);
  console.log(`[agents] Iris read idle ${Date.now() - started} ms after its introduction ended`);
  await owner.call('turns.start', { threadId: nova.threadId, prompt: '[tool:60000] Run the UI tests.' });
  const row = id(`agent-entry-${nova.agent.id}`);
  await page.waitFor(`document.querySelectorAll('${id('sidebar-mochis')} ${id('sidebar-mochi')}[data-kind="bot"]').length === 3`);
  await page.waitFor(`document.querySelector('${sidebarBot(nova.agent.id)}')?.dataset.state === 'working'`);
  // The panel left open beside the open agent (Mira's browser, or a desk) closes for the sidebar's capture.
  await page.evaluate(`document.querySelector('${id('right-panel')} ${id('panel-close')}')?.click()`);
  await page.waitFor(`!(document.querySelector('${id('right-panel')}')?.getBoundingClientRect().width > 0)`);
  await capture('sidebar-three-desktop.png');

  await page.send('Emulation.setDeviceMetricsOverride', PHONE);
  await page.waitFor(`document.querySelector('.agents-main')?.getBoundingClientRect().width > 0`);
  // The open conversation fills the phone; its back arrow shows the list.
  await page.waitFor(`document.querySelector('${id('agent-back')}')?.getBoundingClientRect().width > 0`);
  expect(await page.evaluate(`document.querySelector('.agents-main').getBoundingClientRect().width`)).toBe(PHONE.width);
  await page.click(id('agent-back'));
  await page.waitFor(`document.querySelector('.agents-rail')?.getBoundingClientRect().width === ${PHONE.width} && !(document.querySelector('.agents-main')?.getBoundingClientRect().width > 0)`);
  expect(await page.evaluate(`document.documentElement.scrollWidth <= innerWidth`)).toBe(true);
  // A phone's list is its Mochis screen, not the sidebar's head: its rows list the bots, and Nova's says the step it is on.
  expect(await page.evaluate(`document.querySelector('${id('sidebar-mochis')}')?.getBoundingClientRect().width > 0`)).toBe(false);
  await page.waitFor(`document.querySelectorAll('.agents-rail [data-testid^="agent-entry-"]').length === 3 && document.querySelector('${row}')?.closest('.agent-row')?.dataset.tone === 'working'`);
  await page.waitFor(`document.querySelector('${row} ${id('agent-row-detail')}')?.textContent.includes('fake_tool')`);
  await capture('rail-three-phone.png');
  await page.click(row);
  await page.waitFor(`document.querySelector('.agents-main')?.getBoundingClientRect().width === ${PHONE.width} && document.querySelector('${id('agent-header')}')?.textContent.includes('Nova')`);
  await page.waitFor(`document.querySelector('${id('agent-live')}')?.textContent.includes('fake_tool')`);
  expect(await page.evaluate(`document.documentElement.scrollWidth <= innerWidth`)).toBe(true);
  await capture('working-phone.png');

  // Mira's sign-in card still waits; Open on the phone shows the browser full screen.
  await page.click(id('agent-back'));
  await page.click(id(`agent-entry-${mira.agent.id}`));
  await page.waitFor(`document.querySelector('${id('agent-header')}')?.textContent.includes('Mira')`);
  await page.click('.agents-main [data-testid=activity-question-toggle][aria-expanded=false]');
  await page.waitFor(`document.querySelector('.agents-main ${id('question-open')}')?.getBoundingClientRect().width > 0`);
  await page.click(`.agents-main ${id('question-open')}`);
  await page.waitFor(`document.querySelector('${id('right-panel')}')?.getBoundingClientRect().width === ${PHONE.width}`, 15_000);
  await page.waitFor(shownFrame, 30_000);
  expect(await page.evaluate(`!!document.querySelector('${id('agents-page')}')`)).toBe(true);
  await capture('browser-open-phone.png');

  await page.send('Emulation.setDeviceMetricsOverride', DESKTOP);
  await owner.call('turns.stop', { threadId: nova.threadId });
  expect(page.errors()).toEqual([]);
}, 120_000);

// The app rail once pushed Settings and the machines off a short window when it held more bots than it could. The
// sidebar's Mochis category lists a card each inside the list's one scroll, those at rest past four under "N more at rest".
real('a short window with many mochis keeps the list\'s foot on screen and every card inside the list', async () => {
  for (const name of ['Atlas', 'Cleo', 'Echo', 'Sage']) await agentOf(name, 'Keeps the short list full');
  // The shell's minimum height (window.rs).
  await page.send('Emulation.setDeviceMetricsOverride', { ...DESKTOP, height: 560 });
  try {
    await page.waitFor(`document.querySelector('${id('sidebar-mochis-resting')}') || document.querySelectorAll('${id('sidebar-mochis')} ${id('sidebar-mochi')}').length >= 7`);
    await showRestingMochis(page);
    await page.waitFor(`document.querySelectorAll('${id('sidebar-mochis')} ${id('sidebar-mochi')}').length >= 7`);
    await page.settleAnimations();
    const list = await page.evaluate<{ entries: number; inside: boolean; sideways: boolean; foot: number; footInside: boolean }>(`(() => {
      const sidebar = document.querySelector('${id('sidebar')}').getBoundingClientRect();
      const scroll = document.querySelector('${id('sidebar')} .scroll');
      const entries = [...document.querySelectorAll('${id('sidebar-mochis')} ${id('sidebar-mochi')}')].map(entry => entry.getBoundingClientRect());
      const buttons = [...document.querySelectorAll('${id('sidebar-foot')} button')];
      return { entries: entries.length, inside: entries.every(r => r.width > 0 && r.left >= sidebar.left && r.right <= sidebar.right + 0.5),
        sideways: scroll.scrollWidth > scroll.clientWidth,
        foot: buttons.length, footInside: buttons.every(b => { const r = b.getBoundingClientRect(); return r.height > 0 && r.top >= 0 && r.bottom <= innerHeight; }) };
    })()`);
    // Every mochi inside the list's width, with no sideways scroll; every foot button whole inside the window.
    expect([list.inside, list.sideways]).toEqual([true, false]);
    expect(list.foot).toBeGreaterThan(0);
    expect(list.footInside).toBe(true);
    await capture('sidebar-short-desktop.png');
  } finally {
    // A failure here must not leave the next test a short window.
    await page.send('Emulation.setDeviceMetricsOverride', DESKTOP);
  }
}, 60_000);
test('a mochi\'s menu opens on its sidebar entry on a desktop and on its row\'s long press on a phone: pin, rename, pause, edit, archive, copy', async () => {
  // Lyra speaks first, so it rests before the two others in the sidebar: the bot pinned and long-pressed below is never one they archive or pause.
  await agentOf('Lyra', 'Keeps the calendar');
  const orion = (await agentOf('Orion', 'Watches the builds')).agent;
  const vega = (await agentOf('Vega', 'Reads the papers')).agent;
  /** The cards of the mochis at rest, in the order the sidebar draws them; Mira, whose sign-in card still waits, comes above them. */
  const faces = `${id('sidebar-mochis')} ${id('sidebar-mochi')}[data-kind="bot"]:is([data-state="idle"], [data-state="paused"])`;
  const order = `[...document.querySelectorAll('${faces}')].map(face => face.dataset.agentId)`;
  /** The menu a right click opens on a desktop, and a long press at the finger on a phone. */
  const menu = id('context-menu');
  const items = `[...document.querySelectorAll('${menu} [data-value]')].map(item => item.dataset.value)`;
  const profile = async (agentId: string) => (await snapshot()).profiles.find(p => p.id === agentId)!;
  /** The core's copy of a bot, read until it says what the menu asked. */
  const saved = async (agentId: string, check: (agent: AgentProfile) => boolean) => {
    for (const end = Date.now() + 5_000; !check(await profile(agentId));) {
      if (Date.now() > end) throw new Error(`mochi ${agentId} never matched: ${JSON.stringify(await profile(agentId))}`);
      await Bun.sleep(50);
    }
  };
  const center = (agentId: string) => page.evaluate<{ x: number; y: number }>(`(() => { const r = document.querySelector('${id(`agent-entry-${agentId}`)}').getBoundingClientRect(); return { x: Math.round(r.left + r.width / 2), y: Math.round(r.top + r.height / 2) }; })()`);
  const key = async (name: 'Enter' | 'Escape') => {
    const code = { Enter: 13, Escape: 27 }[name];
    await page.send('Input.dispatchKeyEvent', { type: 'keyDown', key: name, code: name, windowsVirtualKeyCode: code, ...(name === 'Enter' ? { text: '\r' } : {}) });
    await page.send('Input.dispatchKeyEvent', { type: 'keyUp', key: name, code: name, windowsVirtualKeyCode: code });
  };
  /** A right click on the bot's entry in the sidebar. */
  const entryMenu = async (agentId: string) => {
    await rightClick(page, sidebarBot(agentId));
    await page.waitFor(`document.querySelector('${menu} [data-value]')`);
  };
  /** Opens the bot from its entry, then the menu of that entry. */
  const openMenu = async (agentId: string) => {
    await openSidebarBot(page, agentId);
    await entryMenu(agentId);
  };
  const pick = async (action: string) => {
    await page.click(`${menu} [data-value="${action}"]`);
    await page.waitFor(`!document.querySelector('${menu}')`);
  };
  /** Writes in the open settings' name field and leaves it, which saves it. */
  const rename = async (name: string) => {
    await page.type(`${id('agent-editor')} ${id('agent-name')}`, name);
    await page.evaluate(`document.querySelector('${id('agent-editor')} ${id('agent-name')}').dispatchEvent(new Event('change', { bubbles: true }))`);
  };
  await page.evaluate(`document.querySelector('${id('right-panel')} ${id('panel-close')}')?.click()`);
  await page.waitFor(`document.querySelectorAll('${faces}').length >= 3 && document.querySelector('${sidebarBot(orion.id)}') && document.querySelector('${sidebarBot(vega.id)}')`);

  // The mochi lists' menu: Open, then what the owner does to it, Copy path, and Archive last as every menu puts a danger (dangerLast); alone in no group, it has nowhere to move, and it may merge with the others.
  const last = (await page.evaluate<string[]>(order)).filter(agentId => agentId !== orion.id && agentId !== vega.id).at(-1)!;
  await openMenu(last);
  expect(await page.evaluate(items)).toEqual(['open', 'rename', 'pin', 'edit', 'merge', 'pause', 'copy', 'archive']);
  // Its conversation is the one open.
  expect(await page.evaluate(`document.querySelector('${menu} [data-value="open"]').disabled`)).toBe(true);
  await capture('menu-desktop.png');
  // Pinned, the bot climbs to the first card at rest, and its machine keeps the choice.
  await pick('pin');
  await page.waitFor(`${order}[0] === '${last}'`);
  expect((await profile(last)).pinned).toBe(true);
  await entryMenu(last);
  expect(await page.text(`${menu} [data-value="pin"]`)).toContain('Unpin');
  await key('Escape');
  await page.waitFor(`!document.querySelector('${menu}')`);
  // The conversation's head keeps the rest: its settings, its brain, a new conversation, pause and archive.
  await page.click(id('agent-menu'));
  await page.waitFor(`document.querySelector('${id('agent-menu-menu')} [data-value]')`);
  expect(await page.evaluate(`[...document.querySelectorAll('${id('agent-menu-menu')} [data-value]')].map(item => item.dataset.value)`)).toEqual(expect.arrayContaining(['settings', 'brain', 'new-session', 'pause', 'archive']));
  await key('Escape');
  await page.waitFor(`!document.querySelector('${id('agent-menu-menu')}')`);

  // The list has no name field: Rename opens the settings on the name, and the conversation's head follows.
  await openMenu(orion.id);
  await pick('rename');
  await page.waitFor(`document.querySelector('${id('agent-editor')} ${id('agent-name')}')?.value === 'Orion'`);
  await rename('Orion Builds');
  await saved(orion.id, agent => agent.name === 'Orion Builds');
  await page.waitFor(`document.querySelector('${id('agent-header')}')?.textContent.includes('Orion Builds')`);
  await capture('rename-desktop.png');
  await key('Escape');
  await page.waitFor(`!document.querySelector('.agent-sheet')`);

  // Pause and resume.
  await openMenu(vega.id);
  await pick('pause');
  await saved(vega.id, agent => agent.status === 'paused');
  await page.waitFor(`document.querySelector('${sidebarBot(vega.id)}')?.dataset.state === 'paused'`);
  await entryMenu(vega.id);
  await page.waitFor(`${items}.includes('resume')`);
  await pick('resume');
  await saved(vega.id, agent => agent.status === 'active');

  // Edit opens its settings; a pause from the menu while they are open is followed, and the next edits there still save.
  await openMenu(vega.id);
  await pick('edit');
  await page.waitFor(`document.querySelector('${id('agent-header')}')?.textContent.includes('Vega') && document.querySelector('${id('agent-editor')} ${id('agent-name')}')?.value === 'Vega'`);
  await entryMenu(vega.id);
  await pick('pause');
  await saved(vega.id, agent => agent.status === 'paused');
  await rename('Vega Reads');
  await saved(vega.id, agent => agent.name === 'Vega Reads');
  await page.type(id('agent-instructions'), 'Read the papers and keep the best three.');
  await page.evaluate(`document.querySelector('${id('agent-instructions')}').dispatchEvent(new Event('change', { bubbles: true }))`);
  await saved(vega.id, agent => agent.instructions === 'Read the papers and keep the best three.');
  expect(await profile(vega.id)).toMatchObject({ name: 'Vega Reads', status: 'paused' });
  expect(await page.evaluate(`!!document.querySelector('${id('error-toast')}')`)).toBe(false);
  await capture('menu-settings-desktop.png');
  await key('Escape');
  await page.waitFor(`!document.querySelector('.agent-sheet')`);

  // Copy the path: the bot's brain folder on its machine.
  await page.evaluate(`Object.defineProperty(navigator, 'clipboard', { configurable: true, value: { writeText: async text => { window.__copied = text; } } })`);
  await entryMenu(vega.id);
  await pick('copy');
  await page.waitFor('window.__copied');
  expect(await page.evaluate(`window.__copied`)).toBe((await owner.call('agents.brain.get', { agentId: vega.id })).path);

  // Archive still asks for the exact name, and the bot leaves the sidebar.
  await openMenu(orion.id);
  await pick('archive');
  await page.waitFor(`document.activeElement?.matches('${id('confirm-name')}')`);
  expect(await page.evaluate(`document.querySelector('${id('confirm-ok')}').disabled`)).toBe(true);
  await page.type(id('confirm-name'), 'Orion Builds');
  await page.click(id('confirm-ok'));
  await saved(orion.id, agent => agent.status === 'archived');
  await page.waitFor(`!document.querySelector('${sidebarBot(orion.id)}')`);
  // A phone: a long press opens the short menu at the finger, and the press does not open the bot.
  await page.send('Emulation.setDeviceMetricsOverride', PHONE);
  await page.send('Emulation.setTouchEmulationEnabled', { enabled: true, maxTouchPoints: 5 });
  const hold = async (agentId: string) => {
    const at = await center(agentId);
    await page.send('Input.dispatchTouchEvent', { type: 'touchStart', touchPoints: [{ ...at, id: 1 }] });
    await page.waitFor(`document.querySelector('${menu} [data-value]')`);
    await page.send('Input.dispatchTouchEvent', { type: 'touchEnd', touchPoints: [] });
  };
  try {
    // The desk Vega's settings opened beside it on the wide window would cover the phone's list.
    await page.evaluate(`document.querySelector('${id('right-panel')} ${id('panel-close')}')?.click()`);
    await page.waitFor(`!(document.querySelector('${id('right-panel')}')?.getBoundingClientRect().width > 0)`);
    await page.waitFor(`document.querySelector('${id('agent-back')}')?.getBoundingClientRect().width > 0`);
    await page.click(id('agent-back'));
    await page.waitFor(`document.querySelector('.agents-rail')?.getBoundingClientRect().width === ${PHONE.width} && document.querySelector('${id(`agent-entry-${last}`)}')?.getBoundingClientRect().width > 0`);
    await hold(last);
    expect(await page.evaluate(items)).toEqual(['rename', 'pin', 'edit', 'new-session', 'merge', 'pause', 'archive']);
    expect(await page.evaluate(`document.querySelector('.agents-main')?.getBoundingClientRect().width > 0`)).toBe(false);
    expect(await page.evaluate(`document.documentElement.scrollWidth <= innerWidth`)).toBe(true);
    await capture('menu-phone.png');
    await pick('rename');
    await page.waitFor(`document.activeElement?.matches('${id('agent-rename')}')`);
    await capture('rename-phone.png');
    await key('Escape');
    await page.waitFor(`!document.querySelector('${id('agent-rename')}')`);
    const before = (await profile(last)).name;
    expect(await page.text(`${id(`agent-entry-${last}`)} .title`)).toBe(before);
    // Enter saves the name typed in the row, and the keyboard goes back to the row, not to the page.
    await hold(last);
    await pick('rename');
    await page.type(id('agent-rename'), `${before} Keeps`);
    await key('Enter');
    await page.waitFor(`document.querySelector('${id(`agent-entry-${last}`)} .title')?.textContent === '${before} Keeps'`);
    expect((await profile(last)).name).toBe(`${before} Keeps`);
    expect(await page.evaluate(`document.activeElement?.dataset.testid`)).toBe(`agent-entry-${last}`);
    await hold(last);
    await pick('pin');
    await page.waitFor(`!document.querySelector('${id(`agent-entry-${last}`)} ${id('agent-pinned')}')`);
    expect((await profile(last)).pinned).toBeUndefined();
    // A short tap still opens the bot, wherever the unpinned row went.
    const at = await center(last);
    await page.send('Input.dispatchTouchEvent', { type: 'touchStart', touchPoints: [{ ...at, id: 1 }] });
    await page.send('Input.dispatchTouchEvent', { type: 'touchEnd', touchPoints: [] });
    await page.waitFor(`document.querySelector('.agents-main')?.getBoundingClientRect().width === ${PHONE.width}`);
  } finally {
    await page.send('Emulation.setTouchEmulationEnabled', { enabled: false });
    await page.send('Emulation.setDeviceMetricsOverride', DESKTOP);
  }
  expect(page.errors()).toEqual([]);
}, 120_000);
