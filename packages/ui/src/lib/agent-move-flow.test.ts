import { afterEach, expect, test, vi } from 'vitest';
import { RpcErrorCode, type AgentMovePreview, type AgentProfile } from '@boite/contracts';
import { moveBot } from './agent-move-flow';
import { AgentsView } from './agents.svelte';
import { confirm } from './confirm.svelte';
import { FakeClient } from './fake-client';
import { fakeCore } from './fake-client/coordination';
import { bytes } from './format';
import { RpcFailure } from './rpc-error';
import { Store, store as primary } from './store.svelte';
import { fill, strings } from './strings';
import { listNames } from './format';
import { workspace } from './workspace.svelte';

const opened: { store: Store; client: FakeClient }[] = [];
const selection = { providerId: 'echo', accountId: 'echo', model: 'echo', effort: null, permissionMode: 'default' } as AgentProfile['selection'];
const names = { name: 'Mira', machine: 'Second', source: 'First' };

afterEach(() => {
  vi.restoreAllMocks();
  confirm.answer(false);
  for (const { store, client } of opened) { client.close(); store.detach(); }
  opened.length = 0;
  workspace.machines = [];
  workspace.active = primary;
  localStorage.clear();
});

async function machine(id: string, name: string): Promise<{ store: Store; client: FakeClient }> {
  const store = new Store();
  store.machineId = id;
  const client = new FakeClient({ delayMs: 0, coreId: `core-${id}`, coreName: name, publicUrl: `https://${id}.test` });
  store.attach(client);
  await store.connect();
  opened.push({ store, client });
  return { store, client };
}

/** Two machines of one group, both reached from this window, and a paused mochi on the first. */
async function setup() {
  const first = await machine('first', 'First');
  const second = await machine('second', 'Second');
  expect(await first.store.createGroup('Home')).toBe(true);
  const { invite } = await first.client.call('group.invite', {});
  expect(await second.store.joinGroup(invite)).toBe(true);
  await vi.waitFor(() => expect(first.store.group?.cores).toHaveLength(2));
  workspace.machines = [{ id: 'first', label: 'First', store: first.store }, { id: 'second', label: 'Second', store: second.store }];
  workspace.active = first.store;
  const mochi = await first.client.call('agents.profile.save', { value: { name: 'Mira', domain: 'Research', instructions: 'Look things up.', avatar: '', selection, status: 'paused' } });
  await first.client.settled();
  const view = AgentsView.of(first.store);
  await view.refresh();
  return { first, second, mochi, view };
}

/** Its machine answers `agents.move.preview` with this, every other method as it would. */
function counting(client: FakeClient, preview: () => AgentMovePreview | Error) {
  const real = client.call.bind(client);
  return vi.spyOn(client, 'call').mockImplementation(async (method, params) => {
    if (method !== 'agents.move.preview') return real(method, params);
    const answer = preview();
    if (answer instanceof Error) throw answer;
    return structuredClone(answer) as never;
  });
}

/** The dialog's paragraphs once it is up; then it is cancelled. */
async function paragraphs(): Promise<string[]> {
  await vi.waitFor(() => expect(confirm.current).not.toBeNull());
  const body = confirm.current!.body ?? '';
  confirm.answer(false);
  return body.split('\n\n');
}

const nothingLeft: AgentMovePreview['left'] = { triggers: 0, mailboxes: 0, connectors: 0, decisions: 0, threads: 0, grants: 0, picture: false, merged: [], messages: 0 };

