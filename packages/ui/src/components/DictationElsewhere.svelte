<script lang="ts">
  /** What is being said has its menu beside the message box, and here where none is in view. It ends with the voice itself. */
  import { untrack } from 'svelte';
  import Deferred from './Deferred.svelte';
  import { parts } from '../lib/deferred-parts';
  import { dictations } from '../lib/dictations.svelte';
  import { toastSlot } from '../lib/notify-corner';
  import { voice } from '../lib/voice-prefs.svelte';

  /** `covered`: a phone's list, the settings or the panel are over the message box. */
  let { covered, onopen }: { covered: boolean; onopen: () => void } = $props();
  $effect(() => { dictations.covered = covered; });
  $effect(() => { if (!voice.current.enabled) untrack(() => dictations.rest()); });
</script>

{#if dictations.latest && dictations.alone}
  {@const one = dictations.latest}
  <div class="toast-slot" use:toastSlot>
    <Deferred part={parts.DictationPanel} floating>{#snippet children(DictationPanel)}<DictationPanel {one} elsewhere {onopen} />{/snippet}</Deferred>
  </div>
{/if}
