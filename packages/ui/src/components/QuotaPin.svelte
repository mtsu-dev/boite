<script lang="ts">
  import { Pin, PinOff } from '@lucide/svelte';
  import { pinnedQuotas } from '../lib/pinned-quotas.svelte';
  import { strings } from '../lib/strings';
  /** `labelled` writes the words beside the icon: on the Limits page the pin acts on a card shown elsewhere, so the icon alone says too little. */
  let { labelled = false }: { labelled?: boolean } = $props();
  let label = $derived(pinnedQuotas.current.pinned ? strings.quotas.unpin : strings.quotas.pin);
</script>

<button type="button" class={labelled ? 'ghost small pin' : 'ghost icon'} aria-label={labelled ? undefined : label} title={labelled ? strings.quotas.pinHint : label} aria-pressed={pinnedQuotas.current.pinned} data-testid="quota-pin"
  onclick={() => pinnedQuotas.set(!pinnedQuotas.current.pinned)}>
  {#if pinnedQuotas.current.pinned}<PinOff size={16} />{:else}<Pin size={16} />{/if}
  {#if labelled}<span class="ui-label">{label}</span>{/if}
</button>

<style>
  .pin { gap: 6px; }
</style>
