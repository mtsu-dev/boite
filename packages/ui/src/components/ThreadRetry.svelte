<script lang="ts">
  import { Hourglass } from '@lucide/svelte';
  import Notice from './Notice.svelte';
  import ResumeTurnControls from './ResumeTurnControls.svelte';
  import RetryCountdown from './RetryCountdown.svelte';
  import { cardResume } from '../lib/one-status';
  import type { Store } from '../lib/store.svelte';
  import { strings } from '../lib/strings';

  /**
   * What the core will try again by itself on the open thread: the next try
   * of a turn the model refused at capacity, the resume of a thread a usage
   * limit stopped, or of a turn that stopped before its answer, with its
   * countdown and a way to give it up. Stop does the same from the composer.
   * A failed turn whose error card holds its resume counts down there
   * instead (`cardResume`): one notice for one stop.
   */
  let { store }: { store: Store } = $props();
  let retry = $derived(store.openThread?.retry && !cardResume(store)?.planned ? store.openThread.retry : null);
  let recovery = $derived(store.openThread?.recovery ?? null);
  let pending = $state(false);

  let title = $derived(!retry ? '' : retry.kind === 'capacity' ? strings.thread.retryCapacityTitle : retry.kind === 'auto-continue' ? strings.thread.retryContinueTitle : strings.thread.retryLimitTitle);

  async function cancel() {
    const threadId = store.openThread?.id;
    if (!threadId || pending) return;
    pending = true;
    try { await store.cancelRetry(threadId); }
    finally { pending = false; }
  }
</script>

{#snippet giveUp()}
  {#if retry?.kind === 'usage-limit' && recovery?.turnId === retry.turnId}
    <ResumeTurnControls {store} {recovery} />
  {/if}
  <button type="button" class="small" data-testid="thread-retry-cancel" disabled={pending || store.connection !== 'ready'} onclick={cancel}>
    <span class="ui-label">{retry?.kind === 'capacity' ? strings.thread.retryCapacityCancel : strings.thread.retryLimitCancel}</span>
  </button>
{/snippet}

{#if retry}
  <!-- The one notice form, on the conversation's column: what will run again, its countdown, the way to give it up. -->
  <Notice icon={Hourglass} testid="thread-retry" kind={retry.kind} {title} label={title} docked actions={giveUp}>
    <RetryCountdown {retry} />
  </Notice>
{/if}
