import type { SessionConfigOption } from '@agentclientprotocol/sdk/unstable';
import { acpSteeringKind, type AccountId, type ModelInfo, type ProviderDescriptor, type ProviderId, type ThreadId } from '@boite/contracts';
import { agentModelsOf, modelsFrom, plainObject } from './acp/models.ts';
import { AcpSession, type AcpMemory } from './acp/session.ts';
import { forgetCompaction, forgetFolder, forgetThreadResolution, type CompactionPlace } from './acp/opencode-compaction.ts';
import { readModels, withModelEffort, type ProbeEntry } from './acp/probe.ts';
import { isGrok, MINUTE_MS, type AcpDeps } from './acp/protocol.ts';
import { AcpTurn } from './acp/turn.ts';
import type { Driver, LiveTurnSettings, ProbeContext, ProbeFilter, ProbeResult, SessionContext, TurnContext, TurnHandle } from './types.ts';
import { noteWarmSession } from './driver-log.ts';
import { ThreadSessions } from './thread-sessions.ts';
import { sessionKey } from './acp/transport.ts';

/**
 * One ACP agent process per thread, kept between turns the way the Claude one is.
 * `memory`: what outlives a process, given by a test that reads it.
 */
export function createAcpDriver(deps: AcpDeps, memory: AcpMemory = { costPerProcess: new Set<ProviderId>(), refusedLoads: new Set<string>(), compactionWindows: new Map<string, number>(), resolvedModels: new Map<string, { cwd: string; model: string }>() }): Driver {
  const sessions = new ThreadSessions<AcpSession>();
  const probes = new Map<string, ProbeEntry>();
  let probeRevision = 0;
  // Where each live conversation runs, until it is released: a folder left by
  // the account's last one drops what it resolved and its windows.
  const places = new Map<ThreadId, CompactionPlace>();
  const samePlace = (one: CompactionPlace, other: CompactionPlace): boolean => one.providerId === other.providerId && one.accountId === other.accountId && one.cwd === other.cwd;
  const leave = (place: CompactionPlace): void => {
    for (const other of places.values()) if (samePlace(other, place)) return;
    forgetFolder(memory, place);
  };
  // Released, archived or deleted: it resumes on its folder's resolution, if a live one keeps it.
  const forgetThread = (threadId: ThreadId): void => {
    const place = places.get(threadId);
    places.delete(threadId);
    forgetThreadResolution(memory, threadId);
    if (place !== undefined) leave(place);
  };

  const keyOf = (providerId: ProviderId, accountId: AccountId): string => `${providerId}::${accountId}`;

  /** `forTurn`: a turn is about to run, the only time an idle process is replaced for its compaction limit. */
  function acquire(ctx: SessionContext, forTurn = false): AcpSession {
    const threadId = ctx.thread.id;
    const warmMs = Math.max(0, ctx.warmProcessMinutes) * MINUTE_MS;
    const key = sessionKey(ctx);
    const place: CompactionPlace = { providerId: ctx.provider.id, accountId: ctx.account.id, cwd: ctx.thread.cwd };
    const before = places.get(threadId);
    places.set(threadId, place);
    // A conversation that moved may have been the old folder's last one.
    if (before !== undefined && !samePlace(before, place)) leave(before);

    let session = sessions.current.get(threadId) ?? null;
    const compaction = forTurn && session?.compactionMoved(ctx) === true;
    const moved = forTurn && !compaction && session?.programMoved(ctx) === true;
    const usable = session?.usable(key, warmMs) === true && !compaction && !moved;
    const changed = isGrok(ctx.provider) ? 'the thread changed mode, account or folder' : 'the thread changed account or folder';
    const sameSetup = session?.key === key;
    noteWarmSession(ctx, `${ctx.provider.id} ACP`, { kept: session !== null, usable, sameSetup: sameSetup && !compaction && !moved,
      setupChange: !sameSetup ? changed : compaction ? 'the compaction limit changed' : 'the agent changed outside Boite' });
    if (session !== null && !usable) {
      if (sameSetup && compaction) ctx.log('info', 'acp session: OpenCode 2 restarts with the compaction limit of the thread');
      if (sameSetup && moved) ctx.log('info', 'acp session: the agent changed outside Boite, its next turn starts it again');
      const replaced = session;
      void sessions.retire(threadId, replaced, () => replaced.close(sameSetup ? null : changed, ctx));
      session = null;
    }
    const probeKey = keyOf(ctx.provider.id, ctx.account.id);
    const revision = probeRevision;
    if (session === null) {
      session = new AcpSession(
        key,
        warmMs,
        deps,
        memory,
        (ended) => {
          sessions.ended(threadId, ended);
          // Released during its turn: the turn's end noted the folder again.
          if (!places.has(threadId)) {
            forgetThreadResolution(memory, threadId);
            leave(place);
          }
        },
        (options, ownModel) => {
          // Kept beside the probe, never as its result: the picker and the
          // model check still see an account nobody probed.
          if (revision !== probeRevision || (options.length === 0 && ownModel === undefined)) return;
          const entry = probes.get(probeKey) ?? {
            options: [],
            providerId: ctx.provider.id,
            accountId: ctx.account.id,
            running: null,
            result: null,
            effortRead: new Set<string>(),
            ownModel: undefined,
          };
          if (entry.options.length === 0) entry.options = structuredClone(options);
          if (entry.ownModel === undefined && ownModel !== undefined) entry.ownModel = ownModel;
          probes.set(probeKey, entry);
        },
      );
      sessions.current.set(threadId, session);
    }
    const running = session;
    if (sessions.viewed.has(threadId)) running.setViewed(true);
    const probed = probes.get(probeKey);
    running.seedConfig(probed?.options ?? [], probed?.ownModel);
    return running;
  }

  return {
    prepare: (ctx, options) => acquire(ctx, options?.forTurn === true).prepare(ctx, options?.forTurn),
    setViewed: sessions.setViewed,
    exiting: threadId => sessions.exiting(threadId),
    protocol: 'acp',

    async probe(ctx: ProbeContext): Promise<ProbeResult> {
      const key = keyOf(ctx.provider.id, ctx.accountId);
      const entry: ProbeEntry = probes.get(key) ?? {
        options: [],
        providerId: ctx.provider.id,
        accountId: ctx.accountId,
        running: null,
        result: null,
        effortRead: new Set<string>(),
        ownModel: undefined,
      };
      probes.set(key, entry);
      // One process at a time per account: a caller naming a model waits for the
      // list, then looks again at what is still missing.
      while (entry.running !== null) {
        try { await entry.running; } catch { /* that caller hears it; this one reads again */ }
      }
      const wanted = ctx.model;
      // A prepared session already read the agent's catalog. Inspect it without
      // changing its model; an unseen model's efforts use a separate probe.
      const prepared = ctx.catalogThread === undefined ? undefined : sessions.current.get(ctx.catalogThread.id);
      const models = await prepared?.catalog(ctx) ?? null;
      if (models !== null) {
        const previous = new Map((entry.result?.models ?? []).filter(model => model.effort !== undefined).map(model => [model.id, model.effort]));
        entry.result = {
          models: models.map(model => model.effort === undefined && previous.has(model.id) ? { ...model, effort: previous.get(model.id) } : model),
          probedAt: Date.now(),
        };
        for (const model of models) if (model.effort !== undefined) entry.effortRead.add(model.id);
      }
      // The matching preparation was awaited above; another caller may have
      // started its isolated effort probe in the meantime.
      while (entry.running !== null) {
        try { await entry.running; } catch { /* retry the missing reading below */ }
      }
      const known = entry.result;
      const missing = wanted !== undefined
        && !entry.effortRead.has(wanted)
        && (known === null || known.models.some((model) => model.id === wanted && model.effort === undefined));
      if (known !== null && !missing) return known;

      const running = readModels(missing ? ctx : { ...ctx, model: undefined }, deps, (options) => { entry.options = options; }).then((reading) => {
        // Asked once, found or not: a model the agent gives no scale of its
        // own (Grok's without one, a model outside the `model` option) would
        // otherwise start an agent process on every probe that names it.
        if (missing && wanted !== undefined) entry.effortRead.add(wanted);
        else if (reading.effort !== null) entry.effortRead.add(reading.effort.model);
        entry.ownModel = reading.ownModel;
        // A second look keeps the scales the earlier ones found.
        const earlier = new Map((known?.models ?? []).filter((model) => model.effort !== undefined).map((model) => [model.id, model.effort]));
        const models = withModelEffort(reading.models, reading.effort).map((model) => (model.effort === undefined && earlier.has(model.id) ? { ...model, effort: earlier.get(model.id) } : model));
        return { models, probedAt: Date.now() };
      });
      entry.running = running;
      try {
        const result = await running;
        // A `providers.reload` during the probe dropped the entry: nothing is
        // cached behind its back, the next caller probes again.
        if (probes.get(key) === entry) entry.result = result;
        return result;
      } catch (error) {
        // A failed look at one model's efforts leaves the list already read
        // standing, and a failed first look leaves the options a turn noted.
        if (probes.get(key) === entry && known === null && entry.options.length === 0 && entry.ownModel === undefined) probes.delete(key);
        throw error;
      } finally {
        entry.running = null;
      }
    },

    probedModels(providerId: ProviderId, accountId: AccountId): ModelInfo[] | null {
      return probes.get(keyOf(providerId, accountId))?.result?.models ?? null;
    },

    async rememberSession(provider: ProviderDescriptor, accountId: AccountId, created: unknown): Promise<ModelInfo[]> {
      // Read exactly as a probe reads its own `session/new`.
      const listed = plainObject(created)?.['configOptions'];
      const options = Array.isArray(listed) ? (listed as SessionConfigOption[]) : null;
      const models = modelsFrom(provider, options, agentModelsOf(created));
      const key = keyOf(provider.id, accountId);
      const entry: ProbeEntry = probes.get(key) ?? {
        options: [],
        providerId: provider.id,
        accountId,
        running: null,
        result: null,
        effortRead: new Set<string>(),
        ownModel: undefined,
      };
      entry.options = options ?? [];
      entry.result = { models, probedAt: Date.now() };
      entry.ownModel = agentModelsOf(created)?.currentModelId ?? null;
      for (const model of models) if (model.effort !== undefined) entry.effortRead.add(model.id);
      probes.set(key, entry);
      return models;
    },

    forgetProbes(filter: ProbeFilter = {}): void {
      // A refresh changes nothing about the agent: what a session still opening
      // answers may seed the next one.
      if (filter.refresh !== true) probeRevision += 1;
      // Dropped before the sessions hear it: a live process notes again what it runs.
      forgetCompaction(memory, filter);
      for (const session of sessions.current.values()) session.forgetCatalog(filter);
      // A reloaded or updated agent may count its cost differently.
      if (filter.accountId === undefined) {
        if (filter.providerId === undefined) memory.costPerProcess.clear();
        else memory.costPerProcess.delete(filter.providerId);
      }
      for (const [key, entry] of [...probes]) {
        if (filter.providerId !== undefined && filter.providerId !== entry.providerId) continue;
        if (filter.accountId !== undefined && filter.accountId !== entry.accountId) continue;
        probes.delete(key);
      }
    },

    startTurn(ctx: TurnContext): TurnHandle {
      const turn = new AcpTurn(ctx);
      const steering = acpSteeringKind(ctx.provider);
      const warmMs = Math.max(0, ctx.warmProcessMinutes) * MINUTE_MS;
      const running = acquire(ctx, true);
      running.attach(turn, warmMs);
      const steerOpenCode: NonNullable<TurnHandle['steer']> = (text, attachments, onAccepted, signal) => running.steerOpenCode(turn, text, attachments, onAccepted, signal);
      return {
        done: turn.done,
        ...(isGrok(ctx.provider) || ctx.protectedExecution ? {} : { setPermissionMode: (mode: TurnContext['thread']['permissionMode']) => running.setPermissionMode(turn, mode) }),
        ...(isGrok(ctx.provider) ? {} : { applySettings: (change: LiveTurnSettings) => running.applySettings(turn, change) }),
        stop: reason => running.stopTurn(turn, reason),
        // Grok and OpenCode 2's native server can steer the active prompt.
        // With plain ACP, queued input must follow a cancelled prompt.
        get outputRevision() { return turn.outputRevision; },
        cancelForQueuedInput: (attachments) => steering !== 'grok' && !running.steersOpenCode() && running.cancelForQueuedInput(turn, attachments),
        get steer() {
          if (steering === 'grok') return (text: string) => running.steer(turn, text);
          if (steering === 'opencode' && running.steersOpenCode()) return steerOpenCode;
          return undefined;
        },
      };
    },

    releaseThread(threadId: ThreadId): void {
      sessions.viewed.delete(threadId);
      forgetThread(threadId);
      sessions.takeIdle(threadId)?.close(null);
    },

    releaseMoved(threadId: ThreadId): void {
      // A command or a delegation an earlier turn left keeps its process, as it does when the program moves outside Boite.
      if (sessions.current.get(threadId)?.keepsWork() === true) return;
      sessions.takeIdle(threadId)?.close(null);
    },

    shutdown(): void {
      const open = sessions.takeAll();
      places.clear();
      probes.clear();
      memory.costPerProcess.clear();
      memory.refusedLoads.clear();
      memory.compactionWindows.clear();
      memory.resolvedModels.clear();
      for (const session of open) session.close(null);
    },
  };
}
