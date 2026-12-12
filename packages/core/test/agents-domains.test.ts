import { afterEach, beforeEach, expect, spyOn, test } from 'bun:test';
import { existsSync, mkdirSync, readFileSync, rmSync, writeFileSync } from 'node:fs';
import { dirname, join } from 'node:path';
import {
  AGENT_DOMAINS_FILE, AGENT_NOTEBOOK_MAX, agentFaceAvatar, joinMergedInstructions, mergedInstructionsParts,
  type AgentDomain, type AgentDomainsFile, type AgentProfile, type RpcParams,
} from '@boite/contracts';
import { agentContext } from '../src/agents/context.ts';
import type { CoreClient } from '../src/client.ts';
import { echoAccount, makeAgent, scripted } from './agent-fixture.ts';
import { removeDir, startTestCore, waitFor, type TestCore } from './harness.ts';
import { thrown } from './settle.ts';

/*
 * A merged mochi's domains (`agents.domains.list`, `agents.domain.save`): a card per mochi it was made of, read from and
 * written to the notebook its merge gave each. The list lives in `domains.json`, which moves with the brain; a mochi merged
 * before that file reads its list back from its instructions or its notebooks. The mochis below are invented.
 */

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
async function start(): Promise<{ h: TestCore; owner: CoreClient }> {
  const h = await startTestCore();
  cores.push(h);
  const owner = await h.connect();
  h.core.workforce.setLimits({ paused: true });
  return { h, owner };
}

/** Two machines of one group: `desk`, where the mochis are merged, and `pc`. */
async function group() {
  const desk = await startTestCore();
  const pc = await startTestCore();
  cores.push(desk, pc);
  const owner = await desk.connect();
  const pcOwner = await pc.connect();
  await desk.core.group.create('Home');
  await pc.core.group.join((await desk.core.group.invite()).invite);
  const deskId = desk.core.coordination.card().coreId;
  const pcId = pc.core.coordination.card().coreId;
  await waitFor(() => desk.core.group.peers().some(peer => peer.coreId === pcId) && pc.core.group.peers().some(peer => peer.coreId === deskId));
  for (const h of [desk, pc]) h.core.workforce.setLimits({ paused: true });
  return { desk, pc, owner, pcOwner, deskId, pcId };
}

function put(path: string, content: string): void {
  mkdirSync(dirname(path), { recursive: true });
  writeFileSync(path, content);
}

const brainOf = (h: TestCore, agentId: string) => h.core.workforce.resident.brain(agentId).path;
const book = (h: TestCore, agentId: string, name: string) => readFileSync(join(brainOf(h, agentId), 'notebooks', `${name}.md`), 'utf8');

async function mochi(h: TestCore, owner: CoreClient, name: string, over: { avatar?: string; instructions?: string } = {}): Promise<AgentProfile> {
  const { agent } = await makeAgent(h, owner, {
    name, domain: `${name} domain`, instructions: over.instructions ?? `Look after ${name}.`, avatar: over.avatar ?? '',
    selection: { providerId: 'echo', accountId: echoAccount(h), model: 'echo', effort: null, permissionMode: 'default' },
  });
  return agent;
}

/** Ops (a face of its own, a routine, a memory) and Docs merged into Duo on `h`. */
async function duo(h: TestCore, owner: CoreClient) {
  const ops = await mochi(h, owner, 'Ops', { avatar: '🦊' });
  const docs = await mochi(h, owner, 'Docs');
  put(join(brainOf(h, ops.id), 'MEMORY.md'), '# Memory\n\nThe deploy runs on Fridays.\n');
  const check = await owner.call('agents.routine.save', { value: {
    agentId: ops.id, name: 'Check CI', prompt: 'Look at the CI of main.', schedule: { kind: 'interval', everyMinutes: 60 }, enabled: true, nextAt: null, lastTurnId: null, lastScheduledAt: null,
  } });
  const result = await owner.call('agents.merge', { agentIds: [ops.id, docs.id], into: ops.id, name: 'Duo' });
  return { ops, docs, check, result, merged: h.core.workforce.records.get('profile', result.agentId) };
}

/** What a merge before `domains.json` left: no list, and the role it wrote then. */
function asBeforeTheList(h: TestCore, agentId: string, olds: readonly AgentProfile[]): void {
  rmSync(join(brainOf(h, agentId), AGENT_DOMAINS_FILE));
  change(h, agentId, { domain: olds.map(old => `${old.name}: ${old.domain}`).join('; ') });
}

