<script lang="ts">
  import { Activity, ChevronRight } from '@lucide/svelte';
  import type { Account, Message, Turn } from '@boite/contracts';
  import type { Store } from '../lib/store.svelte';
  import { clockTime, exactTime } from '../lib/format';
  import { fill, strings } from '../lib/strings';
  import { promptText } from '../lib/message-display';
  import { keptText } from '../lib/kept-words';
  import TurnErrorCard from './TurnErrorCard.svelte';
  import { cardResume, failedCall } from '../lib/one-status';
  import Prose from './Prose.svelte';
  import TurnSummary from './TurnSummary.svelte';
  import MessageActions from './MessageActions.svelte';
  import AssistantMessage from './AssistantMessage.svelte';

  let { store, threadId, messages, turns, signedOut, canFork, reveal, oninspect }: {
    store: Store; threadId: string; messages: readonly Message[]; turns: Turn[];
    signedOut: Account | null; canFork: boolean; reveal: { id: string } | null;
    oninspect: (opening: boolean) => void;
  } = $props();
  let expanded = $state(false);
  const attempts = $derived(messages.filter(message => message.role === 'assistant'));
  const errors = (message: Message) => message.parts.filter(part => part.type === 'error').map(part => keptText(part.message)).join('\n');
  const first = $derived(turns.find(turn => turn.id === attempts[0]?.turnId));
  const last = $derived(turns.find(turn => turn.id === attempts.at(-1)?.turnId));
  const account = $derived(store.owner ? signedOut : null);
  /** The run's last attempt is the thread's failed last turn: its card resumes it, as a lone failure's does (`cardResume`). */
  const resumable = $derived(store.openThread?.id === threadId ? cardResume(store) : null);
  function reconnect() { if (account) store.openConnect(account.providerId, account.id); }
  $effect(() => { if (reveal && messages.some(message => message.id === reveal.id)) expanded = true; });
</script>

<div data-testid="failed-attempts">
  <TurnErrorCard {store} message={errors(attempts.at(-1)!)} call={failedCall(attempts.at(-1)!)} reconnect={account ? reconnect : undefined}
    resume={!account && resumable?.turnId === attempts.at(-1)?.turnId ? resumable : null}>
    {#snippet history()}
      <details bind:open={expanded} data-testid="failed-attempts-history" ontoggle={event => { if (!event.currentTarget.open) oninspect(false); }}>
        <summary data-testid="failed-attempts-toggle" onclick={() => { if (!expanded) oninspect(true); }}>
          <ChevronRight size={14} strokeWidth={1.75} />
          <span class="ui-label">{fill(strings.chat.failedAttempts, { count: String(attempts.length) })}</span>
          {#if first && last}<span class="range" title={`${exactTime(first.startedAt ?? first.queuedAt)} - ${exactTime(last.finishedAt ?? last.queuedAt)}`}>{clockTime(first.startedAt ?? first.queuedAt)} - {clockTime(last.finishedAt ?? last.queuedAt)}</span>{/if}
        </summary>
        {#if expanded}
          <div class="history">
            {#each messages as message (message.id)}
              <div class="entry" data-mid={`failure:${message.id}`} data-testid="failed-attempt-entry">
                {#if message.role === 'system'}
                  <div class="wake" data-testid="message-system" role="note" aria-label={strings.chat.system}><Activity size={13} aria-hidden="true" /><div>{#each message.parts as part}{#if part.type === 'text'}<Prose text={promptText(part)} {store} {threadId} />{/if}{/each}</div></div>
                {:else}
                  {@const turn = turns.find(turn => turn.id === message.turnId)}
                  <AssistantMessage {store} {threadId} {message} from={0} to={0} {signedOut} showModel={true} />
                  <pre data-testid="error-diagnostic">{errors(message)}</pre>
                  {#if turn}<TurnSummary {turn} clockOffset={store.clockOffset}>
                    {#snippet actions()}<MessageActions {store} text={() => errors(message)} fork={canFork ? worktree => void store.fork(message.id, { worktree }) : undefined} />{/snippet}
                  </TurnSummary>{/if}
                {/if}
              </div>
            {/each}
          </div>
        {/if}
      </details>
    {/snippet}
  </TurnErrorCard>
</div>

<style>
  /* In the card's action row: the fold takes the rest of it, its time range at the end. */
  details { flex: 1 1 auto; }
  summary { display: flex; align-items: center; flex-wrap: wrap; gap: 6px; min-height: var(--control-sm); border-radius: var(--radius-sm); color: var(--color-muted-foreground); font-size: var(--text-xs); cursor: pointer; list-style: none; }
  summary::-webkit-details-marker { display: none; }
  summary:hover { color: var(--color-foreground); }
  summary :global(svg) { transition: transform var(--dur-2) var(--ease-out-quint); flex: none; }
  details[open] summary :global(svg) { transform: rotate(90deg); }
  .range { margin-left: auto; font-variant-numeric: tabular-nums; font-size: var(--text-xs); }
  .history { margin-top: 10px; border-top: 1px solid var(--color-border); }
  .entry { min-width: 0; }
  .wake { display: flex; align-items: center; gap: 7px; margin-top: 16px; color: var(--color-muted-foreground); font-size: var(--text-xs); }
  .wake :global(svg) { flex: none; }
  pre { margin: 8px 0 0; padding: 10px 12px; border-radius: var(--radius-md); background: var(--color-surface-2); color: var(--color-muted-foreground); font-family: var(--font-mono); font-size: var(--text-xs); line-height: 1.65; white-space: pre-wrap; overflow-wrap: anywhere; user-select: text; }
  @media (max-width: 720px), (pointer: coarse) and (max-width: 960px) and (max-height: 500px) { summary { min-height: var(--control-touch); } }
</style>
