import { existsSync, mkdirSync, readFileSync, writeFileSync } from 'node:fs';
import { join } from 'node:path';
import { expect, spyOn } from 'bun:test';
import type { OsProfile, ProviderDescriptor, RpcEvents } from '@boite/contracts';
import type { CoreClient } from '../src/client.ts';
import { setThreadViewed } from '../src/drivers/index.ts';
import type { SpawnedChild } from '../src/procs.ts';
import { startTurn, type TestCore } from './harness.ts';

/** Deliver the captured child's final stderr after exit, before its delayed close. */
export function delayStderrAfterExit(child: SpawnedChild, ms: number, holdClose = false): () => void {
  const stderrEmit = child.stderr.emit.bind(child.stderr), childEmit = child.emit.bind(child);
  const held: unknown[][] = [];
  let close: unknown[] | undefined, timer: ReturnType<typeof setTimeout> | undefined;
  let closeReady = false;
  const drain = (releaseClose = true): void => {
    for (const args of held.splice(0)) stderrEmit('data', ...args);
    closeReady ||= releaseClose;
    if (closeReady && close) { const args = close; close = undefined; childEmit('close', ...args); }
  };
  child.stderr.emit = (name: string | symbol, ...args: unknown[]) => {
    if (name !== 'data') return stderrEmit(name, ...args);
    held.push(args);
    return true;
  };
  child.emit = (name: string | symbol, ...args: unknown[]) => {
    if (name === 'close' && !closeReady) { close = args; return true; }
    const emitted = childEmit(name, ...args);
    if (name === 'exit') timer = setTimeout(() => drain(!holdClose), ms);
    return emitted;
  };
  return () => {
    clearTimeout(timer);
    child.stderr.emit = stderrEmit;
    child.emit = childEmit;
    drain();
  };
}

/** Only launch/filesystem plumbing; each test authors its own descriptor data. */
export function writeScriptedProvider(dataDir: string, script: string, descriptor: Omit<ProviderDescriptor, 'profiles'>): void {
  const profile: OsProfile = {
    detect: {},
    executable: [{ kind: 'path', value: 'bun' }],
    launch: { args: [script] },
    isolation: {},
  };
  const dir = join(dataDir, 'providers');
  mkdirSync(dir, { recursive: true });
  writeFileSync(
    join(dir, `${descriptor.id}.json`),
    JSON.stringify({
      ...descriptor,
      profiles: { windows: profile, linux: profile, macos: profile },
    }),
    'utf8',
  );
}

export function readScriptedLog(path: string): string {
  return existsSync(path) ? readFileSync(path, 'utf8') : '';
}

export function countLogLines(text: string, line: string): number {
  return text
    .split('\n')
    .filter(entry => entry === line).length;
}

export function countProcesses(
  client: CoreClient,
  threadId: string,
): { started: RpcEvents['process.started'][]; exited: RpcEvents['process.exited'][] } {
  const started: RpcEvents['process.started'][] = [];
  const exited: RpcEvents['process.exited'][] = [];
  client.on('process.started', (record) => {
    if (record.threadId === threadId) started.push(record);
  });
  client.on('process.exited', (record) => {
    if (record.threadId === threadId) exited.push(record);
  });
  return { started, exited };
}

/** Drive a real fixture process exit and observe the notice and recovery over RPC. */
export async function expectBackgroundRecovery(client: CoreClient, threadId: string, names: string[], prompt = '[background-work]'): Promise<void> {
  await client.call('threads.subscribe', { threadId });
  const processes = countProcesses(client, threadId);
  expect((await (await startTurn(client, threadId, prompt)).finished).status).toBe('done');
  expect(processes.started).toHaveLength(1);
  const notice = client.next('message.started', message => message.threadId === threadId && message.role === 'system'
    && message.parts.some(part => part.type === 'text' && part.text.includes('did not finish')), 4_000);
  const wake = client.next('turn.finished', turn => turn.threadId === threadId && turn.execution?.backgroundRecovery === true, 6_000);
  void wake.catch(() => undefined);
  process.kill(processes.started[0]!.pid, 'SIGKILL');
  expect((await notice).parts).toEqual([expect.objectContaining({
    type: 'text', text: `Background work did not finish before the agent process exited: ${names.map(name => JSON.stringify(name)).join(', ')}.`,
  })]);
  const recovered = await wake;
  expect(recovered.status).toBe('done');
  const { messages } = await client.call('threads.get', { threadId });
  expect(messages.filter(message => message.role === 'system' &&
    message.parts.some(part => part.type === 'text' && part.text.startsWith('Background work did not finish')))).toHaveLength(1);
  const reply = messages.filter(message => message.turnId === recovered.id && message.role === 'assistant');
  for (const name of names) expect(JSON.stringify(reply)).toContain(name);
}

/**
 * Hold the stdout chunk carrying `marker` (the turn's final result) and kill the agent. Its exit reaches the driver
 * first, then that chunk; the pipes' close waits for the returned call, as when a CLI ends right after its last
 * frame and a tool it started still holds the pipes.
 */
