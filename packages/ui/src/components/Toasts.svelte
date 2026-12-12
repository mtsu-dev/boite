<script lang="ts">
  import UndoToast from './UndoToast.svelte';
  import FileLinkToast from './FileLinkToast.svelte';
  import RewindToast from './RewindToast.svelte';
  import ActionToast from './ActionToast.svelte';

  /**
   * The toasts that share the toasts' one home (`toastSlot`) and need nothing
   * of the page: the last archive's way back, a file link that could not
   * open, the files a rewind left for Git, and what happened off screen
   * with its one way there. `onerror` hears an undo that
   * failed.
   */
  let { onerror }: { onerror: (error: unknown) => void } = $props();
</script>

<UndoToast {onerror} />
<FileLinkToast />
<RewindToast />
<ActionToast />
