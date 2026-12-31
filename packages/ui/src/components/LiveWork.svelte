<script lang="ts">
  import type { Message } from '@boite/contracts';
  import type { Snippet } from 'svelte';
  import type { LiveWork } from '../lib/live-work.svelte';
  import type { Now } from '../lib/live-work';
  import type { ActivityPart, ThinkingStep } from '../lib/tool-groups';
  import type { Store } from '../lib/store.svelte';
  import { wholePart } from '../lib/drawn-parts';
  import { machineAway } from '../lib/machine-away';
  import { textRevision } from '../lib/text-revisions';
  import ThinkingPart from './ThinkingPart.svelte';

  /*
   * What a turn at work is at, under the count of its steps since its last
   * sentence: what it thinks on two lines, then the call that runs, or
   * "Thinking" while it writes that thought. The last step keeps this place
   * until the next one begins, so the lines under it stay where they are. What
   * waits for the user comes last.
   */
  let { work, now, store, threadId, message, group }: {
    work: LiveWork;
    now: Now;
    store: Store;
    threadId: string;
    message: Message;
    /** Draws calls and permissions with all that a run's are given (`AssistantMessage`). */
    group: Snippet<[parts: ActivityPart[], shows: 'now' | undefined, besides: number]>;
  } = $props();

  const thought = $derived(message.parts[work.thought] as ThinkingStep | undefined);
  const does = $derived(message.parts[now.does] as ActivityPart | undefined);
  /** The call with the answer it was given, which it carries. */
  const call = $derived(does?.type === 'tool' ? [does, ...(now.answered < 0 ? [] : [message.parts[now.answered] as ActivityPart])] : null);
  const asks = $derived(now.asks.map(index => message.parts[index] as ActivityPart));
</script>

<div class="now" data-testid="live-work">
  {#if thought}
    {#key work.thought}
      <ThinkingPart says={work.says} text={thought.text} revision={textRevision(thought)} live={work.thought === work.writing} deferred={thought.textDeferred ?? false}
        load={() => store.loadThinking(threadId, message.id, wholePart(message, work.thought))} {store} {threadId} />
    {/key}
  {/if}
  {#if does?.type === 'thinking'}
    <ThinkingPart text="" live={now.does === work.writing && !machineAway(store)} startedAt={does.startedAt ?? null} finishedAt={does.finishedAt ?? null} />
  {:else if call && does?.type === 'tool'}
    {#key does.toolId}{@render group(call, 'now', now.besides)}{/key}
  {/if}
  {#if asks.length}{@render group(asks, undefined, 0)}{/if}
</div>

<style>
  /* Under the count of the steps before them, these lines read as that one does. */
  .now { --step-size: var(--instrument-size); display: flex; flex-direction: column; gap: var(--chat-part-gap); min-width: 0; }
</style>
