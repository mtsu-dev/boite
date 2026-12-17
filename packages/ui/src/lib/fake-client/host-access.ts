import { RpcErrorCode, type HostAccessCard, type HostAccessMinutes, type HostCommand, type Message, type MessagePart, type Thread, type Turn } from '@boite/contracts';
import { RpcFailure } from '../client';
import type { FakeContext, FakeMethods } from './context';

/**
 * Host access in the fake core: no agents socket here, so no mochi asks and
 * there is no card to answer. The core's own answers are in `host/access.ts`.
 *
 * On `?fake=1&host=1` the fake stands in for BoiteOS on one mochi, Keeper:
 * it seeds Keeper's request, answers `host.answer` and `host.close` as the
 * core does with a grant, and runs three scripted commands once allowed.
 * `host.request` stays refused: no agent runs here to ask.
 */

type HostPart = Extract<MessagePart, { type: 'host-access' }>;

interface FakeHostCard {
  card: HostAccessCard;
  message: Message;
  timers: ReturnType<typeof setTimeout>[];
}

const demos = new WeakMap<FakeContext, Map<string, FakeHostCard>>();

const SCRIPT: Array<Omit<HostCommand, 'n' | 'atUnixMs'>> = [
  { argv: ['df', '-h', '/'], cwd: '/', code: 0, ms: 14, tail: 'Filesystem      Size  Used Avail Use% Mounted on\n/dev/nvme0n1p2  233G  226G  7.1G  97% /' },
  { argv: ['du', '-sh', '/var/log/journal'], cwd: '/', code: 0, ms: 412, tail: '38G\t/var/log/journal' },
  { argv: ['journalctl', '--vacuum-size=200M'], cwd: '/', code: 1, ms: 2316, tail: 'Vacuuming done, freed 37.6G of archived journals from /var/log/journal.\nFailed to delete /var/log/journal/user-1000.journal: Device or resource busy' },
];

function notFound(message: string): RpcFailure {
  return new RpcFailure({ code: RpcErrorCode.NotFound, message, data: {} });
}

/** Rewrites the card where it is drawn and tells every client, as the core does on each change. */
function publish(ctx: FakeContext, entry: FakeHostCard): void {
  const { threadId, ...rest } = entry.card;
  const part: HostPart = { type: 'host-access', ...structuredClone(rest) };
  entry.message.parts[0] = part;
  ctx.emitToThread(threadId, 'message.part', { threadId, messageId: entry.message.id, partIndex: 0, part: structuredClone(part) });
  ctx.emit('host.updated', { threadId, requestId: entry.card.requestId, status: entry.card.status, grant: structuredClone(entry.card.grant), ...(entry.card.withdrawError === undefined ? {} : { withdrawError: entry.card.withdrawError }) });
}

function live(entry: FakeHostCard): boolean {
  return entry.card.status === 'pending' || entry.card.status === 'open';
}

/** Each scripted command shows as running, then with its exit, as BoiteOS reports them. */
function runScript(ctx: FakeContext, entry: FakeHostCard): void {
  SCRIPT.forEach((step, index) => {
    entry.timers.push(setTimeout(() => {
      const grant = entry.card.grant;
      if (entry.card.status !== 'open' || !grant) return;
      const { code: _code, ms: _ms, tail: _tail, ...start } = step;
      grant.commands.push({ ...start, n: index + 1, atUnixMs: Date.now() });
      publish(ctx, entry);
      entry.timers.push(setTimeout(() => {
        const command = entry.card.grant?.commands.find(row => row.n === index + 1);
        if (entry.card.status !== 'open' || !command) return;
        Object.assign(command, { code: step.code, ms: step.ms, tail: step.tail });
        publish(ctx, entry);
      }, 300));
    }, 400 + index * 700));
  });
}

function closeGrant(ctx: FakeContext, entry: FakeHostCard): void {
  const grant = entry.card.grant;
  for (const timer of entry.timers) clearTimeout(timer);
  entry.timers = [];
  if (entry.card.status === 'pending') {
    entry.card.status = 'withdrawn';
  } else if (grant) {
    entry.card.status = 'closed';
    const failed = grant.commands.filter(command => command.code !== undefined && command.code !== 0).length;
    grant.closed = { reason: 'revoked', report: { changed: ['/etc/systemd/journald.conf'], commands: grant.commands.length, failed, freeBytesBefore: 7_600_000_000, freeBytesAfter: 47_900_000_000 } };
  }
  publish(ctx, entry);
}