/** A profile changed as a write of the core would. */
function change(h: TestCore, agentId: string, patch: Partial<AgentProfile>): void {
  const { id: _id, revision, createdAt: _created, updatedAt: _updated, ...profile } = h.core.workforce.records.get('profile', agentId);
  h.core.workforce.records.update('profile', agentId, revision, { ...profile, ...patch });
}

const domains = async (owner: CoreClient, agentId: string) => (await owner.call('agents.domains.list', { agentId })).domains;
const card = (domain: AgentDomain, over: Partial<RpcParams<'agents.domain.save'>> = {}): RpcParams<'agents.domain.save'> => ({
  agentId: '', notebook: domain.notebook, expectedRevision: domain.revision, name: domain.name, role: domain.role, instructions: domain.instructions,
  ...(domain.rules !== null ? { rules: domain.rules } : {}), ...over,
});
const refusalOf = async (call: Promise<unknown>) => {
  const error = await call.then(() => null, (caught: unknown) => caught as { message: string; rpc?: { data?: Record<string, unknown> } });
  expect(error).not.toBeNull();
  return { message: error!.message, data: error!.rpc?.data ?? {} };
};

test('a fresh merge lists a card per mochi: its notebook, role, instructions, face and routines; the role is the domains\' names and the prompt reads as before', async () => {
  const { h, owner } = await start();
  const { ops, docs, check, result, merged } = await duo(h, owner);
  expect(merged.domain).toBe('Ops, Docs');
  const record = h.core.workforce.merges.info(merged.id)!;

  // The list the merge wrote, in its brain.
  const file = JSON.parse(readFileSync(join(brainOf(h, merged.id), AGENT_DOMAINS_FILE), 'utf8')) as AgentDomainsFile;
  const copied = h.core.workforce.records.list('routine').find(routine => routine.agentId === merged.id && routine.name === 'Ops: Check CI')!;
  expect(copied.id).not.toBe(check.id);
  expect(file).toEqual({ v: 1, at: record.at, domains: [
    { notebook: 'ops', parts: [], name: 'Ops', from: 'Ops', agentId: ops.id, avatar: '🦊', routineIds: expect.arrayContaining([copied.id]) },
    { notebook: 'docs', parts: [], name: 'Docs', from: 'Docs', agentId: docs.id, avatar: agentFaceAvatar(docs.id, ''), routineIds: [] },
  ] });

  const listed = await owner.call('agents.domains.list', { agentId: merged.id });
  expect(listed.at).toBe(record.at);
  expect(listed.domains.map(domain => [domain.name, domain.notebook, domain.role, domain.instructions, domain.rules, domain.problem])).toEqual([
    ['Ops', 'ops', 'Ops domain', 'Look after Ops.', null, null],
    ['Docs', 'docs', 'Docs domain', 'Look after Docs.', null, null],
  ]);
  expect(listed.domains[0]!.routineIds).toContain(copied.id);
  expect(listed.domains[0]!.characters).toBe(book(h, merged.id, 'ops').length);
  // A mochi that is not merged has no domains.
  const spare = await mochi(h, owner, 'Spare');
  expect(await owner.call('agents.domains.list', { agentId: spare.id })).toEqual({ at: null, domains: [] });

  // The context: Boite's start of its instructions, exactly as before, then what the owner writes for all domains.
  const parts = mergedInstructionsParts(merged.instructions)!;
  expect(parts.own).toBe('');
  const lines = [
    'You are Duo, made on', 'from Ops and Docs, which are archived.', 'Each one\'s role, instructions and memory are now its notebook:',
    '- Ops: notebook ops (`boite mochi memory --domain ops`)', '- Docs: notebook docs (`boite mochi memory --domain docs`)',
    'When a subject of one of those domains comes up, read its notebook first and follow the instructions there for that domain.',
  ];
  for (const line of lines) expect(agentContext(h.core, merged).text).toContain(line);
  const own = 'Answer in two lines at most.';
  const saved = await owner.call('agents.profile.save', { id: merged.id, expectedRevision: merged.revision, value: { ...merged, instructions: joinMergedInstructions(parts, own) } });
  expect(saved.instructions).toBe(`${parts.boite}\n\n${own}`);
  expect(mergedInstructionsParts(saved.instructions)).toMatchObject({ boite: parts.boite, own });
  const text = agentContext(h.core, saved).text;
  expect(text).toContain('You are Duo, Ops, Docs.');
  for (const line of [...lines, own]) expect(text).toContain(line);
  // A card's save changes the notebook, never those lines.
  const ops0 = (await domains(owner, merged.id))[0]!;
  await owner.call('agents.domain.save', card(ops0, { agentId: merged.id, name: 'Infra', role: 'Servers and deploys' }));
  const after = agentContext(h.core, h.core.workforce.records.get('profile', merged.id)).text;
  for (const line of [...lines, own]) expect(after).toContain(line);
  expect(result.from).toEqual(['Ops', 'Docs']);
}, 60_000);

