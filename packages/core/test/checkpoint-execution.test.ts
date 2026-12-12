import {expect, spyOn, test} from 'bun:test';
import {mkdirSync, realpathSync, writeFileSync} from 'node:fs';
import {join} from 'node:path';
import {Bus} from '../src/bus.ts';
import type {Core} from '../src/core.ts';
import {git} from '../src/git/read.ts';
import {ProcRegistry} from '../src/procs.ts';
import {createPosixPlatform} from '../src/platform/posix.ts';
import {overlap, snapshot} from '../src/threads/checkpoint-files.ts';
import {STOP_DEADLINE} from '../src/threads/turn-attempts.ts';
import {echoThread, startTestCore, waitFor} from './harness.ts';
import {thrown} from './settle.ts';

test.each(['begin', 'end'] as const)('Stop frees the scheduler even while checkpoint %s is blocked', async phase => {
  const h = await startTestCore();
  const entered = Promise.withResolvers<void>(), release = Promise.withResolvers<void>();
  const held = spyOn(h.core.threads.codeCheckpoints, phase).mockImplementation(() => {
    entered.resolve();
    return release.promise;
  });
  const grace = STOP_DEADLINE.forceMs;
  STOP_DEADLINE.forceMs = 40;
  try {
    const owner = await h.connect();
    const { threadId } = await echoThread(h, owner);
    const turn = await owner.call('turns.start', { threadId, prompt: '[sleep:60000]' });
    await (phase === 'begin' ? entered.promise : waitFor(() => h.core.threads.runner.handles.has(threadId)));
    expect(await owner.call('turns.stop', { threadId })).toEqual({ stopped: true });
    await entered.promise;
    await waitFor(() => h.core.scheduler.stopTarget(threadId) === undefined, 800);
    expect(h.core.journal.getTurn(turn.id)?.status).toBe('stopped');
  } finally {
    STOP_DEADLINE.forceMs = grace;
    release.resolve();
    held.mockRestore();
    await h.stop();
  }
});

test.each(['snapshot', 'overlap'] as const)('protected checkpoint %s keeps provider control alive and honors Git exclusions', async operation => {
  const h = await startTestCore();
  const root = join(realpathSync(h.dataDir), 'project'); mkdirSync(root);
  mkdirSync(join(root, 'sub'));
  writeFileSync(join(root, '.gitignore'), 'ignored.txt\n');
  writeFileSync(join(root, 'ignored.txt'), 'ignored');
  writeFileSync(join(root, 'sub', 'ordinary.txt'), 'checkpoint');
  const init = Bun.spawn(['git', 'init', '-q', root], {stdout: 'ignore', stderr: 'pipe', windowsHide: true});
  expect(await init.exited).toBe(0);
  let toolLaunches = 0;
  const procs = new ProcRegistry(h.core.journal, new Bus(), {...createPosixPlatform('linux', null),
    protectedExecution: {available: () => true, open: async () => ({
      launch() {toolLaunches++; throw new Error('execution.command: Git is not a captured model tool');},
      flush() {}, close() {},
    })},
  });
  const core = {dataDir: h.core.dataDir, procs, sharedAccess: h.core.sharedAccess, threads: h.core.threads} as Core;
  const id = 'checkpoint';
  try {
    await procs.protection.install(id, {scope: {kind: 'letter', id: 'letter', associationId: 'shared', grantRevision: 1},
      checkout: root, credentialPaths: [], executables: [], expiresAt: Date.now() + 60000}, () => {});
    const control = procs.protection.control(id);
    procs.spawn(control, process.execPath, ['-e', 'setInterval(()=>{},1000)']);
    if (operation === 'snapshot') {
      const saved = await snapshot(core, id, root, join(h.dataDir, 'objects'));
      expect(Object.keys(saved).sort()).toEqual(['.gitignore', 'sub/ordinary.txt']);
    } else expect(await overlap(core, id, root, join(root, 'sub'))).toBe(true);
    expect(toolLaunches).toBe(0);
    expect(() => procs.protection.assert(id)).not.toThrow();
    expect(procs.liveCount(control)).toBe(1);
  } finally {await procs.close(); await h.stop();}
}, 15000);

test('aborting checkpoint begin or a git read before spawn launches no git process', async () => {
  const h = await startTestCore();
  const spawn = spyOn(h.core.procs, 'spawn');
  try {
    const owner = await h.connect();
    const { threadId } = await echoThread(h, owner);
    const thread = h.core.journal.getThread(threadId)!;
    const beginAbort = new AbortController();
    const originalWalk = h.core.journal.walkTurnMessages.bind(h.core.journal);
    const walk = spyOn(h.core.journal, 'walkTurnMessages').mockImplementation((...args) => {
      // Abort after workspaceRoot resolves, right before #capture awaits #pruned and launches git reads.
      beginAbort.abort(new Error('stopped'));
      return originalWalk(...args);
    });
    try {
      await h.core.threads.codeCheckpoints.begin(thread, 'turn_aborted_begin', beginAbort.signal);
    } finally { walk.mockRestore(); }
    expect(spawn).not.toHaveBeenCalled();

    const gitAbort = new AbortController();
    const pending = git(h.core, threadId, thread.cwd, ['rev-parse', 'HEAD'], 5000, 'reading the changes', gitAbort.signal);
    // Abort synchronously while inReadSlot is suspended awaiting readSlot().
    gitAbort.abort(new Error('stopped'));
    expect(await thrown(pending)).toThrow('stopped');
    expect(spawn).not.toHaveBeenCalled();
  } finally {
    spawn.mockRestore();
    await h.stop();
  }
}, 15000);
