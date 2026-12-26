import type { AgentProfile, AgentRecord, Thread } from '../../packages/contracts/src/index.ts';
import { seedKinds } from './kinds.ts';

export const HISTORY = 'latency-history';
export const PICTURES = 'latency-pictures';
export const POOL_SIZE = 32;
export const MOCHI = 'Latency Mochi';
export const SIZES = [100, 1000, 5000];

interface LatencyContext {
  threads: Map<string, Thread>;
  thread(id: string): Thread;
  agents: { seedAgent(profile: Omit<AgentProfile, keyof AgentRecord>, at: number): { threadId: string } };
}

function fillHistory(thread: Thread, count: number, samples: Thread): void {
  const start = Date.now() - 86_400_000;
  thread.turns = Array.from({ length: count / 2 }, (_, index) => {
    const at = start + index * 5000;
    return {
      id: `turn-${thread.id}-${index}`, threadId: thread.id, status: 'done',
      queuedAt: at, startedAt: at, finishedAt: at + 3000, error: null, usage: null,
    };
  });
  thread.messages = Array.from({ length: count }, (_, index) => {
    const sample = samples.messages[index % samples.messages.length]!;
    return {
      ...sample,
      id: `m-${thread.id}-${index}`,
      threadId: thread.id,
      turnId: thread.turns[Math.floor(index / 2)]!.id,
      createdAt: start + index * 2500,
    };
  });
}

/** A screenshot's weight in a PNG: shapes and grain, no two alike. */
function picture(seed: number): string {
  const canvas = Object.assign(document.createElement('canvas'), { width: 1440, height: 900 }), draw = canvas.getContext('2d')!;
  for (let at = 0; at < 9000; at++) {
    draw.fillStyle = `hsl(${(at * 37 + seed * 90) % 360} 40% ${20 + (at * 7) % 60}%)`;
    draw.fillRect((at * 193) % 1440, (at * 71) % 900, 40, 12);
  }
  return canvas.toDataURL('image/png').split(',')[1]!;
}

/** The last prompt of the conversation carries three pictures, as screenshots pasted with a question. */
function withPictures(thread: Thread): Thread {
  const at = thread.messages.findLastIndex(message => message.role === 'user'), prompt = thread.messages[at]!;
  thread.messages[at] = { ...prompt, parts: [...prompt.parts, ...[1, 2, 3].map(seed => ({ type: 'image' as const, mimeType: 'image/png' as const, data: picture(seed), alt: `Screen ${seed}` }))] };
  return thread;
}

/** Runs only in the benchmark bundle, before any client replies or events. */
export function seedLatency(ctx: LatencyContext, makeSample: () => Thread, idle: (count: number) => void): void {
  const params = new URLSearchParams(location.search);
  // `list=7000` fills the list with that many resting conversations.
  idle(Number(params.get('list') ?? 0));
  const count = Number(params.get('latency'));
  if (!SIZES.includes(count)) return;
  // Pinned: a card folds its quiet conversations away, and these are pressed.
  for (const id of ['t-trace', 't-descriptors', 't-heavy', 't-council', 't-long-run']) {
    const thread = ctx.threads.get(id);
    if (thread) thread.pinned = true;
  }
  const samples = makeSample();
  const history = {
    ...samples, id: HISTORY, title: 'Latency history', pinned: true,
    sessionId: 'latency-history-session', updatedAt: Date.now() - 1000,
  };
  fillHistory(history, count, samples);
  ctx.threads.set(history.id, history);
  seedKinds(ctx.threads, samples);
  if (params.has('pictures')) {
    const pictures = { ...samples, id: PICTURES, title: 'Latency pictures', pinned: true, sessionId: 'latency-pictures-session', updatedAt: Date.now() - 2000 };
    fillHistory(pictures, 2, samples);
    ctx.threads.set(pictures.id, withPictures(pictures));
  }
  if (params.has('typing')) idle(POOL_SIZE - Number(params.get('working') ?? 0));
  if (!params.has('mochi')) return;
  const agent = ctx.agents.seedAgent({
    name: MOCHI, domain: 'Release review', instructions: 'Review the test results.', avatar: '',
    selection: { providerId: 'echo', accountId: 'a-echo', model: null, effort: null, permissionMode: 'default' },
    status: 'active', projectIds: ['p-boite'],
  }, Date.now() - 86_400_000);
  fillHistory(ctx.thread(agent.threadId), count, samples);
}
