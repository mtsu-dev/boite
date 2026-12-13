import { mkdir, readFile, realpath, rm, writeFile } from 'node:fs/promises';
import { join } from 'node:path';
import { afterEach, beforeEach, expect, test } from 'bun:test';
import type { CoreClient } from '../src/client.ts';
import { setDriver } from '../src/drivers/index.ts';
import { decodeManifest } from '../src/threads/checkpoint-store.ts';
import { startTestCore, waitFor, type TestCore } from './harness.ts';
import { thrown } from './settle.ts';

let h: TestCore;
let client: CoreClient;
let cwd: string;
let upstream: string;
let threadId: string;
let restore: (() => void) | undefined;
let change: (prompt: string) => Promise<void>;

/** Git with a fixed identity: the fixture must not depend on the runner's configuration. */
function gitIn(folder: string, ...args: string[]): string {
  const ran = Bun.spawnSync({
    cmd: ['git', ...args], cwd: folder,
    env: { ...process.env, GIT_AUTHOR_NAME: 'boite test', GIT_AUTHOR_EMAIL: 'test@boite.invalid', GIT_COMMITTER_NAME: 'boite test', GIT_COMMITTER_EMAIL: 'test@boite.invalid' },
    stdout: 'pipe', stderr: 'pipe', windowsHide: true,
  });
  if (!ran.success) throw new Error(`git ${args.join(' ')}: ${ran.stderr.toString()}`);
  return ran.stdout.toString().trim();
}

const read = (name: string) => readFile(join(cwd, name), 'utf8');
const exists = (name: string) => Bun.file(join(cwd, name)).exists();

/** The checkout: three files, committed. Upstream: a clone one commit ahead. */
async function repositories(...init: string[]): Promise<void> {
  await rm(join(cwd, '.git'), { recursive: true, force: true });
  await rm(upstream, { recursive: true, force: true });
  gitIn(cwd, 'init', '--quiet', ...init);
  await writeFile(join(cwd, 'app.ts'), 'initial');
  await writeFile(join(cwd, 'shared.ts'), 'v1');
  await writeFile(join(cwd, 'gone.ts'), 'old');
  gitIn(cwd, 'add', '.');
  gitIn(cwd, 'commit', '--quiet', '-m', 'base');
  gitIn(h.dataDir, 'clone', '--quiet', cwd, upstream);
  await writeFile(join(upstream, 'shared.ts'), 'v2');
  await writeFile(join(upstream, 'added.ts'), 'new');
  gitIn(upstream, 'rm', '--quiet', 'gone.ts');
  gitIn(upstream, 'add', '.');
  gitIn(upstream, 'commit', '--quiet', '-m', 'upstream');
}

beforeEach(async () => {
  h = await startTestCore();
  client = await h.connect();
  cwd = join(h.dataDir, 'workspace');
  upstream = join(h.dataDir, 'upstream');
  await mkdir(cwd);
  await repositories();
  const project = await client.call('projects.add', { path: cwd, name: 'workspace' });
  const account = (await client.call('accounts.list', {})).find(account => account.providerId === 'echo')!;
  threadId = (await client.call('threads.create', { projectId: project.id, providerId: 'echo', accountId: account.id })).id;
  change = async () => {};
  restore = setDriver('echo', {
    protocol: 'echo',
    startTurn(ctx) {
      return { stop() {}, done: (async () => {
        await change(ctx.prompt);
        const id = ctx.emit.startMessage('assistant');
        ctx.emit.part(id, 0, { type: 'text', text: 'finished' });
        ctx.emit.complete(id, 'complete');
        return { status: 'done' as const, sessionId: null, usage: null };
      })() };
    },
  });
});
afterEach(async () => { restore?.(); await h.stop(); });

async function run(prompt: string, timeoutMs?: number): Promise<string> {
  const turn = await client.call('turns.start', { threadId, prompt });
  await waitFor(() => h.core.journal.getTurn(turn.id)?.finishedAt != null, timeoutMs);
  const finished = h.core.journal.getTurn(turn.id);
  expect(finished?.status, finished?.error ?? undefined).toBe('done');
  return h.core.threads.get(threadId).messages.find(message => message.turnId === turn.id && message.role === 'user')!.id;
}

test('a fast-forward pull during a turn survives its rewind, which undoes only the agent\'s edits', async () => {
  const base = gitIn(cwd, 'rev-parse', 'HEAD');
  const pulled = gitIn(upstream, 'rev-parse', 'HEAD');
  change = async () => {
    await writeFile(join(cwd, 'app.ts'), 'agent');
    await writeFile(join(cwd, 'notes.md'), 'agent');
    gitIn(cwd, 'pull', '--quiet', '--ff-only', upstream, 'HEAD');
  };
  const messageId = await run('edit and pull');
  const turnId = h.core.threads.get(threadId).turns[0]!.id;
  const rewound = await client.call('threads.rewind', { threadId, messageId });
  // The pull's changes, a modification, an addition and a deletion, are still there.
  expect(await read('shared.ts')).toBe('v2');
  expect(await read('added.ts')).toBe('new');
  expect(await exists('gone.ts')).toBe(false);
  // The agent's own edits are undone.
  expect(await read('app.ts')).toBe('initial');
  expect(await exists('notes.md')).toBe(false);
  expect(rewound.files).toEqual({ status: 'restored', count: 2, git: { kept: 3, refused: 0, refusedPaths: [] } });
  expect(gitIn(cwd, 'rev-parse', 'HEAD')).toBe(pulled);
  expect(gitIn(cwd, 'status', '--porcelain')).toBe('');
  // The checkpoint names the heads and the branch on each side.
  const manifest = await decodeManifest<{ git?: { before: { head: string; branch: string | null }; after?: { head: string; branch: string | null } } }>(
    await readFile(join(h.dataDir, 'checkpoints', threadId, `${turnId}.json`)));
  const branch = gitIn(cwd, 'symbolic-ref', '--short', 'HEAD');
  expect(manifest.git?.before).toMatchObject({ head: base, branch });
  expect(manifest.git?.after).toMatchObject({ head: pulled, branch });
});

