import type { CompactionPolicy, CompactionTarget, Settings } from '@boite/contracts';

/** Absent types follow the common defaults, including later changes. */
export function compactionPolicy(settings: Partial<Settings> | null | undefined, target?: CompactionTarget): CompactionPolicy {
  return (target ? settings?.compactionByType?.[target] : undefined) ?? {
    autoCompact: settings?.autoCompact ?? null,
    backgroundCompaction: settings?.backgroundCompaction === true,
    ...(settings?.compactionSummary === undefined ? {} : { compactionSummary: settings.compactionSummary }),
  };
}

/** Settings patches replace the map, so keep every other type and parameter. */
export function compactionPatch(settings: Partial<Settings> | null | undefined, target: CompactionTarget | undefined, patch: Partial<CompactionPolicy>): Partial<Settings> {
  return target ? { compactionByType: { ...settings?.compactionByType, [target]: { ...compactionPolicy(settings, target), ...patch } } } : patch;
}

/** A patch, or one built from the policy the previous write left. */
export type CompactionEdit = Partial<CompactionPolicy> | ((policy: CompactionPolicy) => Partial<CompactionPolicy> | null);

type SettingsOwner = { readonly settings: Partial<Settings> | null | undefined; saveSettings(patch: Partial<Settings>): Promise<boolean> };

/**
 * The writes of one compaction card, one after the other. A per-type patch
 * replaces the whole `compactionByType` map, so each is built from the
 * settings the previous answer left, never from those seen when it was asked:
 * a background switch flipped while a limit saves keeps the limit.
 */
export class CompactionWrites {
  #last: Promise<unknown> = Promise.resolve();

  /** A function patch reads the policy as the previous write left it and returns null when nothing changes. */
  save(machine: SettingsOwner, target: CompactionTarget | undefined, patch: CompactionEdit): Promise<boolean> {
    const sent = this.#last.catch(() => undefined).then(() => {
      const resolved = typeof patch === 'function' ? patch(compactionPolicy(machine.settings, target)) : patch;
      return resolved ? machine.saveSettings(compactionPatch(machine.settings, target, resolved)) : true;
    });
    this.#last = sent;
    return sent;
  }

  /** Resolves once every write asked so far, and any asked meanwhile, has an answer. */
  async idle(): Promise<void> {
    for (let seen = this.#last; ; seen = this.#last) {
      await seen.catch(() => undefined);
      if (seen === this.#last) return;
    }
  }
}
