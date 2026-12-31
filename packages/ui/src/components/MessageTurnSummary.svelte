<script lang="ts">
  import { requestWork, type Message, type Turn } from '@boite/contracts';
  import type { Snippet } from 'svelte';
  import type { Store } from '../lib/store.svelte';
  import TurnSummary, { type SummaryMemory, type SummarySteps } from './TurnSummary.svelte';
  import { endsWhole } from '../lib/drawn-parts';
  import { lastHeard, machineAway } from '../lib/machine-away';
  import { runningCall } from '../lib/part-fold.svelte';
  import type { CompactionPart } from '../lib/tool-groups';

  let { store, threadId, turn, turns = [], message, messages, pointed = false, tucked = false, resting = false, steps, memory, compactions, actions, changes, carded = false, works = false }: {
    /** The failure has its own card: the line keeps its time and buttons, not a second failure mark. */
    carded?: boolean;
    /** The turn is at work and shows all it does above this line (`TurnSummary`). */
    works?: boolean;
    store: Store;
    threadId: string;
    turn: Turn;
    /** The shown thread's turns, to count what the request this turn carries on worked before it (`requestWork`). */
    turns?: Turn[];
    message: Message;
    /** The thread's messages as drawn: a call or a reasoning a fold leaves out shows no work of its own. */
    messages: Message[];
    /** The pointer is on one of the turn's answers, maybe not the one this summary closes. */
    pointed?: boolean;
    /** A phone's message whose buttons wait for a tap (`TurnSummary`). */
    tucked?: boolean;
    /** The turn the finished thread ends on: its line is the thread's footer (`TurnSummary`). */
    resting?: boolean;
    /** The turn's steps, out of sight, opened from the line. */
    steps?: SummarySteps;
    /** The memory pass that followed this turn, as a mark on the line. */
    memory?: SummaryMemory;
    /** The automatic compactions said on this turn's line. */
    compactions?: CompactionPart[];
    actions?: Snippet;
    /** The turn's change count, when it joins this line (`TurnSummary`), receiving middle and end-of-line items so DOM Tab order matches visual order. */
    changes?: Snippet<[Snippet?, Snippet?]>;
  } = $props();

  const active = $derived(turn.status === 'running' ? messages.filter(current => current.turnId === turn.id && current.role === 'assistant') : []);
  // A steering prompt moves the summary, but the preceding reasoning and tools keep working.
  // Only the last assistant message can be writing visible answer text.
  const activeContent = $derived(active.some(current => {
    const tail = current.parts.at(-1);
    return current.state === 'streaming' && endsWhole(current) && (tail?.type === 'thinking' && tail.finishedAt == null ||
      current.id === message.id && tail?.type === 'text' && tail.complete !== true && tail.text.trim().length > 0);
  }));
  const workedBefore = $derived(requestWork(turns).get(turn.id) ?? 0);
  // A running turn's closed waits come with its thread's row (`ThreadSummary.waited`), a closed turn's with itself.
  const waited = $derived(turn.status === 'running' && store.openThread?.id === threadId ? store.openThread.waited ?? 0 : 0);
</script>

<TurnSummary
  {store}
  {turn}
  {carded}
  {works}
  {workedBefore}
  {waited}
  clockOffset={store.clockOffset}
  progress={store.openThread?.id === threadId ? store.openThread.progress : undefined}
  activeTool={active.some(current => runningCall.of(current))}
  {activeContent}
  waiting={store.openThread?.status === 'waiting' && turn.status === 'running'}
  background={store.openThread?.turns.at(-1)?.id === turn.id ? store.openThread?.background ?? [] : []}
  stop={machineAway(store) ? undefined : () => void store.stop()}
  heard={machineAway(store) && store.openThread?.id === threadId ? lastHeard(store.openThread) : null}
  {pointed}
  {tucked}
  {resting}
  {steps}
  {memory}
  {compactions}
  {actions}
  {changes}
/>
