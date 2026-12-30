<script lang="ts">
  import { FileText, Film, Image, Music2 } from '@lucide/svelte';
  import { strings } from '../lib/strings';

  /** A file or a picture of an old conversation that Boite no longer keeps: its name, and that. */
  let { name, mimeType }: { name: string | null; mimeType: string } = $props();
  const kind = $derived(mimeType.split('/')[0]);
</script>

<div class="gone" data-testid="gone-file">
  {#if kind === 'image'}<Image size={18} strokeWidth={1.75} />{:else if kind === 'video'}<Film size={18} strokeWidth={1.75} />{:else if kind === 'audio'}<Music2 size={18} strokeWidth={1.75} />{:else}<FileText size={18} strokeWidth={1.75} />{/if}
  <span>
    <span class="name">{name || strings.composer.attachAlt}</span>
    <small>{kind === 'image' ? strings.chat.gone.picture : strings.chat.gone.file}</small>
  </span>
</div>

<style>
  .gone {
    display: flex;
    align-items: center;
    gap: 10px;
    width: fit-content;
    max-width: 100%;
    padding: 10px 12px;
    border: 1px solid var(--color-edge);
    border-radius: var(--radius-md);
    color: var(--color-muted-foreground);
    font-size: var(--text-sm);
  }

  .gone > :global(svg) { flex: none; }
  .gone > span { display: flex; flex-direction: column; gap: 3px; min-width: 0; }
  .name { color: var(--color-foreground); overflow-wrap: anywhere; }
  small { font-size: var(--text-sm); }
</style>