test('the move dialog counts the whole brain that goes, and says in one line what does not follow, the merge it ends and where its past stays', async () => {
  const { first, mochi, view } = await setup();
  const move = strings.agents.move, parts = move.brain, left = move.left;
  let preview: AgentMovePreview = {
    brain: { files: 12, bytes: 48 * 1024, notebooks: 3, skills: 1, openItems: 4, runs: 2, others: 1 }, plain: false,
    left: { triggers: 2, mailboxes: 1, connectors: 3, decisions: 1, threads: 3, grants: 1, apps: 2, picture: true, merged: ['Ada', 'Bea'], messages: 12 }, problem: null,
  };
  const call = counting(first.client, () => preview);

  let run = moveBot(view, mochi, 'second');
  expect(await paragraphs()).toEqual([
    fill(move.whole, { ...names, brain: [parts.memory, fill(parts.notebooksMany, { count: '3' }), parts.skillsOne, fill(parts.openMany, { count: '4' }), fill(parts.runsMany, { count: '2' }), parts.othersOne].join(', '), size: bytes(48 * 1024) }),
    fill(move.stays, { items: [
      fill(left.removedMail, { items: listNames([fill(left.triggersMany, { count: '2' }), left.mailboxesOne]) }), fill(left.connectorsMany, { count: '3', machine: 'Second' }),
      left.decisionsOne, fill(left.threadsMany, { count: '3' }), left.grantsOne, fill(left.appsMany, { count: '2' }), left.picture, fill(left.messagesMany, { count: '12' }),
    ].join(', ') }),
    fill(move.merged, { ...names, names: listNames(['Ada', 'Bea']) }),
    fill(move.recall, names),
  ]);
  expect(await run).toBe(false);
  // Asked of the mochi's machine, naming the target; cancelled, nothing moved.
  expect(call).toHaveBeenCalledWith('agents.move.preview', { agentId: mochi.id, machine: 'core-second' });
  expect(call.mock.calls.some(([method]) => method === 'agents.move')).toBe(false);

  // One of a kind is singular, none is not named, and with nothing left behind there is no such line.
  preview = { brain: { files: 3, bytes: 900, notebooks: 1, skills: 0, openItems: 0, runs: 0, others: 0 }, plain: false, left: { ...nothingLeft, triggers: 1, threads: 1 }, threadTitles: ['Review the budget'], problem: null };
  run = moveBot(view, mochi, 'second');
  expect(await paragraphs()).toEqual([
    fill(move.whole, { ...names, brain: [parts.memory, parts.notebooksOne].join(', '), size: bytes(900) }),
    fill(move.stays, { items: [fill(left.removed, { items: left.triggersOne }), left.threadsOne + ' (Review the budget)'].join(', ') }),
    fill(move.recall, names),
  ]);
  await run;
  // An older machine may send the whole desk, including an unnamed thread.
  preview = { ...preview, left: { ...nothingLeft, threads: 6 }, threadTitles: [' ', 'Budget', 'Dates', 'Notes', 'Invoices', 'Launch'] };
  run = moveBot(view, mochi, 'second');
  expect((await paragraphs())[1]).toBe(fill(move.stays, { items: fill(left.threadsMany, { count: '6' }) + ' (' + listNames(['Budget', 'Dates', 'Notes']) + ' +3)' }));
  await run;
  preview = { ...preview, left: nothingLeft };
  run = moveBot(view, mochi, 'second');
  expect(await paragraphs()).toEqual([fill(move.whole, { ...names, brain: [parts.memory, parts.notebooksOne].join(', '), size: bytes(900) }), fill(move.recall, names)]);
  await run;
});

test('the work folder that stays and the routines whose command to check on the target are one line each, with the systems when they differ', async () => {
  const { first, second, mochi, view } = await setup();
  const move = strings.agents.move, parts = move.brain, left = move.left, folder = strings.agents.workFolder;
  const brain: AgentMovePreview['brain'] = { files: 2, bytes: 900, notebooks: 0, skills: 0, openItems: 0, runs: 0, others: 0 };
  const whole = fill(move.whole, { ...names, brain: parts.memory, size: bytes(900) });
  const work = { path: 'C:\\Users\\you\\AppData\\Local\\boite2\\agent-workspaces\\a1\\agent-a1', files: 1851, bytes: 470 * 1024 * 1024, more: false };
  let preview: AgentMovePreview = { brain, plain: true, left: { ...nothingLeft, triggers: 1, workFolder: work, checks: ['Sunday', 'Watch'] }, problem: null };
  counting(first.client, () => preview);

  // Both run Windows: no word of the systems.
  let run = moveBot(view, mochi, 'second');
  expect(await paragraphs()).toEqual([
    whole,
    fill(move.stays, { items: [fill(left.removed, { items: left.triggersOne }), fill(left.workFolder, { files: fill(folder.filesMany, { count: '1,851' }), size: bytes(470 * 1024 * 1024) })].join(', ') }),
    fill(move.checksMany, { ...names, count: '2' }),
    fill(move.recall, names),
  ]);
  await run;

  // The target runs Linux: the line says so. One routine is singular; past the bound, both counts are floors.
  second.store.core = { ...second.store.core!, os: 'linux' };
  preview = { brain, plain: true, left: { ...nothingLeft, workFolder: { ...work, files: 20_000, bytes: 590 * 1024 * 1024, more: true }, checks: ['Sunday'] }, problem: null };
  run = moveBot(view, mochi, 'second');
  expect(await paragraphs()).toEqual([
    whole,
    fill(move.stays, { items: fill(left.workFolder, { files: fill(folder.more, { count: '20,000' }), size: fill(folder.atLeast, { size: bytes(590 * 1024 * 1024) }) }) }),
    `${fill(move.checksOne, names)} ${fill(move.checksOs, { ...names, here: 'Windows', there: 'Linux' })}`,
    fill(move.recall, names),
  ]);
  await run;

  // A new core with an empty folder and no command, as an older one that counts neither: no line.
  for (const shape of [{ ...nothingLeft, checks: [] }, nothingLeft]) {
    preview = { brain, plain: true, left: shape, problem: null };
    run = moveBot(view, mochi, 'second');
    expect(await paragraphs()).toEqual([whole, fill(move.recall, names)]);
    await run;
  }
});

