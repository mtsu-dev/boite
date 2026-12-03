/** Changes are retained only while a list response is waiting to be applied. */
export class SnapshotReads<T extends { id: string }> {
  #sequence = 0;
  #reads = new Set<SnapshotRead<T>>();
  /** Applied reads that left rows to newer ones, until those end. */
  #leaving = new Set<SnapshotRead<T>>();
  constructor(private readonly group: (row: T) => string) {}

  /**
   * A read that `protect`s owns its rows against older reads still out. One
   * that does not leaves them their rows: an older read that will land the
   * same rows anyway, its own answer reaching them through `change`.
   */
  begin(scope = 'all', protect = true): SnapshotRead<T> {
    const sequence = ++this.#sequence;
    if (protect) for (const older of this.#reads) {
      if (scope === 'all' || older.scope === 'all' || older.scope === scope) older.protect(scope, sequence);
    }
    const read = new SnapshotRead(scope, sequence, this.group, (applied) => {
      this.#reads.delete(read);
      for (const older of [...this.#reads, ...this.#leaving]) older.release(scope, sequence, applied);
      for (const left of this.#leaving) if (!left.leaving) this.#leaving.delete(left);
      if (read.leaving) this.#leaving.add(read);
    });
    this.#reads.add(read);
    return read;
  }

  change(id: string, row: T | null): void {
    for (const read of this.#reads) { read.changes.set(id, row); read.patches.delete(id); }
  }

  /** Some fields of a row changed: a read in flight lands them over its fresh row and keeps the rest of that row. */
  patch(id: string, fields: Partial<T>): void {
    for (const read of this.#reads) {
      const changed = read.changes.get(id);
      if (changed) read.changes.set(id, { ...changed, ...fields });
      else if (changed === undefined) read.patches.set(id, { ...read.patches.get(id), ...fields });
    }
  }

  clear(): void {
    for (const read of this.#reads) read.cancel();
    for (const left of this.#leaving) left.abandon();
    this.#leaving.clear();
  }
}

export class SnapshotRead<T extends { id: string }> {
  readonly changes = new Map<string, T | null>();
  readonly patches = new Map<string, Partial<T>>();
  readonly protected = new Map<string, { pending: Set<number>; applied: boolean }>();
  /** `apply` left some rows to newer reads, which may still give them up. */
  deferred = false;
  /**
   * After a deferred `apply`: true once every newer read it left rows to has
   * ended and landed them, false when one ended without (a press given up) or
   * the reads were cleared, so those rows are still the held ones.
   */
  leftRows: Promise<boolean> | null = null;
  #settleLeft: ((complete: boolean) => void) | null = null;
  #lost = false;
  active = true;
  constructor(readonly scope: string, readonly sequence: number, private readonly group: (row: T) => string, private readonly close: (applied: boolean) => void) {}

  protect(scope: string, sequence: number): void {
    const entry = this.protected.get(scope) ?? { pending: new Set<number>(), applied: false };
    entry.pending.add(sequence); this.protected.set(scope, entry);
  }

  release(scope: string, sequence: number, applied: boolean): void {
    const entry = this.protected.get(scope);
    if (!entry?.pending.delete(sequence)) return;
    entry.applied ||= applied;
    if (!entry.applied && entry.pending.size === 0) {
      this.protected.delete(scope);
      if (this.#settleLeft) this.#lost = true;
    }
    if (this.#settleLeft && this.#ended()) this.#settle(!this.#lost);
  }

  #ended(): boolean { return [...this.protected.values()].every(held => held.pending.size === 0); }
  /** Waits on newer reads after a deferred `apply`. */
  get leaving(): boolean { return this.#settleLeft !== null; }
  abandon(): void { this.#settle(false); }
  #settle(complete: boolean): void {
    const settle = this.#settleLeft;
    this.#settleLeft = null;
    this.protected.clear();
    settle?.(complete);
  }

  /** Fresh unrelated rows still land; newer reads and events own their rows. */
  apply(fresh: readonly T[], held: readonly T[]): T[] {
    if (!this.active) return [...held];
    this.deferred = this.protected.size > 0;
    const rows = this.preview(fresh, held);
    if (this.deferred) {
      this.leftRows = new Promise(resolve => { this.#settleLeft = resolve; });
      // The newer reads may all have landed already: nothing is left to wait for.
      if (this.#ended()) this.#settle(true);
    }
    this.#finish(true);
    return rows;
  }

  /** The first page can paint while this read still collects events for the final list. */
  preview(fresh: readonly T[], held: readonly T[]): T[] {
    if (!this.active) return [...held];
    const owned = (row: T) => this.scope === 'all' || this.group(row) === this.scope;
    const protectedRow = (row: T) => this.protected.has('all') || this.protected.has(this.group(row));
    const rows = new Map(held.filter(row => !owned(row) || protectedRow(row)).map(row => [row.id, row]));
    for (const row of fresh) if (owned(row) && !protectedRow(row) && !this.changes.has(row.id)) rows.set(row.id, row);
    for (const [id, changed] of this.changes) {
      const row = changed ?? rows.get(id) ?? fresh.find(row => row.id === id);
      if (row && (!owned(row) || protectedRow(row))) continue;
      if (changed) rows.set(id, changed); else rows.delete(id);
    }
    for (const [id, fields] of this.patches) {
      const row = rows.get(id);
      if (row && owned(row) && !protectedRow(row)) rows.set(id, { ...row, ...fields });
    }
    return [...rows.values()];
  }

  cancel(): void { this.#finish(false); }
  #finish(applied: boolean): void {
    if (!this.active) return;
    this.active = false;
    this.close(applied);
    this.changes.clear();
    this.patches.clear();
    if (!this.#settleLeft) this.protected.clear();
  }
}

/** Preserve held row identity while applying a current authoritative list. */
export function retainRows<T extends { id: string }>(held: readonly T[], fresh: T[]): T[] {
  const rows = new Map(held.map(row => [row.id, row]));
  return fresh.map(next => {
    const row = rows.get(next.id);
    if (!row || row === next) return next;
    const target = row as Record<string, unknown>, source = next as Record<string, unknown>;
    for (const key of Object.keys(target)) if (!(key in source)) delete target[key];
    for (const [key, value] of Object.entries(source)) if (!Object.is(target[key], value)) target[key] = value;
    return row;
  });
}
