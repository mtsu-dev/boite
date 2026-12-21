import { afterEach, beforeEach, expect, spyOn, test } from 'bun:test';
import { existsSync, mkdirSync, mkdtempSync, readdirSync, readFileSync, realpathSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { dirname, join } from 'node:path';
import { AGENT_MORNING_NAME, AGENT_OPEN_FILE, AGENT_OPEN_HEADER, AGENT_OPEN_MAX, parseOpenItems, type AgentProfile, type AgentRights, type AgentTrigger, type PermissionMode } from '@boite/contracts';
import { MEMORY_ARCHIVE } from '../src/agents/context.ts';
import { MERGE_PROMPT, MERGE_RULES_PROMPT } from '../src/agents/merge.ts';
import { ARCHIVE_HEADER } from '../src/agents/open-items.ts';
import { BRAIN_FILES } from '../src/agents/resident.ts';
import { connect, type CoreClient } from '../src/client.ts';
import { echoAccount, makeAgent, scripted, settled, turnsOf } from './agent-fixture.ts';
import { removeDir, startTestCore, testProject, waitFor, type TestCore } from './harness.ts';
import { thrown } from './settle.ts';

/* Several mochis of one machine merged into a new one (`agents.merge`), and the merge undone (`agents.merge.undo`). */

const cores: TestCore[] = [];
const dirs: string[] = [];
let driver: ReturnType<typeof scripted> | null = null;
beforeEach(() => { driver = scripted(() => ({ text: 'Noted.' })); });
afterEach(async () => {
  driver?.release();
  for (const h of cores.splice(0)) await h.stop();
  for (const dir of dirs.splice(0)) await removeDir(dir);
  driver?.restore(); driver = null;
});

/** A core with its scheduler paused: nothing runs unless a test lets it. */
async function start(dataDir?: string): Promise<{ h: TestCore; owner: CoreClient }> {
  const h = await startTestCore(dataDir === undefined ? {} : { dataDir });
  cores.push(h);
  const owner = await h.connect();
  h.core.workforce.setLimits({ paused: true });
  return { h, owner };
}

function put(path: string, content: string): void {
  mkdirSync(dirname(path), { recursive: true });
  writeFileSync(path, content);
}

const brainOf = (h: TestCore, agentId: string) => h.core.workforce.resident.brain(agentId).path;

async function mochi(h: TestCore, owner: CoreClient, name: string, over: { permissionMode?: PermissionMode; rights?: AgentRights | null; projectIds?: string[]; budget?: number | null; status?: 'active' | 'paused'; avatar?: string } = {}): Promise<AgentProfile> {
  const { agent } = await makeAgent(h, owner, {
    name, domain: `${name} domain`, instructions: `Look after ${name}.`, avatar: over.avatar ?? '', status: over.status ?? 'active', projectIds: over.projectIds ?? [],
    selection: { providerId: 'echo', accountId: echoAccount(h), model: 'echo', effort: null, permissionMode: over.permissionMode ?? 'default' },
    ...(over.rights !== undefined ? { rights: over.rights } : {}),
  });
  if (over.budget === undefined) return agent;
  const runtime = await owner.call('agents.runtime.get', { agentId: agent.id });
  return owner.call('agents.runtime.configure', { agentId: agent.id, expectedRevision: agent.revision, config: { ...runtime, dailyBudgetUsd: over.budget } });
}

/**
 * Three mochis to merge and one that stays, each with memory, notebooks, an
 * open list, skills, projects, routines, a trigger, desk threads and rights;
 * two notebooks and two skills share a name.
 */
async function three(h: TestCore, owner: CoreClient) {
  const account = echoAccount(h);
  const project = async (name: string) => {
    const path = join(h.dataDir, 'projects', name.toLowerCase());
    mkdirSync(path, { recursive: true });
    return owner.call('projects.add', { path, name });
  };
  const site = await project('Site');
  const handbook = await project('Handbook');
  const ops = await mochi(h, owner, 'Ops', { permissionMode: 'acceptEdits', rights: { alone: ['read the logs', 'commit locally'], ask: ['push'], never: ['force-push'] }, projectIds: [site.id], budget: 2, avatar: '🦊' });
  const docs = await mochi(h, owner, 'Docs', { permissionMode: 'bypassPermissions', rights: { alone: ['read the logs', 'push'], ask: ['merge'], never: [] }, projectIds: [handbook.id], budget: 3, status: 'paused', avatar: '📘' });
  const garden = await mochi(h, owner, 'Garden', { rights: null, projectIds: [site.id, handbook.id], budget: 5 });
  const spare = await mochi(h, owner, 'Spare');

  // Their brains.
  const [opsBrain, docsBrain, gardenBrain] = [ops, docs, garden].map(agent => brainOf(h, agent.id)) as [string, string, string];
  put(join(opsBrain, 'MEMORY.md'), '# Memory\n\nThe deploy runs on Fridays.\n');
  put(join(opsBrain, 'AGENTS.md'), `${BRAIN_FILES['AGENTS.md']!}\n## Mine\n\nRun the tests before a deploy.\n`);
  put(join(opsBrain, 'notebooks', 'deploy.md'), '# deploy\n\nOps deploys with the blue button.\n');
  put(join(opsBrain, 'notebooks', 'infra.md'), '# infra\n\nTwo servers.\n');
  put(join(opsBrain, AGENT_OPEN_FILE), `${AGENT_OPEN_HEADER}- [opsa1] doing: Ship the release\n- [opsa2] waits user: Approve the deploy\n`);
  put(join(opsBrain, MEMORY_ARCHIVE), `${ARCHIVE_HEADER}- [abc22] closed: Rotate the keys\n`);
  put(join(opsBrain, 'skills', 'release', 'SKILL.md'), '---\nname: release\ndescription: How Ops releases.\n---\nTag, then deploy.\n');
  put(join(opsBrain, 'skills', 'notes.md'), 'How Ops writes notes.\n');
  put(join(opsBrain, 'drafts', 'plan.txt'), 'Ops plan\n');
  put(join(docsBrain, 'MEMORY.md'), '# Memory\n\nThe style guide is docs/style.md.\n');
  put(join(docsBrain, 'notebooks', 'deploy.md'), '# deploy\n\nDocs deploy on merge.\n');
  const pages = Array.from({ length: 39 }, (_, i) => `- [docb${String(i + 1).padStart(2, '0')}] doing: Page ${String(i + 1).padStart(2, '0')}`);
  put(join(docsBrain, AGENT_OPEN_FILE), `${AGENT_OPEN_HEADER}${pages.join('\n')}\nKeep pages short.\n`);
  put(join(docsBrain, 'skills', 'release.md'), 'How Docs releases.\n');
  put(join(docsBrain, 'drafts', 'outline.txt'), 'Docs outline\n');
  put(join(gardenBrain, 'MEMORY.md'), '# Memory\n\nWater on Tuesdays.\n');
  put(join(gardenBrain, 'notebooks', 'garden.md'), '# garden\n\nTomatoes in bed two.\n');
  put(join(gardenBrain, AGENT_OPEN_FILE), `${AGENT_OPEN_HEADER}- [abc22] waits user: Water the seedlings\n`);

  // Routines: one run apart with its checkpoint, two morning briefs, one of a paused mochi.
  const checkCi = await owner.call('agents.routine.save', { value: {
    agentId: ops.id, name: 'Check CI', prompt: 'Look at the CI of main.', schedule: { kind: 'interval', everyMinutes: 60 }, enabled: true,
    nextAt: null, lastTurnId: null, lastScheduledAt: null, apart: true,
  } });
  put(join(opsBrain, 'runs', checkCi.id, 'state.json'), '{"seen":1}');
  h.core.workforce.routines.morning(ops.id, '09:00');
  await owner.call('agents.routine.save', { value: {
    agentId: docs.id, name: 'Weekly docs', prompt: 'Read the open pull requests on the handbook.', schedule: { kind: 'daily', time: '09:00', timezone: 'UTC', days: [1] }, enabled: true,
    nextAt: null, lastTurnId: null, lastScheduledAt: null,
  } });
  h.core.workforce.routines.morning(garden.id, '08:00');

  // Triggers.
  const hook = (agentId: string, name: string) => owner.call('agents.trigger.save', { value: { agentId, source: { kind: 'webhook' }, name, prompt: 'Something happened.', enabled: true, cooldownSeconds: 60 } });
  const opsHook = await hook(ops.id, 'Deploy hook');
  const docsHook = await hook(docs.id, 'Docs hook');

  // Desk threads: one each follows, one entrusted.
  const thread = async (projectId: string, title: string) => (await owner.call('threads.create', { projectId, providerId: 'echo', accountId: account, title })).id;
  const login = await thread(site.id, 'Fix the login');
  const guide = await thread(handbook.id, 'Update the guide');
  const beds = await thread(site.id, 'Tidy the beds');
  await owner.call('agents.watch', { agentId: ops.id, watchThreadId: login, watched: true });
  await owner.call('agents.watch', { agentId: docs.id, watchThreadId: guide, watched: true });
  await owner.call('agents.entrust', { threadId: beds, agentId: garden.id, objective: 'Keep the beds tidy' });

  // Connectors: Tracker reaches Ops alone, Calendar none of them.
  const server = (name: string, port: number) => owner.call('mcp.save', { name, transport: 'http', enabled: true, scope: 'global', projectIds: [], url: `http://127.0.0.1:${port}/mcp` });
  const tracker = await server('Tracker', 1);
  const calendar = await server('Calendar', 2);
  for (const agent of [docs, garden]) await owner.call('mcp.agent.toggle', { id: tracker.id, agentId: agent.id, enabled: false });
  for (const agent of [ops, docs, garden]) await owner.call('mcp.agent.toggle', { id: calendar.id, agentId: agent.id, enabled: false });

  // The echo account for all four only.
  await owner.call('agents.accounts.set', { grants: [{ accountId: account, agentIds: [ops.id, docs.id, garden.id, spare.id] }] });

  return { site, handbook, ops, docs, garden, spare, opsBrain, docsBrain, gardenBrain, checkCi, opsHook, docsHook, login, guide, beds, account };
}

/** What a mochi holds, as an undo must put it back. */
function held(h: TestCore, agentId: string) {
  const ws = h.core.workforce;
  const { revision: _revision, updatedAt: _updated, ...profile } = ws.records.get('profile', agentId);
  const brain = brainOf(h, agentId);
  return {
    profile,
    routines: ws.records.list('routine').filter(routine => routine.agentId === agentId),
    triggers: ws.records.list('trigger').filter(trigger => trigger.agentId === agentId)
      .map(trigger => ({ id: trigger.id, name: trigger.name, prompt: trigger.prompt, source: trigger.source, enabled: trigger.enabled, cooldownSeconds: trigger.cooldownSeconds, webhookPath: trigger.webhookPath })),
    desk: ws.projects.saved(agentId),
    watches: ws.projects.watchesOf(agentId).map(watch => watch.threadId).sort(),
    entrusted: ws.entrusted.list().filter(entry => entry.agentId === agentId),
    archived: h.core.journal.getThread(ws.sessionOf(agentId)!.threadId)!.archived,
    connectors: h.core.mcp.connectors(agentId).connectors.map(connector => [connector.server.name, connector.on]),
    runtime: ws.resident.config(agentId),
    brain: readdirSync(brain, { recursive: true }).map(String).sort(),
    memory: readFileSync(join(brain, 'MEMORY.md'), 'utf8'),
  };
}

const post = (h: TestCore, trigger: AgentTrigger, secret: string) => fetch(new URL(trigger.webhookPath!, h.url.replace(/^ws/, 'http')), { method: 'POST', headers: { 'x-boite-secret': secret }, body: '{}' });
const merging = (h: TestCore) => h.core.journal.db.query("SELECT key FROM settings WHERE key LIKE 'agents:merging:%'").all();

test('three mochis become one: a light map, a notebook each, their open items, skills, projects, routines, triggers, desk and rights; the undo puts each back field by field', async () => {
  const { h, owner } = await start();
  const s = await three(h, owner);
  const ws = h.core.workforce;
  const ids = [s.ops.id, s.docs.id, s.garden.id];
  const before = Object.fromEntries(ids.map(id => [id, held(h, id)]));
  const spareBefore = held(h, s.spare.id);
  const oldThreads = ids.map(id => ws.sessionOf(id)!.threadId);

  // The screen before the click.
  const preview = await owner.call('agents.merge.preview', { agentIds: ids, into: s.ops.id });
  expect(preview.candidates.map(candidate => [candidate.name, candidate.blocked])).toEqual([['Ops', null], ['Docs', null], ['Garden', null], ['Spare', null]]);
  expect(preview.candidates.find(candidate => candidate.agentId === s.docs.id)!.status).toBe('paused');
  expect(preview.candidates.find(candidate => candidate.agentId === s.ops.id)!.memory).toBeGreaterThan(0);
  expect(preview.plan).toEqual({
    agentIds: ids, into: s.ops.id,
    notebooks: ['ops', 'docs', 'garden', 'ops-deploy', 'infra', 'docs-deploy', 'garden-garden'].map(name => expect.objectContaining({ name })),
    projects: 0, routines: 4, triggers: 2, threads: 3, connectors: ['Tracker'], budgetUsd: 10, problems: [],
    // Their rules together fit what a mochi reads: AGENTS.md takes them whole, as before.
    rules: { characters: expect.any(Number), max: 32_000, shared: 0, split: false },
  });
  expect((await owner.call('agents.merge.preview', { agentIds: [s.ops.id] })).plan).toBeNull();

  const params = { agentIds: ids, into: s.ops.id, name: 'Atelier', requestId: 'merge-atelier-0001' };
  const result = await owner.call('agents.merge', params);
  expect(result).toEqual({ agentId: expect.stringMatching(/^agt_profile_/), threadId: expect.any(String), name: 'Atelier', from: ['Ops', 'Docs', 'Garden'] });
  // The same request answers the same merge, and makes no second one.
  expect(await owner.call('agents.merge', params)).toEqual(result);
  expect(ws.records.list('profile').filter(agent => agent.name === 'Atelier')).toHaveLength(1);
  expect(merging(h)).toEqual([]);

  // 1, 9, 10: a new mochi, its own thread; face, route and account of the menu mochi, the strictest mode, the sum of the budgets.
  const merged = ws.records.get('profile', result.agentId);
  expect(merged).toMatchObject({ name: 'Atelier', avatar: '🦊', status: 'active', projectIds: [], selection: { ...s.ops.selection, permissionMode: 'default' } });
  // Its role is its domains' names; each one's own stays in its notebook.
  expect(merged.domain).toBe('Ops, Docs, Garden');
  expect(merged.instructions).toContain('- Docs: notebook docs (`boite mochi memory --domain docs`)');
  expect(ws.sessionOf(merged.id)!.threadId).toBe(result.threadId);
  expect(h.core.journal.getThread(result.threadId)!.archived).toBe(false);
  const runtime = ws.resident.config(merged.id);
  expect(runtime.dailyBudgetUsd).toBe(10);
  expect(runtime.defaultRoute.permissionMode).toBe('default');
  expect(ws.resident.grants()).toEqual([{ accountId: s.account, agentIds: [...ids, s.spare.id, merged.id] }]);

  // 8: rights take the strictest: Never and Ask gather, a line stays Alone only where all of them had it.
  expect(merged.rights).toEqual({ alone: ['read the logs'], ask: ['push', 'merge', 'commit locally'], never: ['force-push'] });

  // 2, 3: a short map, a notebook per mochi with its role and instructions; theirs follow, a shared name taken apart.
  const brain = brainOf(h, merged.id);
  const read = (file: string) => readFileSync(join(brain, file), 'utf8');
  expect(readdirSync(join(brain, 'notebooks')).sort()).toEqual(['docs-deploy.md', 'docs.md', 'garden-garden.md', 'garden.md', 'infra.md', 'ops-deploy.md', 'ops.md']);
  expect(read('notebooks/ops-deploy.md')).toBe('# deploy\n\nOps deploys with the blue button.\n');
  expect(read('notebooks/docs-deploy.md')).toBe('# deploy\n\nDocs deploy on merge.\n');
  expect(read('notebooks/garden-garden.md')).toBe('# garden\n\nTomatoes in bed two.\n');
  const opsBook = read('notebooks/ops.md');
  for (const line of ['# ops: domain of Ops', '## Role\n\nOps domain', '## Instructions\n\nLook after Ops.', '## Memory\n\n# Memory\n\nThe deploy runs on Fridays.', '- "Check CI" is now "Ops: Check CI" (']) expect(opsBook).toContain(line);
  expect(read('MEMORY.md')).toContain('# Atelier: map');
  expect(read('MEMORY.md')).toContain('- Ops (Ops domain): notebook ops; also ops-deploy, infra');
  expect(read('MEMORY.md')).toContain('- Garden (Garden domain): notebook garden; also garden-garden');
  expect(read('MEMORY.md')).toContain(`- Docs's conversation is archived (thread ${oldThreads[1]})`);
  expect(read('MEMORY.md').length).toBeLessThan(2_000);
  expect(read('AGENTS.md').startsWith(BRAIN_FILES['AGENTS.md']!)).toBe(true);
  expect(read('AGENTS.md')).toContain('## Rules Ops kept (domain ops)\n\n## Mine\n\nRun the tests before a deploy.');
  expect(read('AGENTS.md')).not.toContain('Rules Docs kept');
  expect(read(MEMORY_ARCHIVE)).toBe(`${ARCHIVE_HEADER}## From Ops\n\n- [abc22] closed: Rotate the keys\n`);

  // 4: one open list within its caps, each item under its mochi's name; an id another one used is renamed; the rest goes to its notebook.
  const open = read(AGENT_OPEN_FILE);
  const items = parseOpenItems(open);
  expect(items).toHaveLength(40);
  expect(open.length).toBeLessThanOrEqual(AGENT_OPEN_MAX);
  expect(items.slice(0, 3).map(item => [item.state, item.text])).toEqual([['waits user', 'Ops: Approve the deploy'], ['waits user', 'Garden: Water the seedlings'], ['doing', 'Ops: Ship the release']]);
  expect(items[0]!.id).toBe('opsa2');
  expect(items[1]!.id).not.toBe('abc22');
  expect(items.at(-1)).toMatchObject({ id: 'docb37', text: 'Docs: Page 37' });
  const docsBook = read('notebooks/docs.md');
  expect(docsBook).toContain('## Open items moved here\n\nAtelier\'s open list had no room for these; they are as Docs wrote them.\n\n- [docb38] doing: Page 38\n- [docb39] doing: Page 39');
  expect(docsBook).toContain('## Notes from its open list\n\nKeep pages short.');
  expect(docsBook).toContain('- "Weekly docs" is now "Docs: Weekly docs" (');
  expect(docsBook).toContain('off: Docs was paused');
  expect(read('notebooks/garden.md')).toContain(`- "${AGENT_MORNING_NAME}" is now "Garden: ${AGENT_MORNING_NAME}" (`);
  expect(read('notebooks/garden.md')).toContain('off: Atelier keeps one morning brief');

  // 5: skills and the rest of the brain, a shared name taken apart; a routine's checkpoint follows its new id.
  expect(readdirSync(join(brain, 'skills')).sort()).toEqual(['docs-release.md', 'notes.md', 'ops-release']);
  expect(read('skills/ops-release/SKILL.md')).toContain('Tag, then deploy.');
  expect(read('skills/docs-release.md')).toBe('How Docs releases.\n');
  expect(read('ops-drafts/plan.txt')).toBe('Ops plan\n');
  expect(read('docs-drafts/outline.txt')).toBe('Docs outline\n');

  // 6: routines all kept with their mochi's name; one morning brief stays on, a paused mochi's stay off.
  const routines = ws.records.list('routine').filter(routine => routine.agentId === merged.id);
  expect(routines.map(routine => [routine.name, routine.enabled, routine.builtin ?? null, routine.apart === true])).toEqual([
    ['Ops: Check CI', true, null, true],
    [AGENT_MORNING_NAME, true, 'morning', true],
    ['Docs: Weekly docs', false, null, false],
    [`Garden: ${AGENT_MORNING_NAME}`, false, null, true],
  ]);
  expect(routines.find(routine => routine.name === 'Docs: Weekly docs')!.schedule).toEqual({ kind: 'daily', time: '09:00', timezone: 'UTC', days: [1] });
  const ci = routines.find(routine => routine.name === 'Ops: Check CI')!;
  expect(ci.prompt).toBe('Look at the CI of main.');
  expect(read(`runs/${ci.id}/state.json`)).toBe('{"seen":1}');

  // 6: triggers change hands with their address and secret; the paused mochi's stays off.
  const triggers = ws.records.list('trigger').filter(trigger => trigger.agentId === merged.id);
  expect(triggers.map(trigger => [trigger.id, trigger.webhookPath, trigger.enabled])).toEqual([[s.opsHook.trigger.id, s.opsHook.trigger.webhookPath, true], [s.docsHook.trigger.id, s.docsHook.trigger.webhookPath, false]]);
  expect((await post(h, s.opsHook.trigger, s.opsHook.secret!)).status).toBe(202);
  expect((await post(h, s.docsHook.trigger, s.docsHook.secret!)).status).toBe(404);

  // 7: the desk and the entrusted thread report to it.
  expect(ws.projects.watchesOf(merged.id).map(watch => watch.threadId)).toEqual(expect.arrayContaining([s.login, s.guide]));
  expect(ws.entrusted.list().find(entry => entry.threadId === s.beds)).toMatchObject({ agentId: merged.id, objective: 'Keep the beds tidy' });

  // 8: every connector linked to one of them follows; the others stay off for it.
  expect(h.core.mcp.connectors(merged.id).connectors.map(connector => [connector.server.name, connector.on])).toEqual([['Tracker', true], ['Calendar', false]]);

  // 12: the old ones archived with everything they held; the one left out untouched.
  for (const id of ids) {
    expect(ws.records.get('profile', id).status).toBe('archived');
    expect(h.core.journal.getThread(ws.sessionOf(id)!.threadId)!.archived).toBe(true);
    expect(readFileSync(join(brainOf(h, id), 'MEMORY.md'), 'utf8')).toBe(before[id]!.memory);
    expect(ws.records.list('routine').filter(routine => routine.agentId === id)).toEqual(before[id]!.routines);
  }
  expect(held(h, s.spare.id)).toEqual(spareBefore);
  expect(ws.merges.formerThreads(merged.id)).toEqual([
    { threadId: oldThreads[0]!, title: 'Ops (before the merge)' }, { threadId: oldThreads[1]!, title: 'Docs (before the merge)' }, { threadId: oldThreads[2]!, title: 'Garden (before the merge)' },
  ]);
  const status = (await owner.call('agents.snapshot', {})).status.find(entry => entry.agentId === merged.id)!;
  expect(status.merged).toEqual({ at: expect.any(Number), from: [{ agentId: s.ops.id, name: 'Ops' }, { agentId: s.docs.id, name: 'Docs' }, { agentId: s.garden.id, name: 'Garden' }], undo: null });

  // 14: the undo puts each one back as it was; the merged one is archived with what it learned.
  expect(await owner.call('agents.merge.undo', { agentId: merged.id, requestId: 'undo-atelier-0001' })).toEqual({ agentIds: ids });
  expect(await owner.call('agents.merge.undo', { agentId: merged.id, requestId: 'undo-atelier-0001' })).toEqual({ agentIds: ids });
  for (const id of ids) expect(held(h, id)).toEqual(before[id]!);
  expect(ws.records.get('profile', merged.id).status).toBe('archived');
  expect(read('MEMORY.md')).toContain('# Atelier: map');
  expect(ws.merges.info(merged.id)).toBeNull();
  expect(await thrown(owner.call('agents.merge.undo', { agentId: merged.id }))).toThrow('is no merged mochi, or its merge was undone already');
  expect((await post(h, s.docsHook.trigger, s.docsHook.secret!)).status).not.toBe(404);
  expect(merging(h)).toEqual([]);
});

test('a mochi that cannot be merged is greyed with its reason and refused: built in, at work, waiting on the user, moving, archived or not on this machine', async () => {
  const { h, owner } = await start();
  const ws = h.core.workforce;
  const ada = await mochi(h, owner, 'Ada');
  const bob = await mochi(h, owner, 'Bob');
  const contacts = await owner.call('agents.builtin.ensure', { kind: 'contacts' });
  const reasons = async () => Object.fromEntries((await owner.call('agents.merge.preview', { agentIds: [] })).candidates.map(candidate => [candidate.name, candidate.blocked]));
  expect(await reasons()).toMatchObject({ Ada: null, Bob: null, [contacts.name]: 'builtin' });
  expect(await thrown(owner.call('agents.merge', { agentIds: [ada.id, contacts.id], into: ada.id, name: 'Both' }))).toThrow(`${contacts.name} cannot be merged now: Boite ships it`);
  expect((await owner.call('agents.merge.preview', { agentIds: [ada.id, contacts.id] })).plan).toBeNull();

  // At work. Bob works too, so his thread has a turn to ask in below.
  driver!.restore();
  driver = scripted(ctx => ({ text: 'Working.', hold: ctx.prompt.includes('HOLD') }));
  const adaThread = ws.sessionOf(ada.id)!.threadId;
  const bobThread = ws.sessionOf(bob.id)!.threadId;
  ws.setLimits({ paused: false });
  await owner.call('turns.start', { threadId: bobThread, prompt: 'Look at the branches' });
  await owner.call('turns.start', { threadId: adaThread, prompt: 'HOLD and build' });
  await waitFor(() => driver!.held.length > 0);
  expect((await reasons()).Ada).toBe('busy');
  expect(await thrown(owner.call('agents.merge', { agentIds: [ada.id, bob.id], into: bob.id, name: 'Both' }))).toThrow('Ada cannot be merged now: it is at work');
  driver.release();
  await waitFor(() => settled(h, adaThread) && settled(h, bobThread) && turnsOf(h, bobThread).length > 0);
  ws.setLimits({ paused: true });

  // Waiting on the user: archiving would drop the question.
  await owner.call('questions.ask', { threadId: bobThread, text: 'Which branch?' });
  expect((await reasons()).Bob).toBe('waiting');
  expect(await thrown(owner.call('agents.merge', { agentIds: [ada.id, bob.id], into: ada.id, name: 'Both' }))).toThrow('Bob cannot be merged now: a question');

  // Moving to another machine.
  const cy = await mochi(h, owner, 'Cy');
  const moving = spyOn(ws.moves, 'moving').mockImplementation((agentId: string) => agentId === cy.id);
  try {
    expect((await reasons()).Cy).toBe('moving');
    expect(await thrown(owner.call('agents.merge', { agentIds: [ada.id, cy.id], into: ada.id, name: 'Both' }))).toThrow('Cy cannot be merged now: it is moving');
  } finally { moving.mockRestore(); }

  // Not on this machine, archived, alone, or `into` outside the list.
  expect(await thrown(owner.call('agents.merge', { agentIds: [ada.id, 'agt_profile_elsewhere'], into: ada.id, name: 'Both' }))).toThrow('no mochi agt_profile_elsewhere on this machine');
  ws.setStatus(ws.records.get('profile', cy.id), 'archived');
  expect(await thrown(owner.call('agents.merge', { agentIds: [ada.id, cy.id], into: ada.id, name: 'Both' }))).toThrow('Cy is archived');
  expect(Object.keys(await reasons())).not.toContain('Cy');
  expect(await thrown(owner.call('agents.merge', { agentIds: [ada.id], into: ada.id, name: 'Alone' }))).toThrow('expected two or more mochis');
  expect(await thrown(owner.call('agents.merge', { agentIds: [ada.id, cy.id], into: bob.id, name: 'Both' }))).toThrow('into: expected one of agentIds');
  expect(ws.records.list('profile').map(agent => agent.name)).not.toContain('Both');

  // An undo is refused once one of them came back meanwhile.
  const dee = await mochi(h, owner, 'Dee');
  const eve = await mochi(h, owner, 'Eve');
  const { agentId } = await owner.call('agents.merge', { agentIds: [dee.id, eve.id], into: dee.id, name: 'Deve' });
  expect(ws.merges.info(agentId)!.undo).toBeNull();
  ws.setStatus(ws.records.get('profile', eve.id), 'active');
  expect(ws.merges.info(agentId)!.undo).toBe('restored');
  expect(await thrown(owner.call('agents.merge.undo', { agentId }))).toThrow('was restored meanwhile');
  expect(ws.records.get('profile', agentId).status).toBe('active');
});

test('all or nothing: a merge that fails before its write commits leaves everything as it was, and one cut short before it is cleared at the next start', async () => {
  const dataDir = mkdtempSync(join(tmpdir(), 'boite-core-'));
  dirs.push(dataDir);
  let { h, owner } = await start(dataDir);
  const s = await three(h, owner);
  const ids = [s.ops.id, s.docs.id, s.garden.id];
  const state = () => ({
    profiles: h.core.workforce.records.list('profile').map(agent => [agent.id, agent.status, agent.revision]),
    routines: h.core.workforce.records.list('routine').map(routine => [routine.id, routine.agentId, routine.revision]),
    triggers: h.core.workforce.records.list('trigger').map(trigger => [trigger.id, trigger.agentId, trigger.revision]),
    entrusted: h.core.workforce.entrusted.list(),
    grants: h.core.workforce.resident.grants(),
    connectors: h.core.mcp.connectors(s.ops.id).connectors.map(connector => connector.server.agents ?? null),
    workspaces: readdirSync(join(dataDir, 'agent-workspaces')).sort(),
    threads: h.core.journal.listThreads().length,
  });
  const before = state();
  h.core.workforce.merges.failBeforeCommit = () => { throw new Error('power cut'); };
  expect(() => h.core.workforce.merges.merge({ agentIds: ids, into: s.ops.id, name: 'Atelier' })).toThrow('power cut');
  h.core.workforce.merges.failBeforeCommit = null;
  expect(state()).toEqual(before);
  expect(merging(h)).toEqual([]);

  // A merge that committed stays whole across a restart; one stopped before its write leaves a folder the next start removes.
  const done = await owner.call('agents.merge', { agentIds: ids, into: s.ops.id, name: 'Atelier' });
  const halfway = join(dataDir, 'agent-workspaces', 'agt_profile_halfway');
  put(join(halfway, 'brain', 'MEMORY.md'), '# Halfway: map\n');
  h.core.journal.setSetting('agents:merging:agt_profile_halfway', { path: join(halfway, 'brain'), workspace: halfway, at: Date.now() });
  await h.stop();
  cores.splice(cores.indexOf(h), 1);
  ({ h, owner } = await start(dataDir));
  expect(existsSync(halfway)).toBe(false);
  expect(merging(h)).toEqual([]);
  expect(h.core.workforce.records.get('profile', done.agentId).status).toBe('active');
  for (const id of ids) expect(h.core.workforce.records.get('profile', id).status).toBe('archived');
  expect(h.core.workforce.merges.info(done.agentId)!.undo).toBeNull();
  expect(readFileSync(join(brainOf(h, done.agentId), 'MEMORY.md'), 'utf8')).toContain('# Atelier: map');
  await owner.call('agents.merge.undo', { agentId: done.agentId });
  for (const id of ids) expect(h.core.workforce.records.get('profile', id).status).toBe(id === s.docs.id ? 'paused' : 'active');
});

test('only the owner merges: a paired phone and a mochi are refused', async () => {
  const { h, owner } = await start();
  const ada = await mochi(h, owner, 'Ada');
  const bob = await mochi(h, owner, 'Bob');
  const { grant } = await owner.call('pairing.grant', {});
  const phone = await connect(h.url, '', { grant, client: { name: 'pwa', version: 'test' } });
  const bot = await connect(h.url, h.core.agents.tokenFor(h.core.workforce.sessionOf(ada.id)!.threadId));
  try {
    for (const caller of [phone, bot]) {
      expect(await thrown(caller.call('agents.merge.preview', { agentIds: [ada.id, bob.id] }))).toThrow('owner only');
      expect(await thrown(caller.call('agents.merge', { agentIds: [ada.id, bob.id], into: ada.id, name: 'Both' }))).toThrow('owner only');
      expect(await thrown(caller.call('agents.merge.undo', { agentId: ada.id }))).toThrow('owner only');
    }
  } finally { phone.close(); bot.close(); }
  expect(h.core.workforce.records.list('profile').map(agent => agent.status)).toEqual(['active', 'active']);
});

test('a step after the write committed that throws leaves the merge whole: its thread, brain and state stay, the old ones stay archived, and the undo works', async () => {
  const { h, owner } = await start();
  // The core keeps a chosen folder's real path: macOS's temporary folder under /var is a link to /private/var.
  const root = realpathSync(mkdtempSync(join(tmpdir(), 'boite-merge-brains-')));
  dirs.push(root);
  expect(await owner.call('agents.brain.root', { path: root })).toEqual({ path: root, custom: true });
  const ada = await mochi(h, owner, 'Ada');
  const bob = await mochi(h, owner, 'Bob');
  const ws = h.core.workforce;
  const sync = ws.triggers.syncWatches.bind(ws.triggers);
  let armed = true;
  // Only the call the merge and its undo make once their write committed: it names no mochi.
  const spy = spyOn(ws.triggers, 'syncWatches').mockImplementation((agentId?: string, projectId?: string) => {
    if (armed && agentId === undefined && projectId === undefined) { armed = false; throw new Error('watch store down'); }
    sync(agentId, projectId);
  });
  try {
    const done = ws.merges.merge({ agentIds: [ada.id, bob.id], into: ada.id, name: 'Atelier' });
    expect(armed).toBe(false);
    expect(ws.agentOfThread(done.threadId)?.id).toBe(done.agentId);
    expect(dirname(brainOf(h, done.agentId))).toBe(root);
    expect(readFileSync(join(brainOf(h, done.agentId), 'MEMORY.md'), 'utf8')).toContain('# Atelier: map');
    expect(ws.records.get('profile', done.agentId).status).toBe('active');
    for (const id of [ada.id, bob.id]) expect(ws.records.get('profile', id).status).toBe('archived');
    expect(merging(h)).toEqual([]);
    expect(ws.merges.info(done.agentId)!.undo).toBeNull();

    armed = true;
    expect(ws.merges.undo({ agentId: done.agentId }).agentIds).toEqual([ada.id, bob.id]);
    expect(armed).toBe(false);
    for (const id of [ada.id, bob.id]) expect(ws.records.get('profile', id).status).toBe('active');
    expect(ws.records.get('profile', done.agentId).status).toBe('archived');
  } finally { spy.mockRestore(); }
});

test('the merged mochi wakes once to introduce itself and list its routines', async () => {
  const { h, owner } = await start();
  const ada = await mochi(h, owner, 'Ada');
  const bob = await mochi(h, owner, 'Bob');
  const { threadId } = await owner.call('agents.merge', { agentIds: [ada.id, bob.id], into: bob.id, name: 'Duo' });
  h.core.workforce.setLimits({ paused: false });
  await waitFor(() => (driver!.prompts.get(threadId) ?? []).some(prompt => prompt.includes(MERGE_PROMPT)), 10_000);
  expect((driver!.prompts.get(threadId) ?? []).filter(prompt => prompt.includes(MERGE_PROMPT))).toHaveLength(1);
  // Their rules fit AGENTS.md together: nothing about rules split by domain.
  expect((driver!.prompts.get(threadId) ?? []).some(prompt => prompt.includes(MERGE_RULES_PROMPT))).toBe(false);
});

test('rules past what AGENTS.md holds: what they share kept once, each one\'s own whole in its domain notebook, a first turn asked for short common rules, and the undo', async () => {
  const { h, owner } = await start();
  const ws = h.core.workforce;
  // A block the owner keeps the same in both brains, a section both hold, then each one's own rules, every line its own.
  const house = `<!-- house -->\n## House rules\n\n${Array.from({ length: 60 }, (_, line) => `- House rule ${line + 1}: ask before deleting anything.`).join('\n')}\n<!-- /house -->`;
  const commits = `## Commit style\n\n${Array.from({ length: 10 }, (_, line) => `- Commit rule ${line + 1}: one change per commit.`).join('\n')}`;
  const own = (name: string) => Array.from({ length: 12 }, (_, section) => `## ${name} rules ${section + 1}\n\n${Array.from({ length: 36 }, (_, line) => `- ${name} rule ${section + 1}.${line + 1}: keep it as written.`).join('\n')}`).join('\n\n');
  const ada = await mochi(h, owner, 'Ada');
  const bob = await mochi(h, owner, 'Bob');
  const texts = new Map<string, string>();
  for (const agent of [ada, bob]) {
    const text = `${agent.name} keeps its part of the work.\n\n${house}\n\n${commits}\n\n${own(agent.name)}\n`;
    put(join(brainOf(h, agent.id), 'AGENTS.md'), text);
    texts.set(agent.id, text);
  }
  const ids = [ada.id, bob.id];
  const before = Object.fromEntries(ids.map(id => [id, held(h, id)]));

  // Before the click: no problem, the line that says where the rules go.
  const plan = (await owner.call('agents.merge.preview', { agentIds: ids, into: ada.id })).plan!;
  expect(plan.problems).toEqual([]);
  expect(plan.rules).toEqual({ characters: expect.any(Number), max: 32_000, shared: 2, split: true });
  expect(plan.rules!.characters).toBeGreaterThan(32_000);
  expect(plan.notebooks.map(notebook => notebook.name)).toEqual(['ada', 'bob']);

  const done = await owner.call('agents.merge', { agentIds: ids, into: ada.id, name: 'Duo' });
  const brain = brainOf(h, done.agentId);
  const rules = readFileSync(join(brain, 'AGENTS.md'), 'utf8');
  expect(rules.length).toBeLessThanOrEqual(32_000);
  expect(rules.startsWith(BRAIN_FILES['AGENTS.md']!)).toBe(true);
  // What they share, once; where each one's own went, one line each.
  expect(rules.split('<!-- house -->')).toHaveLength(2);
  expect(rules.split('## Commit style')).toHaveLength(2);
  expect(rules).toContain('## Rules Ada and Bob shared');
  expect(rules).toContain('- Ada\'s rules (domain ada): notebook ada');
  expect(rules).toContain('- Bob\'s rules (domain bob): notebook bob');
  expect(rules).not.toContain('Ada rule 1.1:');
  // Nothing cut: every line of each one's own rules is in the notebook of its domain, under "Brain rules".
  for (const agent of [ada, bob]) {
    const slug = agent.name.toLowerCase();
    const book = readdirSync(join(brain, 'notebooks')).filter(name => new RegExp(`^${slug}(-\\d+)?\\.md$`).test(name)).map(name => readFileSync(join(brain, 'notebooks', name), 'utf8')).join('\n');
    expect(book).toContain('## Brain rules');
    const lines = texts.get(agent.id)!.split('\n').filter(line => line.startsWith(`- ${agent.name} rule `));
    expect(lines).toHaveLength(12 * 36);
    for (const line of lines) expect(book).toContain(line);
    expect(book).not.toContain('<!-- house -->');
    expect(book).not.toContain('Commit rule 1:');
  }

  // Its first turn reads where the rules are and proposes short common ones, writing nothing.
  ws.setLimits({ paused: false });
  await waitFor(() => (driver!.prompts.get(done.threadId) ?? []).some(prompt => prompt.includes(MERGE_PROMPT)), 10_000);
  const first = driver!.prompts.get(done.threadId)!.find(prompt => prompt.includes(MERGE_PROMPT))!;
  expect(first).toContain(MERGE_RULES_PROMPT);
  await waitFor(() => settled(h, done.threadId));
  ws.setLimits({ paused: true });

  // The undo puts both back as they were, their own AGENTS.md untouched.
  expect(await owner.call('agents.merge.undo', { agentId: done.agentId })).toEqual({ agentIds: ids });
  for (const id of ids) {
    expect(held(h, id)).toEqual(before[id]!);
    expect(readFileSync(join(brainOf(h, id), 'AGENTS.md'), 'utf8')).toBe(texts.get(id)!);
  }
});

test('their rules are counted as the merged AGENTS.md would hold them: one character past what a turn reads sends them to the domain notebooks, not one before', async () => {
  const { h, owner } = await start();
  const ada = await mochi(h, owner, 'Ada');
  const bea = await mochi(h, owner, 'Bea');
  // The texts the fake client's twin test counts (`AgentMergeDialog.test.ts` in packages/ui): a marked block and a section both hold, then each one's own.
  const house = '<!-- house -->\n## House\n\nAsk before deleting anything.\n<!-- /house -->';
  const rules = (name: string, fill: string, length: number) => `${house}\n\n## Sources\n\nCite them.\n\n## ${name}\n\n${fill.repeat(length)}\n`;
  put(join(brainOf(h, bea.id), 'AGENTS.md'), rules('Bea', 'b', 15_000));
  for (const [length, characters, split] of [[16_675, 32_001, true], [16_674, 32_000, false]] as const) {
    put(join(brainOf(h, ada.id), 'AGENTS.md'), rules('Ada', 'a', length));
    const plan = (await owner.call('agents.merge.preview', { agentIds: [ada.id, bea.id], into: ada.id })).plan!;
    expect(plan.rules).toEqual({ characters, max: 32_000, shared: 2, split });
  }
});

test('a desk gathered from several keeps the firmest follow of each thread whatever its date, and the undo hands back what grew firmer since', async () => {
  const { h, owner } = await start();
  const ops = await mochi(h, owner, 'Ops');
  const docs = await mochi(h, owner, 'Docs');
  const { projects } = h.core.workforce;
  const project = await testProject(h, owner);
  const thread = async (title: string) => (await owner.call('threads.create', { projectId: project.id, providerId: 'echo', accountId: echoAccount(h), title })).id;
  const [watched, granted, started, wrote, lent] = [await thread('Watched'), await thread('Granted'), await thread('Started'), await thread('Wrote'), await thread('Lent')];
  const later = () => new Promise(done => setTimeout(done, 2));
  // Ops holds each thread first; Docs only writes to it afterwards.
  projects.follow(ops.id, watched, 'followed');
  await owner.call('agents.watch', { agentId: ops.id, watchThreadId: granted, watched: true });
  projects.follow(ops.id, started, 'started');
  await owner.call('agents.entrust', { threadId: lent, agentId: ops.id, objective: 'Finish it' });
  await later();
  for (const id of [watched, granted, started, wrote, lent]) projects.follow(docs.id, id, 'touched');
  const before = { ops: projects.saved(ops.id), docs: projects.saved(docs.id) };

  const { agentId } = await owner.call('agents.merge', { agentIds: [ops.id, docs.id], into: ops.id, name: 'Both' });
  const held = projects.saved(agentId);
  expect([watched, granted, started, wrote].map(id => [held[id]!.origin, held[id]!.owner])).toEqual([['followed', undefined], ['followed', true], ['started', undefined], ['touched', undefined]]);
  expect([watched, granted, started, wrote, lent].map(id => projects.urgent(agentId, id))).toEqual([true, true, true, false, true]);
  // The entrustment ends: only what it lent goes.
  await owner.call('agents.entrust', { threadId: lent, agentId: null });
  expect(projects.saved(agentId)[lent]).toMatchObject({ origin: 'touched' });
  expect(projects.urgent(agentId, lent)).toBe(false);

  // The merged mochi watches what Docs only wrote to: Ops, whose identity it took, keeps that watch.
  projects.follow(agentId, wrote, 'followed');
  await owner.call('agents.merge.undo', { agentId });
  expect(projects.saved(docs.id)).toEqual(before.docs);
  const { [lent]: _taken, ...kept } = before.ops;
  expect(projects.saved(ops.id)).toMatchObject({ ...kept, [wrote]: { origin: 'followed' } });
  expect(Object.keys(projects.saved(ops.id)).sort()).toEqual([...Object.keys(kept), wrote].sort());
  expect(projects.urgent(ops.id, wrote)).toBe(true);
});

test('an entrustment that ended during a merge is gone from the old mochi\'s desk after the undo, and one given since comes with its follow', async () => {
  const { h, owner } = await start();
  const ops = await mochi(h, owner, 'Ops');
  const docs = await mochi(h, owner, 'Docs');
  const lee = await mochi(h, owner, 'Lee');
  const { projects, entrusted } = h.core.workforce;
  const project = await testProject(h, owner);
  const thread = async (title: string) => (await owner.call('threads.create', { projectId: project.id, providerId: 'echo', accountId: echoAccount(h), title })).id;
  const [taken, watched, written, moved, kept, given] = [await thread('Taken'), await thread('Watched'), await thread('Written'), await thread('Moved'), await thread('Kept'), await thread('Given')];
  const entrust = (threadId: string, agentId: string | null) => owner.call('agents.entrust', { threadId, agentId });
  // Ops followed one of them before: that follow is its own, only the grant was lent.
  projects.follow(ops.id, watched, 'followed');
  for (const id of [taken, watched, written, moved, kept]) await entrust(id, ops.id);
  // The owner put this one on Docs' desk.
  await owner.call('agents.watch', { agentId: docs.id, watchThreadId: given, watched: true });
  const before = { ops: projects.saved(ops.id), docs: projects.saved(docs.id) };

  const { agentId } = await owner.call('agents.merge', { agentIds: [ops.id, docs.id], into: ops.id, name: 'Both' });
  for (const id of [taken, watched, written]) await entrust(id, null);
  await entrust(moved, lee.id);
  await entrust(given, agentId);
  // The merged mochi still writes to a thread it was entrusted before.
  projects.follow(agentId, written, 'touched');
  await owner.call('agents.merge.undo', { agentId });

  expect(Object.fromEntries(entrusted.list().map(entry => [entry.threadId, entry.agentId]))).toEqual({ [moved]: lee.id, [kept]: ops.id, [given]: ops.id });
  const desk = projects.saved(ops.id);
  expect(Object.keys(desk).sort()).toEqual([watched, written, kept, given].sort());
  expect(desk[kept]).toEqual(before.ops[kept]!);
  const { owner: _owner, lent: _lent, ...own } = before.ops[watched]!;
  expect(desk[watched]).toEqual(own);
  expect([desk[written]!.origin, desk[written]!.owner]).toEqual(['touched', undefined]);
  expect([desk[given]!.origin, desk[given]!.owner]).toEqual(['entrusted', true]);
  expect(projects.urgent(ops.id, taken)).toBe(false);
  expect(projects.saved(docs.id)).toEqual(before.docs);
  // Taken back after the undo, it leaves Ops' desk whole.
  await entrust(given, null);
  expect(projects.saved(ops.id)[given]).toBeUndefined();
});

test('news that waits follows its thread: an ask keeps waking the merged mochi, and the undo hands each one back to the mochi that hears it', async () => {
  const { h, owner } = await start();
  const ops = await mochi(h, owner, 'Ops');
  const docs = await mochi(h, owner, 'Docs');
  const { projects, records } = h.core.workforce;
  const runtime = h.core.agentRuntime;
  const project = await testProject(h, owner);
  const thread = async (title: string) => (await owner.call('threads.create', { projectId: project.id, providerId: 'echo', accountId: echoAccount(h), title })).id;
  const [shared, guide, handed] = [await thread('Shared'), await thread('Guide'), await thread('Handed')];
  projects.follow(ops.id, shared, 'started');
  projects.follow(docs.id, shared, 'touched');
  projects.follow(docs.id, guide, 'started');
  await owner.call('agents.entrust', { threadId: handed, agentId: docs.id });
  const waiting = (agentId: string) => Object.fromEntries(runtime.facts(agentId).map(fact => [fact.key, fact.urgent === true]));
  const ask = (agentId: string, key: string, threadId: string) => projects.notify(records.get('profile', agentId), key, 'Which branch?', 0, [threadId], undefined, true);
  // Docs only wrote to that thread: the ask waits for its routine, while it wakes Ops.
  ask(ops.id, 'ask:shared', shared);
  ask(docs.id, 'ask:shared', shared);
  expect([waiting(ops.id), waiting(docs.id)]).toEqual([{ 'ask:shared': true }, { 'ask:shared': false }]);

  const { agentId } = await owner.call('agents.merge', { agentIds: [ops.id, docs.id], into: ops.id, name: 'Both' });
  expect(waiting(agentId)).toEqual({ 'ask:shared': true });
  ask(agentId, 'ask:guide', guide);
  runtime.fact(agentId, { key: `goal:${handed}:complete:1`, text: 'The goal is met.', urgent: true, threadIds: [] });
  runtime.fact(agentId, { key: 'external:build', text: 'The build is green.', urgent: true, threadIds: [] });
  await owner.call('agents.merge.undo', { agentId });
  expect(waiting(ops.id)).toEqual({ 'ask:shared': true, 'external:build': true });
  expect(waiting(docs.id)).toEqual({ 'ask:shared': false, 'ask:guide': true, [`goal:${handed}:complete:1`]: true });
  // Its own introduction was never theirs to give.
  for (const id of [ops.id, docs.id]) expect(h.core.journal.getSetting(`agents:pending:${id}`)).toMatchObject({ events: [] });
});

test('remote accesses change hands with their token, a shared name takes its old mochi\'s name, more than four refuse the merge, and the undo gives them back', async () => {
  const { h, owner } = await start();
  await owner.call('settings.set', { remoteAccess: true });
  const ada = await mochi(h, owner, 'Ada');
  const bob = await mochi(h, owner, 'Bob');
  const add = async (agentId: string, name: string) => owner.call('agents.remote.save', { value: { agentId, name, enabled: true, notifyUrl: null, onReply: false } });
  const adaBot = await add(ada.id, 'Bot');
  const bobBot = await add(bob.id, 'Bot');
  for (const name of ['Two', 'Three', 'Four']) await add(ada.id, name);
  const crowded = await owner.call('agents.merge.preview', { agentIds: [ada.id, bob.id], into: ada.id });
  expect(crowded.plan!.problems).toEqual([{ kind: 'remote', count: 5, max: 4 }]);
  const four = h.core.workforce.records.list('remote').find(access => access.name === 'Four')!;
  await owner.call('agents.remote.remove', { accessId: four.id });
  expect((await owner.call('agents.merge.preview', { agentIds: [ada.id, bob.id], into: ada.id })).plan!.problems).toEqual([]);

  const { agentId } = await owner.call('agents.merge', { agentIds: [ada.id, bob.id], into: ada.id, name: 'Both' });
  const owned = () => Object.fromEntries(h.core.workforce.records.list('remote').map(access => [access.id, [access.agentId, access.name]]));
  expect(owned()[adaBot.access.id]).toEqual([agentId, 'Bot']);
  expect(owned()[bobBot.access.id]).toEqual([agentId, 'Bot (Bob)']);
  const status = await fetch(new URL(bobBot.access.endpointPath, h.url.replace(/^ws/, 'http')), {
    method: 'POST', headers: { authorization: `Bearer ${bobBot.token!}`, 'content-type': 'application/json' },
    body: JSON.stringify({ jsonrpc: '2.0', id: 1, method: 'tools/call', params: { name: 'mochi_status', arguments: {} } }),
  });
  expect(status.status).toBe(200);
  expect(JSON.stringify(await status.json())).toContain('Both');

  await owner.call('agents.merge.undo', { agentId });
  expect(owned()[adaBot.access.id]).toEqual([ada.id, 'Bot']);
  expect(owned()[bobBot.access.id]).toEqual([bob.id, 'Bot']);
});
