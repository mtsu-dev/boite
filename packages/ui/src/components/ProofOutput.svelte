<script lang="ts">
  import type { MessagePart } from '@boite/contracts';
  import { fill, strings } from '../lib/strings';
  import type { Store } from '../lib/store.svelte';

  type Source = Extract<MessagePart, { type: 'text' }>['proofSource'];
  let { store, threadId, source }: { store: Store; threadId: string; source: Source } = $props();
  let expanded = $state(false);
  // Only request the original tool's journalled output while the reader wants it.
  const output = $derived(expanded && source && store.client
    ? store.client.call('messages.toolOutput', { threadId, messageId: source.messageId, toolId: source.toolId })
    : null);
</script>

{#if source}
  <details class="proof-output" bind:open={expanded} data-testid="proof-output">
    <summary class:failed={source.status === 'error'}>
      {source.status === 'error' ? strings.chat.proofError : strings.chat.proofDone}
      {#if source.exitCode != null} · {fill(strings.chat.toolExitCode, { code: String(source.exitCode) })}{/if}
      <span>{strings.chat.toolOutput}</span>
    </summary>
    {#if expanded}
      {#if output}
        {#await output}
          {strings.parts.loading}
        {:then result}
          <pre>{result.output || strings.chat.noOutput}</pre>
        {:catch}
          {strings.chat.proofUnavailable}
        {/await}
      {:else}
        {strings.chat.proofUnavailable}
      {/if}
    {/if}
  </details>
{:else}
  <div class="proof-output">{strings.chat.proofUnknown}</div>
{/if}

<style>
  details, div { margin-block-end: var(--space-2); font-size: var(--text-sm); color: var(--color-muted-foreground); }
  summary { cursor: pointer; }
  .failed { color: var(--color-danger); }
  span { margin-inline-start: var(--space-2); color: var(--color-foreground); text-decoration: underline; }
  pre { margin: var(--space-2) 0; padding: var(--space-2); border-radius: var(--radius-md); background: var(--color-surface-2); max-height: 40vh; overflow-x: hidden; overflow-y: auto; white-space: pre-wrap; overflow-wrap: anywhere; }
</style>