test('a file both the pull and the agent changed is left as it is and named, and a later turn alone still rewinds it', async () => {
  change = async prompt => {
    if (prompt === 'pull and edit') {
      gitIn(cwd, 'pull', '--quiet', '--ff-only', upstream, 'HEAD');
      await writeFile(join(cwd, 'shared.ts'), 'v2 then agent');
      await writeFile(join(cwd, 'app.ts'), 'agent');
      return;
    }
    await writeFile(join(cwd, 'added.ts'), 'new then agent');
  };
  const pulling = await run('pull and edit');
  const later = await run('edit an incoming file');
  // Only the later turn: no Git operation in it, so its edit of a pulled file is undone.
  const first = await client.call('threads.rewind', { threadId, messageId: later });
  expect(first.files).toEqual({ status: 'restored', count: 1 });
  expect(await read('added.ts')).toBe('new');
  const second = await client.call('threads.rewind', { threadId, messageId: pulling });
  expect(second.files).toEqual({ status: 'restored', count: 1, git: { kept: 2, refused: 1, refusedPaths: ['shared.ts'] } });
  expect(await read('shared.ts')).toBe('v2 then agent');
  expect(await read('app.ts')).toBe('initial');
  expect(await read('added.ts')).toBe('new');
  expect(await exists('gone.ts')).toBe(false);
});

test('a commit the agent made in the turn is still undone, while a merge pulled after it is kept', async () => {
  change = async () => {
    await writeFile(join(cwd, 'app.ts'), 'agent commit');
    gitIn(cwd, 'commit', '--quiet', '-am', 'agent');
    gitIn(cwd, 'pull', '--quiet', '--no-rebase', '--no-edit', upstream, 'HEAD');
  };
  const messageId = await run('commit and merge');
  const merged = gitIn(cwd, 'rev-parse', 'HEAD');
  const rewound = await client.call('threads.rewind', { threadId, messageId });
  expect(await read('app.ts')).toBe('initial');
  expect(await read('shared.ts')).toBe('v2');
  expect(await read('added.ts')).toBe('new');
  expect(await exists('gone.ts')).toBe(false);
  expect(rewound.files).toEqual({ status: 'restored', count: 1, git: { kept: 3, refused: 0, refusedPaths: [] } });
  expect(gitIn(cwd, 'rev-parse', 'HEAD')).toBe(merged);
});

test('in a reftable repository, which has no reflog file, a commit of the turn is still undone and the merge kept', async () => {
  await repositories('--ref-format=reftable');
  expect(gitIn(cwd, 'rev-parse', '--show-ref-format')).toBe('reftable');
  change = async () => {
    await writeFile(join(cwd, 'app.ts'), 'agent commit');
    gitIn(cwd, 'commit', '--quiet', '-am', 'agent');
    gitIn(cwd, 'pull', '--quiet', '--no-rebase', '--no-edit', upstream, 'HEAD');
  };
  const rewound = await client.call('threads.rewind', { threadId, messageId: await run('commit and merge in a reftable') });
  expect(await read('app.ts')).toBe('initial');
  expect(await read('shared.ts')).toBe('v2');
  expect(rewound.files).toEqual({ status: 'restored', count: 1, git: { kept: 3, refused: 0, refusedPaths: [] } });
});

test('the first commit of an orphan branch made in the turn is the agent\'s and is undone', async () => {
  change = async () => {
    gitIn(cwd, 'checkout', '--quiet', '--orphan', 'fresh');
    await writeFile(join(cwd, 'app.ts'), 'orphan');
    gitIn(cwd, 'commit', '--quiet', '-am', 'fresh start');
  };
  const rewound = await client.call('threads.rewind', { threadId, messageId: await run('orphan commit') });
  expect(await read('app.ts')).toBe('initial');
  expect(rewound.files).toEqual({ status: 'restored', count: 1 });
});

test('a pull undone by a soft reset leaves HEAD where it was, yet its files are not taken for the agent\'s', async () => {
  const base = gitIn(cwd, 'rev-parse', 'HEAD');
  change = async () => {
    gitIn(cwd, 'pull', '--quiet', '--ff-only', upstream, 'HEAD');
    gitIn(cwd, 'reset', '--quiet', '--soft', base);
    await writeFile(join(cwd, 'app.ts'), 'agent');
  };
  const rewound = await client.call('threads.rewind', { threadId, messageId: await run('pull, then soft reset') });
  expect(gitIn(cwd, 'rev-parse', 'HEAD')).toBe(base);
  expect(await read('shared.ts')).toBe('v2');
  expect(await read('app.ts')).toBe('initial');
  expect(rewound.files).toEqual({ status: 'restored', count: 1, git: { kept: 0, refused: 3, refusedPaths: ['added.ts', 'gone.ts', 'shared.ts'] } });
});

test('a pulled file edited while Git is told to assume it unchanged is still named', async () => {
  change = async () => {
    gitIn(cwd, 'pull', '--quiet', '--ff-only', upstream, 'HEAD');
    gitIn(cwd, 'update-index', '--assume-unchanged', 'shared.ts');
    await writeFile(join(cwd, 'shared.ts'), 'v2 then agent');
  };
  const rewound = await client.call('threads.rewind', { threadId, messageId: await run('pull, then a hidden edit') });
  expect(await read('shared.ts')).toBe('v2 then agent');
  expect(rewound.files).toEqual({ status: 'unchanged', count: 0, git: { kept: 2, refused: 1, refusedPaths: ['shared.ts'] } });
});

