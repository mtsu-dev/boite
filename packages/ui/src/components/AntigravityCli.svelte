<script lang="ts">
  import { tick } from 'svelte';
  import { Terminal } from '@lucide/svelte';
  import { localAcpId } from '@boite/contracts';
  import { providerBlocked } from '../lib/policy';
  import type { Store } from '../lib/store.svelte';
  import { strings } from '../lib/strings';
  import InfoTip from './InfoTip.svelte';

  let { store, busy = $bindable(), disabled }: { store: Store; busy: string | null; disabled: boolean } = $props();
  // The name determines the local provider id across languages and reinstalls.
  const name = 'Antigravity Enterprise';
  const id = localAcpId(name);
  let path = $state('');
  let error = $state('');
  let needsPath = $state(false);

  async function add() {
    if (busy !== null || disabled) return;
    busy = 'antigravity';
    try {
      const result = await store.addLocalProvider({
        name, command: path.trim() || 'agy', args: ['acp'], env: { AGY_CLI_DISABLE_AUTO_UPDATE: 'true' }
      });
      if (!result.ok) {
        error = result.message;
        needsPath = result.field === 'command';
        return;
      }
      path = error = '';
      needsPath = false;
      await tick();
      document.getElementById('settings-provider-' + result.providerId)?.scrollIntoView?.({ block: 'nearest' });
    } finally { busy = null; }
  }
</script>

{#if !store.providerOf(id) && !providerBlocked(store.policy, id)}
  <form onsubmit={(event) => { event.preventDefault(); void add(); }}>
    <span class="label">{strings.providerSettings.enterprise}<InfoTip topic={strings.providerSettings.enterprise} text={strings.providerSettings.enterpriseHint} /></span>
    {#if needsPath}
      <input data-testid="antigravity-path" aria-label={strings.providerSettings.agyPath} placeholder={strings.providerSettings.agyPath}
        bind:value={path} spellcheck="false" autocapitalize="off" autocomplete="off" />
    {/if}
    <button type="submit" class="quiet small" data-testid="antigravity-cli" disabled={busy !== null || disabled}>
      <Terminal size={14} /><span class="ui-label">{strings.providerSettings.useLocalCli}</span>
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
