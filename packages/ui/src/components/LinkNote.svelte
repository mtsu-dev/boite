<script lang="ts">
  import type { ClientLink } from '@boite/contracts';
  import { TriangleAlert } from '@lucide/svelte';
  import { strings } from '../lib/strings';
  import Notice from './Notice.svelte';

  /** Beside a field that takes a credential: who else could read it on its way, once one is `typed`, or that none may leave from here. */
  let { link, typed = true }: { link: ClientLink | null; typed?: boolean } = $props();
  const detail = $derived(link === 'plain' ? strings.mcp.plainLinkSecrets : link === 'private' && typed ? strings.mcp.privateLinkSecrets : null);
</script>

{#if detail}<Notice icon={TriangleAlert} tone="caution" {detail} testid="link-note" />{/if}