test('a commit of the turn rebased onto a pull is still undone, the pull kept', async () => {
  change = async () => {
    await writeFile(join(cwd, 'app.ts'), 'agent commit');
    gitIn(cwd, 'commit', '--quiet', '-am', 'agent');
    gitIn(cwd, 'pull', '--quiet', '--rebase', upstream, 'HEAD');
  };
  const rewound = await client.call('threads.rewind', { threadId, messageId: await run('commit, then pull with rebase') });
  expect(await read('app.ts')).toBe('initial');
  expect(await read('shared.ts')).toBe('v2');
  expect(rewound.files).toEqual({ status: 'restored', count: 1, git: { kept: 3, refused: 0, refusedPaths: [] } });
});

test('two rebases in a row are two Git operations, even when the second undoes the first', async () => {
  const base = gitIn(cwd, 'rev-parse', 'HEAD');
  change = async () => {
    gitIn(cwd, 'fetch', '--quiet', upstream, 'HEAD');
    gitIn(cwd, 'rebase', '--quiet', 'FETCH_HEAD');
    gitIn(cwd, 'rebase', '--quiet', '--onto', base, 'FETCH_HEAD');
    await writeFile(join(cwd, 'shared.ts'), 'agent');
  };
  const rewound = await client.call('threads.rewind', { threadId, messageId: await run('rebase, rebase back, then edit') });
  expect(gitIn(cwd, 'rev-parse', 'HEAD')).toBe(base);
  expect(await read('shared.ts')).toBe('agent');
  expect(rewound.files).toEqual({ status: 'unchanged', count: 0, git: { kept: 0, refused: 1, refusedPaths: ['shared.ts'] } });
});

for (const [when, initInTurn] of [['without a commit yet', false], ['made during the turn', true]] as const) {
  test(`a pull into a repository ${when} is kept, the agent's new file undone`, async () => {
    await rm(join(cwd, '.git'), { recursive: true });
    for (const name of ['app.ts', 'shared.ts', 'gone.ts']) await rm(join(cwd, name));
    if (!initInTurn) gitIn(cwd, 'init', '--quiet');
    change = async () => {
      if (initInTurn) gitIn(cwd, 'init', '--quiet');
      gitIn(cwd, 'pull', '--quiet', '--ff-only', upstream, 'HEAD');
      await writeFile(join(cwd, 'notes.ts'), 'agent');
    };
    const rewound = await client.call('threads.rewind', { threadId, messageId: await run('first pull, then a new file') });
    expect(await read('shared.ts')).toBe('v2');
    expect(await read('added.ts')).toBe('new');
    expect(await exists('notes.ts')).toBe(false);
    expect(rewound.files).toEqual({ status: 'restored', count: 1, git: { kept: 3, refused: 0, refusedPaths: [] } });
  });
}

test('a repository made during the turn that Git cannot read at its end leaves the turn without a file rewind', async () => {
  await rm(join(cwd, '.git'), { recursive: true });
  for (const name of ['app.ts', 'shared.ts', 'gone.ts']) await rm(join(cwd, name));
  const procs = h.core.procs;
  const spawn = procs.spawn;
  change = async () => {
    gitIn(cwd, 'init', '--quiet');
    gitIn(cwd, 'pull', '--quiet', '--ff-only', upstream, 'HEAD');
    procs.spawn = ((scope, command, args, options) => {
      if (command === 'git' && args.includes('--show-ref-format')) throw new Error('injected: git did not start');
      return spawn.call(procs, scope, command, args, options);
    }) as typeof spawn;
  };
  let messageId: string;
  try { messageId = await run('first pull, then Git fails'); } finally { procs.spawn = spawn; }
  const rewound = await client.call('threads.rewind', { threadId, messageId });
  expect(rewound.files?.status).toBe('unavailable');
  expect(await read('shared.ts')).toBe('v2');
});

test('a Git that cannot read HEAD at the start but can at the end leaves the turn without a file rewind', async () => {
  const procs = h.core.procs;
  const spawn = procs.spawn;
  procs.spawn = ((scope, command, args, options) => {
    if (command === 'git' && args.includes('--show-ref-format')) throw new Error('injected: git did not start');
    return spawn.call(procs, scope, command, args, options);
  }) as typeof spawn;
  change = async () => {
    procs.spawn = spawn;
    gitIn(cwd, 'pull', '--quiet', '--ff-only', upstream, 'HEAD');
  };
  let messageId: string;
  try { messageId = await run('Git fails, then a pull'); } finally { procs.spawn = spawn; }
  const rewound = await client.call('threads.rewind', { threadId, messageId });
  expect(rewound.files?.status).toBe('unavailable');
  expect(await read('shared.ts')).toBe('v2');
});

test('a Git that never answers (a dubious owner) keeps the rewind of the files', async () => {
  const procs = h.core.procs;
  const spawn = procs.spawn;
  procs.spawn = ((scope, command, args, options) => {
    if (command === 'git' && args.includes('--show-ref-format')) throw new Error('injected: git did not start');
    return spawn.call(procs, scope, command, args, options);
  }) as typeof spawn;
  change = async () => { await writeFile(join(cwd, 'app.ts'), 'agent'); };
  let messageId: string;
  try { messageId = await run('edit while Git cannot answer'); } finally { procs.spawn = spawn; }
  const rewound = await client.call('threads.rewind', { threadId, messageId });
  expect(rewound.files).toEqual({ status: 'restored', count: 1 });
  expect(await read('app.ts')).toBe('initial');
});

