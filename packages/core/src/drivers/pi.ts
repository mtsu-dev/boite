import type { AccountId, ModelInfo, ProviderId, ThreadId } from '@boite/contracts';
import { ModelProbes } from './model-probes.ts';
import { compactionSetting } from './pi/compaction.ts';
import { agentEnv, modelsFileStamp, piAgentDir, piAgentDirFollowsCwd, sessionKey } from './pi/mapping.ts';
import { readModels } from './pi/models.ts';
import { sideQuestion, title } from './pi/one-shot.ts';
import { forkSession } from './pi/session-files.ts';
import { PiSession } from './pi/session.ts';
import { PiTurn } from './pi/turn.ts';
import type { Driver, ProbeContext, ProbeFilter, ProbeResult, SessionContext, TurnContext, TurnHandle } from './types.ts';
import { noteWarmSession } from './driver-log.ts';
import { ThreadSessions } from './thread-sessions.ts';

const MINUTE_MS = 60_000;

/** One `pi --mode rpc` process per thread, kept between turns like the Codex one. */
export function createPiDriver(): Driver {
  const sessions = new ThreadSessions<PiSession>();
  /** Each thread's last ended session's `gone`, until it settles. */
  const exits = new Map<string, Promise<void>>();
  // pi reads each model's inputs from its configuration folder's `models.json`: a list read under another one is
  // read again. A relative folder is another one in each folder pi starts in, which no list here describes.
  const probes = new ModelProbes(readModels, (ctx) => {
    const env = agentEnv(ctx.accountEnv);
    if (piAgentDirFollowsCwd(env)) return null;
    const dir = piAgentDir(env, ctx.cwd);
    return () => modelsFileStamp(dir);
  });
  function acquire(ctx: SessionContext): PiSession {
    const threadId = ctx.thread.id;
    const warmMs = Math.max(0, ctx.warmProcessMinutes) * MINUTE_MS;
    const key = sessionKey(ctx);
    const compaction = compactionSetting(ctx);

    let session = sessions.current.get(threadId) ?? null;
    const usable = session?.usable(key, warmMs, compaction) === true;
    noteWarmSession(ctx, 'pi', { kept: session !== null, usable, sameSetup: session?.key === key, setupChange: 'the thread changed model, effort, account or folder' });
    let previousGone = exits.get(threadId);
    if (session !== null && !usable) {
      const replaced = session;
      const reason = replaced.key !== key ? 'the thread changed model, effort, account or folder'
        : replaced.compaction !== compaction ? 'the background compaction setting changed' : null;
      // One that died alone closes once it reported its loss: the next one waits for that too.
      previousGone = sessions.retire(threadId, replaced, () => replaced.close(reason, ctx)).then(() => replaced.gone);
      session = null;
    }
    if (session === null) {
      // A session that just went may leave a pi still exiting on the same session file: the next one waits for it.
      session = new PiSession(key, warmMs, (ended) => {
        sessions.ended(threadId, ended);
        exits.set(threadId, ended.gone);
        void ended.gone.then(() => { if (exits.get(threadId) === ended.gone) exits.delete(threadId); });
      }, compaction, previousGone);
      sessions.current.set(threadId, session);
    }
    const running = session;
    if (sessions.viewed.has(threadId)) running.setViewed(true);
    return running;
  }

  return {
    title,
    sideQuestion,
    forkSession,
    prepare: (ctx, options) => acquire(ctx).prepare(ctx, options?.forTurn),
    setViewed: sessions.setViewed,
    exiting: threadId => sessions.exiting(threadId),
    protocol: 'pi',

    probe(ctx: ProbeContext): Promise<ProbeResult> {
      return probes.probe(ctx);
    },

    probedModels(providerId: ProviderId, accountId: AccountId): ModelInfo[] | null {
      return probes.models(providerId, accountId);
    },

    forgetProbes(filter: ProbeFilter = {}): void {
      probes.forget(filter);
    },

    startTurn(ctx: TurnContext): TurnHandle {
      const turn = new PiTurn(ctx);
      const warmMs = Math.max(0, ctx.warmProcessMinutes) * MINUTE_MS;
      const running = acquire(ctx);
      running.attach(turn, warmMs);
      return {
        done: turn.done,
        settingsReady: turn.settingsReady,
        steer: (message, attachments, onAccepted, signal) => running.steer(turn, message, attachments, onAccepted, signal),
        applySettings: (change, signal) => running.applySettings(turn, change, signal),
        stop: (): void => {
          running.stopTurn(turn);
        },
      };
    },

    releaseThread(threadId: ThreadId): void {
      sessions.viewed.delete(threadId);
      sessions.takeIdle(threadId)?.close(null);
    },

    releaseMoved(threadId: ThreadId): void {
      sessions.takeIdle(threadId)?.close(null);
    },

    shutdown(): void {
      const open = sessions.takeAll();
      for (const session of open) session.close(null);
      probes.forget();
    },
  };
}