test('a brain that cannot go as it is, or that a target taking only memory and rules would refuse, is told in the toast with no dialog', async () => {
  const { first, second, mochi, view } = await setup();
  const move = strings.agents.move;
  // A target without the whole brain takes a plain one as before: the dialog of an older machine.
  second.store.core = { ...second.store.core!, features: { ...second.store.core!.features, botMoveBrain: false } };
  let run = moveBot(view, mochi, 'second');
  expect(await paragraphs()).toEqual([fill(move.body, names)]);
  expect(await run).toBe(false);

  // A notebook makes it more than memory and rules, as its machine counts it: that target refuses it, before any dialog.
  await first.client.call('agents.notebook.note', { agentId: mochi.id, name: 'sources', text: 'Primary sources first.' });
  expect(await first.client.call('agents.move.preview', { agentId: mochi.id, machine: 'core-second' })).toMatchObject({ plain: false, brain: { files: 3, notebooks: 1, openItems: 0 }, left: nothingLeft, problem: null });
  const call = vi.spyOn(first.client, 'call');
  expect(await moveBot(view, mochi, 'second')).toBe(false);
  expect(confirm.current).toBeNull();
  expect(first.store.error).toBe(fill(move.brainOlder, names));
  expect(call.mock.calls.some(([method]) => method === 'agents.move' || method === 'agents.move.queue')).toBe(false);
  call.mockRestore();

  // A brain its machine cannot send as it is: the toast gives the reason, even to a target that takes it whole.
  first.store.error = null;
  second.store.core = { ...second.store.core!, features: { ...second.store.core!.features, botMoveBrain: true } };
  const problem = 'notebooks/sources.md is a link; a move copies files only';
  counting(first.client, () => ({ brain: { files: 3, bytes: 90, notebooks: 1, skills: 0, openItems: 0, runs: 0, others: 0 }, plain: false, left: nothingLeft, problem }));
  run = moveBot(view, mochi, 'second', second.store);
  expect(await run).toBe(false);
  expect(confirm.current).toBeNull();
  expect(second.store.error).toBe(fill(move.brainProblem, { name: 'Mira', problem }));
  expect(first.store.error).toBeNull();

  // Asked all the same, the fake core refuses as the core does a target without the whole brain: nothing moves.
  const features = fakeCore('core-second')!.core.features!;
  features.botMoveBrain = false;
  try {
    await expect(first.client.call('agents.move', { agentId: mochi.id, machine: 'core-second' })).rejects.toThrow('agents.move: update Boite on Second to move Mira there: its brain holds more than its memory and rules');
  } finally { features.botMoveBrain = true; }
  expect((await first.client.call('agents.notebooks.list', { agentId: mochi.id })).notebooks.map(book => book.name)).toEqual(['sources']);
  await expect(second.client.call('agents.notebooks.list', { agentId: mochi.id })).rejects.toThrow('unknown agent');
});

