<script lang="ts">
  import { GitMerge, History } from '@lucide/svelte';
  import Notice from './Notice.svelte';
  import { Closing } from '../lib/closing.svelte';
  import { toastSlot } from '../lib/notify-corner';
  import { rewindNotice, type RewindNoticeText } from '../lib/store/rewound-files.svelte';
  import { strings } from '../lib/strings';

  /**
   * What an edit of a sent message did to the files (`rewindNotice`): how many
   * it restored, or the files it left as they are because a Git operation and
   * another edit both changed them. Nothing failed, so it is a notice, not an
   * error; it stays until dismissed or replaced by the next rewind's.
   */
  const toast = new Closing();
  let shown = $state<RewindNoticeText | null>(null);

  $effect(() => {
    const current = rewindNotice.current;
    if (!current) { toast.hide(); return; }
    shown = current;
    toast.show();
  });
</script>

{#if toast.shown}
  <div class="toast-slot" use:toastSlot>
    <div class="toast" class:closing={toast.closing} use:toast.attach onanimationend={toast.end}>
      <Notice icon={shown?.kind === 'restored' ? History : GitMerge} floating testid="rewind-toast" dismissId="rewind-toast-dismiss" title={shown?.title ?? strings.composer.filesGitTitle} detail={shown?.text ?? ''} ondismiss={() => rewindNotice.dismiss()} />
    </div>
  </div>
{/if}

<style>
  .toast { animation: rise var(--motion-duration) var(--motion-curve) var(--motion-lead); }
  .toast.closing {
    animation: fade-out var(--motion-duration) var(--motion-curve) var(--motion-lead);
    pointer-events: none;
  }
</style>