function holdFinalResultUntilExit(child: SpawnedChild, marker: string): () => void {
  const outEmit = child.stdout.emit.bind(child.stdout), childEmit = child.emit.bind(child);
  const held: [string | symbol, unknown[]][] = [];
  const closes = (event: string | symbol): boolean => event === 'end' || event === 'close';
  let state: 'reading' | 'holding' | 'exited' | 'closed' = 'reading', close: unknown[] | undefined;
  const release = (): void => {
    for (const [event, values] of held.filter(([event]) => state === 'closed' || !closes(event))) {
      held.splice(held.findIndex(entry => entry[1] === values), 1);
      outEmit(event, ...values);
    }
    if (state === 'closed' && close) childEmit('close', ...close);
  };
  child.stdout.emit = (name: string | symbol, ...args: unknown[]) => {
    if (state === 'reading' && !(name === 'data' && String(args[0]).includes(marker))) return outEmit(name, ...args);
    if (state === 'closed' || (state === 'exited' && !closes(name))) return outEmit(name, ...args);
    if (state === 'reading') { state = 'holding'; process.kill(child.pid!, 'SIGKILL'); }
    held.push([name, args]);
    return true;
  };
  child.emit = (name: string | symbol, ...args: unknown[]) => {
    if (name === 'close' && state !== 'reading' && state !== 'closed') { close = args; return true; }
    const emitted = childEmit(name, ...args);
    if (name === 'exit' && state === 'holding') setTimeout(() => { state = 'exited'; release(); }, 0);
    return emitted;
  };
  return () => {
    if (state === 'closed') return;
    const exited = state === 'exited';
    state = 'closed';
    if (exited) release();
  };
}

/**
 * The agent exits after its turn's final result was written and before that result was read, with keep-warm at zero:
 * the turn ends done with that result, then the work the exit lost is reported once, even when the thread is left meanwhile.
 */
export async function expectLossAfterFinalResult(h: TestCore, client: CoreClient, threadId: string, names: string[], marker: string, prompt = '[background-work] Wrap up'): Promise<void> {
  await client.call('threads.subscribe', { threadId });
  const procs = h.core.procs;
  const spawn = procs.spawnChild.bind(procs);
  let closePipes: (() => void) | undefined;
  const intercepted = spyOn(procs, 'spawnChild').mockImplementation((...args) => {
    const child = spawn(...args);
    if (!closePipes && args[0] === threadId) closePipes = holdFinalResultUntilExit(child, marker);
    return child;
  });
  try {
    const notice = client.next('message.started', message => message.threadId === threadId && message.role === 'system'
      && message.parts.some(part => part.type === 'text' && part.text.startsWith('Background work did not finish')), 4_000);
    const wake = client.next('turn.finished', turn => turn.threadId === threadId && turn.execution?.backgroundRecovery === true, 6_000);
    void notice.catch(() => undefined);
    void wake.catch(() => undefined);
    const first = await (await startTurn(client, threadId, prompt)).finished;
    expect(first.status).toBe('done');
    // Leaving the thread expires a zero keep-warm window at once, while the exit is still being read.
    setThreadViewed(threadId, false);
    await Bun.sleep(20);
    closePipes!();
    expect((await notice).parts).toEqual([expect.objectContaining({
      type: 'text', text: `Background work did not finish before the agent process exited: ${names.map(name => JSON.stringify(name)).join(', ')}.`,
    })]);
    expect((await wake).status).toBe('done');
    const { messages } = await client.call('threads.get', { threadId });
    expect(JSON.stringify(messages.filter(message => message.turnId === first.id && message.role === 'assistant'))).toContain('Wrap up');
    expect(messages.filter(message => message.role === 'system' &&
      message.parts.some(part => part.type === 'text' && part.text.startsWith('Background work did not finish')))).toHaveLength(1);
  } finally {
    closePipes?.();
    intercepted.mockRestore();
  }
}

/**
 * Kill the idle agent and send a prompt after stdin closed and before the process exit reached
 * the driver. That prompt carries the loss once the driver sees the exit and drains its pipes.
 */
export async function expectLossInNextPrompt(h: TestCore, client: CoreClient, threadId: string, names: string[], prompt = '[background-work]'): Promise<void> {
  await client.call('threads.subscribe', { threadId });
  const procs = h.core.procs;
  const spawn = procs.spawnChild.bind(procs);
  let release: (() => void) | undefined;
  const sent = Promise.withResolvers<RpcEvents['turn.finished']>();
  const intercepted = spyOn(procs, 'spawnChild').mockImplementation((...args) => {
    const child = spawn(...args);
    if (release || args[0] !== threadId) return child;
    release = delayStderrAfterExit(child, 0);
    const emit = child.emit.bind(child);
    child.emit = ((event: string | symbol, ...values: unknown[]) => {
      if (event !== 'exit') return emit(event, ...values);
      child.stdin.emit('close');
      setTimeout(() => emit(event, ...values), 100);
      startTurn(client, threadId, 'carry on', 20_000).then(turn => sent.resolve(turn.finished), sent.reject);
      return true;
    }) as typeof child.emit;
    return child;
  });
  try {
    const processes = countProcesses(client, threadId);
    expect((await (await startTurn(client, threadId, prompt)).finished).status).toBe('done');
    expect(processes.started).toHaveLength(1);
    process.kill(processes.started[0]!.pid, 'SIGKILL');
    const next = await sent.promise;
    expect(next.status).toBe('done');
    expect(next.execution?.backgroundRecovery).toBeUndefined();
    const { messages } = await client.call('threads.get', { threadId });
    expect(messages.filter(message => message.role === 'system' && message.parts.some(part => part.type === 'text' && part.text.startsWith('Background work did not finish')))
      .map(message => message.parts)).toEqual([[expect.objectContaining({
      type: 'text', text: `Background work did not finish before the agent process exited: ${names.map(name => JSON.stringify(name)).join(', ')}.`,
    })]]);
    const reply = JSON.stringify(messages.filter(message => message.turnId === next.id && message.role === 'assistant'));
    for (const name of names) expect(reply).toContain(name);
  } finally {
    release?.();
    intercepted.mockRestore();
  }
}
