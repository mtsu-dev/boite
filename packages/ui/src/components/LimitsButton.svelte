<script lang="ts">
  import { untrack, type Snippet } from 'svelte';
  import { Gauge } from '@lucide/svelte';
  import type { Store } from '../lib/store.svelte';
  import { fill, strings } from '../lib/strings';
  import { quotaLimitName, tenth } from '../lib/format';
  import { paceSaid, quotaEnds, quotaPace } from '../lib/quota-pace';
  import { minuteClock } from '../lib/clock.svelte';
  import { currentQuotaAccount, gatewayReader, headlineCredits, quotaAccountName, quotaReader, quotaTone, remainingPercent, shownQuotas } from '../lib/quota-reader.svelte';
  import { shownWindows } from '../lib/quota-display';
  import { outsideNotice } from '../lib/outside-usage';
  import { work } from '../lib/work-prefs.svelte';
  import { controlMenu } from '../lib/controls';
  import Deferred from './Deferred.svelte';
  import { parts } from '../lib/deferred-parts';
  import Menu from './Menu.svelte';

  let { store, name, onpercentage }: {
    store: Store;
    name?: Snippet<[string, string[]]>;
    onpercentage?: (text: string) => void;
  } = $props();

  const shown = $derived(work.shows('sidebar.limits'));
  /** The reading every limits view shares: kept from the last run, read once when none is, kept current. */
  const quotas = $derived(quotaReader(store.endpointUrl ?? 'here', store.core));
  const rows = $derived(shown ? shownQuotas(quotas.rows ?? [], store.accounts, store.providers) : []);
  let now = $state(Date.now());
  const account = $derived(currentQuotaAccount(rows, store));
  const reading = $derived.by(() => {
    if (!account || account.status !== 'ready' || account.error || quotas.error || headlineCredits(account)) return null;
    const { primary } = shownWindows(account);
    if (!primary || !Number.isFinite(primary.usedPercent) || (primary.resetsAt !== null && primary.resetsAt <= now)) return null;
    const pace = quotaPace(primary, minuteClock.now);
    return {
      tone: quotaTone(primary.usedPercent, quotaEnds(pace, minuteClock.now)), ahead: pace?.verdict.kind === 'ahead' ? paceSaid(pace, minuteClock.now) ?? '' : '', percent: tenth(remainingPercent(primary.usedPercent)), window: quotaLimitName(primary.label),
      provider: account.providerName, account: quotaAccountName(account),
    };
  });
  const percentage = $derived(reading ? fill(strings.quotas.percentage, reading) : '');
  $effect(() => onpercentage?.(percentage));
  const leak = $derived(shown ? outsideNotice(rows, now) : null);
  const leakText = $derived(leak ? fill(strings.quotas.outsideNotice, { percent: tenth(leak.percent), account: leak.account, provider: leak.provider }) : null);
  $effect(() => {
    const client = store.client;
    const current = quotas;
    if (!shown || !client || store.connection !== 'ready') return;
    const off = client.on('quotas.updated', value => current.accept(value));
    untrack(() => { if (current.rows === null && !current.loading) void current.read(client, false).catch(() => {}); });
    return off;
  });
  // Expire the reading and outside-use notice at the next reset.
  $effect(() => {
    const resets = rows.flatMap(row => row.windows.map(window => window.resetsAt)).filter((at): at is number => at !== null && at > now);
    if (resets.length === 0) return;
    const timer = setTimeout(() => { now = Date.now(); }, Math.min(Math.min(...resets) - Date.now() + 1000, 2 ** 31 - 1));
    return () => clearTimeout(timer);
  });

  const title = $derived(reading ? fill(strings.quotas.lineLeftAccount, reading) : strings.quotas.glance);
  const lines = $derived([reading?.ahead, leakText].filter((line) => !!line) as string[]);
  const label = $derived([title, ...lines].join(' · '));

  const gateway = $derived(gatewayReader(store.endpointUrl ?? 'here'));
  const proxy = $derived(store.settings?.subscriptionProxy);
  $effect(() => {
    const client = store.client;
    const current = gateway;
    if (!shown || !client || !proxy?.enabled || proxy.kind !== 'douane') return;
    const off = client.on('subscriptionProxy.quotasUpdated', (value) => current.accept(value));
    untrack(() => void current.read(client));
    return off;
  });

  /** A gateway without native quotas opens its dashboard. A slow answer does not hold the popover. */
  async function beforeOpen() {
    if (!proxy?.enabled) return true;
    const client = store.client;
    const navigation = store.navigationGeneration;
    if (proxy.kind === 'douane' && client && gateway.state === null) {
      await Promise.race([gateway.known(client), new Promise(resolve => setTimeout(resolve, 300))]);
    }
    if (store.client !== client || store.navigationGeneration !== navigation) return false;
    if (proxy.kind === 'douane' && gateway.state?.status !== 'unsupported') return true;
    return () => store.showSettings('limits');
  }
</script>

{#if shown}
  <div class="limits" class:counting={reading !== null}>
  <Menu variant="ghost" testid="nav-limits" popupTestid="limits-glance"
    {label} titled={!name} panelLabel={strings.quotas.glance} beforeopen={beforeOpen}
    oncontextmenu={(event) => controlMenu(event, store, 'sidebar.limits')}>
    {#snippet panel(close, _rows, open)}
      <Deferred part={parts.LimitsGlance}>{#snippet children(Glance)}<Glance {store} {close} {open} />{/snippet}</Deferred>
    {/snippet}
    <span class="glyph" data-tone={reading?.tone}>
      <Gauge size={17} strokeWidth={1.75} aria-hidden="true" />
      {#if leak}<span class="dot" aria-hidden="true" data-testid="limits-leak"></span>{/if}
    </span>
    {#if reading}<span class="percentage" data-tone={reading.tone} aria-hidden="true" data-testid="limits-percentage">{percentage}</span>{/if}
  </Menu>
  </div>
  {@render name?.(title, lines)}
{/if}

<style>
  .limits.counting :global(.trigger) { width: auto; gap: 5px; padding: 0 7px 0 5px; }
  .glyph { position: relative; display: grid; place-items: center; }
  .dot { position: absolute; width: 7px; height: 7px; right: -3px; top: -2px; border-radius: 50%; background: currentColor; box-shadow: 0 0 0 2px var(--color-frame); }
  .percentage { font-size: var(--foot-figure, var(--text-xs)); font-weight: 600; line-height: 1; font-variant-numeric: tabular-nums; pointer-events: none; }
  [data-tone='ok'] { color: var(--limit-ok-ink); }
  [data-tone='low'] { color: var(--limit-low-ink); }
  [data-tone='end'] { color: var(--limit-end-ink); }
</style>