test('a target taking only memory and rules refuses them past 96,000 bytes in UTF-8, characters aside, before anything moves, and takes them at 96,000', async () => {
  const { first, second, mochi } = await setup();
  const save = async (memory: string) => {
    const brain = await first.client.call('agents.brain.get', { agentId: mochi.id });
    // 'é' weighs two bytes in UTF-8: 64,000 here in 32,000 characters.
    await first.client.call('agents.brain.save', { agentId: mochi.id, expectedRevision: brain.revision, instructions: 'é'.repeat(32_000), memory });
  };
  const features = fakeCore('core-second')!.core.features!;
  features.botMoveBrain = false;
  try {
    // '€' weighs three: 32,001 bytes in 10,667 characters, so 96,001 bytes in 42,667 characters, the byte past the cap in MEMORY.md.
    const over = '€'.repeat(10_667);
    await save(over);
    const folder = (await first.client.call('agents.brain.get', { agentId: mochi.id })).path;
    await expect(first.client.call('agents.move', { agentId: mochi.id, machine: 'core-second' }))
      .rejects.toThrow(`agents.move: brain.MEMORY.md: Mira's brain files come to more than the 96000 bytes Second takes; update Boite there, or shorten ${folder}/MEMORY.md first`);
    expect((await first.client.call('agents.snapshot', {})).profiles.find(profile => profile.id === mochi.id)?.status).toBe('paused');
    expect((await first.client.call('agents.brain.get', { agentId: mochi.id })).memory).toBe(over);
    expect((await second.client.call('agents.snapshot', {})).profiles.some(profile => profile.id === mochi.id)).toBe(false);

    // One byte fewer, at the cap: it goes whole.
    const fits = `${'€'.repeat(10_666)}..`;
    await save(fits);
    expect((await first.client.call('agents.move', { agentId: mochi.id, machine: 'core-second' })).machine).toBe('core-second');
    expect((await second.client.call('agents.brain.get', { agentId: mochi.id })).memory).toBe(fits);
    await expect(first.client.call('agents.brain.get', { agentId: mochi.id })).rejects.toThrow('unknown agent');
  } finally { features.botMoveBrain = true; }
});

test('a machine that cannot count the move, or a count that fails, shows the dialog it showed before', async () => {
  const { first, mochi, view } = await setup();
  const move = strings.agents.move;
  const call = counting(first.client, () => new RpcFailure({ code: RpcErrorCode.MethodNotFound, message: 'unknown method agents.move.preview' }));
  let run = moveBot(view, mochi, 'second');
  expect(await paragraphs()).toEqual([fill(move.body, names)]);
  expect(await run).toBe(false);
  expect(call).toHaveBeenCalledWith('agents.move.preview', expect.anything());

  // A machine without the capability is not asked.
  call.mockClear();
  first.store.core = { ...first.store.core!, features: { ...first.store.core!.features, botMoveBrain: false } };
  run = moveBot(view, mochi, 'second');
  expect(await paragraphs()).toEqual([fill(move.body, names)]);
  await run;
  expect(call.mock.calls.some(([method]) => method === 'agents.move.preview')).toBe(false);
});

test('confirmed, the mochi goes with its notebooks and open list, as its machine counted them', async () => {
  const { first, second, mochi, view } = await setup();
  const move = strings.agents.move, parts = move.brain;
  await first.client.call('agents.notebook.note', { agentId: mochi.id, name: 'sources', text: 'Primary sources first.' });
  await first.client.call('agents.open.add', { agentId: mochi.id, text: 'Check the second edition.' });
  const counted = await first.client.call('agents.move.preview', { agentId: mochi.id, machine: 'core-second' });
  expect(counted).toMatchObject({ plain: false, brain: { files: 4, notebooks: 1, openItems: 1 }, problem: null });
  const run = moveBot(view, mochi, 'second');
  await vi.waitFor(() => expect(confirm.current).not.toBeNull());
  expect(confirm.current!.body!.split('\n\n')[0]).toBe(fill(move.whole, { ...names, brain: [parts.memory, parts.notebooksOne, parts.openOne].join(', '), size: bytes(counted.brain.bytes) }));
  confirm.answer(true);
  expect(await run).toBe(true);
  expect((await second.client.call('agents.notebooks.list', { agentId: mochi.id })).notebooks.map(book => book.name)).toEqual(['sources']);
  expect((await second.client.call('agents.open.list', { agentId: mochi.id })).items.map(item => item.text)).toEqual(['Check the second edition.']);
});

test('a historical profile\'s projectIds add no project lines: a mochi holds no projects to carry', async () => {
  const { first, mochi, view } = await setup();
  counting(first.client, () => new RpcFailure({ code: RpcErrorCode.MethodNotFound, message: 'unknown method agents.move.preview' }));
  const historical: AgentProfile = { ...mochi, projectIds: ['p-boite', 'core-second/p-notes'] };
  const run = moveBot(view, historical, 'second');
  expect(await paragraphs()).toEqual([fill(strings.agents.move.body, names)]);
  expect(await run).toBe(false);
});
