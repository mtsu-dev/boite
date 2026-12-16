import type { ThreadId } from '@boite/contracts';
import type { MemoryProcess, MemoryShed } from './memory-guard-logic.ts';

/**
 * How a scope gives memory back without the guard stopping one of its
 * processes by pid. `spare` says whether it has anything to give now; `shed`
 * gives it and says what it stopped, or null.
 */
export interface MemoryRelief {
  spare(): boolean;
  shed(): MemoryShed | null;
}

/**
 * The scopes that free memory their own way when the guard picks them: the
 * agent browser (`memoryRelief` in `browser.ts`). With nothing to spare,
 * every process of such a scope counts as protected, so none is picked.
 */
export class MemoryReliefs {
  readonly #byScope = new Map<ThreadId, MemoryRelief>();

  set(scope: ThreadId, relief: MemoryRelief): void {
    this.#byScope.set(scope, relief);
  }

  /** Before a guard sample: asks each relieved scope once whether it has anything to spare. */
  protect(processes: MemoryProcess[]): void {
    const spare = new Map<ThreadId, boolean>();
    for (const process of processes) {
      const relief = this.#byScope.get(process.threadId);
      if (relief === undefined) continue;
      if (!spare.has(process.threadId)) spare.set(process.threadId, relief.spare());
      if (!spare.get(process.threadId)) process.root = true;
    }
  }

  /** In place of the victim the guard picked: what its scope shed, false for nothing, undefined for a scope without relief. */
  shed(victim: MemoryProcess): MemoryShed | false | undefined {
    const relief = this.#byScope.get(victim.threadId);
    return relief === undefined ? undefined : relief.shed() ?? false;
  }
}
