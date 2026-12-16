import type { SpawnedChild } from '../../procs.ts';

/**
 * How long a turn waits for the CLI's first `init` before the start counts as
 * failed. CLI 2.1.326 says init in 0.4 s here, and waits 30 s for a stdio MCP
 * server that never answers before it gives up on it and starts (probed on
 * 2026-11-17): three times that bound leaves room for a host short of CPU,
 * while a CLI that never starts no longer holds the thread for good.
 */
export const START_DEADLINE_MS = 90_000;

/** The timer of one session's start: armed while a turn waits for `init`, cleared by it. */
export class StartDeadline {
  #timer: ReturnType<typeof setTimeout> | null = null;
  /** From the first arming to `init` or `clear`: the deadline and what a miss reports to. */
  #wait: { ms: number; missed: (reason: string) => void } | null = null;
  /** The CLI compacts before its `init` (`note`). */
  #held = false;

  /** `missed` gets the reason once `ms` passed with no `clear`. Arming again keeps the first timer; a compaction holds it. */
  arm(ms: number, missed: (reason: string) => void): void {
    this.#wait ??= { ms, missed };
    if (this.#timer !== null || this.#held) return;
    this.#timer = setTimeout(() => {
      this.#timer = null;
      missed(`Claude Code did not start within ${ms / 1000} s`);
    }, ms);
    this.#timer.unref?.();
  }

  clear(): void {
    this.#wait = null;
    this.#held = false;
    this.#stop();
  }

  /**
   * A `system` frame of the CLI: `init` ends the wait. Claude Code runs a
   * `/compact` prompt before it says `init` (CLI 2.1.346, probed 2026-12-14:
   * `status: compacting` at 0.6 s, `init` at 67 s on a large session). A
   * compaction under way proves the CLI started, however long its summary
   * takes: its `status` holds the deadline, which starts again in full once
   * the status clears.
   */
  note(message: { subtype: string; status?: unknown }): void {
    if (message.subtype === 'init') return this.clear();
    if (message.subtype !== 'status' || this.#wait === null) return;
    const compacting = message.status === 'compacting';
    if (compacting === this.#held) return;
    this.#held = compacting;
    if (compacting) this.#stop();
    else this.arm(this.#wait.ms, this.#wait.missed);
  }

  #stop(): void {
    if (this.#timer !== null) clearTimeout(this.#timer);
    this.#timer = null;
  }
}

/**
 * Stops the CLI and what it started, through the registry when the core
 * offers it, and resolves once it exited.
 */
export async function stopCli(child: SpawnedChild | null, stopChild?: (child: SpawnedChild) => Promise<void>): Promise<void> {
  if (child === null) return;
  if (stopChild !== undefined) return stopChild(child);
  if (child.exitCode !== null || child.signalCode !== null) return;
  const exited = new Promise<void>((resolve) => { child.once('exit', () => resolve()); child.once('error', () => resolve()); });
  child.kill('SIGKILL');
  await exited;
}
