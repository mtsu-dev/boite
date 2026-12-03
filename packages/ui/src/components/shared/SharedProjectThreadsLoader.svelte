<script lang="ts">
  import type { ComponentProps } from 'svelte';
  import { contactsParts } from '../../lib/contacts-entry';
  import { sharedProjectThreads } from '../../lib/deferred-parts';
  import { strings } from '../../lib/strings';
  import Deferred from '../Deferred.svelte';
  import type SharedProjectThreads from './SharedProjectThreads.svelte';

  let { children: localThreads, ...props }: ComponentProps<typeof SharedProjectThreads> = $props();
</script>

<div class="threads">
  {@render localThreads?.()}
  {#if props.active && contactsParts}
    <Deferred part={sharedProjectThreads} quiet>
      {#snippet failure(retry)}
        <p role="alert">{strings.parts.failed} <button type="button" onclick={retry}>{strings.common.retry}</button></p>
      {/snippet}
      {#snippet children(SharedProjectThreads)}<SharedProjectThreads {...props} />{/snippet}
    </Deferred>
  {/if}
</div>

<style>
  .threads { display: flex; flex-direction: column; min-width: 0; }
  .threads > :global(.shared-local-person) { order: -1; }
</style>
