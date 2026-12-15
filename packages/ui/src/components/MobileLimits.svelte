<script lang="ts">
  import { untrack } from 'svelte';
  import { ChevronRight, RefreshCw } from '@lucide/svelte';
  import type { Store } from '../lib/store.svelte';
  import { strings } from '../lib/strings';
  import { quotaReader, shownQuotas } from '../lib/quota-reader.svelte';
  import QuotaLoadState from './QuotaLoadState.svelte';
  import QuotaOverview from './QuotaOverview.svelte';
  import QuotaMachineScope from './QuotaMachineScope.svelte';

  /**
   * The phone's Limits place, a tab of the bottom bar: every account's subscription windows, the desktop glance
   * (LimitsGlance.svelte) as a whole screen. It reads the core it belongs to while shown, keeps the last reading on
   * screen while the next loads, and sends monitoring and alerts to the Limits page.
   */
  let { store }: { store: Store } = $props();

  let reader = $derived(quotaReader(store.endpointUrl ?? 'here', store.core));
  let rows = $derived(reader.rows === null ? null : shownQuotas(reader.rows, store.accounts, store.providers));
  /** The row the open thread spends, as the glance marks it. */
  let current = $derived(store.openThread && rows?.some((row) => row.accountId === store.openThread?.accountId) ? store.openThread.accountId : null);
  /** A paired device reads what the core holds: forcing the providers is the owner's. */
  function read(refresh = false) {
    if (store.client) void reader.read(store.client, refresh && store.owner).catch(() => {});
  }
  $effect(() => {
    const client = store.client;
    const current = reader;
    if (!client || store.connection !== 'ready') return;
    const off = client.on('quotas.updated', (value) => current.accept(value));
    untrack(() => read());
    return off;
  });
</script>

<div class="limits" data-testid="mobile-limits-page">
  <div class="head">
    <p class="scope"><QuotaMachineScope {store} /></p>
    {#if store.owner}
      <button type="button" class="ghost icon refresh" aria-label={strings.quotas.refresh} title={strings.quotas.refresh} aria-busy={reader.busy} disabled={!store.client || store.connection !== 'ready'} data-testid="mobile-limits-refresh" onclick={() => read(true)}><RefreshCw size={18} /></button>
    {/if}
  </div>
  <QuotaLoadState error={reader.error ?? ''} outdated={reader.outdated} pending={rows === null} busy={reader.busy} retry={() => read(true)} testPrefix="mobile-limits" size="page">
    {#if rows && !(reader.error && rows.length === 0)}
      <QuotaOverview {rows} {current} loading={reader.busy} completed={reader.landed}
        order={store.settings?.quotaOrder ?? []} onreorder={store.owner ? (quotaOrder) => store.saveSettings({ quotaOrder }) : undefined} />
    {/if}
  </QuotaLoadState>
  <button type="button" class="ghost page" data-testid="mobile-limits-all" onclick={() => store.showSettings('limits', null, { here: true })}>
    <span class="ui-label">{strings.quotas.allLimits}</span><ChevronRight size={16} aria-hidden="true" />
  </button>
</div>

<style>
  .limits { display: flex; flex-direction: column; gap: 8px; padding: 4px 0 16px; }
  .head { display: flex; align-items: center; gap: 8px; min-height: 44px; }
  .scope { flex: 1; min-width: 0; margin: 0; color: var(--color-muted-foreground); font-size: var(--text-sm); }
  .refresh { flex: none; width: 44px; height: 44px; color: var(--color-muted-foreground); }
  .refresh[aria-busy='true'] :global(svg) { animation: spin 1s linear infinite var(--loops); }
  .page { align-self: stretch; justify-content: space-between; min-height: 48px; padding: 0 12px; color: var(--color-muted-foreground); }
  @media (prefers-reduced-motion: reduce) { .refresh[aria-busy='true'] :global(svg) { animation: none; } }
</style>
