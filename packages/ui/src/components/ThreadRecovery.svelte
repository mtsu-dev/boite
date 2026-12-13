<script lang="ts">
  import PrivateText from './PrivateText.svelte';
  import { PauseCircle } from '@lucide/svelte';
  import Notice from './Notice.svelte';
  import ResumeTurnControls from './ResumeTurnControls.svelte';
  import { clockTime, providerName } from '../lib/format';
  import { accountName } from '../lib/account-name';
  import type { Store } from '../lib/store.svelte';
  import { fill, strings } from '../lib/strings';
  import { LIMIT_SWITCH_NO_QUOTA } from '@boite/contracts';
  import { folderTrouble } from '../lib/folder-recovery.svelte';
  import { cardResume } from '../lib/one-status';

  let { store }: { store: Store } = $props();
  let pending = $state(false);
  let held = $derived(store.scheduler?.queued.find(entry => entry.threadId === store.openThread?.id && entry.queueHold));
  // A thread without its folder says so on its own card, with the ways out: one card only. So does a failed
  // turn whose error card holds its Resume (`cardResume`).
  let interrupted = $derived.by(() => {
    const recovery = store.openThread?.recovery ?? null;
    if (!recovery || store.openThread?.retry || folderTrouble(store.openThread, store.openProject)) return null;
    return cardResume(store)?.turnId === recovery.turnId ? null : recovery;
  });
  // The core's fixed reason in the user's language; any other detail is the agent's or the provider's own words.
  let detail = $derived(interrupted?.detail === LIMIT_SWITCH_NO_QUOTA ? strings.thread.resumeNoQuota : interrupted?.detail);
  let execution = $derived(store.openThread?.turns.find(turn => turn.id === held?.turnId)?.execution);
  let account = $derived(execution ? store.accounts.find(entry => entry.id === execution.accountId) : undefined);
  let target = $derived(execution ? fill(strings.thread.recoveryTarget, {
    model: execution.model ?? providerName(store, execution.providerId),
    account: account ? accountName(account) : execution.accountId,
  }) : null);

  async function recover(action: 'resume' | 'discard') {
    if (!held || pending) return;
    const { threadId, turnId } = held;
    pending = true;
    try { await store.recoverTurn(threadId, turnId, action); }
    finally { pending = false; }
  }
</script>

{#snippet choices()}
  <button type="button" class="small primary" disabled={pending || store.connection !== 'ready'} onclick={() => recover('resume')}><span class="ui-label">{strings.thread.recoveryResume}</span></button>
  <button type="button" class="small" disabled={pending || store.connection !== 'ready'} onclick={() => recover('discard')}><span class="ui-label">{strings.thread.recoveryDiscard}</span></button>
{/snippet}

{#if held}
  <!-- The one notice form: what is held, where it would go, Resume or Discard. -->
  <Notice icon={PauseCircle} testid="thread-recovery" title={strings.thread.recoveryTitle} detail={strings.thread.recoveryBody} docked actions={choices}>
    {#if target}<span class="target"><PrivateText text={target} /></span>{/if}
  </Notice>
{:else if interrupted}
  {@const quota = interrupted.kind === 'usage-limit'}
  {@const reset = interrupted.resetsAt}
  <!-- The selection was read and found spent: no reset line, its unknown reset would read as the reason. -->
  {@const spent = interrupted.detail === LIMIT_SWITCH_NO_QUOTA}
  {#snippet resume()}
    <ResumeTurnControls {store} recovery={interrupted!} />
  {/snippet}
  <Notice icon={PauseCircle} testid="thread-interrupted" title={quota ? strings.thread.retryLimitTitle : strings.thread.retryContinueTitle}
    detail={quota ? reset == null ? spent ? undefined : strings.thread.resumeUnknownReset : fill(strings.thread.resumeKnownReset, { time: clockTime(reset, Date.now()) })
      : detail ? undefined : strings.thread.resumeInterruptedBody}
    docked actions={resume}>
    {#if detail}<span class="target"><PrivateText text={detail} /></span>{/if}
  </Notice>
{/if}

<style>
  .target { display: block; margin-top: 2px; overflow-wrap: anywhere; }
</style>
