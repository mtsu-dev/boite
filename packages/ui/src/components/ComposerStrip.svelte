<script lang="ts">
  import JumpLatest from './JumpLatest.svelte';
  import { latest } from '../lib/latest.svelte';

  /**
   * The slot above the composer's foot. At rest it has no height of its own,
   * so no band opens between the last message and the composer. While the
   * reader is scrolled up it holds the way back to the latest message in its
   * own band: the timeline ends above it, so the pill never covers the last
   * lines of the conversation. What waits (a decision out of view, the
   * subagents, the queued messages) is the foot under it (`ComposerFoot`);
   * toasts have their own slot above it (`toastSlot`).
   */
  const open = $derived(latest.behind && latest.jump !== null);
</script>

<div class="strip" class:open data-testid="composer-strip">
  <JumpLatest />
</div>

<style>
  .strip {
    display: flex;
    justify-content: center;
    width: 100%;
    max-width: var(--content);
    margin: 0 auto;
  }
  .strip.open { padding-bottom: var(--space-2); }
</style>
