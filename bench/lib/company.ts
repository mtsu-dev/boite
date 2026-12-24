/**
 * Whoever else is at work while a core is measured, each in a thread of its own so that nothing the measuring one does is
 * counted as a wait. Its owner asks for what it waited since the last time with any message:
 *
 * - `writes`: a program that adds 4 KB to a file ten times a second and has the disk keep them;
 * - `reads`: one that reads a megabyte of a large file ten times a second, somewhere else each time;
 * - `agents`: conversations in which an agent writes all along. A wait is the time from one piece of an answer to the next.
 */
import { closeSync, fsyncSync, openSync, readSync, writeSync } from 'node:fs';
import { connect } from '../../packages/core/src/client.ts';
import type { Wait } from './steady-client.ts';

declare const self: Worker;

export type Work =
  | { work: 'writes' | 'reads'; file: string; bytes: number }
  | { work: 'agents'; url: string; token: string; threads: string[]; prompt: string };

const EVERY = 100;
const now = (): number => performance.timeOrigin + performance.now();
let waits: Wait[] = [];

function every(act: () => void): () => void {
  const beat = setInterval(() => {
    const at = now();
    act();
    waits.push({ at, ms: now() - at });
  }, EVERY);
  return () => clearInterval(beat);
}

function writes(file: string): () => void {
  const [opened, page] = [openSync(file, 'w'), Buffer.alloc(4096, 'w')];
  const end = every(() => {
    writeSync(opened, page);
    fsyncSync(opened);
  });
  return () => { end(); closeSync(opened); };
}

function reads(file: string, bytes: number): () => void {
  const [opened, piece] = [openSync(file, 'r'), Buffer.alloc(1 << 20)];
  const end = every(() => { readSync(opened, piece, 0, piece.length, Math.floor(Math.random() * (bytes / piece.length)) * piece.length); });
  return () => { end(); closeSync(opened); };
}

async function agents(url: string, token: string, threads: string[], prompt: string): Promise<() => void> {
  const client = await connect(url, token, { requestTimeoutMs: 120_000 });
  const last = new Map<string, number>();
  let goes = true;
  const say = (threadId: string): unknown => client.call('turns.start', { threadId, prompt }).catch(() => {});
  client.on('message.delta', ({ messageId }) => {
    const [at, before] = [now(), last.get(messageId)];
    if (before) waits.push({ at: before, ms: at - before });
    last.set(messageId, at);
  });
  client.on('message.part', ({ messageId }) => { last.delete(messageId); });
  client.on('turn.finished', ({ threadId }) => {
    last.clear();
    if (goes && threads.includes(threadId)) say(threadId);
  });
  for (const threadId of threads) await client.call('threads.subscribe', { threadId });
  threads.forEach(say);
  return () => { goes = false; client.close(); };
}

self.onmessage = async ({ data }: MessageEvent<Work>) => {
  const end = data.work === 'agents' ? await agents(data.url, data.token, data.threads, data.prompt)
    : data.work === 'reads' ? reads(data.file, data.bytes) : writes(data.file);
  self.onmessage = ({ data: last }: MessageEvent<boolean>) => {
    if (last) end();
    self.postMessage(waits);
    waits = [];
  };
  self.postMessage([]);
};