/** Keeper, a mochi allowed to ask, and its request waiting for the owner. */
export function seedHostDemo(ctx: FakeContext): void {
  const account = ctx.accounts.find(row => row.providerId === 'echo') ?? ctx.accounts[0];
  if (!account) return;
  const selection = { providerId: account.providerId, accountId: account.id, model: null, effort: null, permissionMode: 'default' as const };
  const at = Date.now();
  const keeper = ctx.agents.seedAgent({ name: 'Keeper', domain: 'Machine care', instructions: 'Keep this machine healthy and tell me before anything needs fixing.', avatar: '', selection, status: 'active', projectIds: [], hostAccess: true }, at - 86_400_000);
  const thread: Thread = ctx.thread(keeper.threadId);
  const turn: Turn = { id: `turn-host-demo-${++ctx.seq}`, threadId: thread.id, status: 'done', queuedAt: at - 60_000, startedAt: at - 60_000, finishedAt: at - 30_000, usage: null, error: null };
  thread.turns.push(turn);
  thread.messages.push({ id: `m-${++ctx.seq}`, threadId: thread.id, turnId: turn.id, role: 'user', state: 'complete', createdAt: at - 60_000, parts: [{ type: 'text', text: 'The disk alert fired again. Can you look?' }] });
  thread.messages.push({ id: `m-${++ctx.seq}`, threadId: thread.id, turnId: turn.id, role: 'assistant', state: 'complete', createdAt: at - 45_000, parts: [{ type: 'text', text: 'The data partition is 97% full and the journal looks like the cause. I need administrator access to check it and trim it.' }] });
  const requestId = `hreq_${++ctx.seq}`;
  const card: HostAccessCard = {
    requestId, threadId: thread.id, hostId: 'h_demo1', reason: 'The data partition is 97% full: check what grew and trim the system journal.', suggestedMinutes: 15,
    facts: { thread: 'demo-keeper', project: 'demo', uid: 1000, diskUsedPercent: 97, diskFreeBytes: 7_600_000_000, alerts: ['Data partition 97% full'], alertsMore: 2, session: null },
    status: 'pending', createdAt: at - 30_000, expiresAt: at + 30 * 60_000, grant: null,
  };
  const { threadId: _threadId, ...rest } = card;
  const message: Message = { id: `m-${++ctx.seq}`, threadId: thread.id, turnId: turn.id, role: 'assistant', state: 'complete', createdAt: card.createdAt, parts: [{ type: 'host-access', ...structuredClone(rest) }] };
  thread.messages.push(message);
  thread.updatedAt = Math.max(thread.updatedAt, card.createdAt);
  demos.set(ctx, new Map([[requestId, { card, message, timers: [] }]]));
}

/** Closing the fake core stops the scripted commands. */
export function closeHostDemo(ctx: FakeContext): void {
  for (const entry of demos.get(ctx)?.values() ?? []) for (const timer of entry.timers) clearTimeout(timer);
}

export function hostAccessMethods(ctx: FakeContext) {
  const cards = (): Map<string, FakeHostCard> => demos.get(ctx) ?? new Map();
  const find = (threadId: string, requestId?: string): FakeHostCard | undefined =>
    [...cards().values()].find(entry => entry.card.threadId === threadId && (requestId === undefined ? live(entry) : entry.card.requestId === requestId));
  return {
    'host.request': async () => {
      throw new RpcFailure({ code: RpcErrorCode.Refused, message: 'host access: this machine has no agents socket; only BoiteOS grants access to the machine', data: {} });
    },
    'host.status': async params => {
      const entry = find(params.threadId);
      return { access: entry ? structuredClone(entry.card) : null };
    },
    'host.list': async () => ({ access: [...cards().values()].filter(live).map(entry => structuredClone(entry.card)) }),
    'host.answer': async params => {
      const entry = find(params.threadId, params.requestId);
      if (!entry || entry.card.status !== 'pending') throw notFound(`host access: no pending request ${params.requestId} on this conversation`);
      if (params.decision === 'deny') {
        entry.card.status = 'denied';
      } else {
        const minutes: HostAccessMinutes = params.minutes ?? entry.card.suggestedMinutes;
        entry.card.status = 'open';
        entry.card.grant = { id: 'g_demo1', untilUnix: Math.floor(Date.now() / 1000) + minutes * 60, minutes, commands: [] };
        runScript(ctx, entry);
      }
      publish(ctx, entry);
      return { access: structuredClone(entry.card) };
    },
    'host.close': async params => {
      const entry = find(params.threadId, params.requestId);
      if (!entry || !live(entry)) return { closed: false, access: entry ? structuredClone(entry.card) : null };
      closeGrant(ctx, entry);
      return { closed: true, access: structuredClone(entry.card) };
    },
  } satisfies Partial<FakeMethods>;
}