test('a file that sat ignored until a pull changed the ignore rules is left as it is, not deleted', async () => {
  await writeFile(join(cwd, '.gitignore'), '*.env\n');
  gitIn(cwd, 'add', '.gitignore');
  gitIn(cwd, 'commit', '--quiet', '-m', 'ignore env files');
  gitIn(upstream, 'pull', '--quiet', '--rebase', cwd, 'HEAD');
  await writeFile(join(upstream, '.gitignore'), '*.log\n');
  gitIn(upstream, 'commit', '--quiet', '-am', 'stop ignoring env files');
  await writeFile(join(cwd, 'local.env'), 'secret');
  change = async () => {
    gitIn(cwd, 'pull', '--quiet', '--ff-only', upstream, 'HEAD');
    await writeFile(join(cwd, 'app.ts'), 'agent');
  };
  const rewound = await client.call('threads.rewind', { threadId, messageId: await run('pull new ignore rules, then edit') });
  expect(await read('local.env')).toBe('secret');
  // Git on Windows checks the pulled file out with CRLF under core.autocrlf.
  expect((await read('.gitignore')).replace(/\r\n/g, '\n')).toBe('*.log\n');
  expect(await read('app.ts')).toBe('initial');
  expect(rewound.files).toEqual({ status: 'restored', count: 1, git: { kept: 4, refused: 1, refusedPaths: ['local.env'] } });
});

test('a stash popped during the turn keeps what it brought back, untracked files included', async () => {
  await writeFile(join(cwd, 'app.ts'), 'stashed');
  await writeFile(join(cwd, 'scratch.ts'), 'draft');
  gitIn(cwd, 'stash', 'push', '--quiet', '--include-untracked');
  change = async () => {
    gitIn(cwd, 'stash', 'pop', '--quiet');
    await writeFile(join(cwd, 'notes.md'), 'agent');
  };
  const rewound = await client.call('threads.rewind', { threadId, messageId: await run('pop the stash, then write notes') });
  expect(await read('app.ts')).toBe('stashed');
  expect(await read('scratch.ts')).toBe('draft');
  expect(await exists('notes.md')).toBe(false);
  expect(rewound.files).toEqual({ status: 'restored', count: 1, git: { kept: 0, refused: 2, refusedPaths: ['app.ts', 'scratch.ts'] } });
});

test('a commit whose subject reads like a rebase marker is still the agent\'s', async () => {
  change = async () => {
    await writeFile(join(cwd, 'app.ts'), 'agent');
    gitIn(cwd, 'commit', '--quiet', '-am', 'Service (start): log state');
    await writeFile(join(cwd, 'shared.ts'), 'agent');
    gitIn(cwd, 'commit', '--quiet', '-am', 'Service (finish): done');
  };
  const rewound = await client.call('threads.rewind', { threadId, messageId: await run('two commits with marker-like subjects') });
  expect(await read('app.ts')).toBe('initial');
  expect(await read('shared.ts')).toBe('v1');
  expect(rewound.files).toEqual({ status: 'restored', count: 2 });
});

test('a file that a pull starts to ignore is left as it is and the rest is rewound', async () => {
  await writeFile(join(cwd, 'notes.txt'), 'mine');
  await writeFile(join(upstream, '.gitignore'), 'notes.txt\n');
  gitIn(upstream, 'add', '.gitignore');
  gitIn(upstream, 'commit', '--quiet', '-m', 'ignore notes');
  change = async () => {
    gitIn(cwd, 'pull', '--quiet', '--ff-only', upstream, 'HEAD');
    await writeFile(join(cwd, 'app.ts'), 'agent');
  };
  const rewound = await client.call('threads.rewind', { threadId, messageId: await run('pull an ignore rule, then edit') });
  expect(await read('notes.txt')).toBe('mine');
  expect(await read('app.ts')).toBe('initial');
  expect(await read('shared.ts')).toBe('v2');
  expect(rewound.files).toEqual({ status: 'restored', count: 1, git: { kept: 4, refused: 1, refusedPaths: ['notes.txt'] } });
});

test('reading what Git changed runs no filter command of the repository\'s', async () => {
  const marker = join(h.dataDir, 'filter-ran');
  await writeFile(join(cwd, '.gitattributes'), '* filter=mark\n');
  change = async () => {
    gitIn(cwd, 'pull', '--quiet', '--ff-only', upstream, 'HEAD');
    await writeFile(join(cwd, 'shared.ts'), 'v2 then agent');
    gitIn(cwd, 'config', 'filter.mark.clean', `touch '${marker}'; cat`);
  };
  const rewound = await client.call('threads.rewind', { threadId, messageId: await run('pull, edit, then a filter') });
  expect(await Bun.file(marker).exists()).toBe(false);
  expect(rewound.files?.git?.refusedPaths).toContain('shared.ts');
});

test('the first commit of a reftable repository without a commit yet is the agent\'s and is undone', async () => {
  await rm(join(cwd, '.git'), { recursive: true });
  gitIn(cwd, 'init', '--quiet', '--ref-format=reftable');
  change = async () => {
    await writeFile(join(cwd, 'app.ts'), 'agent');
    gitIn(cwd, 'add', '.');
    gitIn(cwd, 'commit', '--quiet', '-m', 'first');
  };
  const rewound = await client.call('threads.rewind', { threadId, messageId: await run('first commit in a reftable') });
  expect(await read('app.ts')).toBe('initial');
  expect(rewound.files).toEqual({ status: 'restored', count: 1 });
});

