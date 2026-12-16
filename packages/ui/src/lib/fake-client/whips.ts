/**
 * The Whip's tally on the fake core (packages/core/src/whips.ts): a seeded
 * month of cracks on the seeded conversations, derived from the calendar day so
 * a reload draws the same page, then every crack this session records.
 */
import { deviceBound, RpcErrorCode, WHIP_RANKING, type ThreadId, type WhipModelCount, type WhipStats, type WhipThreadCount } from '@boite/contracts';
import { RpcFailure } from '../client';
import type { FakeContext, FakeMethods } from './context';

interface Crack {
  at: number;
  threadId: ThreadId | null;
  title: string | null;
  projectId: string | null;
  providerId: string | null;
  model: string | null;
}

const DAY = 86_400_000;
const recorded = new WeakMap<FakeContext, Crack[]>();

/** A number from 0 to 1 for a seed, the same on every reload. */
function noise(seed: number): number {
  const x = Math.sin(seed * 12.9898) * 43_758.5453;
  return x - Math.floor(x);
}

/**
 * The models the usage demo runs (`fake-usage.ts`), one per seeded
 * conversation, so the models ranking has several entries; the cracks of this
 * session take the conversation's own.
 */
const ROUTES: readonly { providerId: string; model: string | null }[] = [
  { providerId: 'claude', model: 'claude-opus-5-5' },
  { providerId: 'codex', model: 'gpt-6.1-sol' },
  { providerId: 'claude', model: 'claude-sonnet-5-5' },
  { providerId: 'grok', model: 'grok-code-fast-2' },
  { providerId: 'pi', model: 'claude-sonnet-5-5' },
  { providerId: 'opencode', model: null },
];

function seeded(ctx: FakeContext): Crack[] {
  const threads = [...ctx.threads.values()].filter(thread => !thread.incognito && !thread.parentThreadId).slice(0, 6);
  const midnight = new Date();
  midnight.setHours(0, 0, 0, 0);
  const cracks: Crack[] = [];
  if (threads.length === 0) return cracks;
  const now = Date.now();
  for (let day = 34; day >= 0; day -= 1) {
    const start = midnight.getTime() - day * DAY;
    const seed = Math.floor(start / DAY);
    // Today and yesterday always have some: the page shows a streak and a count today.
    if (day > 1 && noise(seed) < 0.3) continue;
    const count = Math.floor(noise(seed + 0.5) * 14) + 1;
    for (let index = 0; index < count; index += 1) {
      const pick = noise(seed * 31 + index);
      // The first conversations get the most: a ranking with a clear leader.
      const rank = Math.min(threads.length - 1, Math.floor(pick * pick * threads.length));
      const thread = threads[rank]!;
      const route = ROUTES[rank % ROUTES.length]!;
      const at = start + Math.floor(noise(seed * 7 + index) * Math.max(1, Math.min(DAY, now - start) - 1));
      const open = noise(seed * 13 + index) > 0.12;
      cracks.push(open
        ? { at, threadId: thread.id, title: thread.title, projectId: thread.projectId, ...route }
        : { at, threadId: null, title: null, projectId: null, providerId: null, model: null });
    }
  }
  return cracks.sort((a, b) => a.at - b.at);
}

function ledger(ctx: FakeContext): Crack[] {
  let cracks = recorded.get(ctx);
  if (!cracks) { cracks = seeded(ctx); recorded.set(ctx, cracks); }
  return cracks;
}

export function whipMethods(ctx: FakeContext): Pick<FakeMethods, 'whips.record' | 'whips.stats'> {
  return {
    'whips.record': async ({ threadId }) => {
      const at = Date.now();
      if (threadId === null) { ledger(ctx).push({ at, threadId: null, title: null, projectId: null, providerId: null, model: null }); return { at }; }
      const thread = ctx.threads.get(threadId);
      if (!thread) throw new RpcFailure({ code: RpcErrorCode.NotFound, message: `threadId: no thread ${threadId}`, data: { field: 'threadId' } });
      ledger(ctx).push(thread.incognito || thread.incognitoParent
        ? { at, threadId: null, title: null, projectId: null, providerId: null, model: null }
        : { at, threadId, title: thread.title, projectId: thread.projectId, providerId: thread.providerId, model: thread.model });
      return { at };
    },
    'whips.stats': async ({ edges }) => {
      const cracks = ledger(ctx);
      const from = edges[0]!;
      const to = edges[edges.length - 1]!;
      const inRange = cracks.filter(crack => crack.at >= from && crack.at < to);
      const buckets = edges.slice(1).map((edge, index) => inRange.filter(crack => crack.at >= edges[index]! && crack.at < edge).length);
      const visibleOnly = deviceBound(ctx.bus.principal);
      const threads = new Map<ThreadId, WhipThreadCount>();
      const models = new Map<string, WhipModelCount>();
      for (const crack of inRange) {
        if (crack.providerId !== null) {
          const key = `${crack.providerId}\u0000${crack.model ?? ''}`;
          const entry = models.get(key) ?? { providerId: crack.providerId, model: crack.model, count: 0 };
          entry.count += 1;
          models.set(key, entry);
        }
        if (crack.threadId === null || (visibleOnly && !ctx.threads.has(crack.threadId))) continue;
        const entry = threads.get(crack.threadId) ?? { threadId: crack.threadId, title: '', projectId: null, providerId: '', model: null, count: 0, lastAt: 0 };
        entry.count += 1;
        entry.lastAt = crack.at;
        entry.title = crack.title ?? '';
        entry.projectId = crack.projectId;
        entry.providerId = crack.providerId ?? '';
        entry.model = crack.model;
        threads.set(crack.threadId, entry);
      }
      const ranked = [...threads.values()].sort((a, b) => b.count - a.count || b.lastAt - a.lastAt);
      const attributed = ranked.reduce((sum, entry) => sum + entry.count, 0);
      const result: WhipStats = {
        edges,
        buckets,
        total: inRange.length,
        unattributed: inRange.length - attributed,
        threads: ranked.slice(0, WHIP_RANKING),
        models: [...models.values()].sort((a, b) => b.count - a.count),
        allTime: cracks.length,
        lastAt: cracks.length > 0 ? Math.max(...cracks.map(crack => crack.at)) : null,
      };
      return result;
    },
  };
}
