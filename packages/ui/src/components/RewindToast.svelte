<script lang="ts">
  import { GitMerge } from '@lucide/svelte';
  import Notice from './Notice.svelte';
  import { Closing } from '../lib/closing.svelte';
  import { toastSlot } from '../lib/notify-corner';
  import { rewindNotice } from '../lib/store/rewound-files.svelte';
  import { strings } from '../lib/strings';

  /**
   * Names the files an edit of a sent message left as they are because a Git
   * operation and another edit both changed them (`rewindNotice`). Nothing
   * failed, so it is a notice, not an error; it stays until dismissed or
   * replaced by the next rewind's.
   */
  const toast = new Closing();
  let text = $state('');

  $effect(() => {
    const current = rewindNotice.current;
    if (!current) { toast.hide(); return; }
    text = current.text;
    toast.show();
  });
</script>

{#if toast.shown}
  <div class="toast-slot" use:toastSlot>
    <div class="toast" class:closing={toast.closing} use:toast.attach onanimationend={toast.end}>
      <Notice icon={GitMerge} floating testid="rewind-toast" dismissId="rewind-toast-dismiss" title={strings.composer.filesGitTitle} detail={text} ondismiss={() => rewindNotice.dismiss()} />
    </div>
  </div>
{/if}

<style>
  .toast { animation: rise var(--motion-duration) var(--motion-curve); }
  .toast.closing {
    animation: fade-out var(--motion-duration) var(--motion-curve);
    pointer-events: none;
  }
</style>