for (const [resolve, later] of [['continue', false], ['commit', false], ['commit', true]] as const) test(`a pull with rebase resumed after a conflict (${resolve}${later ? ', in the next turn' : ''}) ${later ? 'leaves the agent\'s commit, named' : 'is one Git operation: the agent\'s commit is undone'}`, async () => {
  const resume = async () => {
    await writeFile(join(cwd, 'shared.ts'), 'resolved');
    gitIn(cwd, 'add', 'shared.ts');
    if (resolve === 'commit') gitIn(cwd, 'commit', '--quiet', '--no-edit');
    gitIn(cwd, '-c', 'core.editor=true', 'rebase', '--continue');
  };
  change = async () => {
    await writeFile(join(cwd, 'app.ts'), 'agent commit');
    await writeFile(join(cwd, 'shared.ts'), 'agent');
    gitIn(cwd, 'commit', '--quiet', '-am', 'agent');
    expect(() => gitIn(cwd, 'pull', '--quiet', '--rebase', upstream, 'HEAD')).toThrow();
    if (!later) await resume();
  };
  const messageId = await run('commit, then pull with rebase and a conflict');
  if (later) {
    change = resume;
    await run('resolve the conflict');
  }
  const rewound = await client.call('threads.rewind', { threadId, messageId });
  expect(await read('shared.ts')).toBe('resolved');
  expect(await read('added.ts')).toBe('new');
  if (later) {
    // A turn that ends inside a rebase sees half of it: the agent's commit, replayed by Git, is refused rather than guessed.
    expect(await read('app.ts')).toBe('agent commit');
    expect(rewound.files).toEqual({ status: 'unchanged', count: 0, git: { kept: 2, refused: 2, refusedPaths: ['app.ts', 'shared.ts'] } });
    return;
  }
  expect(await read('app.ts')).toBe('initial');
  expect(rewound.files).toEqual({ status: 'restored', count: 1, git: { kept: 2, refused: 1, refusedPaths: ['shared.ts'] } });
});

test('a reset that discards an uncommitted edit is undone: the edit comes back, the commits it reset to stay', async () => {
  await writeFile(join(cwd, 'app.ts'), 'local');
  change = async () => {
    gitIn(cwd, 'fetch', '--quiet', upstream, 'HEAD');
    gitIn(cwd, 'reset', '--quiet', '--hard', 'FETCH_HEAD');
  };
  const rewound = await client.call('threads.rewind', { threadId, messageId: await run('hard reset onto upstream') });
  expect(await read('app.ts')).toBe('local');
  expect(await read('shared.ts')).toBe('v2');
  // The working tree differs from the new HEAD by the edit made before the turn only, never by a reverse of Git's move.
  expect(gitIn(cwd, 'diff', '--name-only', 'HEAD')).toBe('app.ts');
  expect(rewound.files).toEqual({ status: 'restored', count: 1, git: { kept: 3, refused: 0, refusedPaths: [] } });
});

test('a new branch on the same commit moves nothing and keeps the rewind', async () => {
  change = async () => {
    gitIn(cwd, 'switch', '--quiet', '-c', 'topic');
    await writeFile(join(cwd, 'app.ts'), 'agent');
  };
  const rewound = await client.call('threads.rewind', { threadId, messageId: await run('new branch, then edit') });
  expect(await read('app.ts')).toBe('initial');
  expect(rewound.files).toEqual({ status: 'restored', count: 1 });
});

test('revoked Git authority leaves the turn complete and its file rewind unavailable', async () => {
  const protection = h.core.procs.protection;
  change = async () => {
    await writeFile(join(cwd, 'app.ts'), 'agent');
    const checkout = await realpath(cwd);
    // Windows can still report checkpoint Git processes after the last Git read returns.
    await h.core.procs.waitForExit(threadId, undefined, { native: true });
    expect(await thrown(protection.install(threadId, {
      scope: { kind: 'letter', id: 'letter', associationId: 'association', grantRevision: 1 },
      checkout, credentialPaths: [], expiresAt: Date.now() + 60_000,
    }, () => { throw new Error('test authority was revoked'); }))).toThrow('test authority was revoked');
  };
  const messageId = await run('edit before authority is revoked');
  await protection.release(threadId);
  const rewound = await client.call('threads.rewind', { threadId, messageId });
  expect(rewound.files).toEqual({ status: 'unavailable', count: 0, reason: 'execution.scope: captured authority was revoked' });
  expect(await read('app.ts')).toBe('agent');
});

test('without a reflog to tell them apart, a commit of the turn counts as Git\'s and stays', async () => {
  gitIn(cwd, 'config', 'core.logAllRefUpdates', 'false');
  await rm(join(cwd, '.git', 'logs'), { recursive: true });
  change = async () => {
    await writeFile(join(cwd, 'app.ts'), 'agent commit');
    gitIn(cwd, 'commit', '--quiet', '-am', 'agent');
    await writeFile(join(cwd, 'app.ts'), 'agent commit, then edited');
  };
  const messageId = await run('commit without a reflog');
  const rewound = await client.call('threads.rewind', { threadId, messageId });
  expect(rewound.files).toEqual({ status: 'unchanged', count: 0, git: { kept: 0, refused: 1, refusedPaths: ['app.ts'] } });
  expect(await read('app.ts')).toBe('agent commit, then edited');
});

