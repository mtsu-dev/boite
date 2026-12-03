import type { Project, ThreadId } from '@boite/contracts';
import { rm } from 'node:fs/promises';
import type { CheckoutGit } from '../checkout-recovery.ts';
import type { Core } from '../core.ts';
import { removeDir } from '../fs-retry.ts';
import { logMessageOf } from '../log-errors.ts';
import { withVacantCheckout } from '../checkout-removal.ts';
import { applyArgs, discardCapturedFiles, patchState, type ImportedPatch } from './move-workspace-state.ts';

const SETTING = 'draftReservationOwnership';
export const DRAFT_CLEANUP_TIMEOUT_MS = 10_000;

/** Private intent written before the first mutation, never a visible conversation. */
export interface DraftOwnership {
  threadId: ThreadId;
  project: Project;
  path: string;
  branch: string | null;
  base?: string;
  kind: 'draft' | 'incognito' | 'worktree';
  imported?: { directory: string; patches: ImportedPatch[] };
}

export type BeforeDraftMutation = ((ownership: DraftOwnership) => (() => void) | void) & { assertActive?: (threadId: ThreadId) => void };

export class DraftReservationLedger {
  constructor(private readonly core: Core) {}

  list(): DraftOwnership[] {
    return (this.core.journal.getSetting(SETTING) as DraftOwnership[] | undefined) ?? [];
  }

  record(ownership: DraftOwnership): () => void {
    this.core.journal.setSetting(SETTING, [...this.list().filter(item => item.threadId !== ownership.threadId), ownership]);
    return () => this.forget(ownership.threadId);
  }

  forget(threadId: ThreadId): void {
    const records = this.list();
    const imported = records.find(item => item.threadId === threadId)?.imported;
    const remaining = records.filter(item => item.threadId !== threadId);
    if (remaining.length) this.core.journal.setSetting(SETTING, remaining);
    else this.core.journal.deleteSetting(SETTING);
    if (imported) this.core.bus.whenCommitted(() => {
      void rm(imported.directory, { recursive: true, force: true }).catch(error => {
        this.core.log('warn', `thread move patch cleanup: ${logMessageOf(error)}`, { threadId });
      });
    });
  }

  /** Publication wins, including a crash after journal commit but before intent removal. */
  async cleanup(ownership: DraftOwnership): Promise<boolean> {
    try {
      // A stop request can leave the agent alive during its native termination grace.
      // Keep both its folder and durable ownership until its actual exit is recorded.
      await this.core.procs.waitForExit(ownership.threadId);
    } catch (error) {
      this.core.log('warn', `draft cleanup retained for ${ownership.path}: ${logMessageOf(error)}`, { threadId: ownership.threadId });
      return false;
    }
    if (this.core.journal.getThread(ownership.threadId)) {
      this.forget(ownership.threadId);
      return true;
    }
    // A failed exclusive mkdir can revoke its intent: the competing folder is not ours.
    if (!this.list().some(item => item.threadId === ownership.threadId && item.path === ownership.path)) return true;
    try {
      const removed = ownership.kind === 'worktree' && ownership.branch
        ? await this.core.worktrees.remove(ownership.threadId, ownership.project, { path: ownership.path, branch: ownership.branch, base: ownership.base },
          DRAFT_CLEANUP_TIMEOUT_MS, undefined, ownership.imported ? (cwd, git, capture) => this.#undoImport(ownership, cwd, git, capture) : undefined)
        : await withVacantCheckout(this.core, ownership.project, ownership.path,
          () => removeDir(ownership.path, message => this.core.log('warn', message)));
      if (removed) this.forget(ownership.threadId);
      return removed;
    } catch (error) {
      this.core.log('warn', `draft cleanup retained for ${ownership.path}: ${logMessageOf(error)}`, { threadId: ownership.threadId });
      return false;
    }
  }

  async #undoImport(ownership: DraftOwnership, cwd: string, git: CheckoutGit, capture: (names: string[]) => Promise<string>): Promise<void> {
    const patches = ownership.imported!.patches;
    for (const { path, staged, names, before, after } of [...patches].reverse()) {
      // An import recorded by an earlier build hashed its state without intent-to-add flags.
      const legacy = !before.startsWith('v2:');
      if (staged === true) {
        // Undoing the unstaged patch restores the indexed bytes with new file metadata.
        // Refresh the index's stat cache before git apply --index checks those bytes.
        const refreshed = await git(['update-index', '-q', '--refresh']);
        if (refreshed.code !== 0) throw new Error(refreshed.stderr.trim() || 'could not refresh the checkout index');
      }
      const state = await patchState(cwd, names, git, legacy);
      if (state !== before) {
        if (state !== after) throw new Error(`the files changed after import: ${names.join(', ')}`);
        if (staged === 'raw') {
          // Recheck the index and bytes after the files leave their names. Until then the
          // checkout removal journal can put the originals back, including after a crash.
          const saved = await capture(names);
          const discarded = await discardCapturedFiles(saved, names, async () =>
            await patchState(saved, names, git, legacy) === after && await patchState(cwd, names, git, legacy) === before);
          if (!discarded) {
            throw new Error(`could not verify that imported files were unchanged and free of writers: ${names.join(', ')}`);
          }
        } else {
          const result = await git([...applyArgs(staged), '--reverse', '--', path]);
          if (result.code !== 0 || await patchState(cwd, names, git, legacy) !== before) {
            throw new Error(result.stderr.trim() || `could not restore the original state of ${names.join(', ')}`);
          }
        }
      }
      patches.pop();
      this.record(ownership);
    }
  }

  async recover(): Promise<void> {
    // Sequential so a crash backlog never starts one git process per stored intent.
    for (const ownership of this.list()) await this.cleanup(ownership);
  }
}