test('a card rewrites its notebook\'s sections, one part or several, and keeps every other byte; past what its parts hold, changed meanwhile, busy, gone or reshaped, it is refused', async () => {
  const { h, owner } = await start();
  const { merged } = await duo(h, owner);
  const [ops] = await domains(owner, merged.id);
  const before = book(h, merged.id, 'ops');

  // The same card saved again writes the same bytes.
  await owner.call('agents.domain.save', card(ops!, { agentId: merged.id }));
  expect(book(h, merged.id, 'ops')).toBe(before);
  // A new role and new instructions: only their sections change.
  const saved = await owner.call('agents.domain.save', card(ops!, { agentId: merged.id, role: 'Servers', instructions: 'Deploy on Fridays.\n\nNever on Mondays.' }));
  expect(book(h, merged.id, 'ops')).toBe(before.replace('## Role\n\nOps domain\n', '## Role\n\nServers\n').replace('## Instructions\n\nLook after Ops.\n', '## Instructions\n\nDeploy on Fridays.\n\nNever on Mondays.\n'));
  expect(saved).toMatchObject({ name: 'Ops', role: 'Servers', instructions: 'Deploy on Fridays.\n\nNever on Mondays.', problem: null });
  // Emptied, a section reads as the merge writes an empty one.
  const emptied = await owner.call('agents.domain.save', card(saved, { agentId: merged.id, role: '' }));
  expect(book(h, merged.id, 'ops')).toContain('## Role\n\n(none written)\n\n## Instructions');
  expect(emptied.role).toBe('');

  // What its card read changed: the mochi noted a fact in that notebook.
  await owner.call('agents.notebook.note', { agentId: merged.id, name: 'ops', text: 'The gate code changed' });
  const stale = await refusalOf(owner.call('agents.domain.save', card(emptied, { agentId: merged.id, role: 'Old' })));
  expect(stale.data).toMatchObject({ reason: 'changed', field: 'expectedRevision' });
  const fresh = (await domains(owner, merged.id))[0]!;
  // A memory pass or a tidy rewrites notebooks: a card waits for it.
  const pass = spyOn(h.core.workforce.memory, 'passRunning').mockReturnValue(true);
  expect((await refusalOf(owner.call('agents.domain.save', card(fresh, { agentId: merged.id, role: 'Servers' })))).data).toMatchObject({ reason: 'busy' });
  pass.mockRestore();
  const tidy = spyOn(h.core.workforce.memory.tidy, 'running').mockReturnValue(true);
  expect((await refusalOf(owner.call('agents.domain.save', card(fresh, { agentId: merged.id, role: 'Servers' })))).data).toMatchObject({ reason: 'busy' });
  tidy.mockRestore();
  // Past what one notebook holds, with the count.
  const room = AGENT_NOTEBOOK_MAX - '# ops: domain of Ops'.length - 3;
  const full = await refusalOf(owner.call('agents.domain.save', card(fresh, { agentId: merged.id, instructions: 'x'.repeat(room) })));
  expect(full.data).toMatchObject({ reason: 'full', max: room, characters: expect.any(Number) });
  expect(full.message).toContain(`past the ${room} its 1 notebook hold`);
  // A heading that would end its section early.
  expect((await refusalOf(owner.call('agents.domain.save', card(fresh, { agentId: merged.id, instructions: 'One\n## Memory\nTwo' })))).data).toMatchObject({ field: 'instructions' });
  expect((await domains(owner, merged.id))[0]!.revision).toBe(fresh.revision);

  // Its notebook reshaped by hand: shown, never rewritten.
  const docsPath = join(brainOf(h, merged.id), 'notebooks', 'docs.md');
  writeFileSync(docsPath, '# docs\n\nAll about the docs, rewritten.\n');
  const reshaped = (await domains(owner, merged.id))[1]!;
  expect(reshaped.problem).toBe('shape');
  expect((await refusalOf(owner.call('agents.domain.save', card(reshaped, { agentId: merged.id, role: 'Docs' })))).data).toMatchObject({ reason: 'shape' });
  // Its notebook gone: still a card, which says so; its name may still change.
  rmSync(docsPath);
  const gone = (await domains(owner, merged.id))[1]!;
  expect(gone).toMatchObject({ problem: 'missing', characters: 0, name: 'Docs' });
  expect((await refusalOf(owner.call('agents.domain.save', card(gone, { agentId: merged.id })))).data).toMatchObject({ reason: 'missing' });
}, 60_000);

