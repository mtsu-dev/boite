import { LIVE_SETTINGS_TIMEOUT_MS, type LiveTurnSettings } from '../types.ts';
import { isRecord } from '../stdio.ts';
import { effortReportOf, launchEffortOf } from './effort-default.ts';
import { alignLaunchedPair } from './launch-pair.ts';
import { supportedLevels } from './models.ts';
import { piThinkingLevel, THINKING_LEVELS, type PiModel } from './protocol.ts';
import { dataOf, type PiPeer } from './rpc.ts';
import type { PiTurn } from './turn.ts';

type ModelTarget = { provider: string; modelId: string };
type EffortReply = { success: boolean | null; before: number };
type EffortWrite = { level: string; after: number; reply?: EffortReply; crossesModel?: boolean };
type EchoWindow = { level: string; after: number; before: number; required: boolean };

function samePair(model: PiModel | null, observed: PiModel): boolean {
  return model !== null && model.provider === observed.provider && model.id === observed.id;
}

/** Pi 1.6.1 takes the next supported level above a disabled one, then searches below it. */
function boundedLevel(model: PiModel | null, requested: string): string {
  if (model?.reasoning === undefined) return requested;
  const supported = supportedLevels(model);
  const from = THINKING_LEVELS.findIndex(level => level === requested);
  if (from < 0) return supported[0] ?? 'off';
  return THINKING_LEVELS.slice(from).find(level => supported.includes(level)) ?? supported.at(-1) ?? 'off';
}

/** Match writes in stdin order within their send and reply boundaries. */
function effortEchoes(writes: readonly EchoWindow[], events: readonly string[], base: string | null): Set<number> {
  const nativeEvent = 1, echoEvent = 2;
  const actions = writes.map(() => new Uint8Array(events.length + 1));
  // A successful change requires an echo unless the preceding level already
  // matches. Prefer explaining successes, then matching as many echoes as possible.
  const unexplained = writes.length + 1;
  let next = new Float64Array(events.length + 1);
  for (let index = writes.length - 1; index >= 0; index -= 1) {
    const write = writes[index]!;
    const row = new Float64Array(events.length + 1).fill(-Infinity);
    const action = actions[index]!;
    for (let at = write.before; at >= 0; at -= 1) {
      if (at >= write.after) {
        const previous = at === 0 ? base : events[at - 1];
        row[at] = next[at]! - (write.required && previous !== write.level ? unexplained : 0);
        if (at < write.before && events[at] === write.level && next[at + 1]! + 1 >= row[at]!) {
          row[at] = next[at + 1]! + 1;
          action[at] = echoEvent;
        }
      }
      if (at < write.before && row[at + 1]! > row[at]!) {
        row[at] = row[at + 1]!;
        action[at] = nativeEvent;
      }
    }
    next = row;
  }
  const echoes = new Set<number>();
  let at = 0;
  for (const action of actions) {
    while (action[at] === nativeEvent) at += 1;
    if (action[at] === echoEvent) {
      echoes.add(at);
      at += 1;
    }
  }
  return echoes;
}

/** Effort belongs to the current process and the model Pi currently runs. */
export class PiEffort {
  #level: string | null = null;
  #native: string | null = null;
  #model: PiModel | null = null;
  #launchEffort: string | null = null;
  #nativeVersion = 0;
  readonly #writes: EffortWrite[] = [];
  readonly #observations: string[] = [];
  #observationBase: string | null = null;

  beginLaunch(): void {
    this.#launchEffort = null;
    this.#model = null;
    this.#level = this.#native = null;
    this.#writes.length = this.#observations.length = 0;
  }

  readStartupState(peer: PiPeer): Promise<Record<string, unknown>> {
    return peer.command('get_state', {}, { timeoutMs: 20_000, onAccepted: response => this.#observeState(response) });
  }

  #observeState(response: unknown): void {
    if (!isRecord(response)) return;
    const { model, thinkingLevel } = dataOf(response);
    if (isRecord(model)) this.#observeModel(model as PiModel);
    const level = piThinkingLevel(thinkingLevel);
    if (level !== null) this.#observeNativeLevel(level);
  }

  #observeModel(model: PiModel): void {
    if (!samePair(this.#model, model)) {
      this.#level = this.#native = null;
      this.#resetObservations();
    }
    this.#model = model;
  }

  #observeNativeLevel(level: string): void {
    this.#resetObservations();
    this.#level = level;
    this.#setNativeLevel(level);
  }

