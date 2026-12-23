import { resolveModelSelection } from '@boite/contracts';
import type { ModelInfo, ThreadId } from '@boite/contracts';
import { claudePrecomputes } from './claude/precompute.ts';
import { spliceClaudeTail } from './claude/splice.ts';
import { readClaudeModel, readClaudeModels } from './claude/models.ts';
export { readClaudeQuota } from './claude/quota.ts';
import { claudeModelId } from './claude/config.ts';
import { sessionKey } from './claude/query.ts';
import type { ClaudeDeps } from './claude/query.ts';
import { ClaudeSession } from './claude/session.ts';
import { titleQuery } from './claude/title.ts';
import { sideQuestion } from './claude/side-question.ts';
import { ClaudeTurn } from './claude/turn.ts';
import type { Driver, DriverCapabilities, ProbeContext, ProbeResult, TitleContext, SessionContext, TurnContext, TurnHandle } from './types.ts';
import { noteWarmSession } from './driver-log.ts';
import { ThreadSessions } from './thread-sessions.ts';

const MINUTE_MS = 60_000;

/** A `PostToolBatch` hook is the step boundary, and a swap goes on in the same turn (`claude/step.ts`). */
const CLAUDE_CAPABILITIES: DriverCapabilities = { stepSwap: true, ownBackgroundCompaction: claudePrecomputes, spliceTail: spliceClaudeTail };

/** What one account's CLI listed. */
interface ModelList {
  providerId: string;
  accountId: string;
  pending?: Promise<ProbeResult>;
  result?: ProbeResult;
  /**
   * Models a conversation holds that the CLI's list lacks, each read by one
   * launch on it: the CLI still runs them, and then adds their own row. They
   * outlive a refresh, whose plain read misses them too.
   */
  former: Map<string, ModelInfo>;
}

/** The CLI's list, then the models it only names when launched on them, among the older ones. */
function withFormer(list: ModelList, result: ProbeResult): ProbeResult {
  const missing = [...list.former.values()].filter(row => !result.models.some(model => model.id === row.id));
  return missing.length === 0 ? result : { ...result, models: [...result.models, ...missing.map(row => ({ ...row, legacy: true }))] };
}

/**
 * One session per thread. `warmProcessMinutes` at zero keeps the old rule, one
 * `query()` per turn and the CLI gone with it; above zero the next turn of the
 * thread reuses the CLI that is already up, as long as nothing of its setup moved.
 */
export function createClaudeDriver(deps: ClaudeDeps): Driver {
  const sessions = new ThreadSessions<ClaudeSession>();
  const probes = new Map<string, ModelList>();

  /** The thread's session, started if it has none and replaced if it cannot serve this turn. */
  function acquire(ctx: SessionContext): ClaudeSession {
    const threadId = ctx.thread.id;
    const warmMs = Math.max(0, ctx.warmProcessMinutes) * MINUTE_MS;
    const key = sessionKey(ctx);

    let session = sessions.current.get(threadId) ?? null;
    // A turn that resumes at an entry needs a CLI of its own: the running one
    // holds the whole session, the part a rewind removed included.
    const usable = session?.usable(key, warmMs) === true;
    noteWarmSession(ctx, 'Claude CLI', { kept: session !== null, usable, sameSetup: session?.key === key, setupChange: 'the thread changed account, folder or bypass mode' });
    if (session !== null && !usable) {
      const previous = session;
      void sessions.retire(threadId, previous, () => previous.close(previous.key === key ? null : 'the thread changed account, folder or bypass mode'));
      session = null;
    }
    if (session === null) {
      session = new ClaudeSession(
        key,
        warmMs,
        deps,
        {
          ended: dead => sessions.ended(threadId, dead),
          stranded: (turns): void => {
            for (const moved of turns) attach(moved);
          },
        },
        ctx,
      );
      if (sessions.viewed.has(threadId)) session.setViewed(true);
      sessions.current.set(threadId, session);
    }
    return session;
  }

  function attach(turn: ClaudeTurn): void {
    const session = acquire(turn.ctx);
    turn.session = session;
    session.attach(turn, Math.max(0, turn.ctx.warmProcessMinutes) * MINUTE_MS);
  }

  return {
    protocol: 'claude-sdk',
    capabilities: CLAUDE_CAPABILITIES,
    sideQuestion: ctx => sideQuestion(deps, ctx),
    prepare: (ctx, options) => acquire(ctx).prepare(options?.forTurn),
    setViewed: sessions.setViewed,
    exiting: threadId => sessions.exiting(threadId),
    async probe({ model: asked, ...ctx }: ProbeContext): Promise<ProbeResult> {
      const model = asked === undefined ? undefined : claudeModelId(asked);
      const key = ctx.provider.id + '::' + ctx.accountId;
      const list: ModelList = probes.get(key) ?? { providerId: ctx.provider.id, accountId: ctx.accountId, former: new Map() };
      probes.set(key, list);
      if (list.pending === undefined) {
        const pending: Promise<ProbeResult> = readClaudeModels(ctx, deps).then(result => { if (list.pending === pending) list.result = result; return result; })
          .catch(error => { if (list.pending === pending) list.pending = undefined; throw error; });
        list.pending = pending;
      }
      const result = await list.pending;
      if (model !== undefined && !list.former.has(model) && resolveModelSelection(result.models, model) === undefined) {
        const row = await readClaudeModel(ctx, deps, model);
        if (row !== undefined) list.former.set(model, row);
      }
      return withFormer(list, result);
    },
    probedModels(providerId, accountId) {
      const list = probes.get(providerId + '::' + accountId);
      return list?.result ? withFormer(list, list.result).models : null;
    },
    forgetProbes(filter = {}) {
      for (const [key, list] of probes) {
        if ((filter.providerId && filter.providerId !== list.providerId) || (filter.accountId && filter.accountId !== list.accountId)) continue;
        if (filter.refresh) list.pending = list.result = undefined;
        else probes.delete(key);
      }
    },

    startTurn(ctx: TurnContext): TurnHandle {
      const turn = new ClaudeTurn(ctx);
      // A turn opened for output the CLI wrote on its own belongs to that CLI.
      // With the CLI gone there is nothing to adopt and no prompt to send.
      if (ctx.turn.execution?.operation === 'background' && sessions.current.get(ctx.thread.id)?.adoptable() !== true) {
        turn.settle();
        return { done: turn.done, stop: (): void => undefined };
      }
      attach(turn);
      return {
        done: turn.done,
        setPermissionMode: mode => turn.session?.setPermissionMode(turn, mode) ?? Promise.resolve(false),
        applySettings: change => turn.session?.applySettings(turn, change) ?? Promise.resolve({}),
        steerUser: (message, attachments, onAccepted) => turn.session?.steer(turn, message, attachments, onAccepted) ?? Promise.resolve(false),
        stop: (): void => {
          // The session that holds it, which is not always the one it started on.
          turn.session?.stopTurn(turn);
        },
      };
    },

    releaseThread(threadId: ThreadId): void {
      // A turn still running on it keeps it: the idle window ends it soon enough.
      sessions.takeIdle(threadId)?.close(null);
    },

    title(ctx: TitleContext): Promise<string | null> {
      return titleQuery(deps, ctx);
    },

    shutdown(): void {
      const open = sessions.takeAll();
      for (const session of open) session.close(null, 0);
    },
  };
}