test('a domain in two parts: its rules and memory read across them, a save placed again over both, never a third; the cap is both parts', async () => {
  const { h, owner } = await start();
  const ops = await mochi(h, owner, 'Ops');
  const docs = await mochi(h, owner, 'Docs');
  // Their own rules too long together for AGENTS.md: each one's go whole to its notebook, with a long memory past one part.
  const rule = (who: string) => Array.from({ length: 400 }, (_, i) => `- ${who} rule ${i}: ${'r'.repeat(40)}`).join('\n');
  for (const agent of [ops, docs]) {
    const brain = await owner.call('agents.brain.get', { agentId: agent.id });
    await owner.call('agents.brain.save', { agentId: agent.id, expectedRevision: brain.revision, instructions: `${brain.instructions}\n## ${agent.name}\n\n${rule(agent.name)}\n`, memory: brain.memory });
  }
  const memory = Array.from({ length: 300 }, (_, i) => `- fact ${i}: ${'m'.repeat(40)}`).join('\n');
  put(join(brainOf(h, ops.id), 'MEMORY.md'), `# Memory\n\n${memory}\n`);
  const { agentId } = await owner.call('agents.merge', { agentIds: [ops.id, docs.id], into: ops.id, name: 'Duo' });
  const [domain] = await domains(owner, agentId);
  expect(domain!.parts).toEqual(['ops-2']);
  expect(book(h, agentId, 'ops-2').startsWith('# ops-2: domain of Ops (part 2)\n\n')).toBe(true);
  expect(domain!.rules).toBe(`## Ops\n\n${rule('Ops')}`);
  expect(domain!.characters).toBe(book(h, agentId, 'ops').length + book(h, agentId, 'ops-2').length);
  const whole = () => [book(h, agentId, 'ops'), book(h, agentId, 'ops-2')];
  const before = whole();

  // Saved as read: both parts as they were.
  await owner.call('agents.domain.save', card(domain!, { agentId }));
  expect(whole()).toEqual(before);
  // Shorter rules: the memory moves up into the first part, the second keeps its heading and what is left.
  const saved = await owner.call('agents.domain.save', card(domain!, { agentId, rules: 'Run the tests first.' }));
  const [first, second] = whole();
  expect(first!.length).toBeLessThanOrEqual(AGENT_NOTEBOOK_MAX);
  expect(first).toContain('## Brain rules\n\nOps\'s own rules from its AGENTS.md, whole: follow them when you act in this domain.\n\nRun the tests first.\n\n## Memory\n');
  expect(second!.startsWith('# ops-2: domain of Ops (part 2)\n\n')).toBe(true);
  expect(`${first}${second}`).toContain('- fact 299');
  expect(saved).toMatchObject({ rules: 'Run the tests first.', parts: ['ops-2'], problem: null });
  expect(existsSync(join(brainOf(h, agentId), 'notebooks', 'ops-3.md'))).toBe(false);
  // Longer again than both parts hold: refused with both parts' room.
  const room = (heading: string) => AGENT_NOTEBOOK_MAX - heading.length - 3;
  const full = await refusalOf(owner.call('agents.domain.save', card(saved, { agentId, rules: 'x'.repeat(70_000) })));
  expect(full.data).toMatchObject({ reason: 'full', max: room('# ops: domain of Ops') + room('# ops-2: domain of Ops (part 2)') });
  expect(full.message).toContain('its 2 notebooks hold');
  // A part gone: the card says so.
  rmSync(join(brainOf(h, agentId), 'notebooks', 'ops-2.md'));
  expect((await domains(owner, agentId))[0]!.problem).toBe('missing');
}, 60_000);

