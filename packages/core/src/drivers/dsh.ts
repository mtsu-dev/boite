import { dshModels, type ThreadId } from '@boite/contracts';
import { noteWarmSession } from './driver-log.ts';
import { oneShot } from './dsh/one-shot.ts';
import { DshPeer } from './dsh/rpc.ts';
import { DshSession, setupKey } from './dsh/session.ts';
import { DshTurn } from './dsh/turn.ts';
import { ModelProbes } from './model-probes.ts';
import { ThreadSessions } from './thread-sessions.ts';
import type { Driver, SessionContext } from './types.ts';

/** One SDK runtime per thread. The Cordis compaction engine owns the in-turn copy. */
export function createDshDriver(): Driver {
  const sessions = new ThreadSessions<DshSession>();
  const exits = new Map<ThreadId, Promise<void>>();
  const probes = new ModelProbes(async ctx => {
    const peer = new DshPeer(ctx, () => {});
    try {
      await peer.initialize();
      return dshModels();
    } finally { peer.close(); }
  });

  function ended(session: DshSession) {
    sessions.ended(session.id, session);
    exits.set(session.id, session.gone);
    void session.gone.then(() => { if (exits.get(session.id) === session.gone) exits.delete(session.id); });
  }

  function acquire(ctx: SessionContext) {
    const id = ctx.thread.id;
    const key = setupKey(ctx);
    const current = sessions.current.get(id);
    const usable = current?.usable(ctx, key) === true;
    noteWarmSession(ctx, 'dsh', { kept: !!current, usable, sameSetup: current?.key === key });
    if (current && usable) return current;
    current?.close();
    const session = new DshSession(ctx, key, exits.get(id), ended);
    sessions.current.set(id, session);
    if (sessions.viewed.has(id)) session.setViewed(true);
    return session;
  }

  return {
    protocol: 'dsh',
    title: oneShot,
    sideQuestion: oneShot,
    prepare: (ctx, options) => acquire(ctx).prepare(options?.forTurn),
    setViewed: sessions.setViewed,
    exiting: id => exits.get(id),
    probe: ctx => probes.probe(ctx),
    probedModels: (provider, account) => probes.models(provider, account),
    forgetProbes: filter => probes.forget(filter),
    startTurn: ctx => acquire(ctx).attach(new DshTurn(ctx)),
    async forkSession(ctx, checkpoint) {
      const peer = new DshPeer(ctx, () => {});
      const sessionId = crypto.randomUUID();
      try {
        await peer.initialize(ctx.thread.effort);
        await peer.call('boite/fork', { sessionId: checkpoint.sessionId, into: sessionId, at: Number(checkpoint.entry) });
      } catch (error) {
        peer.close();
        throw error;
      }
      const release = () => { peer.close(); return peer.gone; };
      return { sessionId, release, async discard() {
        try { await peer.call('boite/discard', { sessionId }); }
        finally { await release(); }
      } };
    },
    releaseThread(id) {
      sessions.viewed.delete(id);
      sessions.takeIdle(id)?.close();
    },
    shutdown() {
      for (const session of sessions.takeAll()) session.close();
      probes.forget();
    },
  };
}
