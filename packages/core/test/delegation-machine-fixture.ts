import { expect } from 'bun:test';
import { mkdirSync } from 'node:fs';
import { basename, join } from 'node:path';
import type { DelegatedAgent } from '@boite/contracts';
import { runCli } from '../src/cli.ts';
import { setDriver } from '../src/drivers/index.ts';
import type { TurnContext, TurnResult } from '../src/drivers/types.ts';
import { echoThread, startTestCore, waitFor, type TestCore } from './harness.ts';

/** What the delegation-machine tests share: two machines of one group and a driver that holds its turns. */

export const cores: TestCore[] = [];
export const restores: (() => void)[] = [];
/** Stops the cores of a test, then puts back what it replaced: each file runs it after each test. */
export async function stopMachines(): Promise<void> { for (const h of cores.splice(0)) await h.stop(); for (const restore of restores.splice(0)) restore(); }

// Let the original failure settle on slow runners before the quota window ends.
export const REMOTE_QUOTA_RESET_MS = 1_500;

/** An echo driver that records every prompt and answers with its folder's name; a prompt with HOLD-ON waits until released or stopped, and a stopped turn ends once `stopping` settles. */
export function answering(stopping?: () => Promise<void>) {
  const prompts = new Map<string, string[]>();
  const held = new Map<string, (result?: TurnResult) => void>();
  restores.push(setDriver('echo', { protocol: 'echo', startTurn(ctx: TurnContext) {
    prompts.set(ctx.thread.id, [...(prompts.get(ctx.thread.id) ?? []), ctx.prompt]);
    const answer = () => {
      const id = ctx.emit.startMessage('assistant');
      ctx.emit.part(id, 0, { type: 'text', text: `Done in ${basename(ctx.thread.cwd)}` });
      ctx.emit.complete(id, 'complete');
    };
    const done: TurnResult = { status: 'done', sessionId: `session:${ctx.thread.id}`, usage: null };
    if (!ctx.prompt.includes('HOLD-ON')) {
      answer();
      return { done: Promise.resolve(done), stop() {} };
    }
    const finished = Promise.withResolvers<TurnResult>();
    held.set(ctx.thread.id, result => { held.delete(ctx.thread.id); answer(); finished.resolve(result ?? done); });
    const end = () => finished.resolve({ status: 'stopped', sessionId: null, usage: null });
    return { done: finished.promise, setPermissionMode: async () => true, stop() { held.delete(ctx.thread.id); if (stopping) void stopping().then(end); else end(); } };
  } }));
  const wakes = (threadId: string) => (prompts.get(threadId) ?? []).filter(prompt => prompt.includes('Boite delegation messages')).length;
  return { prompts, held, wakes };
}

/** Two machines of one group: a parent thread on `desk` in project test, a project Notes on `pc`, which lets the group start work there. */
export async function setup(allow = true) {
  const desk = await startTestCore();
  const pc = await startTestCore();
  cores.push(desk, pc);
  const owner = await desk.connect();
  const pcOwner = await pc.connect();
  await desk.core.group.create('Home');
  await pc.core.group.join((await desk.core.group.invite()).invite);
  const pcId = pc.core.coordination.card().coreId, deskId = desk.core.coordination.card().coreId;
  await waitFor(() => desk.core.group.peers().some(peer => peer.coreId === pcId) && pc.core.group.peers().some(peer => peer.coreId === deskId));
  const { threadId } = await echoThread(desk, owner, 'Family helper');
  const notesPath = join(pc.dataDir, 'notes');
  mkdirSync(notesPath, { recursive: true });
  const notes = await pcOwner.call('projects.add', { path: notesPath, name: 'Notes' });
  if (allow) await pc.core.settings.set({ groupThreads: true });
  const cli = async (args: string[], on: TestCore = desk, as = threadId) => {
    let out = '', err = '';
    const code = await runCli(args, { out: s => { out += s; }, err: s => { err += s; }, env: { BOITE_THREAD_ID: as, BOITE_CORE_URL: on.url, BOITE_AGENT_TOKEN: on.core.agents.tokenFor(as) }, cwd: on.dataDir });
    return { code, out, err };
  };
  const spawn = async (brief: string, ...rest: string[]) => {
    const started = await cli(['delegate', 'spawn', brief, '--machine', pcId.slice(0, 8), ...rest, '--json']);
    expect(started.err).toBe('');
    return JSON.parse(started.out) as DelegatedAgent;
  };
  const spawnResumingChild = async (held: ReturnType<typeof answering>['held'], prompts: ReturnType<typeof answering>['prompts']) => {
    const child = await spawn('Review the index HOLD-ON', '--project', 'notes');
    const agentId = child.thread.id;
    await waitFor(() => held.has(agentId));
    // The reset, parent confirmation and file checkpoint all precede dispatch to the driver.
    const started = pcOwner.next('turn.started', turn => turn.threadId === agentId && turn.execution?.quotaResume === true, 10_000);
    held.get(agentId)!({ status: 'error', sessionId: null, usage: null, error: 'usage limit', refusal: { kind: 'usage-limit', resetsAt: Date.now() + REMOTE_QUOTA_RESET_MS } });
    const cut = await started;
    await waitFor(() => held.has(agentId));
    expect(prompts.get(agentId)).toHaveLength(2);
    expect(pc.core.journal.listTurns(agentId)[1]?.id).toBe(cut.id);
    return { agentId, cut };
  };
  const childrenOnPc = () => pc.core.journal.listThreads().filter(thread => thread.projectId === notes.id);
  return { desk, pc, owner, pcOwner, threadId, notes, notesPath, pcId, deskId, machine: pcId.slice(0, 8), pcName: pc.core.coordination.identity().name, cli, spawn, spawnResumingChild, childrenOnPc };
}