test('a mochi merged before the list reads its cards back from its instructions, else its notebooks\' headings, with the faces its merge kept; the first save writes the list', async () => {
  const { h, owner } = await start();
  const { ops, docs, merged } = await duo(h, owner);
  const fresh = await domains(owner, merged.id);
  asBeforeTheList(h, merged.id, [ops, docs]);
  expect(h.core.workforce.records.get('profile', merged.id).domain).toBe('Ops: Ops domain; Docs: Docs domain');

  // The same cards: the routines found by the name the merge gave them.
  const read = await owner.call('agents.domains.list', { agentId: merged.id });
  expect(read.at).toBe(h.core.workforce.merges.info(merged.id)!.at);
  expect(read.domains).toEqual(fresh);
  // Its instructions rewritten by hand: the headings of its notebooks say the same, those of another merge left out.
  change(h, merged.id, { instructions: 'Look after the servers and the docs.' });
  put(join(brainOf(h, merged.id), 'notebooks', 'old.md'), '# old: domain of Old\n\nOld was merged into Someone on 2026-01-02. This is what Old was for, how it worked and what it knew: follow its instructions for this domain.\n');
  expect((await domains(owner, merged.id)).map(domain => [domain.name, domain.notebook, domain.avatar, domain.routineIds.length])).toEqual([
    ['Docs', 'docs', agentFaceAvatar(docs.id, ''), 0], ['Ops', 'ops', '🦊', 1],
  ]);

  // The first save writes the list as read; the next reads it.
  const opsCard = (await domains(owner, merged.id)).find(domain => domain.notebook === 'ops')!;
  await owner.call('agents.domain.save', card(opsCard, { agentId: merged.id, name: 'Infra' }));
  const file = JSON.parse(readFileSync(join(brainOf(h, merged.id), AGENT_DOMAINS_FILE), 'utf8')) as AgentDomainsFile;
  expect(file.domains.map(domain => [domain.name, domain.from, domain.agentId])).toEqual([['Docs', 'Docs', docs.id], ['Infra', 'Ops', ops.id]]);
  // A rename is the card's name only: the notebook, its heading and the instructions keep the mochi's.
  expect(book(h, merged.id, 'ops').startsWith('# ops: domain of Ops\n\n')).toBe(true);
}, 60_000);

test('moved between two machines: the list moves with the brain both ways, a card saved there comes back; a merge from before the list moved there reads its cards there', async () => {
  const { desk, pc, owner, pcOwner, deskId, pcId } = await group();
  const { ops, docs, merged } = await duo(desk, owner);
  const [opsCard] = await domains(owner, merged.id);
  await owner.call('agents.domain.save', card(opsCard!, { agentId: merged.id, name: 'Infra', role: 'Servers' }));
  const listed = await domains(owner, merged.id);
  const brainFile = readFileSync(join(brainOf(desk, merged.id), AGENT_DOMAINS_FILE), 'utf8');

  // The window counts the list with the notebooks, not as a file of its own.
  const preview = await owner.call('agents.move.preview', { agentId: merged.id, machine: pcId });
  expect(preview.brain).toMatchObject({ notebooks: 2, others: 0 });
  await owner.call('agents.move', { agentId: merged.id, machine: pcId, requestId: 'duo-out' });
  // There: the same file, byte for byte, as a machine without this list keeps it, and the same cards; the routines have new ids, found by name.
  expect(readFileSync(join(brainOf(pc, merged.id), AGENT_DOMAINS_FILE), 'utf8')).toBe(brainFile);
  const there = await domains(pcOwner, merged.id);
  const routine = pc.core.workforce.records.list('routine').find(entry => entry.agentId === merged.id && entry.name === 'Ops: Check CI')!;
  expect(there.map(domain => ({ ...domain, routineIds: [] }))).toEqual(listed.map(domain => ({ ...domain, routineIds: [] })));
  expect(there[0]!.routineIds).toEqual([routine.id]);
  expect(pc.core.workforce.merges.info(merged.id)).toBeNull();

  // Saved there, then back: the card as saved there.
  await pcOwner.call('agents.domain.save', card(there[1]!, { agentId: merged.id, name: 'Handbook', instructions: 'Short pages.' }));
  await pcOwner.call('agents.move', { agentId: merged.id, machine: deskId, requestId: 'duo-back' });
  const back = await domains(owner, merged.id);
  expect(back.map(domain => [domain.name, domain.role, domain.instructions])).toEqual([['Infra', 'Servers', 'Look after Ops.'], ['Handbook', 'Docs domain', 'Short pages.']]);

  // A merge from before the list, moved: there its cards come from its instructions, faces drawn from their names.
  const solo = await mochi(desk, owner, 'Solo');
  const garden = await mochi(desk, owner, 'Garden', { avatar: '🌱' });
  const older = await owner.call('agents.merge', { agentIds: [solo.id, garden.id], into: solo.id, name: 'Pair' });
  asBeforeTheList(desk, older.agentId, [solo, garden]);
  await owner.call('agents.move', { agentId: older.agentId, machine: pcId, requestId: 'pair-out' });
  expect(existsSync(join(brainOf(pc, older.agentId), AGENT_DOMAINS_FILE))).toBe(false);
  const read = await pcOwner.call('agents.domains.list', { agentId: older.agentId });
  const day = mergedInstructionsParts(pc.core.workforce.records.get('profile', older.agentId).instructions)!.day;
  expect(read.at).toBe(Date.parse(`${day}T12:00:00Z`));
  expect(read.domains.map(domain => [domain.name, domain.notebook, domain.agentId, domain.avatar, domain.role])).toEqual([
    ['Solo', 'solo', null, agentFaceAvatar('Solo', ''), 'Solo domain'], ['Garden', 'garden', null, agentFaceAvatar('Garden', ''), 'Garden domain'],
  ]);
  for (const agent of [ops, docs]) expect(desk.core.workforce.records.get('profile', agent.id).status).toBe('archived');
}, 90_000);

