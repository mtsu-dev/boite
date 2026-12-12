import { accessRefusal, machineMoveLocks, type ThreadId, type ThreadMoveMachine, type ThreadSummary } from '@boite/contracts';
import { Closing } from './closing.svelte';
import { confirm } from './confirm.svelte';
import { errorText } from './errors';
import { focusedElement, restoreFocus } from './focus';
import type { Store } from './store.svelte';
import { fill, strings } from './strings';
import { canMove } from './thread-move.svelte';

/**
 * Whether the core lets this client call a move method: the owner, and the
 * owner's paired devices (`DEVICE_METHODS`), but not an agent, which only
 * proposes. A `hello` in flight counts as the owner, as `Connection.owner` does.
 */
export function mayMoveMachine(store: Store, method: 'threads.moveMachines' | 'threads.moveToMachine' | 'threads.moveMachineCancel'): boolean {
  return accessRefusal(method, { principal: store.principal ?? 'owner', threadId: null }) === null;
}

/** A Drafts conversation has no project folder to take along: the core refuses it until it moves to a project. */
export function canMoveToMachine(store: Store, thread: ThreadSummary): boolean {
  return mayMoveMachine(store, 'threads.moveToMachine') && store.core?.features?.threadMachineMove === true && !!store.group
    && canMove(thread) && !thread.teamId && !thread.councilId && !machineMoveLocks(thread.machineMove)
    && store.projects.find((project) => project.id === thread.projectId)?.kind !== 'drafts';
}

class MachineMovePicker {
  readonly popover = new Closing();
  request = $state.raw<{ store: Store; threadId: ThreadId; trigger: HTMLElement | null } | null>(null);
  targets = $state.raw<ThreadMoveMachine[]>([]);
  loading = $state(false);
  error = $state('');

  async open(store: Store, threadId: ThreadId, trigger = focusedElement()): Promise<void> {
    const client = store.client;
    if (!client || !mayMoveMachine(store, 'threads.moveMachines')) return;
    const request = { store, threadId, trigger };
    this.request = request;
    this.targets = [];
    this.error = '';
    this.loading = true;
    this.popover.show();
    try {
      const targets = await client.call('threads.moveMachines', { threadId });
      if (this.request === request && store.client === client) this.targets = targets;
    } catch (error) {
      if (this.request === request) this.error = errorText(error);
    } finally {
      if (this.request === request) this.loading = false;
    }
  }

  close(refocus = false): void {
    const trigger = this.request?.trigger ?? null;
    this.request = null;
    this.popover.hide();
    if (refocus) restoreFocus(trigger);
  }

  async pick(target: ThreadMoveMachine): Promise<void> {
    const request = this.request;
    if (!request) return;
    this.close();
    const labels = strings.threadMove.machine;
    if (!await confirm.ask({
      title: fill(labels.confirmTitle, { machine: target.machine }),
      body: labels.confirmBody,
      confirmLabel: labels.confirm,
      cancelLabel: strings.common.cancel,
    })) return;
    await request.store.moveToMachine(request.threadId, target.coreId, target.projectId);
  }
}

export const machineMovePicker = new MachineMovePicker();
