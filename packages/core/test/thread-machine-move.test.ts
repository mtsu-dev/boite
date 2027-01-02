import { afterEach, expect, test } from 'bun:test';
import { createHash, generateKeyPairSync, randomBytes, sign } from 'node:crypto';
import { closeSync, existsSync, mkdirSync, mkdtempSync, openSync, readdirSync, readFileSync, rmSync, utimesSync, writeFileSync, writeSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { dirname, join } from 'node:path';
import { deviceAdmitInput } from '@boite/contracts';
import { connect } from '../src/client.ts';
import { REQUESTS_PER_MINUTE } from '../src/coordination-peer.ts';
import { DRAFT_CLEANUP_TIMEOUT_MS, DraftReservationLedger, type DraftOwnership } from '../src/threads/draft-reservation-ledger.ts';
import { recordFolderGone } from '../src/threads/folder-gone-state.ts';
import { patchState } from '../src/threads/move-workspace-state.ts';
import { WAKE_TIMING } from '../src/threads/scheduled-wakes.ts';
import { startTestCore, waitFor, type TestCore } from './harness.ts';
import { thrown } from './settle.ts';

const cores: TestCore[] = [];
const directories: string[] = [];
afterEach(async () => {
  for (const core of cores.splice(0)) await core.stop();
  for (const directory of directories.splice(0)) rmSync(directory, { recursive: true, force: true });
});

async function group(dataDir?: string) {
  const source = await startTestCore({ dataDir });
  cores.push(source);
  const destination = await startTestCore();
  cores.push(destination);
  const owner = await source.connect();
  const remoteOwner = await destination.connect();
  await source.core.group.create('Test workspaces');
  await destination.core.group.join((await source.core.group.invite()).invite);
  const coreId = destination.core.coordination.card().coreId;
  await waitFor(() => source.core.group.peers().some(peer => peer.coreId === coreId));
  await remoteOwner.call('settings.set', { groupThreads: true });
  const account = source.core.accounts.list().find(item => item.providerId === 'echo')!;
  return { source, destination, owner, remoteOwner, coreId, account };
}

function git(cwd: string, ...args: string[]) {
  const result = Bun.spawnSync(['git', ...args], { cwd, env: {
    ...process.env, GIT_AUTHOR_NAME: 'Test', GIT_AUTHOR_EMAIL: 'test@boite.invalid',
    GIT_COMMITTER_NAME: 'Test', GIT_COMMITTER_EMAIL: 'test@boite.invalid',
  } });
  if (!result.success) throw new Error(result.stderr.toString());
  return result.stdout.toString();
}

// Git for Windows turns on core.autocrlf: a move writes tracked files as Git on the destination
// checks them out, so these checkouts convert nothing and the tests compare exact bytes.
// Untracked files keep their bytes whatever the configuration.
function plainRepository(cwd: string) {
  git(cwd, 'init', '-q');
  git(cwd, 'config', 'core.autocrlf', 'false');
}

function plainClone(cwd: string, from: string, to: string) {
  git(cwd, 'clone', '-q', '-c', 'core.autocrlf=false', from, to);
}

async function repositories(dataDir?: string) {
  const pair = await group(dataDir);
  const { source, destination, owner, remoteOwner, account } = pair;
  const here = join(source.dataDir, 'field-guide');
  const there = join(destination.dataDir, 'guide-clone');
  mkdirSync(here);
  plainRepository(here);
  writeFileSync(join(here, 'guide.txt'), 'base\n');
  writeFileSync(join(here, 'keep-local.txt'), 'Keep the file outside the index.\n');
  git(here, 'add', '.');
  git(here, 'commit', '-qm', 'Initial guide');
  plainClone(destination.dataDir, here, there);
  // Both are local fixture clones. Their configured remote identifies the same upstream.
  git(here, 'remote', 'add', 'origin', 'https://example.invalid/fixture/guide.git');
  git(there, 'remote', 'set-url', 'origin', 'git@example.invalid:fixture/guide');
  const project = await owner.call('projects.add', { path: here, name: 'Field guide' });
  const target = await remoteOwner.call('projects.add', { path: there, name: 'Guide clone' });
  const thread = await owner.call('threads.create', { projectId: project.id, providerId: 'echo', accountId: account.id, title: 'Update the guide', worktree: {} });
  return { ...pair, here, there, project, target, thread, move: { threadId: thread.id, coreId: pair.coreId, projectId: target.id } };
}

test('a group thread carries its commits, staged and unstaged files, and recent conversation to a new thread', async () => {
  const { source, destination, owner, remoteOwner, coreId, here, project, target, thread, move } = await repositories();
  writeFileSync(join(thread.cwd, 'guide.txt'), 'committed\n');
  // Untracked files keep their exact bytes, whatever their line-ending or filter attributes say.
  writeFileSync(join(thread.cwd, '.gitattributes'), '*.crlf text eol=crlf\n*.auto text=auto\n*.shout filter=shout\n');
  git(here, 'config', 'filter.shout.clean', 'tr a-z A-Z');
  git(thread.cwd, 'add', '.gitattributes');
  writeFileSync(join(thread.cwd, ' leading.txt'), '');
  writeFileSync(join(thread.cwd, 'appendix'), 'Old appendix.\n');
  git(thread.cwd, 'add', '--', ' leading.txt', 'appendix');
  git(thread.cwd, 'commit', '-qam', 'Local guide work');
  const head = git(thread.cwd, 'rev-parse', 'HEAD').trim();
  rmSync(join(thread.cwd, ' leading.txt'));
  git(thread.cwd, 'rm', 'appendix');
  mkdirSync(join(thread.cwd, 'appendix'));
  writeFileSync(join(thread.cwd, 'appendix', 'draft.txt'), 'New appendix.\n');
  writeFileSync(join(thread.cwd, 'guide.txt'), 'staged\n');
  git(thread.cwd, 'add', 'guide.txt');
  writeFileSync(join(thread.cwd, 'guide.txt'), 'unstaged\n');
  git(thread.cwd, 'rm', '--cached', 'keep-local.txt');
  writeFileSync(join(thread.cwd, 'sample.bin'), Buffer.from([0, 7, 255]));
  const sample = Buffer.concat(Array.from({ length: 8192 }, (_, index) => createHash('sha256').update(String(index)).digest()));
  writeFileSync(join(thread.cwd, 'scan.bin'), sample);
  const raw = { 'mixed.crlf': 'one\ntwo\r\n', 'windows.auto': 'a\r\nb\r\n', 'quiet.shout': 'keep me lower\n' };
  for (const [name, bytes] of Object.entries(raw)) writeFileSync(join(thread.cwd, name), bytes);
  writeFileSync(join(thread.cwd, 'planned.txt'), 'Planned work.\n');
  writeFileSync(join(thread.cwd, 'empty-plan.txt'), '');
  writeFileSync(join(thread.cwd, 'dropped.txt'), 'Dropped plan.\n');
  git(thread.cwd, 'add', '--intent-to-add', 'planned.txt', 'empty-plan.txt', 'dropped.txt');
  rmSync(join(thread.cwd, 'dropped.txt'));
  const exact = (cwd: string) => {
    expect(git(cwd, 'diff', '--name-only', '-z', '--', ' leading.txt')).toBe(' leading.txt\0');
    expect(readFileSync(join(cwd, 'appendix', 'draft.txt'), 'utf8')).toBe('New appendix.\n');
    expect(git(cwd, 'status', '--short', '--no-renames', '--', 'planned.txt', 'empty-plan.txt', 'dropped.txt')).toBe(' D dropped.txt\n A empty-plan.txt\n A planned.txt\n');
    expect(existsSync(join(cwd, 'dropped.txt'))).toBe(false);
    expect(readFileSync(join(cwd, 'planned.txt'), 'utf8')).toBe('Planned work.\n');
    for (const [name, bytes] of Object.entries(raw)) expect(readFileSync(join(cwd, name), 'latin1')).toBe(bytes);
  };
  exact(thread.cwd);
  const first = await owner.call('turns.start', { threadId: thread.id, prompt: 'Remember the blue notebook.' });
  await waitFor(() => source.core.journal.getTurn(first.id)?.status === 'done');

  expect(await owner.call('threads.moveMachines', { threadId: thread.id })).toContainEqual(expect.objectContaining({ coreId, projectId: target.id }));
  let gitBytes = 0, requestBytes = 0, requests = 0;
  const request = source.core.coordination.request.bind(source.core.coordination);
  source.core.coordination.request = (peer, operation, payload) => {
    if (operation === 'thread.move') {
      requests++;
      requestBytes += Buffer.byteLength(JSON.stringify(payload));
      const { phase, data } = payload as { phase: string; data?: string };
      if (phase === 'chunk' && data) gitBytes += Buffer.from(data, 'base64').length;
    }
    return request(peer, operation, payload);
  };
  const started = performance.now();
  const moved = await owner.call('threads.moveToMachine', move);
  if (process.env.BOITE_MEASURE_THREAD_MOVE === '1') console.log(JSON.stringify({ ms: performance.now() - started, gitBytes, requestBytes, requests, restoredBinaryBytes: sample.length }));
  if (moved.machineMove?.status !== 'moved') throw Error(`missing destination link: ${JSON.stringify(moved.machineMove)}`);
  const arrived = await remoteOwner.call('threads.get', { threadId: moved.machineMove.thread.threadId });
  expect(arrived).toMatchObject({ providerId: 'echo', model: thread.model, sessionId: null, archived: false });
  expect(git(arrived.cwd, 'rev-parse', 'HEAD').trim()).toBe(head);
  expect(git(arrived.cwd, 'show', ':guide.txt')).toBe('staged\n');
  expect(readFileSync(join(arrived.cwd, 'guide.txt'), 'utf8')).toBe('unstaged\n');
  expect(readFileSync(join(arrived.cwd, 'keep-local.txt'), 'utf8')).toBe('Keep the file outside the index.\n');
  expect(readFileSync(join(arrived.cwd, 'sample.bin'))).toEqual(Buffer.from([0, 7, 255]));
  expect(readFileSync(join(arrived.cwd, 'scan.bin'))).toEqual(sample);
  exact(arrived.cwd);
  expect(git(arrived.cwd, 'status', '--short')).toBe(git(thread.cwd, 'status', '--short'));
  expect(arrived.messages.some(message => message.role === 'user' && message.parts.some(part => part.type === 'text' && part.text.includes('blue notebook')))).toBe(true);
  expect(destination.core.journal.listTurns(arrived.id).every(turn => turn.usage === null)).toBe(true);
  expect(await thrown(owner.call('turns.start', { threadId: thread.id, prompt: 'Another live copy' }))).toThrow(/moved/i);

  const next = await remoteOwner.call('turns.start', { threadId: arrived.id, prompt: 'Continue the guide.' });
  await waitFor(() => destination.core.journal.getTurn(next.id)?.status === 'done');
  const continued = destination.core.journal.listMessages(arrived.id).filter(message => message.turnId === next.id && message.role === 'assistant');
  expect(continued.flatMap(message => message.parts.filter(part => part.type === 'text').map(part => part.text)).join(' ')).toContain('blue notebook');

  await owner.call('settings.set', { groupThreads: true });
  // The receiving checkout already knows the moved commit and has advanced past it.
  git(here, 'merge', '--ff-only', head);
  writeFileSync(join(here, 'extra.txt'), 'Later default branch work.\n');
  git(here, 'add', 'extra.txt');
  git(here, 'commit', '-qm', 'Advance the default branch');
  git(arrived.cwd, 'fetch', here, 'HEAD');
  let bundled: number | undefined;
  const sendBack = destination.core.coordination.request.bind(destination.core.coordination);
  destination.core.coordination.request = (peer, operation, payload) => {
    const offer = payload as { phase: string; workspace?: { sizes: number[] } };
    if (operation === 'thread.move' && offer.phase === 'prepare') bundled = offer.workspace?.sizes[0];
    return sendBack(peer, operation, payload);
  };
  const returned = await remoteOwner.call('threads.moveToMachine', { threadId: arrived.id, coreId: source.core.coordination.card().coreId, projectId: project.id });
  if (returned.machineMove?.status !== 'moved') throw Error(JSON.stringify(returned.machineMove));
  const back = await owner.call('threads.get', { threadId: returned.machineMove.thread.threadId });
  // It holds the commit already: no bundle.
  expect(bundled).toBe(0);
  expect(back.branch).not.toBe(thread.branch);
  expect(git(back.cwd, 'rev-parse', 'HEAD').trim()).toBe(head);
  exact(back.cwd);
  expect(git(back.cwd, 'status', '--short')).toBe(git(thread.cwd, 'status', '--short'));
});

test('a machine move waits for the first title to finish renaming the checked-out branch', async () => {
  const { source, owner, remoteOwner, thread, move } = await repositories();
  const renaming = Promise.withResolvers<void>();
  const finish = Promise.withResolvers<void>();
  const run = source.core.worktrees.git.bind(source.core.worktrees);
  source.core.worktrees.git = async (...args) => {
    const [, cwd, [command, flag, before, after]] = args;
    const result = await run(...args);
    if (cwd === thread.cwd && command === 'branch' && flag === '-m' && result.code === 0) {
      // Hold Git between moving the ref and updating the linked worktree's HEAD.
      git(cwd, 'symbolic-ref', 'HEAD', `refs/heads/${before}`);
      renaming.resolve();
      await finish.promise;
      git(cwd, 'symbolic-ref', 'HEAD', `refs/heads/${after}`);
    }
    return result;
  };
  source.core.threads.machineMoves.replyMs = 250;
  await owner.call('threads.subscribe', { threadId: thread.id });
  try {
    const finished = owner.next('turn.finished', row => row.threadId === thread.id, 10_000);
    await owner.call('turns.start', { threadId: thread.id, prompt: 'Name this guide' });
    await Promise.all([renaming.promise, finished]);
    const reply = await owner.call('threads.moveToMachine', move);
    expect(reply.machineMove).toMatchObject({ status: 'moving' });
  } finally { finish.resolve(); }
  const { machineMove: result } = await owner.next('thread.updated', row => row.id === thread.id &&
    (row.machineMove?.status === 'moved' || row.machineMove?.status === 'failed'), 15_000);
  if (result?.status !== 'moved') throw Error(JSON.stringify(result));
  const arrived = await remoteOwner.call('threads.get', { threadId: result.thread.threadId });
  expect(git(arrived.cwd, 'branch', '--show-current').trim()).toBe('boite/name-this-guide');
}, 25_000);

test('a diverged clone with large shared history receives only the local commit, on its own branch beside a colliding one', async () => {
  const { source, destination, owner, remoteOwner, coreId, account } = await group();
  const here = join(source.dataDir, 'field-guide');
  const there = join(destination.dataDir, 'guide-clone');
  mkdirSync(here);
  plainRepository(here);
  // Incompressible and over the 8 MiB move limit: sending the shared commit fails the move.
  writeFileSync(join(here, 'atlas.bin'), randomBytes(9 * 1024 * 1024));
  git(here, 'add', '.');
  git(here, 'commit', '-qm', 'Shared atlas');
  plainClone(destination.dataDir, here, there);
  git(here, 'remote', 'add', 'origin', 'https://example.invalid/fixture/guide.git');
  git(there, 'remote', 'set-url', 'origin', 'https://example.invalid/fixture/guide.git');
  // The destination advanced on its own; the source never fetched that commit.
  writeFileSync(join(there, 'ahead.txt'), 'Destination only.\n');
  git(there, 'add', '.');
  git(there, 'commit', '-qm', 'Advance the destination');
  // A destination branch named like a folder of the source branch: Git cannot hold both refs.
  git(there, 'branch', 'feat');
  // Nor the fallback branch below a `boite` branch.
  git(there, 'branch', 'boite');
  const project = await owner.call('projects.add', { path: here, name: 'Field guide' });
  const target = await remoteOwner.call('projects.add', { path: there, name: 'Guide clone' });
  const thread = await owner.call('threads.create', { projectId: project.id, providerId: 'echo', accountId: account.id, title: 'Update the guide', worktree: {} });
  writeFileSync(join(thread.cwd, 'note.txt'), 'Source only.\n');
  git(thread.cwd, 'add', '.');
  git(thread.cwd, 'commit', '-qm', 'Note the guide');
  git(thread.cwd, 'branch', '-m', 'feat/login');
  const head = git(thread.cwd, 'rev-parse', 'HEAD').trim();
  let gitBytes = 0;
  const request = source.core.coordination.request.bind(source.core.coordination);
  source.core.coordination.request = (peer, operation, payload) => {
    const { phase, data } = payload as { phase: string; data?: string };
    if (operation === 'thread.move' && phase === 'chunk' && data) gitBytes += Buffer.from(data, 'base64').length;
    return request(peer, operation, payload);
  };

  const moved = await owner.call('threads.moveToMachine', { threadId: thread.id, coreId, projectId: target.id });
  if (moved.machineMove?.status !== 'moved') throw Error(JSON.stringify(moved.machineMove));
  const arrived = await remoteOwner.call('threads.get', { threadId: moved.machineMove.thread.threadId });
  expect(git(arrived.cwd, 'rev-parse', 'HEAD').trim()).toBe(head);
  expect(git(arrived.cwd, 'symbolic-ref', '--short', 'HEAD').trim()).toBe(`boite-moved-${arrived.id.slice(4)}`);
  expect(readFileSync(join(arrived.cwd, 'note.txt'), 'utf8')).toBe('Source only.\n');
  expect(git(arrived.cwd, 'status', '--short')).toBe('');
  expect(gitBytes).toBeGreaterThan(0);
  expect(gitBytes).toBeLessThan(64 * 1024);
});

async function folders() {
  const pair = await group();
  const add = async (core: TestCore, owner: Awaited<ReturnType<TestCore['connect']>>) => {
    const path = join(core.dataDir, 'field-guide');
    mkdirSync(path);
    return owner.call('projects.add', { path, name: 'Field guide' });
  };
  const project = await add(pair.source, pair.owner);
  const target = await add(pair.destination, pair.remoteOwner);
  const thread = await pair.owner.call('threads.create', { projectId: project.id, providerId: 'echo', accountId: pair.account.id, title: 'Update the guide' });
  return { ...pair, project, target, thread, move: { threadId: thread.id, coreId: pair.coreId, projectId: target.id } };
}

test('only the owner picks a machine, and sending while a move waits cancels it', async () => {
  const { source, destination, owner, remoteOwner, thread, target, move } = await folders();
  await owner.call('threads.subscribe', { threadId: thread.id });
  const agent = await connect(source.url, source.core.agents.tokenFor(thread.id));
  try {
    await agent.call('agent.proposeMachineMove', { threadId: thread.id, reason: 'Finish the guide overnight.' });
    expect(await owner.call('threads.get', { threadId: thread.id })).toMatchObject({ machineMove: { status: 'proposed', reason: 'Finish the guide overnight.' } });
    expect(await thrown(agent.call('threads.moveToMachine', move))).toThrow();
    expect(await thrown(agent.call('agent.proposeMachineMove', { threadId: 'thr_other', reason: 'Move somebody else' }))).toThrow();
  } finally { agent.close(); }
  const hold = async () => {
    const requested = owner.next('permission.requested', card => card.threadId === thread.id);
    await owner.call('turns.start', { threadId: thread.id, prompt: '[permission]' });
    return requested;
  };
  const first = await hold();
  expect(await owner.call('threads.moveToMachine', move)).toMatchObject({ machineMove: { status: 'waiting' } });
  await owner.call('composer.enqueue', { threadId: thread.id, prompt: 'Keep working here.', clientRequestId: 'continue-here' });
  expect((await owner.call('threads.get', { threadId: thread.id })).machineMove).toBeNull();
  await owner.call('permissions.answer', { requestId: first.id, decision: 'allow' });
  await waitFor(() => source.core.journal.listTurns(thread.id).length === 2 && !source.core.threads.isBusy(thread.id));
  expect(destination.core.journal.listThreads(target.id)).toHaveLength(0);

  const second = await hold();
  const { url } = await source.core.group.clients.addDevice();
  const grant = new URL(url).searchParams.get('grant')!;
  const { publicKey, privateKey } = generateKeyPairSync('ed25519');
  const key = publicKey.export({ format: 'jwk' }).x!;
  const sig = sign(null, Buffer.from(deviceAdmitInput(grant, key)), privateKey).toString('base64url');
  const phone = await connect(source.url, '', { grant, device: { publicKey: key, sig }, client: { name: 'pwa', version: 'test' } });
  expect(await phone.call('threads.moveMachines', { threadId: thread.id })).toMatchObject([{ coreId: move.coreId, projectId: target.id }]);
  expect(await phone.call('threads.moveToMachine', move)).toMatchObject({ machineMove: { status: 'waiting' } });
  const updated = owner.next('thread.updated', row => row.id === thread.id && row.machineMove?.status === 'moved');
  await owner.call('permissions.answer', { requestId: second.id, decision: 'allow' });
  const { machineMove } = await updated;
  if (machineMove?.status !== 'moved') throw Error('missing destination');
  expect(await remoteOwner.call('threads.get', { threadId: machineMove.thread.threadId })).toMatchObject({ cwd: target.path, branch: null });
  phone.close();
});

test('a refusal leaves the source usable, and a lost activation reply keeps it locked without duplicating the destination', async () => {
  const { source, owner, remoteOwner, target, thread, move } = await folders();
  await remoteOwner.call('settings.set', { groupThreads: false });
  expect(await owner.call('threads.moveToMachine', move)).toMatchObject({ machineMove: { status: 'failed' } });
  const continued = await owner.call('turns.start', { threadId: thread.id, prompt: 'Continue here after refusal.' });
  await waitFor(() => source.core.journal.getTurn(continued.id)?.status === 'done');
  await remoteOwner.call('settings.set', { groupThreads: true });

  const request = source.core.coordination.request.bind(source.core.coordination);
  let fail = true;
  source.core.coordination.request = async (peer, operation, payload) => {
    const answer = await request(peer, operation, payload);
    if (fail && operation === 'thread.move' && (payload as { phase: string }).phase === 'activate') {
      fail = false;
      throw new Error('test: activation reply lost');
    }
    return answer;
  };
  expect(await owner.call('threads.moveToMachine', move)).toMatchObject({ machineMove: { status: 'confirming' } });
  expect(await thrown(owner.call('turns.start', { threadId: thread.id, prompt: 'Must stay locked' }))).toThrow(/moving/);
  const [arrived] = await remoteOwner.call('threads.list', { projectId: target.id });
  expect(arrived).toBeDefined();
  expect(await owner.call('threads.moveToMachine', move)).toMatchObject({ machineMove: { status: 'moved', thread: { threadId: arrived!.id } } });
  expect(await remoteOwner.call('threads.list', { projectId: target.id })).toHaveLength(1);
});

test.each(['missing directory', 'changed branch', 'changed commit', 'changed index', 'staged intent-to-add file', 'missing untracked file'] as const)(
  'activation refuses a prepared checkout with a %s and leaves the source usable', async change => {
    const { source, destination, owner, here, project, account, thread: initial, target, coreId } = await repositories();
    let thread = initial;
    if (change === 'changed index') {
      const cwd = join(here, 'notes');
      mkdirSync(cwd);
      writeFileSync(join(cwd, 'readme.txt'), 'Notes.\n');
      git(here, 'add', 'notes');
      git(here, 'commit', '-qm', 'Add the notes folder');
      thread = await owner.call('threads.create', { projectId: project.id, providerId: 'echo', accountId: account.id, cwd });
      writeFileSync(join(here, 'guide.txt'), 'Staged guide.\n');
      git(here, 'add', 'guide.txt');
    }
    if (change === 'staged intent-to-add file') {
      writeFileSync(join(thread.cwd, 'empty-guide.txt'), '');
      git(thread.cwd, 'add', '--intent-to-add', 'empty-guide.txt');
    }
    if (change === 'missing untracked file') writeFileSync(join(thread.cwd, 'new-guide.txt'), 'New guide.\n');
    const move = { threadId: thread.id, coreId, projectId: target.id };
    const request = source.core.coordination.request.bind(source.core.coordination);
    let replay: (() => Promise<unknown>) | undefined;
    let preparedPath = '';
    // The refusal discards in the background, and an import's undo stages the checkout away
    // from its path while it runs: the kept checkout is checked once that removal settles.
    const removals: Promise<unknown>[] = [];
    const remove = destination.core.worktrees.remove.bind(destination.core.worktrees);
    destination.core.worktrees.remove = (...args) => {
      const removal = remove(...args);
      removals.push(removal);
      return removal;
    };
    source.core.coordination.request = async (peer, operation, payload) => {
      if (operation === 'thread.move' && (payload as { phase: string }).phase === 'activate' && !replay) {
        preparedPath = new DraftReservationLedger(destination.core).list()[0]!.path;
        if (change === 'missing directory') rmSync(preparedPath, { recursive: true });
        if (change === 'changed branch') git(preparedPath, 'switch', '-qc', 'local-save');
        if (change === 'changed commit') git(preparedPath, 'commit', '--allow-empty', '-qm', 'Destination edit');
        if (change === 'changed index') git(preparedPath, 'reset', '--quiet', 'HEAD', '--', 'guide.txt');
        if (change === 'staged intent-to-add file') git(preparedPath, 'add', 'empty-guide.txt');
        if (change === 'missing untracked file') rmSync(join(preparedPath, 'new-guide.txt'));
        replay = () => request(peer, operation, payload);
        const reply = await replay();
        expect(reply).toMatchObject({ refused: expect.stringMatching(/destination checkout changed/i) });
        throw Error('test: activation reply lost');
      }
      return request(peer, operation, payload);
    };
    expect(await owner.call('threads.moveToMachine', move)).toMatchObject({ machineMove: { status: 'confirming' } });
    expect(await replay!()).toMatchObject({ refused: expect.stringMatching(/destination checkout changed/i) });
    expect(await owner.call('threads.moveToMachine', move)).toMatchObject({ machineMove: { status: 'failed' } });
    expect(destination.core.journal.listThreads(target.id)).toHaveLength(0);
    const continued = await owner.call('turns.start', { threadId: thread.id, prompt: 'Continue on the source.' });
    await waitFor(() => source.core.journal.getTurn(continued.id)?.status === 'done');
    if (change !== 'missing directory' && change !== 'missing untracked file') {
      await waitFor(() => removals.length > 0);
      await Promise.allSettled(removals);
      expect(existsSync(preparedPath)).toBe(true);
    }
    if (change === 'staged intent-to-add file') expect(git(preparedPath, 'status', '--short', '--', 'empty-guide.txt')).toBe('A  empty-guide.txt\n');
  },
);

test.each(['during', 'between patches in', 'after'] as const)('a checkout reset %s its import cannot activate', async when => {
  const { source, destination, owner, thread, move, target } = await repositories();
  writeFileSync(join(thread.cwd, 'guide.txt'), 'Imported guide.\n');
  git(thread.cwd, 'add', 'guide.txt');
  if (when === 'between patches in') writeFileSync(join(thread.cwd, 'guide.txt'), 'Unstaged notes.\n');
  writeFileSync(join(thread.cwd, 'new-guide.txt'), 'Imported notes.\n');
  let reset = false;
  if (when !== 'after') {
    const ledger = new DraftReservationLedger(destination.core);
    const run = destination.core.worktrees.git.bind(destination.core.worktrees);
    destination.core.worktrees.git = (...args) => {
      const prepared = ledger.list()[0];
      const patch = prepared?.imported?.patches.at(-1);
      if (!reset && args[1] === prepared?.path && patch?.staged === true
        && (when === 'during' ? args[2].includes('--stage') : patch.after && args[2].includes('ls-files'))) {
        if (when === 'during') git(prepared.path, 'reset', '--hard', 'HEAD');
        else git(prepared.path, 'reset', '--quiet', 'HEAD', '--', 'guide.txt');
        reset = true;
      }
      return run(...args);
    };
  } else {
    const creation = destination.core.threads.creation;
    const create = creation.create.bind(creation);
    creation.create = (...args) => {
      const checkout = create(...args);
      git(checkout.cwd, 'reset', '--hard', 'HEAD');
      rmSync(join(checkout.cwd, 'new-guide.txt'));
      reset = true;
      return checkout;
    };
  }
  expect(await owner.call('threads.moveToMachine', move)).toMatchObject({ machineMove: { status: 'failed' } });
  expect(reset).toBe(true);
  expect(destination.core.journal.listThreads(target.id)).toHaveLength(0);
  const turn = await owner.call('turns.start', { threadId: thread.id, prompt: 'Continue on the source.' });
  await waitFor(() => source.core.journal.getTurn(turn.id)?.status === 'done');
});

test('activation refuses an index rewritten after Git reports its staged entries', async () => {
  const { source, destination, owner, thread, move, target } = await repositories();
  writeFileSync(join(thread.cwd, 'guide.txt'), 'Imported guide.\n');
  git(thread.cwd, 'add', 'guide.txt');
  const ledger = new DraftReservationLedger(destination.core);
  const send = source.core.coordination.request.bind(source.core.coordination);
  const run = destination.core.worktrees.git.bind(destination.core.worktrees);
  let prepared = '';
  let reset = false;
  source.core.coordination.request = (peer, operation, payload) => {
    if (operation === 'thread.move' && (payload as { phase: string }).phase === 'activate') prepared = ledger.list()[0]!.path;
    return send(peer, operation, payload);
  };
  destination.core.worktrees.git = async (...args) => {
    const result = await run(...args);
    if (!reset && args[1] === prepared && args[2].includes('--stage')) {
      git(prepared, 'reset', '--quiet', 'HEAD', '--', 'guide.txt');
      reset = true;
    }
    return result;
  };
  expect(await owner.call('threads.moveToMachine', move)).toMatchObject({ machineMove: { status: 'failed' } });
  expect(reset).toBe(true);
  expect(destination.core.journal.listThreads(target.id)).toHaveLength(0);
});

test('a restarted source replaces a prepared copy with its current checkout', async () => {
  const dataDir = mkdtempSync(join(tmpdir(), 'boite-move-restart-'));
  directories.push(dataDir);
  const { source, owner, remoteOwner, thread, target, move } = await repositories(dataDir);
  const port = Number(new URL(source.url).port);
  writeFileSync(join(thread.cwd, 'guide.txt'), 'Before the restart.\n');
  const request = source.core.coordination.request.bind(source.core.coordination);
  let markPrepared!: () => void;
  const prepared = new Promise<void>(resolve => { markPrepared = resolve; });
  let release!: () => void;
  const stopped = new Promise<void>(resolve => { release = resolve; });
  source.core.coordination.request = async (peer, operation, payload) => {
    const reply = await request(peer, operation, payload);
    if (operation === 'thread.move' && (payload as { phase: string }).phase === 'prepare') {
      markPrepared();
      await stopped;
    }
    return reply;
  };
  const sending = owner.call('threads.moveToMachine', move).catch(() => undefined);
  try {
    await prepared;
    await source.core.drain();
  } finally { release(); }
  await source.stop();
  await sending;
  writeFileSync(join(thread.cwd, 'guide.txt'), 'After the restart.\n');
  const restarted = await startTestCore({ port, dataDir });
  cores.push(restarted);
  await waitFor(() => restarted.core.group.peers().some(peer => peer.coreId === move.coreId));
  await restarted.core.threads.machineMoves.recover();
  const [arrived] = await remoteOwner.call('threads.list', { projectId: target.id });
  expect(arrived).toBeDefined();
  expect(readFileSync(join(arrived!.cwd, 'guide.txt'), 'utf8')).toBe('After the restart.\n');
  expect(restarted.core.threads.machineMoves.state(thread.id)).toMatchObject({ status: 'moved', thread: { threadId: arrived!.id } });
});

test('a move leaves a source with an in-progress message edit available', async () => {
  const { source, destination, owner, thread, target, move } = await folders();
  const turn = await owner.call('turns.start', { threadId: thread.id, prompt: 'A message to edit.' });
  await waitFor(() => source.core.journal.getTurn(turn.id)?.status === 'done');
  const message = source.core.journal.listMessages(thread.id).find(row => row.role === 'user')!;
  const checkpoint = source.core.threads.codeCheckpoints;
  const rewind = checkpoint.rewind.bind(checkpoint);
  let markEditing!: () => void;
  const editing = new Promise<void>(resolve => { markEditing = resolve; });
  let release!: () => void;
  const ready = new Promise<void>(resolve => { release = resolve; });
  checkpoint.rewind = async (...args) => { markEditing(); await ready; return rewind(...args); };
  const secondWindow = await source.connect();
  const edit = owner.call('threads.rewind', { threadId: thread.id, messageId: message.id });
  try {
    await editing;
    expect(await secondWindow.call('threads.moveToMachine', move)).toMatchObject({ machineMove: { status: 'failed', reason: expect.stringMatching(/message edit/) } });
  } finally { release(); }
  await edit;
  expect(destination.core.journal.listThreads(target.id)).toHaveLength(0);
  expect(source.core.journal.getMessage(message.id)).toBeNull();
});

test('discarding an imported worktree removes the transferred changes and preserves unrelated destination files', async () => {
  const { source, destination, owner, remoteOwner, there, thread, target, move } = await repositories();
  writeFileSync(join(thread.cwd, 'guide.txt'), 'Staged guide.\n');
  git(thread.cwd, 'add', 'guide.txt');
  writeFileSync(join(thread.cwd, 'guide.txt'), 'Unstaged guide.\n');
  // macOS keeps raw imports when it cannot exclude writers. The open-editor test covers retention.
  if (process.platform !== 'darwin') writeFileSync(join(thread.cwd, 'untracked.txt'), 'Untracked guide.\n');
  writeFileSync(join(thread.cwd, 'dropped.txt'), 'Dropped plan.\n');
  git(thread.cwd, 'add', '--intent-to-add', 'dropped.txt');
  rmSync(join(thread.cwd, 'dropped.txt'));
  const request = source.core.coordination.request.bind(source.core.coordination);
  // Git lists the main checkout first, with forward slashes on Windows.
  const worktrees = () => git(there, 'worktree', 'list', '--porcelain').match(/^worktree /gm)!.length;
  const ledger = new DraftReservationLedger(destination.core);
  let keepFile = false;
  let preparedPath: string | undefined;
  let preparedStatus = '';
  let staleIndexStat = false;
  const run = destination.core.worktrees.git.bind(destination.core.worktrees);
  destination.core.worktrees.git = async (...args) => {
    const result = await run(...args);
    const command = args[2];
    if (result.code === 0 && command[0] === '-C' && command.includes('--reverse') && command.at(-1)?.endsWith('unstaged.files.patch')) {
      // Force another timestamp tick without changing the bytes restored by Git.
      utimesSync(join(command[1]!, 'guide.txt'), 946684800, 946684800);
      staleIndexStat = true;
    }
    return result;
  };
  const cleanupWarnings: string[] = [];
  destination.core.bus.onAny((name, payload) => {
    if (name === 'core.log' && 'message' in payload && /cleanup|checkout/i.test(String(payload.message))) {
      cleanupWarnings.push(String(payload.message));
    }
  });
  source.core.coordination.request = async (peer, operation, payload) => {
    if (operation === 'thread.move' && (payload as { phase: string }).phase === 'activate') {
      preparedPath = ledger.list()[0]?.path;
      if (!preparedPath || worktrees() !== 2) throw Error('transfer did not prepare a checkout');
      preparedStatus = git(preparedPath, 'status', '--short');
      if (keepFile) writeFileSync(join(preparedPath, 'destination.txt'), 'Keep the destination file.\n');
      await remoteOwner.call('settings.set', { groupThreads: false });
    }
    return request(peer, operation, payload);
  };
  expect(await owner.call('threads.moveToMachine', move)).toMatchObject({ machineMove: { status: 'failed', reason: expect.stringMatching(/groupThreads is off/) } });
  expect(preparedStatus).toBe(git(thread.cwd, 'status', '--short'));
  expect(preparedPath).toBeDefined();
  await waitFor(() => !existsSync(preparedPath!) && ledger.list().length === 0, DRAFT_CLEANUP_TIMEOUT_MS).catch(error => {
    throw new Error(`The destination did not discard the worktree: ${cleanupWarnings.join('\n')}`, { cause: error });
  });
  expect(staleIndexStat).toBe(true);
  expect(worktrees()).toBe(1);
  expect(readFileSync(join(thread.cwd, 'guide.txt'), 'utf8')).toBe('Unstaged guide.\n');

  keepFile = true;
  await remoteOwner.call('settings.set', { groupThreads: true });
  expect(await owner.call('threads.moveToMachine', move)).toMatchObject({ machineMove: { status: 'failed' } });
  await waitFor(() => !!preparedPath && existsSync(join(preparedPath, 'destination.txt')) && !existsSync(join(preparedPath, 'untracked.txt')));
  expect(readFileSync(join(preparedPath!, 'destination.txt'), 'utf8')).toBe('Keep the destination file.\n');
  expect(destination.core.journal.listThreads(target.id)).toHaveLength(0);
});

test.each(['write', 'stage'] as const)('a destination %s of a just-imported untracked file survives the failed move', async change => {
  const { destination, owner, move, thread } = await repositories();
  writeFileSync(join(thread.cwd, 'new-guide.txt'), 'New guide.\n');
  const ledger = new DraftReservationLedger(destination.core);
  const run = destination.core.worktrees.git.bind(destination.core.worktrees);
  let written = '';
  destination.core.worktrees.git = async (...args) => {
    const prepared = ledger.list()[0]?.path;
    // The local edit arrives as soon as the import has created the file.
    if (!written && prepared && existsSync(join(prepared, 'new-guide.txt'))) {
      written = join(prepared, 'new-guide.txt');
      if (change === 'write') writeFileSync(written, 'Local destination edit.\n');
      else git(prepared, 'add', 'new-guide.txt');
    }
    return run(...args);
  };

  expect(await owner.call('threads.moveToMachine', move)).toMatchObject({ machineMove: { status: 'failed' } });
  expect(written).not.toBe('');
  await ledger.recover();
  expect(readFileSync(written, 'utf8')).toBe(change === 'write' ? 'Local destination edit.\n' : 'New guide.\n');
  if (change === 'stage') expect(git(dirname(written), 'status', '--short', '--', 'new-guide.txt')).toBe('A  new-guide.txt\n');
});

test('discard preserves a file staged after the first rollback index read', async () => {
  const { source, destination, owner, remoteOwner, thread, move } = await repositories();
  writeFileSync(join(thread.cwd, 'new-guide.txt'), 'Imported notes.\n');
  const ledger = new DraftReservationLedger(destination.core);
  const send = source.core.coordination.request.bind(source.core.coordination);
  const run = destination.core.worktrees.git.bind(destination.core.worktrees);
  let prepared = '';
  let staged = false;
  source.core.coordination.request = async (peer, operation, payload) => {
    if (operation === 'thread.move' && (payload as { phase: string }).phase === 'activate') {
      prepared = ledger.list()[0]!.path;
      await remoteOwner.call('settings.set', { groupThreads: false });
    }
    return send(peer, operation, payload);
  };
  destination.core.worktrees.git = async (...args) => {
    const result = await run(...args);
    const command = args[2];
    if (prepared && !staged && command[0] === '-C' && command.includes('--stage')) {
      git(command[1]!, 'add', 'new-guide.txt');
      staged = true;
    }
    return result;
  };
  expect(await owner.call('threads.moveToMachine', move)).toMatchObject({ machineMove: { status: 'failed' } });
  // The checkout comes back through `git worktree move`, which since Git 2.48 rewrites its .git file after the
  // folder is visible: wait until the staging folder is gone before running Git in it.
  const staging = () => readdirSync(dirname(prepared)).some(name => name.startsWith('.boite-removing-'));
  await waitFor(() => staged && existsSync(prepared) && !staging(), DRAFT_CLEANUP_TIMEOUT_MS);
  expect(readFileSync(join(prepared, 'new-guide.txt'), 'utf8')).toBe('Imported notes.\n');
  expect(git(prepared, 'status', '--short', '--', 'new-guide.txt')).toBe('A  new-guide.txt\n');
});

test('discard preserves imported bytes while an editor has the file open for writing', async () => {
  const { source, destination, owner, remoteOwner, thread, move } = await repositories();
  writeFileSync(join(thread.cwd, 'new-guide.txt'), 'Imported notes.\n');
  const ledger = new DraftReservationLedger(destination.core);
  const send = source.core.coordination.request.bind(source.core.coordination);
  let prepared = '';
  let writer: number | undefined;
  source.core.coordination.request = async (peer, operation, payload) => {
    if (operation === 'thread.move' && (payload as { phase: string }).phase === 'activate') {
      prepared = ledger.list()[0]!.path;
      writeFileSync(join(prepared, 'keep.txt'), 'Unrelated notes.\n');
      writer = openSync(join(prepared, 'new-guide.txt'), 'a');
      await remoteOwner.call('settings.set', { groupThreads: false });
    }
    return send(peer, operation, payload);
  };
  try {
    expect(await owner.call('threads.moveToMachine', move)).toMatchObject({ machineMove: { status: 'failed' } });
    // Let the first cleanup finish with the handle held. A second attempt must also preserve it.
    await ledger.recover();
    expect(writer).toBeDefined();
    writeSync(writer!, 'Local destination edit.\n');
    expect(readFileSync(join(prepared, 'new-guide.txt'), 'utf8')).toBe('Imported notes.\nLocal destination edit.\n');
  } finally { if (writer !== undefined) closeSync(writer); }
});

test('move recovery still reads a checkout state recorded before intent-to-add flags', async () => {
  const cwd = mkdtempSync(join(tmpdir(), 'boite-move-state-'));
  directories.push(cwd);
  git(cwd, 'init', '-q');
  git(cwd, 'commit', '-q', '--allow-empty', '-m', 'Start');
  const checkoutGit = async (args: string[]) => {
    const result = Bun.spawnSync(['git', ...args], { cwd });
    return { code: result.exitCode ?? -1, stdout: result.stdout.toString(), stderr: result.stderr.toString() };
  };
  writeFileSync(join(cwd, 'plan.txt'), '');
  git(cwd, 'add', '--intent-to-add', 'plan.txt');
  const prior = await patchState(cwd, ['plan.txt'], checkoutGit, true);
  git(cwd, 'add', 'plan.txt');
  expect(await patchState(cwd, ['plan.txt'], checkoutGit, true)).toBe(prior);
  expect(prior).toMatch(/^[a-f0-9]{64}$/);
});

test('interrupted rollback never reverses the same import twice', async () => {
  const { source, destination, owner, remoteOwner, there, thread, move } = await repositories();
  writeFileSync(join(thread.cwd, 'guide.txt'), 'Imported change.\n');
  const request = source.core.coordination.request.bind(source.core.coordination);
  const history = new DraftReservationLedger(destination.core);
  const set = destination.core.journal.setSetting.bind(destination.core.journal);
  const run = destination.core.worktrees.git.bind(destination.core.worktrees);
  let rollback = 0;
  let interrupted = false;
  destination.core.worktrees.git = (...args) => {
    if (args[2].includes('--reverse') && !args[2].includes('--check')) rollback++;
    return run(...args);
  };
  destination.core.journal.setSetting = (key, value) => {
    if (rollback === 1 && !interrupted && key === 'draftReservationOwnership'
      && (value as DraftOwnership[])[0]?.imported?.patches.length === 0) {
      interrupted = true;
      throw Error('test: lost the checkpoint immediately after reversing the import');
    }
    return set(key, value);
  };
  source.core.coordination.request = async (peer, operation, payload) => {
    if (operation === 'thread.move' && (payload as { phase: string }).phase === 'activate') {
      await remoteOwner.call('settings.set', { groupThreads: false });
    }
    return request(peer, operation, payload);
  };
  expect(await owner.call('threads.moveToMachine', move)).toMatchObject({ machineMove: { status: 'failed' } });
  const [reservation] = history.list();
  expect(reservation?.imported?.patches).toHaveLength(1);
  await waitFor(() => interrupted && existsSync(reservation!.path));
  expect(readFileSync(join(reservation!.path, 'guide.txt'), 'utf8')).toBe('base\n');
  await history.recover();
  expect(rollback).toBe(1);
  expect(history.list()).toHaveLength(0);
  expect(git(there, 'worktree', 'list', '--porcelain').match(/^worktree /gm)).toHaveLength(1);
});

test('a checkout taken over after the cleanup starts keeps its new branch and files', async () => {
  const { source, destination, owner, remoteOwner, there, thread, move } = await repositories();
  writeFileSync(join(thread.cwd, 'guide.txt'), 'Keep the imported file on this branch.\n');
  const request = source.core.coordination.request.bind(source.core.coordination);
  const run = destination.core.worktrees.git.bind(destination.core.worktrees);
  let preparedPath = '';
  let switched = false;
  let checkedBranch = false;
  destination.core.worktrees.git = async (...args) => {
    const result = await run(...args);
    const [, cwd, command] = args;
    if (!switched && preparedPath && cwd === there && command[0] === 'worktree' && command[1] === 'list') {
      switched = true;
      git(preparedPath, 'switch', '-qc', 'local-save');
    }
    if (switched && command.includes('symbolic-ref') && result.stdout.trim() === 'refs/heads/local-save') checkedBranch = true;
    return result;
  };
  source.core.coordination.request = async (peer, operation, payload) => {
    if (operation === 'thread.move' && (payload as { phase: string }).phase === 'activate') {
      preparedPath = new DraftReservationLedger(destination.core).list()[0]!.path;
      await remoteOwner.call('settings.set', { groupThreads: false });
    }
    return request(peer, operation, payload);
  };
  expect(await owner.call('threads.moveToMachine', move)).toMatchObject({ machineMove: { status: 'failed' } });
  // The cleanup puts the checkout back with `git worktree move`, which rewrites its .git file in place: wait until its
  // staging folder is gone, or a read in between can find that file still empty.
  const staging = () => readdirSync(dirname(preparedPath)).some(name => name.startsWith('.boite-removing-'));
  await waitFor(() => checkedBranch && existsSync(preparedPath) && !staging());
  expect(git(preparedPath, 'branch', '--show-current').trim()).toBe('local-save');
  expect(readFileSync(join(preparedPath, 'guide.txt'), 'utf8')).toBe('Keep the imported file on this branch.\n');
});

test('a destination that takes longer than an ordinary peer request to prepare still receives one usable thread', async () => {
  const { destination, owner, remoteOwner, there, thread, move } = await repositories();
  writeFileSync(join(thread.cwd, 'guide.txt'), 'committed\n');
  git(thread.cwd, 'commit', '-qam', 'Local guide work');
  const head = git(thread.cwd, 'rev-parse', 'HEAD').trim();
  writeFileSync(join(thread.cwd, 'guide.txt'), 'unstaged\n');
  const receiver = destination.core.threads.machineMoves.receiver;
  const receive = receiver.receive.bind(receiver);
  let prepares = 0;
  receiver.receive = async (peer, raw) => {
    // Checking out and applying a large change can outlast the 5 s ordinary peer deadline.
    if ((raw as { phase?: string }).phase === 'prepare') { prepares++; await Bun.sleep(6_500); }
    return receive(peer, raw);
  };
  const moved = await owner.call('threads.moveToMachine', move);
  if (moved.machineMove?.status !== 'moved') throw Error(`missing destination link: ${JSON.stringify(moved.machineMove)}`);
  expect(prepares).toBeGreaterThan(0);
  const arrived = await remoteOwner.call('threads.get', { threadId: moved.machineMove.thread.threadId });
  expect(git(arrived.cwd, 'rev-parse', 'HEAD').trim()).toBe(head);
  expect(readFileSync(join(arrived.cwd, 'guide.txt'), 'utf8')).toBe('unstaged\n');
  expect(destination.core.journal.listThreads().filter(entry => entry.title === thread.title)).toHaveLength(1);
  expect(new DraftReservationLedger(destination.core).list()).toHaveLength(0);
  expect(git(there, 'worktree', 'list', '--porcelain').match(/^worktree /gm)).toHaveLength(2);
}, 30_000);

test('a moved source is archived, pinned, deleted and its project removed like any thread, but never while the transfer confirms', async () => {
  const { source, owner, remoteOwner, project, target, thread, move } = await folders();
  const request = source.core.coordination.request.bind(source.core.coordination);
  let fail = true;
  source.core.coordination.request = async (peer, operation, payload) => {
    const answer = await request(peer, operation, payload);
    if (fail && operation === 'thread.move' && (payload as { phase: string }).phase === 'activate') {
      fail = false;
      throw new Error('test: activation reply lost');
    }
    return answer;
  };
  expect(await owner.call('threads.moveToMachine', move)).toMatchObject({ machineMove: { status: 'confirming' } });
  // The destination may already be live: nothing here may let a second copy run.
  expect(await thrown(owner.call('threads.archive', { threadId: thread.id }))).toThrow(/moving/);
  expect(await thrown(owner.call('threads.pin', { threadId: thread.id }))).toThrow(/moving/);
  expect(await thrown(owner.call('threads.recoverFolder', { threadId: thread.id, action: 'check' }))).toThrow(/moving/);
  expect(await thrown(owner.call('threads.remove', { threadId: thread.id }))).toThrow(/moving/);
  expect(await thrown(owner.call('projects.remove', { projectId: project.id }))).toThrow(/moving/);
  expect(await owner.call('threads.get', { threadId: thread.id })).toMatchObject({ archived: false, machineMove: { status: 'confirming' } });

  const moved = await owner.call('threads.moveToMachine', move);
  if (moved.machineMove?.status !== 'moved') throw Error(JSON.stringify(moved.machineMove));
  const link = moved.machineMove;
  expect(await owner.call('threads.pin', { threadId: thread.id })).toMatchObject({ pinned: true, machineMove: link });
  expect(await owner.call('threads.archive', { threadId: thread.id })).toMatchObject({ archived: true, machineMove: link });
  expect(await owner.call('threads.archive', { threadId: thread.id, archived: false })).toMatchObject({ archived: false, machineMove: link });
  expect(await thrown(owner.call('turns.start', { threadId: thread.id, prompt: 'Restored, still read-only' }))).toThrow(/moved/);
  expect(await thrown(owner.call('threads.recoverFolder', { threadId: thread.id, action: 'check' }))).toThrow(/moved/);
  await owner.call('threads.remove', { threadId: thread.id });
  expect(await owner.call('threads.restore', { threadId: thread.id })).toMatchObject({ machineMove: link });
  expect(await thrown(owner.call('turns.start', { threadId: thread.id, prompt: 'Undone, still read-only' }))).toThrow(/moved/);
  await owner.call('projects.remove', { projectId: project.id });
  await owner.call('projects.add', { path: project.path });
  expect(await owner.call('threads.get', { threadId: thread.id })).toMatchObject({ archived: false, machineMove: link });
  expect(await thrown(owner.call('turns.start', { threadId: thread.id, prompt: 'Reopened, still read-only' }))).toThrow(/moved/);
  expect(await remoteOwner.call('threads.list', { projectId: target.id })).toHaveLength(1);
  // Only the permanent purge takes the link with the conversation.
  await owner.call('threads.remove', { threadId: thread.id });
  source.core.journal.purgeDeletedThreads(Date.now() + 1);
  expect(source.core.threads.machineMoves.state(thread.id)).toBeNull();
});

test('a machine move is refused during folder recovery and can be retried after it', async () => {
  const { source, owner, here, thread, move } = await repositories();
  git(here, 'worktree', 'remove', thread.cwd);
  recordFolderGone(source.core.journal, thread, true, null);
  const entered = Promise.withResolvers<void>();
  const reattach = Promise.withResolvers<void>();
  const reattached = Promise.withResolvers<void>();
  const release = Promise.withResolvers<void>();
  const recover = source.core.worktrees.recover.bind(source.core.worktrees);
  source.core.worktrees.recover = async (...args) => {
    entered.resolve();
    await reattach.promise;
    const restored = await recover(...args);
    reattached.resolve();
    await release.promise;
    return restored;
  };
  const checking = owner.call('threads.recoverFolder', { threadId: thread.id, action: 'check' });
  const endedEarly = checking.then(() => { throw new Error('Recovery ended before the test released it'); });
  try {
    await Promise.race([entered.promise, endedEarly]);
    expect(await thrown(owner.call('threads.moveToMachine', move))).toThrow(/folder recovery/);
    expect(existsSync(thread.cwd)).toBe(false);
    reattach.resolve();
    await Promise.race([reattached.promise, endedEarly]);
    expect(await thrown(owner.call('threads.moveToMachine', move))).toThrow(/folder recovery/);
    expect(await owner.call('threads.get', { threadId: thread.id })).toMatchObject({ machineMove: null, folderGone: { path: thread.cwd } });
  } finally {
    reattach.resolve();
    release.resolve();
  }
  expect(await checking).toMatchObject({ folderGone: null });
  expect(await owner.call('threads.moveToMachine', move)).toMatchObject({ machineMove: { status: 'moved' } });
});

test('archiving a thread cancels a waiting move before stopping the turn', async () => {
  const { source, destination, owner, thread, target, move } = await folders();
  await owner.call('threads.subscribe', { threadId: thread.id });
  const requested = owner.next('permission.requested', card => card.threadId === thread.id);
  await owner.call('turns.start', { threadId: thread.id, prompt: '[permission]' });
  await requested;
  expect(await owner.call('threads.moveToMachine', move)).toMatchObject({ machineMove: { status: 'waiting' } });
  expect(await owner.call('threads.archive', { threadId: thread.id })).toMatchObject({ archived: true, machineMove: null });
  await waitFor(() => !source.core.threads.isBusy(thread.id));
  await owner.call('threads.archive', { threadId: thread.id, archived: false });
  await source.core.threads.machineMoves.recover();
  expect((await owner.call('threads.get', { threadId: thread.id })).machineMove).toBeNull();
  expect(destination.core.journal.listThreads(target.id)).toHaveLength(0);
});

test('a successful move cancels a source wake that was scheduled by the agent', async () => {
  const { source, owner, thread, move } = await folders();
  const turn = await owner.call('turns.start', { threadId: thread.id, prompt: 'Check the guide.' });
  await waitFor(() => source.core.journal.getTurn(turn.id)?.status === 'done');
  const message = source.core.journal.listMessages(thread.id).find(row => row.role === 'assistant')!;
  source.core.bus.emit('message.part', {
    threadId: thread.id, messageId: message.id, partIndex: 0,
    part: { type: 'tool', toolId: 'schedule-guide', name: 'ScheduleWakeup', status: 'done',
      input: { delaySeconds: 240, prompt: 'Check the guide again.' }, output: 'Next wakeup scheduled for 13:55:00 (in 240s).' },
  });
  expect(source.core.wakes.of(thread.id)?.turnId).toBe(turn.id);
  expect(await owner.call('threads.moveToMachine', move)).toMatchObject({ machineMove: { status: 'moved' }, wake: null });
  expect(source.core.wakes.of(thread.id)).toBeNull();
});

test('a wake due during activation resumes on the source after a signed refusal', async () => {
  const { source, destination, owner, thread, move } = await folders();
  const turn = await owner.call('turns.start', { threadId: thread.id, prompt: 'Check the guide.' });
  await waitFor(() => source.core.journal.getTurn(turn.id)?.status === 'done');
  const message = source.core.journal.listMessages(thread.id).find(row => row.role === 'assistant')!;
  const request = source.core.coordination.request.bind(source.core.coordination);
  const graceMs = WAKE_TIMING.graceMs;
  WAKE_TIMING.graceMs = 0;
  try {
    source.core.coordination.request = async (peer, operation, payload, options) => {
      if (operation === 'thread.move' && (payload as { phase: string }).phase === 'activate') {
        source.core.bus.emit('message.part', {
          threadId: thread.id, messageId: message.id, partIndex: 0,
          part: { type: 'tool', toolId: 'schedule-guide', name: 'ScheduleWakeup', status: 'done', finishedAt: Date.now() - 1_000,
            input: { prompt: 'Check the guide again.' }, output: 'Next wakeup scheduled for 13:55:00 (in 0s).' },
        });
        await Bun.sleep(50);
        expect(source.core.journal.listTurns(thread.id)).toHaveLength(1);
        destination.core.settings.set({ groupThreads: false });
      }
      return request(peer, operation, payload, options);
    };
    expect(await owner.call('threads.moveToMachine', move)).toMatchObject({ machineMove: { status: 'failed' } });
    const finished = () => source.core.journal.listTurns(thread.id).some(row => row.id !== turn.id && row.status === 'done');
    await waitFor(finished, 1_500).catch(() => { throw Error('the due wake did not resume after the move was refused'); });
    expect(source.core.wakes.of(thread.id)).toBeNull();
  } finally { WAKE_TIMING.graceMs = graceMs; }
});

test('a move refuses while a message waits in the queue and leaves the queue to run here', async () => {
  const { source, destination, owner, thread, target, move } = await folders();
  await owner.call('threads.subscribe', { threadId: thread.id });
  const requested = owner.next('permission.requested', card => card.threadId === thread.id);
  await owner.call('turns.start', { threadId: thread.id, prompt: '[permission]' });
  const held = await requested;
  await owner.call('composer.enqueue', { threadId: thread.id, prompt: 'Queued before the move.', clientRequestId: 'queued-before-move' });
  expect(await thrown(owner.call('threads.moveToMachine', move))).toThrow(/queued message/);
  expect((await owner.call('threads.get', { threadId: thread.id })).machineMove).toBeNull();
  await owner.call('permissions.answer', { requestId: held.id, decision: 'allow' });
  await waitFor(() => source.core.journal.listTurns(thread.id).length === 2 && !source.core.threads.isBusy(thread.id) && !source.core.composer.hasQueuedInput(thread.id));
  const sent = source.core.journal.listMessages(thread.id).filter(message => message.role === 'user' && message.parts.some(part => part.type === 'text' && part.text.includes('Queued before the move.')));
  expect(sent).toHaveLength(1);
  expect(destination.core.journal.listThreads(target.id)).toHaveLength(0);
  expect(await owner.call('threads.moveToMachine', move)).toMatchObject({ machineMove: { status: 'moved' } });
});

test('a workspace upload waits out one signed quota refusal and finishes the same move', async () => {
  const { source, destination, owner, remoteOwner, thread, move } = await repositories();
  // Random bytes do not compress: the upload takes several chunks.
  const sample = Buffer.concat(Array.from({ length: 12_000 }, (_, index) => createHash('sha256').update(`chunk ${index}`).digest()));
  writeFileSync(join(thread.cwd, 'scan.bin'), sample);
  const sourceId = source.core.coordination.card().coreId;
  const rates = (destination.core.coordination as unknown as { desk: { rates: Map<string, { since: number; count: number }> } }).desk.rates;
  const request = source.core.coordination.request.bind(source.core.coordination);
  let spent = false;
  const phases: string[] = [];
  source.core.coordination.request = (peer, operation, payload) => {
    const { phase, index } = payload as { phase: string; index?: number };
    if (operation === 'thread.move') phases.push(phase === 'chunk' ? `chunk ${index}` : phase);
    // Other traffic used this minute's allowance just before the second chunk.
    if (operation === 'thread.move' && phase === 'chunk' && index === 1 && !spent) {
      spent = true;
      rates.set(sourceId, { since: Date.now(), count: REQUESTS_PER_MINUTE.member });
    }
    return request(peer, operation, payload);
  };
  const waits: number[] = [];
  // The test clock: the destination's minute passes during the wait instead of in real time.
  (source.core.threads.machineMoves as unknown as { wait: (ms: number) => Promise<void> }).wait = async ms => {
    waits.push(ms);
    rates.get(sourceId)!.since -= 61_000;
  };
  const moved = await owner.call('threads.moveToMachine', move);
  if (moved.machineMove?.status !== 'moved') throw Error(`missing destination link: ${JSON.stringify(moved.machineMove)}`);
  expect(waits).toHaveLength(1);
  expect(waits[0]).toBeGreaterThan(0);
  expect(waits[0]).toBeLessThanOrEqual(61_000);
  expect(phases.filter(phase => phase === 'chunk 1')).toHaveLength(2);
  expect(phases.filter(phase => phase === 'prepare')).toHaveLength(1);
  const arrived = await remoteOwner.call('threads.get', { threadId: moved.machineMove.thread.threadId });
  expect(readFileSync(join(arrived.cwd, 'scan.bin'))).toEqual(sample);
  expect(git(arrived.cwd, 'status', '--short')).toBe(git(thread.cwd, 'status', '--short'));
});

test('a core that drains during a quota wait stops waiting and keeps the move for its restart', async () => {
  const { source, destination, owner, thread, move } = await repositories();
  writeFileSync(join(thread.cwd, 'guide.txt'), 'Waiting for the next minute.\n');
  const sourceId = source.core.coordination.card().coreId;
  const rates = (destination.core.coordination as unknown as { desk: { rates: Map<string, { since: number; count: number }> } }).desk.rates;
  const request = source.core.coordination.request.bind(source.core.coordination);
  source.core.coordination.request = (peer, operation, payload) => {
    if (operation === 'thread.move' && (payload as { phase: string }).phase === 'chunk') rates.set(sourceId, { since: Date.now(), count: REQUESTS_PER_MINUTE.member });
    return request(peer, operation, payload);
  };
  const moves = source.core.threads.machineMoves as unknown as { wait: (ms: number, signal: AbortSignal) => Promise<void> };
  const wait = moves.wait;
  let waiting = 0;
  moves.wait = (ms, signal) => { waiting = ms; return wait(ms, signal); };
  const moving = owner.call('threads.moveToMachine', move);
  await waitFor(() => waiting > 0);
  const started = performance.now();
  await source.core.drain();
  const left = await moving;
  expect(performance.now() - started).toBeLessThan(5_000);
  expect(waiting).toBeGreaterThan(5_000);
  expect(left.machineMove).toMatchObject({ status: 'moving' });
  expect(source.core.journal.getSetting(`thread-machine-out:${thread.id}`)).toMatchObject({ view: { status: 'moving' } });
});

/** What `promise` settled to within `ms`, or `'pending'`: a request left running would hold the test for its whole deadline. */
async function within<T>(promise: Promise<T>, ms: number): Promise<{ value: T } | 'pending'> {
  let timer: ReturnType<typeof setTimeout> | undefined;
  const late = new Promise<'pending'>(resolve => { timer = setTimeout(() => resolve('pending'), ms); });
  try { return await Promise.race([promise.then(value => ({ value })), late]); }
  finally { clearTimeout(timer); }
}

test('a core that drains while the destination prepares calls the request off and keeps the move for its restart', async () => {
  const { source, destination, owner, thread, move } = await repositories();
  writeFileSync(join(thread.cwd, 'guide.txt'), 'Prepared during the drain.\n');
  const receiver = destination.core.threads.machineMoves.receiver;
  const receive = receiver.receive.bind(receiver);
  let preparing = false;
  let release!: () => void;
  const held = new Promise<void>(resolve => { release = resolve; });
  receiver.receive = async (peer, raw) => {
    if ((raw as { phase?: string }).phase === 'prepare') { preparing = true; await held; }
    return receive(peer, raw);
  };
  try {
    const moving = owner.call('threads.moveToMachine', move);
    await waitFor(() => preparing);
    await source.core.drain();
    // The prepare deadline is 50 s: only the drain's signal ends the wait this early.
    const left = await within(moving, 3_000);
    if (left === 'pending') throw Error('the move still waits for the destination after the drain');
    expect(left.value.machineMove).toMatchObject({ status: 'moving' });
    expect(source.core.journal.getSetting(`thread-machine-out:${thread.id}`)).toMatchObject({ view: { status: 'moving' } });
  } finally { release(); }
});

test('a move closed during its activation keeps the source locked and never asks the owner app to relay it', async () => {
  const { source, destination, owner, thread, move } = await folders();
  const receiver = destination.core.threads.machineMoves.receiver;
  const receive = receiver.receive.bind(receiver);
  let activating = false;
  let release!: () => void;
  const held = new Promise<void>(resolve => { release = resolve; });
  receiver.receive = async (peer, raw) => {
    if ((raw as { phase?: string }).phase === 'activate') { activating = true; await held; }
    return receive(peer, raw);
  };
  // An owner app holds both machines: a failed direct request would be asked again through it.
  const bridge = source.core.coordination.bridge;
  let relayed = 0;
  bridge.available = coreId => coreId === move.coreId;
  bridge.request = async () => { relayed++; throw Error('test: relay unavailable'); };
  try {
    const moving = owner.call('threads.moveToMachine', move);
    await waitFor(() => activating);
    // The first step of `core.close()`, before the drain closes the bridge.
    source.core.threads.machineMoves.close();
    const left = await within(moving, 2_000);
    if (left === 'pending') throw Error('the activation still waits for the destination after close');
    // The destination may have published the thread: the source stays read-only until it answers.
    expect(left.value.machineMove).toMatchObject({ status: 'confirming' });
    expect(source.core.journal.getSetting(`thread-machine-out:${thread.id}`)).toMatchObject({ view: { status: 'confirming' } });
    expect(await thrown(owner.call('turns.start', { threadId: thread.id, prompt: 'Must stay locked' }))).toThrow(/moving/);
    expect(relayed).toBe(0);
  } finally { release(); }
});

test('the machine picker gives a slow destination the ordinary 5 s, and a move without Git still waits for its search', async () => {
  const { destination, owner, remoteOwner, move } = await folders();
  const receiver = destination.core.threads.machineMoves.receiver;
  const receive = receiver.receive.bind(receiver);
  let finds = 0;
  receiver.receive = async (peer, raw) => {
    if ((raw as { phase?: string }).phase === 'find') { finds++; await Bun.sleep(5_500); }
    return receive(peer, raw);
  };
  const started = performance.now();
  expect(await owner.call('threads.moveMachines', { threadId: move.threadId })).toEqual([]);
  expect(performance.now() - started).toBeLessThan(5_500);
  const moved = await owner.call('threads.moveToMachine', move);
  if (moved.machineMove?.status !== 'moved') throw Error(`missing destination link: ${JSON.stringify(moved.machineMove)}`);
  expect(finds).toBe(2);
  expect(await remoteOwner.call('threads.get', { threadId: moved.machineMove.thread.threadId })).toMatchObject({ archived: false });
}, 30_000);

test('a transfer that outlasts the reply bound answers as journaled and still finishes the same move', async () => {
  const { source, destination, owner, remoteOwner, thread, move } = await repositories();
  writeFileSync(join(thread.cwd, 'guide.txt'), 'A long preparation.\n');
  const receiver = destination.core.threads.machineMoves.receiver;
  const receive = receiver.receive.bind(receiver);
  let preparing = false;
  let release!: () => void;
  const held = new Promise<void>(resolve => { release = resolve; });
  receiver.receive = async (peer, raw) => {
    if ((raw as { phase?: string }).phase === 'prepare') { preparing = true; await held; }
    return receive(peer, raw);
  };
  // The production bound is 90 s, under the client's 120 s RPC deadline.
  (source.core.threads.machineMoves as unknown as { replyMs: number }).replyMs = 500;
  try {
    const left = await within(owner.call('threads.moveToMachine', move), 3_000);
    if (left === 'pending') throw Error('the RPC still waits for the whole transfer');
    expect(left.value.machineMove).toMatchObject({ status: 'moving' });
    // The bound may expire before the source sends its prepare, as on Windows where packing the
    // work is slower: either way the answered move goes on to the destination, held there.
    await waitFor(() => preparing);
    expect(await thrown(owner.call('turns.start', { threadId: thread.id, prompt: 'Must wait for the move' }))).toThrow(/moving/);
  } finally { release(); }
  await waitFor(() => source.core.threads.machineMoves.state(thread.id)?.status === 'moved');
  const state = source.core.threads.machineMoves.state(thread.id);
  if (state?.status !== 'moved') throw Error(JSON.stringify(state));
  expect(readFileSync(join((await remoteOwner.call('threads.get', { threadId: state.thread.threadId })).cwd, 'guide.txt'), 'utf8')).toBe('A long preparation.\n');
});