test('undone after its cards changed, merged again, and merged into another mochi: each merged mochi lists the mochis it was made of', async () => {
  const { h, owner } = await start();
  const { ops, docs, merged } = await duo(h, owner);
  const [opsCard] = await domains(owner, merged.id);
  await owner.call('agents.domain.save', card(opsCard!, { agentId: merged.id, name: 'Infra', role: 'Servers' }));
  // The undo after a card's save: both back as they were, their brains untouched.
  expect(await owner.call('agents.merge.undo', { agentId: merged.id })).toEqual({ agentIds: [ops.id, docs.id] });
  expect(h.core.workforce.records.get('profile', ops.id)).toMatchObject({ status: 'active', domain: 'Ops domain' });
  expect(existsSync(join(brainOf(h, ops.id), AGENT_DOMAINS_FILE))).toBe(false);

  // Merged again: a new list, with what the old ones held.
  const again = await owner.call('agents.merge', { agentIds: [ops.id, docs.id], into: ops.id, name: 'Duo' });
  expect(again.agentId).not.toBe(merged.id);
  expect((await domains(owner, again.agentId)).map(domain => [domain.name, domain.role])).toEqual([['Ops', 'Ops domain'], ['Docs', 'Docs domain']]);

  // That one merged with another: a card for each of the two, the inner domains notebooks of the first; its list is not copied.
  const garden = await mochi(h, owner, 'Garden');
  const trio = await owner.call('agents.merge', { agentIds: [again.agentId, garden.id], into: garden.id, name: 'Trio' });
  const cards = await domains(owner, trio.agentId);
  expect(cards.map(domain => [domain.name, domain.notebook, domain.role])).toEqual([['Garden', 'garden', 'Garden domain'], ['Duo', 'duo', 'Ops, Docs']]);
  expect(mergedInstructionsParts(cards[1]!.instructions)?.domains.map(domain => domain.from)).toEqual(['Ops', 'Docs']);
  const file = JSON.parse(readFileSync(join(brainOf(h, trio.agentId), AGENT_DOMAINS_FILE), 'utf8')) as AgentDomainsFile;
  expect(file.domains.map(domain => domain.from)).toEqual(['Garden', 'Duo']);
  expect(existsSync(join(brainOf(h, trio.agentId), 'notebooks', 'ops.md'))).toBe(true);
  expect(h.core.workforce.records.get('profile', trio.agentId).domain).toBe('Garden, Duo');
  expect(await thrown(owner.call('agents.domain.save', card(cards[0]!, { agentId: trio.agentId, notebook: 'nope' })))).toThrow('nope is no domain of this mochi');
}, 60_000);
