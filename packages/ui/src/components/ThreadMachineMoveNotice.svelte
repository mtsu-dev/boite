<script lang="ts">
  import { ArrowRightLeft, LoaderCircle } from '@lucide/svelte';
  import { machineMoveLocks, type ThreadMachineMove, type ThreadSummary } from '@boite/contracts';
  import type { Store } from '../lib/store.svelte';
  import { keptText } from '../lib/kept-words';
  import { fill, strings } from '../lib/strings';
  import { canMoveToMachine, machineMovePicker, mayMoveMachine } from '../lib/thread-machine-move.svelte';
  import { workspace } from '../lib/workspace.svelte';

  let { store, thread: source, move }: { store: Store; thread: ThreadSummary; move: ThreadMachineMove } = $props();
  let threadId = $derived(source.id);
  let labels = $derived(strings.threadMove.machine);
  let status = $derived(move.status === 'proposed' ? labels.proposed : fill(labels[move.status], { machine: move.target.machine }));
  let reason = $derived('reason' in move ? keptText(move.reason) : '');
  let transferring = $derived(move.status === 'moving' || move.status === 'confirming');
</script>

<div class="move-slot" class:replaces={machineMoveLocks(move)}>
  <div class="move-card" role="status" data-testid="thread-machine-move" data-status={move.status}>
    <span class="mark" aria-hidden="true">
      {#if transferring}<LoaderCircle class="spin" size={16} />{:else}<ArrowRightLeft size={16} />{/if}
    </span>
    <div class="words">
      <span class="ui-label">{status}</span>
      {#if reason}<p>{reason}</p>{/if}
    </div>
    {#if move.status === 'moved'}
      {@const { target, thread } = move}
      <button type="button" class="small primary" onclick={() => void workspace.openThreadLink(store, threadId, target.coreId, thread.threadId)}>{labels.open}</button>
    {:else if mayMoveMachine(store, 'threads.moveMachineCancel') && !transferring}
      <!-- A mochi goes with its settings, from its own page: a machine chosen here would be refused. -->
      {#if (move.status === 'proposed' || move.status === 'failed') && canMoveToMachine(store, source)}
        <button type="button" class="small primary" onclick={() => void machineMovePicker.open(store, threadId)}>{labels.choose}</button>
      {/if}
      <button type="button" class="small ghost" onclick={() => void store.cancelMachineMove(threadId)}>{move.status === 'waiting' ? strings.threadMove.cancelMove : labels.dismiss}</button>
    {/if}
  </div>
</div>

<style>
  .move-slot { display: flex; justify-content: center; width: min(calc(100% - 40px), var(--content)); margin: 0 auto; padding: 4px 0 8px; }
  .replaces { padding-bottom: 16px; }
  .move-card {
    display: flex; align-items: center; flex-wrap: wrap; gap: 8px 10px; min-width: 0; max-width: 100%; min-height: 48px;
    padding: 6px 8px 6px 14px; border: 1px solid var(--color-composer-edge); border-radius: var(--radius-composer);
    background: var(--color-composer-surface); box-shadow: var(--shadow-composer); font-size: var(--text-sm);
  }
  .mark { display: inline-flex; color: var(--color-muted-foreground); }
  .words { flex: 1 1 10rem; min-width: 0; font-weight: 500; overflow-wrap: anywhere; }
  p { margin: 2px 0 0; color: var(--color-muted-foreground); font-weight: 400; }
  button { flex: none; }
  @media (max-width: 720px), (pointer: coarse) and (max-width: 960px) and (max-height: 500px) {
    .move-slot { width: calc(100% - 20px); }
    .move-card { width: 100%; }
    button { min-height: 40px; }
  }
</style>
