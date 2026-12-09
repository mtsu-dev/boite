<script lang="ts">
  import { Info } from '@lucide/svelte';
  import Notice from './Notice.svelte';
  import { Closing } from '../lib/closing.svelte';
  import { ACTION_NOTICE_MS, actionNotice, type ActionNoticeText } from '../lib/action-notice.svelte';
  import { toastSlot } from '../lib/notify-corner';

  /**
   * What happened away from the screen and the one button that leads there
   * (`actionNotice`). It goes on its own after a while, like a minor error;
   * a new one replaces it.
   */
  const toast = new Closing();
  let shown = $state<ActionNoticeText | null>(null);

  $effect(() => {
    const current = actionNotice.current;
    if (!current) { toast.hide(); return; }
    shown = current;
    toast.show();
    const timer = setTimeout(() => { if (actionNotice.current?.key === current.key) actionNotice.dismiss(); }, ACTION_NOTICE_MS);
    return () => clearTimeout(timer);
  });
</script>

{#if toast.shown && shown}
  <div class="toast-slot" use:toastSlot>
    <div class="toast" class:closing={toast.closing} use:toast.attach onanimationend={toast.end}>
      <Notice icon={Info} floating testid="action-toast" title={shown.title} detail={shown.detail} ids={{ title: 'action-toast-title', detail: 'action-toast-detail' }} dismissId="action-toast-dismiss" ondismiss={() => actionNotice.dismiss()}>
        {#snippet actions()}
          <button type="button" class="small" data-testid="action-toast-run" onclick={() => actionNotice.take()}><span class="ui-label">{shown?.action}</span></button>
        {/snippet}
      </Notice>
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
