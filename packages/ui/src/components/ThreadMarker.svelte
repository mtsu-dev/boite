<script lang="ts" module>
  import type { Message } from '@boite/contracts';
  import { movedBy, newConversationOf, startedFrom } from '../lib/message-display';
  import { userRunOf } from '../lib/user-run';

  /** Whether a system message is one of these markers rather than a step or a line of text of its turn. */
  export function isMarker(message: Message): boolean {
    return !!(movedBy(message) || newConversationOf(message) || startedFrom(message) || userRunOf(message));
  }
</script>

<script lang="ts">
  import type { Store } from '../lib/store.svelte';
  import MoveMarker from './MoveMarker.svelte';
  import NewConversationMarker from './NewConversationMarker.svelte';
  import SpawnMarker from './SpawnMarker.svelte';
  import UserRunCard from './UserRunCard.svelte';

  /**
   * A timeline row the thread itself records, not the agent: a move, a mochi's
   * new conversation, a thread this one started, or a command the user ran.
   */
  let { store, threadId, message }: { store: Store; threadId: string; message: Message } = $props();
  let moved = $derived(movedBy(message));
  let fresh = $derived(newConversationOf(message));
  let started = $derived(startedFrom(message));
  let run = $derived(userRunOf(message));
</script>

{#if moved}<MoveMarker notice={moved} />
{:else if fresh}<NewConversationMarker {store} {threadId} notice={fresh} />
{:else if started}<SpawnMarker {store} link={started} direction="to" />
{:else if run}<UserRunCard {store} {threadId} messageId={message.id} part={run} />
{/if}