test('a rebase on a detached HEAD, which writes no finish entry, ends before the agent\'s next commit', async () => {
  gitIn(cwd, 'checkout', '--quiet', '--detach');
  change = async () => {
    gitIn(cwd, 'fetch', '--quiet', upstream, 'HEAD');
    gitIn(cwd, 'rebase', '--quiet', 'FETCH_HEAD');
    await writeFile(join(cwd, 'app.ts'), 'agent commit');
    gitIn(cwd, 'commit', '--quiet', '-am', 'agent');
  };
  const rewound = await client.call('threads.rewind', { threadId, messageId: await run('detached rebase, then commit') });
  expect(await read('shared.ts')).toBe('v2');
  expect(await read('app.ts')).toBe('initial');
  expect(rewound.files).toEqual({ status: 'restored', count: 1, git: { kept: 3, refused: 0, refusedPaths: [] } });
});

test('a picked commit whose subject reads like a rebase marker opens no rebase run', async () => {
  gitIn(upstream, 'commit', '--quiet', '--amend', '-m', 'Service (start): log state');
  change = async () => {
    gitIn(cwd, 'fetch', '--quiet', upstream, 'HEAD');
    gitIn(cwd, 'cherry-pick', 'FETCH_HEAD');
    await writeFile(join(cwd, 'app.ts'), 'agent commit');
    gitIn(cwd, 'commit', '--quiet', '-am', 'agent');
  };
  const rewound = await client.call('threads.rewind', { threadId, messageId: await run('cherry-pick, then commit') });
  expect(await read('shared.ts')).toBe('v2');
  expect(await read('app.ts')).toBe('initial');
  expect(rewound.files).toEqual({ status: 'restored', count: 1, git: { kept: 3, refused: 0, refusedPaths: [] } });
});

test('a repository made during the turn whose .git is broken at its end is not read as no repository', async () => {
  await rm(join(cwd, '.git'), { recursive: true });
  for (const name of ['app.ts', 'shared.ts', 'gone.ts']) await rm(join(cwd, name));
  change = async () => {
    gitIn(cwd, 'init', '--quiet');
    gitIn(cwd, 'pull', '--quiet', '--ff-only', upstream, 'HEAD');
    await rm(join(cwd, '.git'), { recursive: true });
    await writeFile(join(cwd, '.git'), `gitdir: ${join(h.dataDir, 'missing')}\n`);
  };
  const rewound = await client.call('threads.rewind', { threadId, messageId: await run('first pull, then a broken .git') });
  expect(rewound.files?.status).toBe('unavailable');
  expect(await read('shared.ts')).toBe('v2');
});

test.skipIf(process.platform === 'win32')('reading the stash runs no signature program of the repository\'s', async () => {
  const marker = join(h.dataDir, 'gpg-ran');
  const program = join(h.dataDir, 'fake-gpg');
  await writeFile(program, `#!/bin/sh\ntouch '${marker}'\n`, { mode: 0o755 });
  await writeFile(join(cwd, 'app.ts'), 'stashed');
  gitIn(cwd, 'stash', 'push', '--quiet');
  const stashed = gitIn(cwd, 'cat-file', 'commit', 'refs/stash');
  const signed = stashed.replace(/^(committer .*)$/m, '$1\ngpgsig -----BEGIN PGP SIGNATURE-----\n \n iQEz\n -----END PGP SIGNATURE-----');
  const object = join(h.dataDir, 'signed-stash');
  await writeFile(object, `${signed}\n`);
  gitIn(cwd, 'update-ref', '-m', 'signed', 'refs/stash', gitIn(cwd, 'hash-object', '-w', '-t', 'commit', object));
  gitIn(cwd, 'config', 'log.showSignature', 'true');
  gitIn(cwd, 'config', 'gpg.program', program);
  change = async () => { await writeFile(join(cwd, 'notes.md'), 'agent'); };
  await client.call('threads.rewind', { threadId, messageId: await run('a plain turn') });
  expect(await Bun.file(marker).exists()).toBe(false);
});

test('in a project inside a repository, a pull that changes an ignore file above it keeps the files it surfaced', async () => {
  await mkdir(join(cwd, 'sub'));
  await writeFile(join(cwd, 'sub', 'app.ts'), 'initial');
  await writeFile(join(cwd, '.gitignore'), '*.env\n');
  gitIn(cwd, 'add', '.');
  gitIn(cwd, 'commit', '--quiet', '-m', 'sub project, ignore env files');
  gitIn(upstream, 'pull', '--quiet', '--rebase', cwd, 'HEAD');
  await writeFile(join(upstream, '.gitignore'), '*.log\n');
  gitIn(upstream, 'commit', '--quiet', '-am', 'stop ignoring env files');
  await writeFile(join(cwd, 'sub', 'local.env'), 'secret');
  const project = await client.call('projects.add', { path: join(cwd, 'sub'), name: 'sub' });
  const account = (await client.call('accounts.list', {})).find(account => account.providerId === 'echo')!;
  threadId = (await client.call('threads.create', { projectId: project.id, providerId: 'echo', accountId: account.id })).id;
  change = async () => {
    gitIn(cwd, 'pull', '--quiet', '--ff-only', upstream, 'HEAD');
    await writeFile(join(cwd, 'sub', 'app.ts'), 'agent');
  };
  const rewound = await client.call('threads.rewind', { threadId, messageId: await run('pull new ignore rules above, then edit') });
  expect(await read('sub/local.env')).toBe('secret');
  expect(await read('sub/app.ts')).toBe('initial');
  expect(rewound.files).toEqual({ status: 'restored', count: 1, git: { kept: 0, refused: 1, refusedPaths: ['local.env'] } });
});

