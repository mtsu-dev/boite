<script lang="ts">
  let { terminal, work = false }: { terminal: boolean; work?: boolean } = $props();
</script>

<svg class="art" viewBox="0 0 138 100" fill="none" aria-hidden="true">
  <g stroke="var(--ink)" stroke-width="2.1" stroke-linecap="round" stroke-linejoin="round">
  <g transform="rotate(-7 54 45)"><rect x="10" y="15" width="97" height="67" rx="10" fill="var(--color-accent)"/></g>
  <rect x="13" y="15" width="100" height="68" rx="10" fill="{terminal ? 'var(--ink)' : 'var(--paper)'}"/>
  <g stroke="{terminal ? 'var(--paper)' : 'var(--ink)'}"><path d="M13 32h100" opacity=".24"/><path d="M24 24h.1m7 0h.1m7 0h.1" stroke-width="3.6"/></g>
  {#if terminal}<path d="m29 48 9 8-9 8m16 0h13" stroke="var(--color-accent)" stroke-width="4"/>
  {#if work}<g transform="rotate(6 96 63)"><path d="M93 57h22a4 4 0 0 1 4 4v29H93z" fill="var(--color-accent)"/><path d="M74 90V46a4 4 0 0 1 4-4h21a4 4 0 0 1 4 4v44z" fill="var(--paper)"/><path stroke-width="4" d="M83 52v2m11-2v2m-11 8v2m11-2v2m17 3v2m0 7v2"/><path fill="var(--color-accent)" d="M84 90V75h9v15z"/><path d="M68 90h57"/></g>
  {:else}<circle cx="94" cy="65" r="26" fill="var(--tint)"/><path d="m81 66 8 8 17-18" stroke-width="5"/>{/if}
  {:else}
  <path d="M26 48h37m-37 9h28m-28 9h13" stroke-width="4" stroke="var(--color-border)"/><circle cx="94" cy="65" r="29" fill="var(--tint)"/><circle cx="94" cy="57" r="9" fill="var(--color-accent)"/><path d="M76 87c1-21 35-21 36 0a29 29 0 0 1-36 0Z" fill="var(--color-accent)"/>
  {/if}
  </g></svg>

<style>
  .art {
    --ink: var(--color-foreground);
    --paper: var(--color-surface);
    --tint: color-mix(in oklab, var(--color-accent) 20%, var(--paper));
    width: 124px;
    max-width: 100%;
    margin: -4px 0 8px -4px;
  }
  @container (max-width: 560px) { .art { width: 86px; margin-bottom: 0; } }
</style>
