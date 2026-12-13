import { MAX_THREAD_RUNS, type Message, type ThreadId } from '@boite/contracts';
import { RpcFailure } from './client';
import { canRun, shellCommandOf } from './user-run';

export { canRun, shellCommandOf };
import { errorText } from './errors';
import { fill, strings } from './strings';
import type { Store } from './store.svelte';

function busyText(): string {
  return fill(strings.terminal.run.busy, { max: String(MAX_THREAD_RUNS) });
}

/** The core's refusal of a run past `MAX_THREAD_RUNS` at once, started from another window say, in the user's words. */
function refusalText(reason: unknown): string {
  const field = reason instanceof RpcFailure ? (reason.data as { field?: unknown } | undefined)?.field : undefined;
  return field === 'running' ? busyText() : errorText(reason);
}

export interface PendingRun { threadId: ThreadId; runId: string; messageId: string; command: string; stopping: boolean }

/** The commands this box started and whose message has not come yet. They belong to one composer and machine. */
export class ComposerRun {
  pending = $state<PendingRun[]>([]);

  clear(): void { this.pending = []; }

  /** The runs of this thread still waiting for their message: one that came leaves the list. */
  waiting(threadId: string | undefined, messages: readonly Pick<Message, 'id'>[]): PendingRun[] {
    if (!threadId) return [];
    const arrived = new Set(messages.map(message => message.id));
    return this.pending.filter(run => run.threadId === threadId && !arrived.has(run.messageId));
  }

  /**
   * Lets go of the runs of this thread whose message came. Called as messages arrive, not when the list is read: a
   * long thread later drops its oldest messages from memory, and a run whose message went with them is still done.
   */
  settle(threadId: string | undefined, messages: readonly Pick<Message, 'id'>[]): void {
    if (!threadId || !this.pending.some(run => run.threadId === threadId)) return;
    const arrived = new Set(messages.map(message => message.id));
    if (this.pending.some(run => run.threadId === threadId && arrived.has(run.messageId))) this.pending = this.pending.filter(run => run.threadId !== threadId || !arrived.has(run.messageId));
  }

  /** True means the text was a `!` command, including one refused here: it never reaches the agent. */
  submit(store: Store, key: string, prompt: string): boolean {
    const command = shellCommandOf(prompt);
    if (command === null) return false;
    const state = store.composerStates[key];
    const thread = store.openThread;
    let error: string | null = null;
    if (!store.owner) error = strings.terminal.run.ownerOnly;
    else if (!canRun(store) || !thread) error = strings.terminal.run.needsThread;
    else if (!command) error = strings.terminal.run.commandRequired;
    else if (state?.attachments.length || state?.previewReferences?.length) error = strings.terminal.run.textOnly;
    else if (state?.editing) error = strings.terminal.run.editing;
    else if (store.connection !== 'ready' || !store.client) error = strings.terminal.run.offline;
    if (error) { store.error = error; return true; }
    const client = store.client!, threadId = thread!.id;
    // The core would refuse one more: it stays in the box, as any refusal here.
    if (this.pending.filter(run => run.threadId === threadId).length >= MAX_THREAD_RUNS) { store.error = busyText(); return true; }
    store.editComposerText(key, '');
    void client.call('terminals.run', { threadId, command }).then(({ runId, messageId }) => {
      if (store.client === client) this.pending = [...this.pending, { threadId, runId, messageId, command, stopping: false }];
    }, reason => {
      store.error = refusalText(reason);
      // Refused: the command comes back to the box, unless something was written there since.
      if (!store.composerStates[key]?.text) store.editComposerText(key, prompt);
    });
    return true;
  }

  stop(store: Store, run: PendingRun): void {
    const client = store.client;
    if (!client || run.stopping) return;
    this.pending = this.pending.map(entry => entry.runId === run.runId ? { ...entry, stopping: true } : entry);
    void client.call('terminals.runStop', { threadId: run.threadId, runId: run.runId }).then(({ stopped }) => {
      // Ended already: its message is on its way, or the core that ran it is gone.
      if (!stopped) this.pending = this.pending.filter(entry => entry.runId !== run.runId);
    }, reason => {
      store.error = errorText(reason);
      this.pending = this.pending.map(entry => entry.runId === run.runId ? { ...entry, stopping: false } : entry);
    });
  }
}
