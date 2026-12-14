<script lang="ts">
  import { confirm } from '../lib/confirm.svelte';
  import { strings } from '../lib/strings';

  type Channel = 'stable' | 'nightly';
  /**
   * Release and Nightly, as the updates card offers them for this app and a
   * managed server's row for that server. Release asks nothing. Nightly asks
   * first, in the app's own dialog, and only a confirmation calls `onchoose`,
   * with the consent the shell and the core require of Nightly.
   */
  let { channel, disabled = false, testid = 'app-update', onchoose }: {
    channel: Channel;
    disabled?: boolean;
    /** `<testid>-nightly` and `<testid>-stable` name the two buttons. */
    testid?: string;
    onchoose: (channel: Channel, consent: boolean) => unknown;
  } = $props();

  async function choose(next: Channel): Promise<void> {
    if (next === channel) return;
    if (next === 'nightly' && !await confirm.ask({
      title: strings.appUpdate.nightlyConfirmTitle,
      body: strings.appUpdate.nightlyConfirmBody,
      confirmLabel: strings.appUpdate.nightlyConfirm,
      cancelLabel: strings.appUpdate.nightlyStay,
      // A warning: Enter keeps Release.
      danger: true
    })) return;
    await onchoose(next, next === 'nightly');
  }
</script>

<div class="segmented channel" role="group" aria-label={strings.appUpdate.channel}>
  <button type="button" class:on={channel === 'nightly'} aria-pressed={channel === 'nightly'} data-testid="{testid}-nightly"
    {disabled} onclick={() => void choose('nightly')}><span class="ui-label">{strings.appUpdate.nightlyShort}</span></button>
  <button type="button" class:on={channel === 'stable'} aria-pressed={channel === 'stable'} data-testid="{testid}-stable"
    {disabled} onclick={() => void choose('stable')}><span class="ui-label">{strings.appUpdate.releaseShort}</span></button>
</div>

<style>
  @media (max-width: 720px), (pointer: coarse) and (max-width: 960px) and (max-height: 500px) {
    .channel button { min-height: var(--touch-target); }
  }
</style>
