<script lang="ts">
  import { CircleAlert } from '@lucide/svelte';
  import { strings } from '../lib/strings';
  import Notice from './Notice.svelte';

  /** Somebody else wrote the file under an unsaved edit: which of the two stays. One that opens read only takes no edit. */
  let { readOnly, busy, keepMine, takeTheirs }: { readOnly: boolean; busy: boolean; keepMine: () => void; takeTheirs: () => void } = $props();
</script>

<div class="question">
  <Notice icon={CircleAlert} tone="caution" role="alert" testid="file-changed" title={strings.files.changedMeanwhile}>
    {#snippet actions()}
      {#if !readOnly}<button type="button" class="small" data-testid="file-keep-mine" disabled={busy} onclick={keepMine}><span class="ui-label">{strings.files.keepMine}</span></button>{/if}
      <button type="button" class="small" data-testid="file-take-theirs" disabled={busy} onclick={takeTheirs}><span class="ui-label">{strings.files.takeTheirs}</span></button>
    {/snippet}
  </Notice>
</div>

<style>
  .question { flex: none; padding: 6px 8px; }
</style>
