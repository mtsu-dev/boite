import { afterEach, beforeEach, expect, spyOn, test } from 'bun:test';
import { existsSync, lstatSync, mkdirSync, mkdtempSync, readdirSync, readFileSync, rmdirSync, rmSync, symlinkSync, unlinkSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { basename, dirname, join } from 'node:path';
import { AGENT_NOTEBOOKS_MAX, AGENT_OPEN_FILE, AGENT_OPEN_HEADER, openItemLine, parseOpenItem, parseOpenItems, type AgentOpenItem, type CoordinationPeer } from '@boite/contracts';
import { connect, type CoreClient } from '../src/client.ts';
import { MEMORY_ARCHIVE } from '../src/agents/context.ts';
import { TEMPORARY_FILE } from '../src/agents/brain-files.ts';
import { BRAIN_FILE_MAX, PIECE_BYTES, piecesPayload, sha256 } from '../src/agents/move-brain.ts';
import { PeerRefusal } from '../src/coordination-wire.ts';
import { makeAgent, scripted, settled } from './agent-fixture.ts';
import { removeDir, startTestCore, waitFor, type TestCore } from './harness.ts';
import { thrown } from './settle.ts';

/*
 * A mochi moves with its whole brain (`agents.move`, `bot.move.files`, `bot.move`): every file byte for byte, checked by
 * its print before the machine it leaves lets it go; what cannot go is refused there or on arrival, naming the file.
 * The mochis below are invented, at the sizes of a real case: four brains of 19 to 41 KB of memory and rules, notebooks,
 * skills, other folders and open lists.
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

/** Two machines of one group: `desk`, where the mochis live, and `pc`, where they go. `pcDir`: pc's data directory, kept for a restart. */
async function group(pcDir?: string) {
  const desk = await startTestCore();
  const pc = await startTestCore(pcDir === undefined ? {} : { dataDir: pcDir });
  cores.push(desk, pc);
  const owner = await desk.connect();
  const pcOwner = await pc.connect();
  await desk.core.group.create('Home');
  await pc.core.group.join((await desk.core.group.invite()).invite);
  const deskId = desk.core.coordination.card().coreId;
  const pcId = pc.core.coordination.card().coreId;
  await waitFor(() => desk.core.group.peers().some(peer => peer.coreId === pcId) && pc.core.group.peers().some(peer => peer.coreId === deskId));
  const pcPeer = desk.core.group.peers().find(peer => peer.coreId === pcId)!;
  const path = join(desk.dataDir, 'garden');
  mkdirSync(path, { recursive: true });
  const deskProject = await owner.call('projects.add', { path, name: 'Garden' });
  return { desk, pc, owner, pcOwner, deskId, pcId, pcPeer, deskProject };
}

function put(path: string, data: string | Uint8Array): void {
  mkdirSync(dirname(path), { recursive: true });
  writeFileSync(path, data);
}

/** Bytes that are no text: every byte value, then a pattern of `seed`. */
function binary(size: number, seed = 1): Buffer {
  const data = Buffer.alloc(size);
  let state = seed;
  for (let index = 0; index < size; index += 1) {
    state = (state * 1_103_515_245 + 12_345) >>> 0;
    data[index] = index < 256 ? index : state >>> 24;
  }
  return data;
}

/** Every file of a brain folder by its path with `/`, a temporary file a stopped write left aside. */
function filesOf(dir: string): Map<string, Buffer> {
  const out = new Map<string, Buffer>();
  const walk = (at: string, prefix: string) => {
    for (const entry of readdirSync(at).sort()) {
      const full = join(at, entry);
      const path = prefix ? `${prefix}/${entry}` : entry;
      if (lstatSync(full).isDirectory()) walk(full, path);
      else if (!TEMPORARY_FILE.test(entry)) out.set(path, readFileSync(full));
    }
  };
  walk(dir, '');
  return out;
}

const prints = (dir: string): Record<string, string> => Object.fromEntries([...filesOf(dir)].map(([path, data]) => [path, sha256(data)]));

/** The folder a moved mochi's brain keeps on the machine it left: renamed beside it, nothing deleted. */
function leftBehind(brain: string): string {
  const kept = readdirSync(dirname(brain)).filter(name => name.startsWith(`${basename(brain)}-moved-`));
  expect(kept).toHaveLength(1);
  return join(dirname(brain), kept[0]!);
}

const brainOf = (h: TestCore, agentId: string) => h.core.workforce.brainOf({ agentId }).path;

const WORDS = ['check', 'the', 'build', 'before', 'each', 'merge', 'keep', 'notes', 'short', 'ask', 'when', 'unsure', 'log', 'every', 'change', 'review', 'daily', 'backup', 'server', 'invoice'];

/** Invented markdown of exactly `length` characters, every line its own: `- <tag> <n>: words.` */
function prose(tag: string, length: number): string {
  let out = '';
  for (let line = 1; out.length < length; line += 1) {
    out += `- ${tag} ${line}: ${Array.from({ length: 8 + line % 7 }, (_, index) => WORDS[(line * 7 + index * 3) % WORDS.length]).join(' ')}.\n`;
  }
  return `${out.slice(0, length - 1)}\n`;
}

const sized = (head: string, tag: string, size: number) => head + prose(tag, size - head.length);

/** The rules four brains keep the same, between markers, about 3 400 characters. */
const HOUSE = `<!-- house -->\n## House rules\n\n${prose('house rule', 3_360)}<!-- /house -->\n`;
/** A section two of them hold the same. */
const COMMITS = `## Commit style\n\n${prose('commit rule', 560)}`;

/** An AGENTS.md of exactly `size` characters that does not start with Boite's own: the house rules, then its own sections. */
function agentsMd(name: string, size: number, commits: boolean): string {
  const start = `${name} keeps its part of the work tidy. Read these rules before each task.\n\n${HOUSE}\n${commits ? `${COMMITS}\n` : ''}`;
  let body = '';
  for (let section = 1; ; section += 1) {
    const next = `## ${name} rules ${section}\n\n${prose(`${name} rule ${section}`, 1_200)}\n`;
    if (start.length + body.length + next.length + 600 > size) break;
    body += next;
  }
  const tail = `## ${name} last rules\n\n`;
  return start + body + tail + prose(`${name} last rule`, size - start.length - body.length - tail.length);
}

interface Spec {
  name: string; key: string; agents: number; memory: number; archive: number; commits: boolean;
  notebooks: { names: string[]; bytes: number }; skills: { names: string[]; bytes: number };
  others: [path: string, size: number, binary?: true][]; open: { items: number; bytes: number };
}

/** The sizes of the real case, with invented names and words. */
const SPECS: Spec[] = [
  {
    name: 'Atlas', key: 'atl', agents: 20_927, memory: 12_000, archive: 8_573, commits: true,
    notebooks: { names: ['servers', 'billing', 'clients', 'roadmap'], bytes: 13_600 },
    skills: { names: ['deploy', 'backup', 'invoice', 'triage', 'release', 'audit', 'report', 'onboard'], bytes: 40_000 },
    others: [['scripts/sync.sh', 700], ['scripts/report.ps1', 600], ['assets/logo.png', 800, true], ['assets/palette.json', 500]],
    open: { items: 5, bytes: 1_200 },
  },
  {
    name: 'Beacon', key: 'bea', agents: 14_799, memory: 14_000, archive: 10_201, commits: true,
    notebooks: { names: ['suppliers', 'stock', 'orders', 'returns', 'pricing', 'shipping', 'claims', 'catalog', 'partners', 'roadmap'], bytes: 32_400 },
    skills: { names: ['deploy', 'restock'], bytes: 5_800 },
    others: [['research/market.md', 6_000], ['research/survey.csv', 5_200], ['research/chart.bin', 2_500, true]],
    open: { items: 30, bytes: 7_900 },
  },
  {
    name: 'Cedar', key: 'ced', agents: 12_486, memory: 11_000, archive: 8_014, commits: false,
    notebooks: { names: ['garden', 'tools', 'seasons', 'roadmap'], bytes: 17_600 },
    skills: { names: ['prune', 'water'], bytes: 5_800 },
    others: [['drafts/letter.md', 3_000], ['drafts/plan.md', 2_900], ['drafts/sketch.bin', 1_800, true]],
    open: { items: 30, bytes: 5_500 },
  },
  {
    name: 'Delta', key: 'del', agents: 11_091, memory: 5_000, archive: 3_609, commits: false,
    notebooks: { names: ['travel', 'visas', 'budget', 'contacts'], bytes: 10_900 },
    skills: { names: ['book', 'pack'], bytes: 5_500 },
    others: [['exports/summary.bin', 1_600, true]],
    open: { items: 10, bytes: 2_500 },
  },
];

const STATES: AgentOpenItem['state'][] = ['doing', 'waits user', 'doing', 'waits other'];

/** Its open list: `items` lines of about `bytes` together. */
function openList(spec: Spec): string {
  const room = Math.floor((spec.open.bytes - AGENT_OPEN_HEADER.length) / spec.open.items) - 45;
  const lines = Array.from({ length: spec.open.items }, (_, index) => {
    const text = `${spec.name} item ${index + 1}: ${'waiting on the answer about the next delivery and its invoice '.repeat(6)}`.slice(0, room).trim();
    return openItemLine({ id: `${spec.key}${String(index + 1).padStart(2, '0')}`, state: STATES[index % STATES.length]!, text, opened: `2026-11-${String(1 + index % 28).padStart(2, '0')}`, changed: '' });
  });
  return `${AGENT_OPEN_HEADER}${lines.join('\n')}\n`;
}

const each = (total: number, count: number, index: number) => Math.floor(total / count) + (index < total % count ? 1 : 0);

/** A mochi of `spec` on `h`, its brain written in full, with a routine, rights and a project. */
async function realSize(h: TestCore, owner: CoreClient, spec: Spec, projectId: string) {
  const { agent } = await makeAgent(h, owner, {
    name: spec.name, domain: `${spec.name} domain`, instructions: `Look after ${spec.name}.`, projectIds: [projectId],
    rights: { alone: [], ask: ['push to main'], never: ['delete a branch'] },
  });
  await owner.call('agents.routine.save', { value: { agentId: agent.id, name: `${spec.name} round`, prompt: 'Look around.', schedule: { kind: 'interval', everyMinutes: 60 }, enabled: true, nextAt: null, lastTurnId: null, lastScheduledAt: null } });
  const brain = brainOf(h, agent.id);
  const rules = agentsMd(spec.name, spec.agents, spec.commits);
  put(join(brain, 'AGENTS.md'), rules);
  put(join(brain, 'MEMORY.md'), sized(`# ${spec.name} memory\n\n`, `${spec.name} memory`, spec.memory));
  put(join(brain, MEMORY_ARCHIVE), sized(`# ${spec.name} older notes\n\n`, `${spec.name} older note`, spec.archive));
  spec.notebooks.names.forEach((name, index) => put(join(brain, 'notebooks', `${name}.md`), sized(`# ${name}\n\n`, `${spec.name} ${name}`, each(spec.notebooks.bytes, spec.notebooks.names.length, index))));
  spec.skills.names.forEach((name, index) => put(join(brain, 'skills', name, 'SKILL.md'), sized(`---\nname: ${name}\ndescription: How ${spec.name} does ${name}.\n---\n\n`, `${spec.name} ${name} step`, each(spec.skills.bytes, spec.skills.names.length, index))));
  for (const [path, size, bytes] of spec.others) put(join(brain, ...path.split('/')), bytes ? binary(size, size) : sized(`# ${path}\n\n`, `${spec.name} ${path}`, size));
  put(join(brain, AGENT_OPEN_FILE), openList(spec));
  // A rewrite a stop cut short: no file of the brain, it does not travel.
  put(join(brain, '.MEMORY.md.0123456789abcdef01234567.tmp'), 'half written');
  const files = filesOf(brain);
  return { agent: h.core.workforce.records.get('profile', agent.id), brain, rules, prints: prints(brain), bytes: [...files.values()].reduce((sum, data) => sum + data.length, 0) };
}

/** Replaces `h`'s requests to other machines; the real one is returned. */
type Request = TestCore['core']['coordination']['request'];
/** A coordination operation, as equest names it. */
type Operation = Parameters<Request>[1];

function intercept(h: TestCore, through: (request: Request, peer: CoordinationPeer, operation: Operation, payload: unknown) => Promise<unknown>) {
  const request = h.core.coordination.request.bind(h.core.coordination);
  h.core.coordination.request = (async (peer: CoordinationPeer, operation: Operation, payload: unknown) => through(request, peer, operation, payload)) as typeof h.core.coordination.request;
  return request;
}

test('four mochis of real size move with their whole brain, byte for byte, then merge there: rules split by domain, nothing cut, and the undo', async () => {
  const { desk, pc, owner, pcOwner, deskId, pcId, deskProject } = await group();
  const made = [];
  for (const spec of SPECS) made.push(await realSize(desk, owner, spec, deskProject.id));
  expect(made.map(entry => entry.rules.length)).toEqual([20_927, 14_799, 12_486, 11_091]);

  // The move window, before the click: what goes, counted.
  const preview = await owner.call('agents.move.preview', { agentId: made[0]!.agent.id, machine: pcId });
  expect(preview).toMatchObject({
    brain: { files: 20, bytes: made[0]!.bytes, notebooks: 4, skills: 8, openItems: 5, runs: 0, others: 4 }, plain: false, problem: null,
    left: { triggers: 0, mailboxes: 0, connectors: 0, decisions: 0, threads: 0, grants: 0, picture: false, merged: [] },
  });

  for (const [index, entry] of made.entries()) {
    const moved = await owner.call('agents.move', { agentId: entry.agent.id, machine: pcId, requestId: `real-size-${index}` });
    expect(moved.projectIds).toEqual([`${deskId}/${deskProject.id}`]);
    // There: every file, by its print, and nothing more; the temporary file stayed.
    const there = brainOf(pc, entry.agent.id);
    expect(prints(there)).toEqual(entry.prints);
    expect(readdirSync(there).some(name => TEMPORARY_FILE.test(name))).toBe(false);
    expect(parseOpenItems(readFileSync(join(there, AGENT_OPEN_FILE), 'utf8'))).toHaveLength(SPECS[index]!.open.items);
    const profile = pc.core.workforce.records.get('profile', entry.agent.id);
    expect(profile.rights).toEqual({ alone: [], ask: ['push to main'], never: ['delete a branch'] });
    expect(pc.core.workforce.records.list('routine').filter(routine => routine.agentId === entry.agent.id).map(routine => routine.name)).toEqual([`${SPECS[index]!.name} round`]);
    // Here: its folder under another name, whole, the temporary file with it.
    const kept = leftBehind(entry.brain);
    expect(prints(kept)).toEqual(entry.prints);
    expect(readdirSync(kept).filter(name => TEMPORARY_FILE.test(name))).toHaveLength(1);
    expect(desk.core.workforce.records.find('profile', entry.agent.id)).toBeNull();
  }

  // Merged there: no refusal for their rules, which go by domain.
  pc.core.workforce.setLimits({ paused: true });
  const ids = made.map(entry => entry.agent.id);
  const plan = (await pcOwner.call('agents.merge.preview', { agentIds: ids, into: ids[0]! })).plan!;
  expect(plan.problems).toEqual([]);
  expect(plan.projects).toBe(1);
  expect(plan.routines).toBe(4);
  expect(plan.rules).toEqual({ characters: expect.any(Number), max: 32_000, shared: 2, split: true });
  expect(plan.rules!.characters).toBeGreaterThan(32_000);
  // Their 22 notebooks, and the notebooks of their four domains, a domain past one notebook in parts.
  const domain = /^(atlas|beacon|cedar|delta)(-\d+)?$/;
  expect(plan.notebooks.filter(notebook => !domain.test(notebook.name))).toHaveLength(22);
  const parts = plan.notebooks.filter(notebook => domain.test(notebook.name)).map(notebook => notebook.name);
  expect(parts.filter(name => !name.includes('-'))).toEqual(['atlas', 'beacon', 'cedar', 'delta']);
  // Measured: 26 of the 30 a mochi may hold, each domain in one notebook with its brain rules (48 849 characters together).
  expect(plan.notebooks).toHaveLength(26);
  expect(parts).toEqual(['atlas', 'beacon', 'cedar', 'delta']);
  expect(AGENT_NOTEBOOKS_MAX).toBe(30);

  const result = await pcOwner.call('agents.merge', { agentIds: ids, into: ids[0]!, name: 'Quartet' });
  const merged = brainOf(pc, result.agentId);
  const rules = readFileSync(join(merged, 'AGENTS.md'), 'utf8');
  expect(rules.length).toBeLessThanOrEqual(32_000);
  expect(rules.split('<!-- house -->')).toHaveLength(2);
  expect(rules.split('## Commit style')).toHaveLength(2);
  for (const spec of SPECS) expect(rules).toContain(`- ${spec.name}'s rules (domain ${spec.name.toLowerCase()}): notebook ${spec.name.toLowerCase()}`);
  // Nothing cut: each one's own rule lines whole in its domain's notebooks.
  for (const [index, spec] of SPECS.entries()) {
    const slug = spec.name.toLowerCase();
    const book = readdirSync(join(merged, 'notebooks')).filter(name => new RegExp(`^${slug}(-\\d+)?\\.md$`).test(name)).map(name => readFileSync(join(merged, 'notebooks', name), 'utf8')).join('\n');
    expect(book).toContain('## Brain rules');
    const own = made[index]!.rules.split('\n').filter(line => line.startsWith(`- ${spec.name} `));
    expect(own.length).toBeGreaterThan(50);
    for (const line of own) expect(book).toContain(line);
  }
  // Their 75 open items: in the merged list, or moved to the notebook of their domain.
  const listed = parseOpenItems(readFileSync(join(merged, AGENT_OPEN_FILE), 'utf8')).map(item => item.id);
  const moved = readdirSync(join(merged, 'notebooks')).filter(name => domain.test(name.replace(/\.md$/, ''))).flatMap(name => readFileSync(join(merged, 'notebooks', name), 'utf8').split('\n')).map(line => parseOpenItem(line)?.id).filter(id => id !== undefined);
  expect([...listed, ...moved].sort()).toEqual(SPECS.flatMap(spec => Array.from({ length: spec.open.items }, (_, index) => `${spec.key}${String(index + 1).padStart(2, '0')}`)).sort());

  // The undo: all four back, their brains as they arrived.
  expect(await pcOwner.call('agents.merge.undo', { agentId: result.agentId })).toEqual({ agentIds: ids });
  for (const entry of made) {
    expect(pc.core.workforce.records.get('profile', entry.agent.id).status).toBe('active');
    expect(prints(brainOf(pc, entry.agent.id))).toEqual(entry.prints);
  }
}, 60_000);

test('merged on the machine it leaves, with its team there, a mochi moves with its team place; the window and its arrival say the merge stays behind', async () => {
  const { desk, pc, owner, pcOwner, deskId, pcId } = await group();
  await owner.call('client.preferences', { app: 'app-desktop-0001', language: 'en', experiments: [], labels: {} });
  const { agent: ada } = await makeAgent(desk, owner, { name: 'Ada' });
  const { agent: bob } = await makeAgent(desk, owner, { name: 'Bob' });
  const { agent: cy } = await makeAgent(desk, owner, { name: 'Cy' });
  put(join(brainOf(desk, ada.id), 'notebooks', 'servers.md'), '# servers\n\nThe backup runs at night.\n');
  const crew = desk.core.teams.create({ name: 'Crew', members: [ada.id, bob.id, cy.id] });
  desk.core.workforce.setLimits({ paused: true });
  const merged = await owner.call('agents.merge', { agentIds: [ada.id, bob.id], into: ada.id, name: 'Duo' });
  expect(desk.core.teams.get(crew.id)!.members.map(member => member.botId)).toEqual([merged.agentId, cy.id]);
  const brain = brainOf(desk, merged.agentId);
  const before = prints(brain);
  expect(Object.keys(before)).toContain('notebooks/servers.md');

  const preview = await owner.call('agents.move.preview', { agentId: merged.agentId, machine: pcId });
  expect(preview.left.merged).toEqual(['Ada', 'Bob']);
  const moved = await owner.call('agents.move', { agentId: merged.agentId, machine: pcId, requestId: 'duo' });
  // Its place in the team, now on that machine; the one that stayed keeps its own.
  expect(desk.core.teams.get(crew.id)!.members.map(member => [member.botId, member.coreId])).toEqual([[merged.agentId, pcId], [cy.id, deskId]]);
  expect(prints(brainOf(pc, merged.agentId))).toEqual(before);
  // The undo stays behind with the old mochis, archived here.
  expect(desk.core.workforce.merges.info(merged.agentId)).toBeNull();
  for (const id of [ada.id, bob.id]) expect(desk.core.workforce.records.get('profile', id).status).toBe('archived');

  // A merge there cannot take it while that team is held here: the refusal says what to do.
  const { agent: eve } = await makeAgent(pc, pcOwner, { name: 'Eve' });
  await waitFor(() => pc.core.teams.heldElsewhere(merged.agentId).length > 0, 10_000);
  expect(await thrown(pcOwner.call('agents.merge', { agentIds: [merged.agentId, eve.id], into: eve.id, name: 'Trio' }))).toThrow('take it out of that team on that machine, or merge before moving');

  // Its first prompt there: what came, and that what MEMORY.md says of its merge holds there only.
  await pcOwner.call('turns.start', { threadId: moved.threadId, prompt: 'Hello there' });
  await waitFor(() => settled(pc, moved.threadId) && (driver!.prompts.get(moved.threadId)?.length ?? 0) === 1, 10_000);
  const first = driver!.prompts.get(moved.threadId)![0]!;
  expect(first).toContain('Your whole brain folder came with you, byte for byte: your memory and rules and 3 notebooks');
  expect(first).toContain('Your MEMORY.md says the conversations of Ada and Bob are archived and that `boite mochi recall` finds what they said: that holds on');
  expect(first).toContain('Your merge can no longer be undone');
  expect(first).toContain('`boite mochi recall` does not find them from here');
}, 60_000);

test('pieces lost on the way and a silent target leave the mochi whole here; the same requestId sends only what the target lacks', async () => {
  const { desk, pc, owner, pcId } = await group();
  const { agent } = await makeAgent(desk, owner, { name: 'Ada' });
  const brain = brainOf(desk, agent.id);
  // The largest file a move carries: nine requests of pieces.
  put(join(brain, 'exports', 'dump.bin'), binary(BRAIN_FILE_MAX, 7));
  put(join(brain, 'notebooks', 'servers.md'), '# servers\n\nThe backup runs at night.\n');
  const before = prints(brain);
  const whole = [...filesOf(brain).values()].reduce((sum, data) => sum + data.length, 0);
  const here = () => ({ profile: desk.core.workforce.records.find('profile', agent.id)?.status ?? null, prints: prints(brain), moving: desk.core.workforce.moves.moving(agent.id) });

  // A target that never answers: nothing leaves, nothing changes.
  let request = intercept(desk, async () => { throw new Error('connect ECONNREFUSED'); });
  expect(await thrown(owner.call('agents.move', { agentId: agent.id, machine: pcId, requestId: 'pieces' }))).toThrow('did not answer (connect ECONNREFUSED); the mochi stays here');
  expect(here()).toEqual({ profile: 'active', prints: before, moving: false });
  desk.core.coordination.request = request;

  // The answer to the third request of pieces is lost: the target kept them, this machine never heard it.
  let pieces = 0;
  request = intercept(desk, async (real, peer, operation, payload) => {
    const answer = await real(peer, operation, payload);
    if (operation === 'bot.move.files' && (payload as { pieces?: unknown }).pieces !== undefined && ++pieces === 3) throw new Error('the connection dropped');
    return answer;
  });
  expect(await thrown(owner.call('agents.move', { agentId: agent.id, machine: pcId, requestId: 'pieces' }))).toThrow('did not answer (the connection dropped)');
  expect(here()).toEqual({ profile: 'active', prints: before, moving: false });
  expect(pc.core.workforce.records.find('profile', agent.id)).toBeNull();
  desk.core.coordination.request = request;

  // Again: the target says what it holds, and only the rest goes.
  const sent: number[] = [];
  request = intercept(desk, async (real, peer, operation, payload) => {
    const carried = (payload as { pieces?: { data: string }[] }).pieces;
    if (operation === 'bot.move.files' && carried !== undefined) sent.push(...carried.map(piece => Buffer.from(piece.data, 'base64').length));
    return real(peer, operation, payload);
  });
  await owner.call('agents.move', { agentId: agent.id, machine: pcId, requestId: 'pieces' });
  const resent = sent.reduce((sum, bytes) => sum + bytes, 0);
  expect(resent).toBeGreaterThan(0);
  // The three requests the target kept are not sent again; the manifest is the rest.
  expect(resent).toBeLessThan(whole - 3 * PIECE_BYTES + 2_000);
  expect(sent.every(bytes => bytes <= PIECE_BYTES)).toBe(true);
  expect(prints(brainOf(pc, agent.id))).toEqual(before);
  expect(prints(leftBehind(brain))).toEqual(before);
  // Nothing stays staged once the brain is written.
  expect(readdirSync(join(pc.dataDir, 'agent-moves-in'), { recursive: true }).filter(entry => /[0-9a-f]{64}/.test(String(entry)))).toEqual([]);
}, 60_000);

test('an answer lost once the target took the mochi: the same requestId sends what changed here and keeps what the target wrote to files this machine did not touch', async () => {
  const { desk, pc, owner, pcId, pcPeer } = await group();
  const { agent } = await makeAgent(desk, owner, { name: 'Ada' });
  const brain = brainOf(desk, agent.id);
  for (const name of ['servers', 'billing', 'old', 'kept']) put(join(brain, 'notebooks', `${name}.md`), `# ${name}\n\nFirst version.\n`);
  put(join(brain, 'assets', 'logo.bin'), binary(5_000));
  let lose = true;
  let last: Record<string, unknown> = {};
  const request = intercept(desk, async (real, peer, operation, payload) => {
    if (operation === 'bot.move') last = payload as Record<string, unknown>;
    const answer = await real(peer, operation, payload);
    if (operation === 'bot.move' && lose) { lose = false; throw new Error('the connection dropped'); }
    return answer;
  });
  expect(await thrown(owner.call('agents.move', { agentId: agent.id, machine: pcId, requestId: 'lost' }))).toThrow('the same requestId tries again');
  const there = brainOf(pc, agent.id);
  expect(prints(there)).toEqual(prints(brain));

  // Meanwhile both machines write to its brain.
  const write = (root: string, path: string, text: string) => put(join(root, ...path.split('/')), text);
  write(brain, 'notebooks/billing.md', 'Changed here.\n');
  rmSync(join(brain, 'notebooks', 'old.md'));
  rmSync(join(brain, 'notebooks', 'kept.md'));
  write(brain, 'skills/restock/SKILL.md', 'Added here.\n');
  write(there, 'notebooks/servers.md', 'Changed there.\n');
  write(there, 'notebooks/kept.md', 'Changed there.\n');
  write(there, 'notebooks/diary.md', 'Added there.\n');

  const moved = await owner.call('agents.move', { agentId: agent.id, machine: pcId, requestId: 'lost' });
  const read = (path: string) => readFileSync(join(there, ...path.split('/')), 'utf8');
  expect(read('notebooks/billing.md')).toBe('Changed here.\n');
  expect(read('skills/restock/SKILL.md')).toBe('Added here.\n');
  // Removed here and untouched there: removed there. Changed there: kept, whatever happened here.
  expect(existsSync(join(there, 'notebooks', 'old.md'))).toBe(false);
  expect(read('notebooks/kept.md')).toBe('Changed there.\n');
  expect(read('notebooks/servers.md')).toBe('Changed there.\n');
  expect(read('notebooks/diary.md')).toBe('Added there.\n');
  expect(readFileSync(join(there, 'assets', 'logo.bin')).equals(binary(5_000))).toBe(true);
  expect(pc.core.workforce.records.list('profile').filter(profile => profile.id === agent.id)).toHaveLength(1);

  // The same request again: the same answer, nothing written.
  const settledPrints = prints(there);
  expect(await request(pcPeer, 'bot.move', last)).toMatchObject({ agentId: agent.id, threadId: moved.threadId, brain: (last.tree as { manifest: string }).manifest });
  expect(prints(there)).toEqual(settledPrints);
  desk.core.coordination.request = request;
  expect(await owner.call('agents.move', { agentId: agent.id, machine: pcId, requestId: 'lost' })).toEqual(moved);
}, 60_000);

test('a brain file written while the mochi travels goes in the next round', async () => {
  const { desk, pc, owner, pcId } = await group();
  const { agent } = await makeAgent(desk, owner, { name: 'Ada' });
  const brain = brainOf(desk, agent.id);
  put(join(brain, 'notebooks', 'servers.md'), '# servers\n\nBefore the move.\n');
  let legs = 0;
  intercept(desk, async (real, peer, operation, payload) => {
    const answer = await real(peer, operation, payload);
    if (operation === 'bot.move' && ++legs === 1) {
      put(join(brain, 'notebooks', 'servers.md'), '# servers\n\nWritten on the way.\n');
      put(join(brain, 'notebooks', 'late.md'), '# late\n\nAdded on the way.\n');
    }
    return answer;
  });
  await owner.call('agents.move', { agentId: agent.id, machine: pcId, requestId: 'on-the-way' });
  expect(legs).toBe(2);
  const kept = prints(leftBehind(brain));
  expect(prints(brainOf(pc, agent.id))).toEqual(kept);
  expect(readFileSync(join(brainOf(pc, agent.id), 'notebooks', 'servers.md'), 'utf8')).toContain('Written on the way.');
}, 60_000);

test('a turn the owner starts while the mochi travels keeps it and its brain here; what the turn wrote goes once the same requestId finishes', async () => {
  const { desk, pc, owner, pcId } = await group();
  const { agent, threadId } = await makeAgent(desk, owner, { name: 'Ada' });
  const brain = brainOf(desk, agent.id);
  put(join(brain, 'notebooks', 'servers.md'), '# servers\n\nBefore the move.\n');
  const request = intercept(desk, async (real, peer, operation, payload) => {
    const answer = await real(peer, operation, payload);
    if (operation === 'bot.move' && !desk.core.threads.isBusy(threadId)) {
      driver!.restore();
      driver = scripted(() => ({ text: 'Working.', hold: true }));
      await owner.call('turns.start', { threadId, prompt: 'One more thing.' });
      await waitFor(() => desk.core.threads.isBusy(threadId));
      // What the turn writes to its brain meanwhile.
      put(join(brain, 'notebooks', 'servers.md'), '# servers\n\nWritten by the turn.\n');
    }
    return answer;
  });
  const refusal = await owner.call('agents.move', { agentId: agent.id, machine: pcId, requestId: 'turn' }).catch(error => error as { rpc: { data: Record<string, unknown> } });
  expect((refusal as { rpc: { data: Record<string, unknown> } }).rpc.data.reason).toBe('turn-in-flight');
  expect(desk.core.workforce.records.find('profile', agent.id)).not.toBeNull();
  expect(readFileSync(join(brain, 'notebooks', 'servers.md'), 'utf8')).toContain('Written by the turn.');
  expect(readdirSync(dirname(brain)).filter(name => name.includes('-moved-'))).toEqual([]);
  desk.core.coordination.request = request;
  driver!.release();
  await waitFor(() => settled(desk, threadId), 10_000);
  await owner.call('agents.move', { agentId: agent.id, machine: pcId, requestId: 'turn' });
  expect(readFileSync(join(brainOf(pc, agent.id), 'notebooks', 'servers.md'), 'utf8')).toContain('Written by the turn.');
  expect(desk.core.workforce.records.find('profile', agent.id)).toBeNull();
}, 60_000);

test('a target that restarts mid-move clears what it staged and a brain it was placing; the same requestId then moves the mochi whole', async () => {
  const pcDir = mkdtempSync(join(tmpdir(), 'boite-core-'));
  dirs.push(pcDir);
  const { desk, pc, owner, pcId, pcPeer } = await group(pcDir);
  const { agent } = await makeAgent(desk, owner, { name: 'Ada' });
  const brain = brainOf(desk, agent.id);
  put(join(brain, 'exports', 'dump.bin'), binary(3 * PIECE_BYTES, 3));
  const before = prints(brain);
  let pieces = 0;
  const request = intercept(desk, async (real, peer, operation, payload) => {
    if (operation === 'bot.move.files' && (payload as { pieces?: unknown }).pieces !== undefined && ++pieces === 3) throw new Error('the machine stopped');
    return real(peer, operation, payload);
  });
  expect(await thrown(owner.call('agents.move', { agentId: agent.id, machine: pcId, requestId: 'restart' }))).toThrow('did not answer (the machine stopped)');
  desk.core.coordination.request = request;
  const staged = join(pcDir, 'agent-moves-in');
  expect(readdirSync(staged, { recursive: true }).some(entry => /[0-9a-f]{64}\.part$/.test(String(entry)))).toBe(true);
  // A brain another move was placing when the machine stopped.
  const half = join(pcDir, 'agent-workspaces', 'agt_profile_halfway', '.brain.0123abcd.tmp');
  put(join(half, 'AGENTS.md'), 'Half placed.\n');
  pc.core.journal.setSetting('agents:move-placing:agt_profile_halfway', half);

  await pc.stop();
  cores.splice(cores.indexOf(pc), 1);
  const again = await startTestCore({ dataDir: pcDir });
  cores.push(again);
  expect(existsSync(staged)).toBe(false);
  expect(existsSync(half)).toBe(false);
  expect(again.core.journal.getSetting('agents:move-placing:agt_profile_halfway')).toBeUndefined();
  await waitFor(() => desk.core.group.peers().find(peer => peer.coreId === pcId)?.url !== pcPeer.url, 20_000);

  await owner.call('agents.move', { agentId: agent.id, machine: pcId, requestId: 'restart' });
  expect(prints(brainOf(again, agent.id))).toEqual(before);
  expect(desk.core.workforce.records.find('profile', agent.id)).toBeNull();
}, 60_000);

test('a brain that cannot go is refused here before anything leaves, naming the file and what to do; the move window says the same', async () => {
  const { desk, pc, owner, pcId } = await group();
  const { agent } = await makeAgent(desk, owner, { name: 'Ada' });
  const brain = brainOf(desk, agent.id);
  const asked: string[] = [];
  intercept(desk, async (real, peer, operation, payload) => { asked.push(operation); return real(peer, operation, payload); });
  const refusedWith = async (text: string) => {
    expect(await thrown(owner.call('agents.move', { agentId: agent.id, machine: pcId }))).toThrow(text);
    expect((await owner.call('agents.move.preview', { agentId: agent.id, machine: pcId })).problem).toContain(text);
    expect(asked.filter(operation => operation.startsWith('bot.move'))).toEqual([]);
    expect(desk.core.workforce.records.find('profile', agent.id)?.status).toBe('active');
    expect(pc.core.workforce.records.find('profile', agent.id)).toBeNull();
  };

  // A link, to a folder or anywhere.
  const outside = join(desk.dataDir, 'outside');
  mkdirSync(outside);
  const link = join(brain, 'notebooks');
  symlinkSync(outside, link, process.platform === 'win32' ? 'junction' : 'dir');
  await refusedWith('notebooks in Ada\'s brain: it is a link; a move carries files only');
  if (process.platform === 'win32') rmdirSync(link); else unlinkSync(link);

  // One file past what a move carries, then too much in all.
  put(join(brain, 'exports', 'dump.bin'), binary(BRAIN_FILE_MAX + 1));
  await refusedWith('exports/dump.bin in Ada\'s brain: it weighs 1.0 MB, more than the 1.0 MB a move carries for one file; move it out of');
  rmSync(join(brain, 'exports'), { recursive: true });
  for (const [name, size] of [['a.bin', 1_000_000], ['b.bin', 990_000], ['c.bin', 980_000], ['d.bin', 970_000], ['e.bin', 960_000]] as const) put(join(brain, 'data', name), binary(size, size));
  await refusedWith('the largest are data/a.bin (977 KB), data/b.bin (967 KB), data/c.bin (957 KB): move some out of');
  rmSync(join(brain, 'data'), { recursive: true });

  // A name a Windows machine cannot write, whatever system runs this test.
  const view = desk.core.group.view.bind(desk.core.group);
  const windows = spyOn(desk.core.group, 'view').mockImplementation(((...args: Parameters<typeof view>) => {
    const found = view(...args);
    return found && { ...found, cores: found.cores.map(entry => entry.coreId === pcId ? { ...entry, os: 'windows' as const } : entry) };
  }) as typeof view);
  try {
    put(join(brain, 'skills', 'aux.md'), '# aux\n');
    await refusedWith('skills/aux.md in Ada\'s brain: aux.md is a device name Windows keeps; rename it in');
  } finally { windows.mockRestore(); }

  // Fixed, it goes.
  rmSync(join(brain, 'skills', 'aux.md'));
  await owner.call('agents.move', { agentId: agent.id, machine: pcId });
  expect(pc.core.workforce.records.find('profile', agent.id)).not.toBeNull();
}, 60_000);

test('the target refuses a brain it cannot write, naming the file, and writes nothing of it', async () => {
  const { desk, pc, owner, pcId, pcPeer } = await group();
  const { agent } = await makeAgent(desk, owner, { name: 'Ada' });
  // A real move's request, held back here to be sent again with other brains.
  let sent: Record<string, unknown> | null = null;
  const request = intercept(desk, async (real, peer, operation, payload) => {
    if (operation === 'bot.move') { sent = payload as Record<string, unknown>; throw new Error('held back'); }
    return real(peer, operation, payload);
  });
  await thrown(owner.call('agents.move', { agentId: agent.id, machine: pcId, requestId: 'probe' }));
  desk.core.coordination.request = request;
  expect(sent).not.toBeNull();
  // The rules of a Windows machine, whatever system runs this test.
  pc.core.workforce.moves.os = 'windows';
  const rules = Buffer.from('# Ada\n');
  // Each file with its bytes, and the size its manifest lists when that is not their length.
  const tree = async (requestId: string, files: [string, Buffer, number?][], folders: string[]) => {
    const manifest = Buffer.from(JSON.stringify({ v: 1, files: files.map(([path, data, size]) => [path, size ?? data.length, sha256(data)]), folders }));
    const blobs = [manifest, ...new Set(files.map(([, data]) => data))];
    await request(pcPeer, 'bot.move.files', piecesPayload(requestId, blobs.map(data => ({ sha: sha256(data), size: data.length, offset: 0, data }))));
    return { manifest: sha256(manifest), files: files.length, bytes: files.reduce((sum, [, data, size]) => sum + (size ?? data.length), 0) };
  };
  const craft = async (requestId: string, files: [string, Buffer, number?][], folders: string[] = []) => thrown(request(pcPeer, 'bot.move', { ...sent!, requestId, tree: await tree(requestId, files, folders) }));
  expect(await craft('outside', [['AGENTS.md', rules], ['../outside.md', rules]])).toThrow('../outside.md: it holds .., which leaves its folder');
  expect(await craft('absolute', [['AGENTS.md', rules], ['/etc/outside.md', rules]])).toThrow('/etc/outside.md: it is not relative to the brain');
  expect(await craft('drive', [['AGENTS.md', rules], ['C:/outside.md', rules]])).toThrow('C:/outside.md: it is not relative to the brain');
  expect(await craft('device', [['AGENTS.md', rules], ['notebooks/aux.md', rules]])).toThrow('notebooks/aux.md: aux.md is a device name Windows keeps');
  expect(await craft('stream', [['AGENTS.md', rules], ['note:b.md', rules]])).toThrow('note:b.md: the name note:b.md holds one of');
  expect(await craft('dot', [['AGENTS.md', rules], ['notes.', rules]])).toThrow('notes.: the name notes. ends with a dot or a space');
  expect(await craft('twins', [['Notes.md', rules], ['notes.md', rules]])).toThrow('notes.md: Notes.md differs from it only by case');
  expect(await craft('long', [['AGENTS.md', rules], [`${'n'.repeat(200)}/${'m'.repeat(60)}.md`, rules]])).toThrow('longer than the 240 characters a moved path may be');
  // A path within that cap, but past what Windows tools open once under this machine's brain folder.
  expect(await craft('deep', [['AGENTS.md', rules], [`${'n'.repeat(110)}/${'m'.repeat(110)}.md`, rules]])).toThrow(`${'n'.repeat(110)}/${'m'.repeat(110)}.md`);
  // The same for an empty folder, which no file names; a folder under a file; a file longer than its manifest says.
  const deep = `${'n'.repeat(110)}/${'m'.repeat(110)}`;
  expect(await craft('deep-folder', [['AGENTS.md', rules]], [deep])).toThrow(`${deep} would be`);
  expect(await craft('under', [['AGENTS.md', rules], ['notes', rules]], ['notes/old'])).toThrow('notes/old: notes is a file, not a folder');
  expect(await craft('sizes', [['AGENTS.md', rules, 1]])).toThrow('AGENTS.md: it is 6 bytes, not the 1 its manifest lists');
  // Nothing of them here: no mochi, no brain folder, nothing staged.
  expect(pc.core.workforce.records.find('profile', agent.id)).toBeNull();
  expect(existsSync(join(pc.dataDir, 'agent-workspaces', agent.id))).toBe(false);
  expect(readdirSync(join(pc.dataDir, 'agent-moves-in'), { recursive: true }).filter(entry => /[0-9a-f]{64}/.test(basename(String(entry))) && !String(entry).includes(sha256('probe').slice(0, 32)))).toEqual([]);
  // The machine's own rules again, the move held back goes whole.
  pc.core.workforce.moves.os = process.platform === 'win32' ? 'windows' : process.platform === 'darwin' ? 'macos' : 'linux';
  await owner.call('agents.move', { agentId: agent.id, machine: pcId, requestId: 'probe' });
  expect(pc.core.workforce.records.find('profile', agent.id)).not.toBeNull();

  // The same request again with a newer brain it cannot take, as after an answer lost: refused by name, nothing of it written.
  pc.core.workforce.moves.os = 'windows';
  const there = brainOf(pc, agent.id);
  const held = prints(there);
  const own = readFileSync(join(there, 'AGENTS.md'));
  const update = async (files: [string, Buffer, number?][], folders: string[] = []) => (await request(pcPeer, 'bot.move', { ...sent!, requestId: 'probe', tree: await tree('probe', files, folders) }) as { refused?: string }).refused;
  expect(await update([['AGENTS.md', own]], [deep])).toContain(`${deep} would be`);
  expect(await update([['AGENTS.md', Buffer.from('# Ada, later\n'), 2]])).toContain('AGENTS.md: it is 13 bytes, not the 2 its manifest lists');
  // A file this machine wrote already counts at the size it was written at.
  expect(await update([['AGENTS.md', own, own.length + 1]])).toContain(`AGENTS.md: it is ${own.length} bytes, not the ${own.length + 1} its manifest lists`);
  expect(prints(there)).toEqual(held);
  expect(existsSync(join(there, 'n'.repeat(110)))).toBe(false);
}, 60_000);

test('a target older than the whole brain takes a brain of only memory and rules as before; any other brain is refused with "update Boite on" that machine', async () => {
  const { desk, pc, owner, pcId, pcPeer } = await group();
  const moves: { v: number; tree?: unknown; agentId: string }[] = [];
  // What an older target answers to an operation it does not know.
  intercept(desk, async (real, peer, operation, payload) => {
    if (operation === 'bot.move.files') throw new PeerRefusal('operation: expected directory, deliver, receipt, search, read, group.sync, group.push, relay.*, thread.start, thread.move, project.add, delegation.*, setting.*, bot.* or team.*');
    if (operation === 'bot.move') moves.push({ ...(payload as { v: number; tree?: unknown }), agentId: (payload as { profile: { id: string } }).profile.id });
    return real(peer, operation, payload);
  });
  const { agent: plain } = await makeAgent(desk, owner, { name: 'Plain' });
  await owner.call('agents.brain.save', { agentId: plain.id, expectedRevision: (await owner.call('agents.brain.get', { agentId: plain.id })).revision, instructions: '# Plain\n\nWater the plants.\n', memory: 'The door is blue.\n' });
  const plainBrain = brainOf(desk, plain.id);
  await owner.call('agents.move', { agentId: plain.id, machine: pcId, requestId: 'old-plain' });
  expect(moves.map(move => [move.agentId, move.v, move.tree ?? null])).toEqual([[plain.id, 1, null]]);
  // Its memory and rules, byte for byte, as an older target writes them.
  expect(Object.keys(prints(brainOf(pc, plain.id)))).toEqual(['AGENTS.md', 'MEMORY.md']);
  expect(prints(brainOf(pc, plain.id))).toEqual(prints(leftBehind(plainBrain)));

  const { agent: full } = await makeAgent(desk, owner, { name: 'Full' });
  const brain = brainOf(desk, full.id);
  put(join(brain, 'notebooks', 'servers.md'), '# servers\n');
  const before = prints(brain);
  const refusal = await owner.call('agents.move', { agentId: full.id, machine: pcId }).catch(error => error as { message: string; rpc: { data: Record<string, unknown> } });
  expect((refusal as { message: string }).message).toContain(`update Boite on ${pcPeer.name} to move Full there: its brain holds more than its memory and rules`);
  expect((refusal as { rpc: { data: Record<string, unknown> } }).rpc.data).toMatchObject({ expected: 'features.botMoveBrain' });
  expect(moves.filter(move => move.agentId === full.id)).toEqual([]);
  expect(desk.core.workforce.records.find('profile', full.id)?.status).toBe('active');
  expect(prints(brain)).toEqual(before);
  expect(pc.core.workforce.records.find('profile', full.id)).toBeNull();
}, 60_000);

test('only the owner previews a move, and only a member of the group sends a brain', async () => {
  const { desk, pc, owner, pcId } = await group();
  const { agent } = await makeAgent(desk, owner, { name: 'Ada' });
  const { grant } = await owner.call('pairing.grant', {});
  const phone = await connect(desk.url, '', { grant, client: { name: 'pwa', version: 'test' } });
  const bot = await connect(desk.url, desk.core.agents.tokenFor(desk.core.workforce.sessionOf(agent.id)!.threadId));
  try {
    for (const caller of [phone, bot]) expect(await thrown(caller.call('agents.move.preview', { agentId: agent.id, machine: pcId }))).toThrow('owner only');
  } finally { phone.close(); bot.close(); }

  // A machine linked by hand, outside the group.
  const stranger = await startTestCore();
  cores.push(stranger);
  pc.core.coordination.trust(stranger.core.coordination.identity());
  const data = Buffer.from('# Ada\n');
  for (const payload of [{ v: 1, requestId: 'outsider', ask: [sha256(data)] }, piecesPayload('outsider', [{ sha: sha256(data), size: data.length, offset: 0, data }])]) {
    expect(await thrown(stranger.core.coordination.request({ ...pc.core.coordination.identity() }, 'bot.move.files', payload))).toThrow('sealed requests only');
  }
  expect(existsSync(join(pc.dataDir, 'agent-moves-in'))).toBe(false);
}, 60_000);
