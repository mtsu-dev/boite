import { LIVE_SETTINGS_TIMEOUT_MS, type LiveTurnSettings, type TurnHandle } from '../drivers/types.ts';

/** The effort and the speed a running turn is on, or should move to. */
export interface TurnSettings {
  effort: string | null;
  speed: string | null;
}

/**
 * Carries an effort or speed change to the running native turn. Changes are
 * sent one at a time and each one is the difference between what the turn is
 * on and the latest selection, so a slider dragged across several levels ends
 * on the last one. A driver with no setter, or one that declines a field,
 * leaves that field for the next turn: nothing here ever restarts a turn.
 */
export class LiveSettings {
  private handle: TurnHandle | null = null;
  private wanted: TurnSettings | null = null;
  private effortChange = new AbortController();
  private pending = Promise.resolve();
  private finished = Promise.withResolvers<void>();
  private unconfirmed: LiveTurnSettings = {};

  constructor(private readonly current: () => TurnSettings, private readonly applied: (taken: LiveTurnSettings) => void) {}

  attach(handle: TurnHandle): void {
    this.handle = handle;
    this.finished = Promise.withResolvers<void>();
    this.unconfirmed = {};
    if (this.wanted !== null) this.change(this.wanted);
  }

  detach(): void {
    this.handle = null;
    this.finished.resolve();
  }

  readEffort(): { effort: string | null; superseded: AbortSignal } {
    return { effort: this.wanted === null ? this.current().effort : this.wanted.effort, superseded: this.effortChange.signal };
  }

  change(wanted: TurnSettings): void {
    const previous = this.readEffort().effort;
    this.wanted = wanted;
    if (previous !== wanted.effort) {
      const superseded = this.effortChange;
      this.effortChange = new AbortController();
      superseded.abort();
    }
    const handle = this.handle;
    const finished = this.finished.promise;
    const unconfirmed = this.unconfirmed;
    if (!handle?.applySettings) return;
    this.pending = this.pending.then(async () => {
      if (handle.settingsReady && !await Promise.race([handle.settingsReady.catch(() => false), finished.then(() => false)])) return;
      if (this.handle !== handle || this.wanted === null) return;
      const change = difference(this.current(), this.wanted, unconfirmed);
      if (change === null) return;
      const attempt = new AbortController();
      let timer: ReturnType<typeof setTimeout> | undefined;
      try {
        const cancel = () => { attempt.abort(); return null; };
        const timeout = new Promise<null>(resolve => { timer = setTimeout(() => resolve(cancel()), LIVE_SETTINGS_TIMEOUT_MS); });
        timer?.unref?.();
        const taken = await Promise.race([handle.applySettings!(change, attempt.signal), finished.then(cancel), timeout]);
        attempt.signal.throwIfAborted();
        if (this.handle !== handle || taken === null) return;
        // Only what was asked for counts, whatever else the driver names.
        const kept: LiveTurnSettings = {};
        if ('effort' in change && 'effort' in taken) {
          kept.effort = change.effort ?? null;
          delete unconfirmed.effort;
        }
        if ('speed' in change && 'speed' in taken) {
          kept.speed = change.speed ?? null;
          delete unconfirmed.speed;
        }
        if ('effort' in kept || 'speed' in kept) this.applied(kept);
      } catch {
        // A setter can apply before answering. Reassert even the previous value on a later selection.
        Object.assign(unconfirmed, change);
      } finally {
        clearTimeout(timer);
      }
    });
  }

  async settled(): Promise<void> {
    for (;;) {
      const pending = this.pending;
      await pending;
      if (pending === this.pending) return;
    }
  }
}

function difference(from: TurnSettings, to: TurnSettings, unconfirmed: LiveTurnSettings): LiveTurnSettings | null {
  const change: LiveTurnSettings = {};
  if (to.effort !== from.effort || 'effort' in unconfirmed) change.effort = to.effort;
  if (to.speed !== from.speed || 'speed' in unconfirmed) change.speed = to.speed;
  return 'effort' in change || 'speed' in change ? change : null;
}