  #resetObservations(): void {
    this.#observations.length = 0;
    const pending = this.#writes.findIndex(write => write.reply === undefined);
    this.#writes.splice(0, pending < 0 ? this.#writes.length : pending);
    // A setter already on stdin may have run before the snapshot or may run on its model.
    for (const write of this.#writes) {
      write.after = 0;
      write.crossesModel = true;
    }
  }

  #setNativeLevel(level: string): void {
    this.#native = level;
    this.#nativeVersion += 1;
  }

  acceptReport(message: Record<string, unknown>): boolean {
    if (message['type'] === 'thinking_level_changed') {
      const level = piThinkingLevel(message['level']);
      if (level !== null) {
        if (this.#writes.length === 0) this.#setNativeLevel(level);
        else {
          if (this.#observations.length === 0) this.#observationBase = this.#level;
          this.#observations.push(level);
        }
        this.#level = level;
      }
      return true;
    }
    const launch = launchEffortOf(message);
    if (launch !== null) {
      this.#launchEffort = launch;
      return true;
    }
    const report = effortReportOf(message);
    if (report === null) return false;
    // A Pi extension can switch models while Boite's selection stays the same.
    if (report.reasoning !== undefined || !samePair(this.#model, report)) this.#observeModel(report);
    this.#observeNativeLevel(report.level);
    return true;
  }

  async launched(peer: PiPeer, state: Record<string, unknown>, options: {
    pair?: ModelTarget;
    requested: () => string | null; readMs: number; writeMs: number;
  }): Promise<void> {
    const { pair, requested, readMs, writeMs } = options;
    if (pair === undefined || !await alignLaunchedPair(peer, state, pair, null, {
      readMs, writeMs, onSelected: response => this.#observeSelection(response, pair),
    })) return;
    const explicit = this.#launchEffort;
    await this.#readModelState(peer, readMs, requested, explicit);
    // A launch override still needs to be applied to the aligned model.
    if (explicit !== null) this.#native = explicit;
  }

  #observeSelection(response: unknown, pair: ModelTarget): void {
    if (isRecord(response)) this.#observeModel({ ...dataOf(response), provider: pair.provider, id: pair.modelId });
  }

  async #readModelState(peer: PiPeer, readMs: number, requested: () => string | null, explicit: string | null = null): Promise<void> {
    try {
      // Apply state on the wire before a later model or effort event in the same read.
      await peer.command('get_state', {}, { timeoutMs: readMs, onAccepted: response => this.#observeState(response) });
    } catch (error) {
      if ((explicit ?? this.#native ?? requested()) === null) throw error;
    }
  }

  async switchModel(peer: PiPeer, pair: ModelTarget, turn: PiTurn, readMs: number, writeMs: number): Promise<void> {
    // With no model or account default, Pi keeps the incoming level. Restore the native
    // level if Boite changed it. Pi's own model selection and its hooks are already applied.
    if (this.#writes.length > 0 || this.#level !== this.#native) await this.#write(peer, this.#native ?? this.#level, writeMs);
    // Pi answers once its model_select hooks ran.
    await peer.command('set_model', pair, { timeoutMs: writeMs, onAccepted: response => this.#observeSelection(response, pair) });
    const selection = turn.ctx.promptEffort;
    const requested = () => selection ? selection.read().effort : turn.ctx.thread.effort;
    await this.#readModelState(peer, readMs, requested);
  }

  async beforePrompt<T>(peer: PiPeer, turn: PiTurn, timeoutMs: number, send: () => T): Promise<Awaited<T> | null> {
    const stop = new AbortController();
    void turn.stopped.then(() => stop.abort());
    const initial = turn.ctx.thread.effort;
    const selection = turn.ctx.promptEffort;
    const deadline = performance.now() + Math.max(timeoutMs, LIVE_SETTINGS_TIMEOUT_MS);
    while (!turn.isStopped && !turn.decided) {
      const { effort, superseded } = selection?.read() ?? { effort: initial, superseded: stop.signal };
      const remaining = deadline - performance.now();
      if (remaining <= 0) throw new Error('pi agent: effort selection did not settle before the prompt');
      const bound = effort === initial ? timeoutMs : Math.min(timeoutMs, LIVE_SETTINGS_TIMEOUT_MS);
      const signal = AbortSignal.any([stop.signal, superseded]);
      const nativeVersion = this.#nativeVersion;
      try {
        const level = effort ?? this.#native;
        // An untouched peer can use its own default even if it did not name the level.
        if (level === null && (this.#writes.length > 0 || this.#level !== null)) {
          throw new Error('pi agent: could not determine the model default effort');
        }
        // Cancelling the wait leaves an already written RPC in order on Pi's stdin.
        await this.#write(peer, level, Math.min(bound, remaining), signal);
      } catch (error) {
        if (!superseded.aborted) throw error;
      }
      if (nativeVersion !== this.#nativeVersion) continue;
      // Send in the same step as checking the selection, then let later changes go through live settings.
      if (!turn.isStopped && !turn.decided && !superseded.aborted) {
        const command = send();
        selection?.confirm(effort);
        turn.allowLiveSettings();
        return await command;
      }
    }
    return null;
  }

  async apply(turn: PiTurn, { effort }: LiveTurnSettings, getPeer: () => PiPeer | null, signal: AbortSignal, timeoutMs: number): Promise<LiveTurnSettings> {
    if (effort === undefined || signal.aborted) return {};
    const peer = getPeer();
    if (peer === null) return {};
    const deadline = performance.now() + timeoutMs;
    for (;;) {
      const level = effort ?? this.#native;
      if (level === null) return {};
      const remaining = deadline - performance.now();
      if (remaining <= 0) throw new Error('pi agent: request timed out');
      await this.#write(peer, level, remaining, signal);
      if (signal.aborted || getPeer() !== peer) return {};
      // The reply can reveal a native change that the restore just overwrote.
      if (effort === null && level !== this.#native) continue;
      turn.ctx.thread.effort = effort;
      return { effort };
    }
  }

  async #write(peer: PiPeer, level: string | null, timeoutMs: number, signal?: AbortSignal): Promise<void> {
    if (level === null) return;
    const effective = boundedLevel(this.#model, level);
    if (this.#writes.length === 0 && this.#level === effective) return;
    const write: EffortWrite = { level, after: 0 };
    await peer.command('set_thinking_level', { level }, { signal, timeoutMs,
      onWrite: () => {
        write.after = this.#observations.length;
        this.#writes.push(write);
      },
      onOrderedReply: success => this.#acknowledge(write, success),
    });
    signal?.throwIfAborted();
  }

  #acknowledge(write: EffortWrite, success: boolean): void {
    const index = this.#writes.indexOf(write);
    if (index < 0) return;
    const observations = this.#observations;
    for (const earlier of this.#writes.slice(0, index)) earlier.reply ??= { success: null, before: observations.length };
    write.reply = { success, before: observations.length };
    // Pi can finish the rest of this batch before or after this ACK. Keep
    // earlier boundaries until later replies can distinguish a no-op from an echo.
    if (index < this.#writes.length - 1) return;
    const completed = this.#writes.splice(0);
    if (observations.length === 0) return;
    const windows = completed.flatMap(({ level, after, reply, crossesModel }) => reply === undefined || reply.success === false ? [] : [{
      level: boundedLevel(this.#model, level), after, before: reply.before, required: reply.success === true && !crossesModel,
    }]);
    const echoes = effortEchoes(windows, observations, this.#observationBase);
    for (const [at, level] of observations.splice(0).entries()) {
      if (!echoes.has(at)) this.#setNativeLevel(level);
    }
  }
}