for (const twice of [false, true]) {
  test(`a stash entry older than the ones a head keeps, popped during the turn, leaves the turn without a file rewind${twice ? ', when the oldest kept entry is also on top' : ''}`, async () => {
    await writeFile(join(cwd, 'scratch.ts'), 'draft');
    gitIn(cwd, 'stash', 'push', '--quiet', '--include-untracked');
    for (let index = 0; index < (twice ? 63 : 64); index += 1) {
      await writeFile(join(cwd, 'app.ts'), `stash ${index}`);
      gitIn(cwd, 'stash', 'push', '--quiet');
    }
    // The same commit stored again on top: stash@{0} and stash@{63} are one entry, stash@{64} the draft.
    if (twice) gitIn(cwd, 'stash', 'store', '--quiet', '-m', 'again', gitIn(cwd, 'rev-parse', 'stash@{62}'));
    change = async () => {
      gitIn(cwd, 'stash', 'pop', '--quiet', 'stash@{64}');
      await writeFile(join(cwd, 'notes.md'), 'agent');
    };
    const rewound = await client.call('threads.rewind', { threadId, messageId: await run('pop the oldest of 65 stashes') });
    expect(rewound.files?.status).toBe('unavailable');
    expect(await read('scratch.ts')).toBe('draft');
  });
}

test('two stash entries on the same commit, one popped during the turn, keep what it brought back', async () => {
  await writeFile(join(cwd, 'app.ts'), 'stashed');
  gitIn(cwd, 'stash', 'push', '--quiet');
  await writeFile(join(cwd, 'shared.ts'), 'other');
  gitIn(cwd, 'stash', 'push', '--quiet');
  // Git stores no entry equal to the top one: the same commit goes back on top of another, as stash@{0} and stash@{2}.
  gitIn(cwd, 'stash', 'store', '--quiet', '-m', 'again', gitIn(cwd, 'rev-parse', 'stash@{1}'));
  change = async () => {
    gitIn(cwd, 'stash', 'pop', '--quiet');
    await writeFile(join(cwd, 'notes.md'), 'agent');
  };
  const rewound = await client.call('threads.rewind', { threadId, messageId: await run('pop one of two equal stashes') });
  expect(await read('app.ts')).toBe('stashed');
  expect(await exists('notes.md')).toBe(false);
  expect(rewound.files).toEqual({ status: 'restored', count: 1, git: { kept: 0, refused: 1, refusedPaths: ['app.ts'] } });
});

for (const [how, always, stops] of [['fails at the start', false, false], ['fails at the start and at the end', true, false], ['never answers, at the start and at the end', true, true]] as const) {
  test(`a stash list that ${how} leaves a pop during the turn without a file rewind`, async () => {
    await writeFile(join(cwd, 'app.ts'), 'stashed');
    gitIn(cwd, 'stash', 'push', '--quiet');
    const procs = h.core.procs;
    const spawn = procs.spawn;
    let failing = true;
    procs.spawn = ((scope, command, args, options) => {
      if (failing && command === 'git' && args.includes('stash') && args.includes('list')) {
        failing = always;
        // A read that times out rejects rather than exiting.
        if (stops) throw new Error('injected: git stash list timed out');
        // A list that fails even with no stash left, which `stash list --bogus` would not.
        return spawn.call(procs, scope, command, args.map(arg => arg === 'list' ? 'no-such-command' : arg), options);
      }
      return spawn.call(procs, scope, command, args, options);
    }) as typeof spawn;
    change = async () => {
      gitIn(cwd, 'stash', 'pop', '--quiet');
      await writeFile(join(cwd, 'notes.md'), 'agent');
    };
    let messageId: string;
    try { messageId = await run('the stash list fails, then a pop'); } finally { procs.spawn = spawn; }
    const rewound = await client.call('threads.rewind', { threadId, messageId });
    expect(rewound.files?.status).toBe('unavailable');
    expect(await read('app.ts')).toBe('stashed');
  });
}

test('HEAD unreadable at the start, then a stash list that fails at the end, leaves a pop during the turn without a file rewind', async () => {
  await writeFile(join(cwd, 'scratch.ts'), 'draft');
  gitIn(cwd, 'stash', 'push', '--quiet', '--include-untracked');
  const procs = h.core.procs;
  const spawn = procs.spawn;
  let phase: 'head' | 'stash' = 'head';
  procs.spawn = ((scope, command, args, options) => {
    if (command === 'git' && phase === 'head' && args.includes('--show-ref-format')) throw new Error('injected: HEAD timed out');
    if (command === 'git' && phase === 'stash' && args.includes('stash') && args.includes('list')) throw new Error('injected: git stash list timed out');
    return spawn.call(procs, scope, command, args, options);
  }) as typeof spawn;
  change = async () => {
    phase = 'stash';
    gitIn(cwd, 'stash', 'pop', '--quiet');
    await writeFile(join(cwd, 'notes.md'), 'agent');
  };
  let messageId: string;
  try { messageId = await run('HEAD fails, then a pop, then the stash list fails'); } finally { procs.spawn = spawn; }
  const rewound = await client.call('threads.rewind', { threadId, messageId });
  expect(rewound.files?.status).toBe('unavailable');
  expect(await read('scratch.ts')).toBe('draft');
});

for (const [where, below] of [['on top of the other', true], ['where it was', false]] as const) {
  test(`a stash entry popped and stored again ${where} keeps what the pop brought back`, async () => {
    await writeFile(join(cwd, 'app.ts'), 'stashed');
    gitIn(cwd, 'stash', 'push', '--quiet');
    if (below) {
      await writeFile(join(cwd, 'shared.ts'), 'other');
      gitIn(cwd, 'stash', 'push', '--quiet');
    }
    const entry = below ? 'stash@{1}' : 'stash@{0}';
    const popped = gitIn(cwd, 'rev-parse', entry);
    change = async () => {
      gitIn(cwd, 'stash', 'pop', '--quiet', entry);
      gitIn(cwd, 'stash', 'store', '--quiet', '-m', 'kept for later', popped);
      await writeFile(join(cwd, 'notes.md'), 'agent');
    };
    const rewound = await client.call('threads.rewind', { threadId, messageId: await run('pop a stash, store it again') });
    expect(await read('app.ts')).toBe('stashed');
    expect(await exists('notes.md')).toBe(false);
    expect(rewound.files).toEqual({ status: 'restored', count: 1, git: { kept: 0, refused: 1, refusedPaths: ['app.ts'] } });
  });
}

