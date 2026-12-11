import { afterEach, beforeEach, expect, test } from 'bun:test';
import { mkdirSync, mkdtempSync, readFileSync, symlinkSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { WORK_FOLDER_COUNT_MAX, type CoordinationPeer, type MoveNotice } from '@boite/contracts';
import type { CoreClient } from '../src/client.ts';
import { sizeText } from '../src/agents/move-brain.ts';
import { readPayload, type BotMovePayload } from '../src/agents/move-payload.ts';
import { countWorkFolder, workFolderOf } from '../src/agents/work-folder.ts';
import { MOVE_NOTE_PREFIX } from '../src/threads/records.ts';
import { echoAccount, makeAgent, scripted } from './agent-fixture.ts';
import { removeDir, startTestCore, waitFor, type TestCore } from './harness.ts';

/*
 * A mochi's work folder stays on its machine when it moves or merges: the move window, the merge screen and the notes
 * it reads count it within one bound, and name its routines whose command ran there. The folders below are invented,
 * at the counts of a real case: one of 1,851 files, one past the bound.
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

function scratch(): string {
  const dir = mkdtempSync(join(tmpdir(), 'boite-work-folder-'));
  dirs.push(dir);
  return dir;
}

/** `count` files of 0 to 600 bytes in folders of 500 under `folder`; their total size. */
function fill(folder: string, count: number): number {
  let bytes = 0;
  for (let index = 0; index < count; index += 1) {
    const dir = join(folder, `part-${Math.floor(index / 500)}`);
    if (index % 500 === 0) mkdirSync(dir, { recursive: true });
    const size = (index % 7) * 100;
    writeFileSync(join(dir, `note-${index}.txt`), 'x'.repeat(size));
    bytes += size;
  }
  return bytes;
}

/** A folder of three files elsewhere, and a link to it: a junction on Windows, which needs no privilege. */
function linkOutside(folder: string): void {
  const outside = join(scratch(), 'elsewhere');
  fill(outside, 3);
  mkdirSync(folder, { recursive: true });
  symlinkSync(outside, join(folder, 'elsewhere'), 'junction');
}

test('a work folder is counted without following a link; empty, missing or only folders, it counts as nothing', () => {
  const root = scratch();
  expect(countWorkFolder(join(root, 'missing'))).toBeNull();
  mkdirSync(join(root, 'empty'));
  expect(countWorkFolder(join(root, 'empty'))).toBeNull();
  mkdirSync(join(root, 'hollow', 'a', 'b'), { recursive: true });
  expect(countWorkFolder(join(root, 'hollow'))).toBeNull();

  const small = join(root, 'small');
  const bytes = fill(small, 12);
  expect(countWorkFolder(small)).toEqual({ files: 12, bytes, more: false });
  // A link to a folder elsewhere is one file of no size: what it points to is not read.
  linkOutside(small);
  expect(countWorkFolder(small)).toEqual({ files: 13, bytes, more: false });
  // A work folder that is itself a link is not read either.
  symlinkSync(small, join(root, 'linked'), 'junction');
  expect(countWorkFolder(join(root, 'linked'))).toBeNull();
});

test('past its bound a look stops with floors, and the folders of one look share the bound', () => {
  const root = scratch();
  fill(join(root, 'a'), 6);
  // 6 files and their folder are 7 entries.
  expect(countWorkFolder(join(root, 'a'), { left: 7 })).toMatchObject({ files: 6, more: false });
  const stopped = countWorkFolder(join(root, 'a'), { left: 4 });
  expect(stopped?.more).toBe(true);
  expect(stopped!.files).toBeLessThan(6);
  fill(join(root, 'b'), 3);
  const budget = { left: 9 };
  expect(countWorkFolder(join(root, 'a'), budget)).toMatchObject({ files: 6, more: false });
  expect(countWorkFolder(join(root, 'b'), budget)).toMatchObject({ more: true });
});

/** Two machines of one group: `desk`, where the mochi lives, and `pc`, where it goes. */
async function group() {
  const desk = await startTestCore();
  const pc = await startTestCore();
  cores.push(desk, pc);
  const owner = await desk.connect();
  await desk.core.group.create('Home');
  await pc.core.group.join((await desk.core.group.invite()).invite);
  const deskId = desk.core.coordination.card().coreId;
  const pcId = pc.core.coordination.card().coreId;
  await waitFor(() => desk.core.group.peers().some(peer => peer.coreId === pcId) && pc.core.group.peers().some(peer => peer.coreId === deskId));
  const deskName = desk.core.group.view('owner')!.cores.find(entry => entry.coreId === deskId)!.name;
  return { desk, pc, owner, deskId, pcId, deskName };
}

async function routine(owner: CoreClient, agentId: string, name: string, check: string | undefined, enabled = true) {
  await owner.call('agents.routine.save', { value: { agentId, name, prompt: `Do ${name}.`, schedule: { kind: 'interval', everyMinutes: 60 }, enabled, ...(check === undefined ? {} : { check }), nextAt: null, lastTurnId: null, lastScheduledAt: null } });
}

const noteOf = (h: TestCore, threadId: string) => (h.core.journal.getSetting(`${MOVE_NOTE_PREFIX}${threadId}`) as MoveNotice).note;

type Request = TestCore['core']['coordination']['request'];
function intercept(h: TestCore, through: (request: Request, peer: CoordinationPeer, operation: Parameters<Request>[1], payload: unknown) => Promise<unknown>) {
  const request = h.core.coordination.request.bind(h.core.coordination);
  h.core.coordination.request = (async (peer: CoordinationPeer, operation: Parameters<Request>[1], payload: unknown) => through(request, peer, operation, payload)) as Request;
}

test('a move window counts the work folder that stays and names the routines that run a command; there, the note says where it stayed and to check them', async () => {
  const { desk, pc, owner, deskId, pcId, deskName } = await group();
  const { agent } = await makeAgent(desk, owner, { name: 'Ada' });
  const folder = workFolderOf(desk.core.dataDir, agent.id);
  const bytes = fill(folder, 1_851);
  linkOutside(folder);
  await routine(owner, agent.id, 'Morning round', undefined);
  await routine(owner, agent.id, 'Sunday', 'git -C notes status --short');
  await routine(owner, agent.id, 'Watch', 'ls notes', false);

  const preview = await owner.call('agents.move.preview', { agentId: agent.id, machine: pcId });
  expect(preview.problem).toBeNull();
  expect(preview.left.workFolder).toEqual({ path: folder, files: 1_852, bytes, more: false });
  expect(preview.left.checks).toEqual(['Sunday', 'Watch']);

  // The system each end runs, as the target knows them: named in the note when they differ.
  const deskOs = pc.core.group.view('owner')!.cores.find(entry => entry.coreId === deskId)!.os!;
  pc.core.workforce.moves.os = deskOs === 'linux' ? 'windows' : 'linux';
  const there = { windows: 'Windows', linux: 'Linux', macos: 'macOS' } as const;
  const moved = await owner.call('agents.move', { agentId: agent.id, machine: pcId, requestId: 'work-folder' });
  const note = noteOf(pc, moved.threadId);
  expect(note).toContain(`Your work folder stayed on ${deskName}, at ${folder} (1852 files, ${sizeText(bytes)}): here you start from an empty one.`);
  expect(note).toContain(`Your routines "Sunday" and "Watch" run commands written for ${deskName}: check that each works here before its next run. ${deskName} runs ${there[deskOs]}, this machine ${there[pc.core.workforce.moves.os]}.`);
  // Nothing of the folder moved: it is whole on the machine it left, and the mochi starts from an empty one.
  expect(countWorkFolder(folder)).toEqual({ files: 1_852, bytes, more: false });
  expect(countWorkFolder(workFolderOf(pc.core.dataDir, agent.id))).toBeNull();
}, 60_000);

test('a work folder past the bound is told as floors, in the window and the note', async () => {
  const { desk, pc, owner, pcId } = await group();
  const { agent } = await makeAgent(desk, owner, { name: 'Bea' });
  const folder = workFolderOf(desk.core.dataDir, agent.id);
  fill(folder, 28_615);
  const preview = await owner.call('agents.move.preview', { agentId: agent.id, machine: pcId });
  expect(preview.left.workFolder).toMatchObject({ path: folder, more: true });
  expect(preview.left.workFolder!.files).toBeLessThanOrEqual(WORK_FOLDER_COUNT_MAX);
  expect(preview.left.checks).toEqual([]);
  const moved = await owner.call('agents.move', { agentId: agent.id, machine: pcId, requestId: 'past-the-bound' });
  const note = noteOf(pc, moved.threadId);
  expect(note).toMatch(new RegExp(`at ${folder.replace(/[\\^$.*+?()[\]{}|]/g, '\\$&')} \\(more than ${WORK_FOLDER_COUNT_MAX} files and folders, at least [0-9.]+ MB\\)`));
  expect(note).not.toContain('run a command');
  expect(note).not.toContain('runs a command');
  // Its 28,615 files go here, within this test's time, not in the hook that stops the cores.
  await removeDir(folder);
}, 120_000);

test('an empty or missing work folder and no command to check add nothing to the window or the note', async () => {
  const { desk, pc, owner, pcId } = await group();
  const { agent: empty } = await makeAgent(desk, owner, { name: 'Cy' });
  const { agent: missing } = await makeAgent(desk, owner, { name: 'Di' });
  await removeDir(workFolderOf(desk.core.dataDir, missing.id));
  for (const agent of [empty, missing]) {
    const preview = await owner.call('agents.move.preview', { agentId: agent.id, machine: pcId });
    expect(preview.left.workFolder).toBeUndefined();
    expect(preview.left.checks).toEqual([]);
    const moved = await owner.call('agents.move', { agentId: agent.id, machine: pcId, requestId: `nothing-${agent.name}` });
    expect(noteOf(pc, moved.threadId)).not.toContain('work folder');
    expect(noteOf(pc, moved.threadId)).not.toContain('command');
  }
}, 60_000);

test('from a source that predates the count, the move goes and the note keeps its earlier lines', async () => {
  const { desk, pc, owner, pcId } = await group();
  const { agent } = await makeAgent(desk, owner, { name: 'Eve' });
  fill(workFolderOf(desk.core.dataDir, agent.id), 40);
  await routine(owner, agent.id, 'Sunday', 'ls notes');
  // What a source of the whole brain (`features.botMoveBrain`) sends: `left` without the work folder and the checks.
  const sent: BotMovePayload[] = [];
  intercept(desk, async (real, peer, operation, payload) => {
    if (operation !== 'bot.move') return real(peer, operation, payload);
    const { workFolder: _folder, checks: _checks, ...left } = (payload as BotMovePayload).left!;
    sent.push({ ...(payload as BotMovePayload), left });
    return real(peer, operation, sent.at(-1));
  });
  const moved = await owner.call('agents.move', { agentId: agent.id, machine: pcId, requestId: 'older-source' });
  expect(sent.length).toBeGreaterThan(0);
  expect(pc.core.workforce.records.get('profile', moved.agentId).name).toBe('Eve');
  const note = noteOf(pc, moved.threadId);
  expect(note).not.toContain('work folder');
  expect(note).not.toContain('command');
  expect(note).toContain('Your conversations from before this move stay archived');
}, 60_000);

test('a target reads `left` field by field: one a newer core adds is left out, never refused', () => {
  const left = { triggers: 0, mailboxes: 0, connectors: 0, decisions: 0, threads: 0, grants: 0, picture: false, merged: [], messages: 0 };
  const payload = {
    v: 2, requestId: 'newer', from: { coreId: 'core-a', name: 'Desk' },
    profile: { id: 'agt_profile_a', name: 'Ada', domain: '', instructions: '', avatar: '', status: 'active', projectIds: [], selection: { providerId: 'echo', model: 'echo', effort: null, permissionMode: 'default' } },
    settings: null, brain: {}, routines: [], history: { messages: [], omitted: 0 }, facts: [],
  };
  const work = { path: '/data/agent-workspaces/agt_profile_a/agent-agt_profile_a', files: 3, bytes: 12, more: false };
  expect(readPayload({ ...payload, left: { ...left, workFolder: work, checks: ['Sunday'], laterField: { any: 'shape' } } }).left).toEqual({ ...left, workFolder: work, checks: ['Sunday'] });
  expect(readPayload({ ...payload, left }).left).toEqual(left);
  expect(() => readPayload({ ...payload, left: { ...left, workFolder: { ...work, files: -1 } } })).toThrow('bot.move.left.workFolder.files');
  expect(() => readPayload({ ...payload, left: { ...left, checks: 'Sunday' } })).toThrow('bot.move.left.checks');
});

test('a merge counts the old work folders that stay and its routines that run a command; its map names each folder and those routines', async () => {
  const h = await startTestCore();
  cores.push(h);
  const owner = await h.connect();
  h.core.workforce.setLimits({ paused: true });
  const make = async (name: string) => (await makeAgent(h, owner, {
    name, domain: `${name} domain`, instructions: `Look after ${name}.`, selection: { providerId: 'echo', accountId: echoAccount(h), model: 'echo', effort: null, permissionMode: 'default' },
  })).agent;
  const ada = await make('Ada');
  const bea = await make('Bea');
  const cy = await make('Cy');
  const folder = workFolderOf(h.core.dataDir, ada.id);
  const bytes = fill(folder, 1_851);
  await routine(owner, ada.id, 'Sunday', 'git -C notes status --short');
  await routine(owner, bea.id, 'Watch', 'ls notes', false);
  await routine(owner, cy.id, 'Plan', undefined);

  const plan = (await owner.call('agents.merge.preview', { agentIds: [ada.id, bea.id, cy.id], into: ada.id })).plan!;
  expect(plan.workFolders).toEqual({ files: 1_851, bytes, more: false, mochis: 1 });
  expect(plan.checks).toBe(2);
  // Without a folder holding a file, the plan has no line for them.
  const bare = (await owner.call('agents.merge.preview', { agentIds: [bea.id, cy.id], into: bea.id })).plan!;
  expect(bare.workFolders).toBeUndefined();
  expect(bare.checks).toBe(1);

  const merged = await owner.call('agents.merge', { agentIds: [ada.id, bea.id, cy.id], into: ada.id, name: 'Atelier' });
  const map = readFileSync(join(h.core.workforce.resident.brain(merged.agentId).path, 'MEMORY.md'), 'utf8');
  expect(map).toContain(`- Ada's work folder stays at ${folder}, and you work in a new one. Its routines that run a command: "Ada: Sunday"; check that each works from your work folder before its next run.`);
  expect(map).toContain('- Bea\'s routines that run a command: "Bea: Watch"; check that each works from your work folder before its next run.');
  expect(map).not.toContain('Cy\'s work folder');
  expect(map).not.toContain('"Cy: Plan"');
  // Nothing was copied or moved: the old folder is whole, the merged mochi's own is empty.
  expect(countWorkFolder(folder)).toEqual({ files: 1_851, bytes, more: false });
  expect(countWorkFolder(workFolderOf(h.core.dataDir, merged.agentId))).toBeNull();
  // The undo puts the old mochis back on their folders, as before.
  await owner.call('agents.merge.undo', { agentId: merged.agentId });
  expect(h.core.workforce.records.get('profile', ada.id).status).not.toBe('archived');
  expect(countWorkFolder(folder)).toEqual({ files: 1_851, bytes, more: false });
}, 60_000);
