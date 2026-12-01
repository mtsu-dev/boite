import { existsSync, mkdirSync, readFileSync, writeFileSync } from 'node:fs';
import { join } from 'node:path';
import { expect } from 'bun:test';
import type { OsProfile, ProviderDescriptor, RpcEvents } from '@boite/contracts';
import type { CoreClient } from '../src/client.ts';
import type { SpawnedChild } from '../src/procs.ts';
import { startTurn } from './harness.ts';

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
