/**
 * Notices when the core's event loop was held. One thread runs every request,
 * event and timer: while a synchronous read or pass holds it, a thread the
 * user clicks waits too, whatever its own cost. A tick that comes a second or
 * more late is a stall, reported with how long, the CPU the process spent
 * meanwhile and the labelled work that ran in it: an RPC's handler up to its
 * first await, a background pass. The CPU counts every thread of the process,
 * Workers included: it hints at the cause, never settles it. CPU far below
 * the stall's length suggests the core was not running (a starved CPU, swap,
 * a blocking system call); close to it, unlabelled JavaScript or SQL, or a
 * Worker busy while the main thread waited on it.
 */

/** How often the watch ticks; a tick later than its period plus `MIN_STALL_MS` is a stall. */
const TICK_MS = 1_000;
const MIN_STALL_MS = 1_000;
/** Work shorter than this is not worth naming in a stall. */
const NOTE_MS = 50;
/** Labels kept between two ticks: the longest win once a stall reports. */
const NOTES_KEPT = 32;

export interface LoopStall {
  /** How late the tick came: about how long the loop was held. */
  ms: number;
  /** CPU the process spent over the same window, every thread of it. */
  cpuMs: number;
  /** The labelled work that ran in the window, longest first, at most three. */
  held: { label: string; ms: number }[];
}

export class LoopWatch {
  #notes: { label: string; ms: number }[] = [];
  #timer: ReturnType<typeof setTimeout> | null = null;
  #last = 0;
  #cpu = 0;
  #currentMs = 0;
  #quietTicks = 0;
  readonly #adaptive: boolean;

  constructor(
    private readonly report: (stall: LoopStall) => void,
    private readonly tickMs = TICK_MS,
    private readonly minStallMs = MIN_STALL_MS,
  ) {
    this.#adaptive = tickMs === TICK_MS;
  }

  start(): () => void {
    if (this.#timer !== null) return () => this.stop();
    this.#last = performance.now();
    this.#cpu = cpuMs();
    this.#quietTicks = 0;
    this.#arm(this.tickMs);
    return () => this.stop();
  }

  stop(): void {
    if (this.#timer !== null) clearTimeout(this.#timer);
    this.#timer = null;
    this.#notes = [];
    this.#quietTicks = 0;
  }

  #arm(delayMs: number): void {
    if (this.#timer !== null) clearTimeout(this.#timer);
    this.#currentMs = delayMs;
    this.#timer = setTimeout(() => {
      this.#timer = null;
      this.#tick();
    }, delayMs);
    this.#timer.unref?.();
  }

  /** Runs `fn` and names it in a stall it took part in. */
  run<T>(label: string, fn: () => T): T {
    const started = performance.now();
    try { return fn(); } finally { this.note(label, performance.now() - started); }
  }

  /** Synchronous work of `ms` that just ended, named in the next stall it took part in. */
  note(label: string, ms: number): void {
    if (ms < NOTE_MS || this.#timer === null) return;
    this.#quietTicks = 0;
    this.#notes.push({ label, ms });
    if (this.#notes.length > NOTES_KEPT) {
      this.#notes.sort((a, b) => b.ms - a.ms);
      this.#notes.length = NOTES_KEPT;
    }
  }

  #tick(): void {
    const now = performance.now();
    const cpu = cpuMs();
    const late = now - this.#last - this.#currentMs;
    const spent = cpu - this.#cpu;
    const notes = this.#notes;
    this.#last = now;
    this.#cpu = cpu;
    this.#notes = [];
    if (late >= this.minStallMs) {
      this.#quietTicks = 0;
      const byLabel = new Map<string, number>();
      for (const { label, ms } of notes) byLabel.set(label, (byLabel.get(label) ?? 0) + ms);
      const held = [...byLabel].map(([label, ms]) => ({ label, ms: Math.round(ms) })).sort((a, b) => b.ms - a.ms).slice(0, 3);
      this.report({ ms: Math.round(late), cpuMs: Math.round(spent), held });
    } else if (notes.length > 0 || spent >= 10) {
      this.#quietTicks = 0;
    } else {
      this.#quietTicks += 1;
    }
    const nextMs = this.#adaptive && this.#quietTicks >= 3 ? this.tickMs * 5 : this.tickMs;
    this.#arm(nextMs);
  }
}

function cpuMs(): number {
  const { user, system } = process.cpuUsage();
  return (user + system) / 1000;
}

/** The log line of a stall: a warning from five seconds, information below. */
export function describeStall(stall: LoopStall): { level: 'info' | 'warn'; message: string } {
  const seconds = (ms: number) => `${(ms / 1000).toFixed(1)} s`;
  const work = stall.held.length > 0
    ? `; it ran ${stall.held.map(entry => `${entry.label} (${seconds(entry.ms)})`).join(', ')}`
    : '; no request or labelled pass ran in it';
  return {
    level: stall.ms >= 5_000 ? 'warn' : 'info',
    message: `The core's event loop was held ${seconds(stall.ms)}, ${seconds(stall.cpuMs)} of CPU${work}`,
  };
}
