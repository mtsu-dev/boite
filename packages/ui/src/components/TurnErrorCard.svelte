<script lang="ts">
  import ErrorCard from './ErrorCard.svelte';
  import RetryCountdown from './RetryCountdown.svelte';
  import type { FailedCall } from '../lib/one-status';
  import type { Store } from '../lib/store.svelte';
  import { strings } from '../lib/strings';
  import type { ThreadRetry } from '@boite/contracts';
  import type { Snippet } from 'svelte';

  /**
   * The error card of the open thread's last failed turn (`cardResume`): its
   * one button resumes the turn in its own session, the prompt is not sent
   * again. While the core plans that resume by itself, the card counts it
   * down and the button sends it now; Do not resume gives it up and leaves
   * the button.
   */
  let { store, message, call, reconnect, resume, history }: {
    store: Store; message: string; call: FailedCall | null; reconnect?: () => void;
    resume: { turnId: string; planned: ThreadRetry | null } | null;
    /** The earlier attempts a run of failures folds under its last one (`FailedAttempts`). */
    history?: Snippet;
  } = $props();
  let pending = $state(false);
  let disabled = $derived(pending || store.connection !== 'ready');

  async function run(action: (threadId: string) => Promise<void>) {
    const threadId = store.openThread?.id;
    if (!threadId || disabled) return;
    pending = true;
    try { await action(threadId); }
    finally { pending = false; }
  }
  const resumeNow = () => run(threadId => store.resumeTurn({ threadId, turnId: resume!.turnId, expectedSelectionVersion: store.openThread?.selectionVersion ?? 0 }));
  const giveUp = () => run(threadId => store.cancelRetry(threadId));
</script>

{#snippet countdown()}<RetryCountdown retry={resume!.planned!} />{/snippet}
{#snippet cancel()}
  <button type="button" class="small" data-testid="error-resume-cancel" {disabled} onclick={giveUp}><span class="ui-label">{strings.thread.retryLimitCancel}</span></button>
{/snippet}

<ErrorCard {message} {call} {reconnect} retry={resume ? () => void resumeNow() : undefined} retryDisabled={disabled}
  retryLabel={resume?.planned ? strings.chat.resumeNow : strings.thread.resumeInterrupted}
  planned={resume?.planned ? countdown : undefined} more={resume?.planned ? cancel : undefined} {history} />
