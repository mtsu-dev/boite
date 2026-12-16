<script lang="ts">
  import { tick } from 'svelte';
  import { Terminal } from '@lucide/svelte';
  import type { Store } from '../lib/store.svelte';
  import { strings } from '../lib/strings';
  import InfoTip from './InfoTip.svelte';

  let { store, busy = $bindable(), disabled, added }: {
    store: Store; busy: string | null; disabled: boolean; added: () => void;
  } = $props();
  const id = 'antigravity';
  let path = $state('');
  let error = $state('');

  async function add() {
    if (busy !== null || disabled) return;
    busy = id;
    try {
      const account = await store.addAccount({
        providerId: id, label: strings.providerSettings.cliAccount, antigravityCli: path.trim() || 'agy'
      }, message => { error = message; });
      if (!account) return;
      path = error = '';
      added();
      await tick();
      document.getElementById('settings-provider-' + id)?.scrollIntoView?.({ block: 'nearest' });
    } finally { busy = null; }
  }
</script>

{#if !store.accountsOf(id).some(account => account.isolationDir === null)}
  <form onsubmit={(event) => { event.preventDefault(); void add(); }}>
    <span class="label">{strings.providerSettings.enterprise}<InfoTip topic={strings.providerSettings.enterprise} text={strings.providerSettings.enterpriseHint} /></span>
    {#if error}
      <input data-testid="antigravity-path" aria-label={strings.providerSettings.agyPath} placeholder={strings.providerSettings.agyPath}
        bind:value={path} spellcheck="false" autocapitalize="off" autocomplete="off" />
    {/if}
    <button type="submit" class="quiet small" data-testid="antigravity-cli" disabled={busy !== null || disabled}>
      <Terminal size={14} /><span class="ui-label">{strings.providerSettings.useCli}</span>
    </button>
    {#if error}<span role="alert">{error}</span>{/if}
  </form>
{/if}

<style>
  form { display: flex; flex-wrap: wrap; align-items: center; gap: 6px; margin-left: 32px; color: var(--color-muted-foreground); font-size: var(--text-sm); }
  .label { display: inline-flex; align-items: center; gap: 2px; white-space: nowrap; }
  input { flex: 1 1 180px; min-width: 0; max-width: 360px; }
  [role=alert] { flex-basis: 100%; overflow-wrap: anywhere; color: var(--color-danger); }
  @container (max-width: 640px) {
    form { margin-left: 0; }
  }
</style>