// A turn that spawns 63 Git commits outlasts the usual wait on a busy Windows runner, where each spawn is slow.
for (const [many, moves, timeoutMs] of [
  ['63 empty commits', () => { for (let index = 0; index < 63; index += 1) gitIn(cwd, 'commit', '--quiet', '--allow-empty', '-m', `empty ${index}`); }, 30_000],
  ['a commit whose subject outgrows the reflog read', async () => {
    const message = join(h.dataDir, 'long-subject');
    await writeFile(message, `${'x'.repeat(4 * 1024 * 1024 + 1)}\n`);
    gitIn(cwd, 'commit', '--quiet', '--allow-empty', '-F', message);
  }, undefined],
] as const) {
  test(`a pull taken back by a mixed reset, then ${many}, leaves the turn without a file rewind`, async () => {
    const base = gitIn(cwd, 'rev-parse', 'HEAD');
    change = async () => {
      gitIn(cwd, 'pull', '--quiet', '--ff-only', upstream, 'HEAD');
      gitIn(cwd, 'reset', '--quiet', '--mixed', base);
      await moves();
    };
    const rewound = await client.call('threads.rewind', { threadId, messageId: await run('pull, reset, then commits', timeoutMs) });
    expect(rewound.files?.status).toBe('unavailable');
    expect(await read('shared.ts')).toBe('v2');
    expect(await read('added.ts')).toBe('new');
  });
}

test('a repository made and pulled into while the end\'s files are read, in a folder outside any, leaves the turn without a file rewind', async () => {
  await rm(join(cwd, '.git'), { recursive: true });
  for (const name of ['app.ts', 'shared.ts', 'gone.ts']) await rm(join(cwd, name));
  const procs = h.core.procs;
  const spawn = procs.spawn;
  let armed = false;
  procs.spawn = ((scope, command, args, options) => {
    if (armed && command === 'git' && args.includes('ls-files')) {
      armed = false;
      gitIn(cwd, 'init', '--quiet');
      gitIn(cwd, 'pull', '--quiet', '--ff-only', upstream, 'HEAD');
    }
    return spawn.call(procs, scope, command, args, options);
  }) as typeof spawn;
  change = async () => {
    await writeFile(join(cwd, 'notes.md'), 'agent');
    armed = true;
  };
  let messageId: string;
  try { messageId = await run('a clone lands in the background'); } finally { procs.spawn = spawn; }
  const rewound = await client.call('threads.rewind', { threadId, messageId });
  expect(rewound.files?.status).toBe('unavailable');
  expect(await read('shared.ts')).toBe('v2');
  expect(await read('added.ts')).toBe('new');
});

test('in a project whose folder name begins with a space, a pull inside it is kept', async () => {
  await mkdir(join(cwd, ' projet'));
  await writeFile(join(cwd, ' projet', 'app.ts'), 'initial');
  gitIn(cwd, 'add', '.');
  gitIn(cwd, 'commit', '--quiet', '-m', 'project with a leading space');
  gitIn(upstream, 'pull', '--quiet', '--rebase', cwd, 'HEAD');
  await writeFile(join(upstream, ' projet', 'app.ts'), 'v2');
  gitIn(upstream, 'commit', '--quiet', '-am', 'change inside the project');
  const project = await client.call('projects.add', { path: join(cwd, ' projet'), name: 'projet' });
  const account = (await client.call('accounts.list', {})).find(account => account.providerId === 'echo')!;
  threadId = (await client.call('threads.create', { projectId: project.id, providerId: 'echo', accountId: account.id })).id;
  change = async () => {
    gitIn(cwd, 'pull', '--quiet', '--ff-only', upstream, 'HEAD');
    await writeFile(join(cwd, ' projet', 'notes.md'), 'agent');
  };
  const rewound = await client.call('threads.rewind', { threadId, messageId: await run('pull, then write notes') });
  expect(await read(' projet/app.ts')).toBe('v2');
  expect(await exists(' projet/notes.md')).toBe(false);
  expect(rewound.files).toEqual({ status: 'restored', count: 1, git: { kept: 1, refused: 0, refusedPaths: [] } });
});

test('a Git operation that lands while the turn\'s last files are read leaves the turn without a file rewind', async () => {
  const procs = h.core.procs;
  const spawn = procs.spawn;
  let armed = false;
  procs.spawn = ((scope, command, args, options) => {
    // A pull the agent left running in the background finishes between the end's reads of HEAD and of the files.
    if (armed && command === 'git' && args.includes('ls-files')) {
      armed = false;
      gitIn(cwd, 'pull', '--quiet', '--ff-only', upstream, 'HEAD');
    }
    return spawn.call(procs, scope, command, args, options);
  }) as typeof spawn;
  change = async () => {
    await writeFile(join(cwd, 'app.ts'), 'agent');
    armed = true;
  };
  let messageId: string;
  try { messageId = await run('edit while a pull runs in the background'); } finally { procs.spawn = spawn; }
  const rewound = await client.call('threads.rewind', { threadId, messageId });
  expect(rewound.files?.status).toBe('unavailable');
  expect(await read('shared.ts')).toBe('v2');
  expect(await read('added.ts')).toBe('new');
});
