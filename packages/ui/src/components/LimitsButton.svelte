<script lang="ts">
  import { untrack, type Snippet } from 'svelte';
  import { Gauge } from '@lucide/svelte';
  import type { Store } from '../lib/store.svelte';
  import { fill, strings } from '../lib/strings';
  import { quotaLimitName, quotaResetTime } from '../lib/format';
  import { gatewayReader, quotaReader, shownQuotas } from '../lib/quota-reader.svelte';
  import { countdown, limitsNotice, windowSpan } from '../lib/limits-meter';
  import { outsideNotice } from '../lib/outside-usage';
  import { tenth } from '../lib/format';
  import { work } from '../lib/work-prefs.svelte';
  import { controlMenu } from '../lib/controls';
  import Deferred from './Deferred.svelte';
  import { parts } from '../lib/deferred-parts';
  import Menu from './Menu.svelte';

  /**
   * The limits in the rail's foot, above Settings: one glyph that says nothing
   * until there is something to act on or to wait for (`limitsNotice`). Quiet,
   * the gauge. Running low, a ring of what the best account has left.
   * Out, a red ring that fills as the first account's return comes near and
   * the time left beside it. A red dot only for use outside Douane. The sentence is the rail's
   * name card; a click opens the glance; a right click hides it, like the
   * other list controls (`sidebar.limits`).
   */
  let { store, name }: { store: Store; name?: Snippet<[string, string[]]> } = $props();

  const shown = $derived(work.shows('sidebar.limits'));
  /** The reading every limits view shares: kept from the last run, read once when none is, kept current. */
  const quotas = $derived(quotaReader(store.endpointUrl ?? 'here', store.core));
  const rows = $derived(shown ? shownQuotas(quotas.rows ?? [], store.accounts, store.providers) : []);
  /** The clock the notice reads: a reset that passes drops its stale reading, and the countdown moves. */
  let now = $state(Date.now());
  const meter = $derived(shown ? limitsNotice(rows, now) : null);
  /** An account Douane cannot explain the use of: a red dot on the glyph, whatever the limits say. */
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
  // Out: a tick each 30 s for the countdown. Otherwise one wake at the next reset, the moment the notice or the
  // leak dot can change; that wake moves `now`, which schedules the one after.
  $effect(() => {
    if (meter?.kind === 'out') {
      const timer = setInterval(() => { now = Date.now(); }, 30_000);
      return () => clearInterval(timer);
    }
    const resets = rows.flatMap(row => row.windows.map(window => window.resetsAt)).filter((at): at is number => at !== null && at > now);
    if (resets.length === 0) return;
    const timer = setTimeout(() => { now = Date.now(); }, Math.min(Math.min(...resets) - Date.now() + 1000, 2 ** 31 - 1));
    return () => clearTimeout(timer);
  });

  /** Out: whose limit, every account where several were counted. Low: the best account's, named past one. */
  const text = $derived.by(() => {
    if (!meter) return strings.quotas.glance;
    const values = { percent: String(meter.left), window: quotaLimitName(meter.window), provider: meter.provider, account: meter.account };
    if (meter.kind === 'low') return fill(meter.accounts > 1 ? strings.quotas.lineLeftAccount : strings.quotas.lineLeft, values);
    return fill(meter.accounts > 1 && !meter.scoped ? strings.quotas.lineOutAll : strings.quotas.lineOut, values);
  });
  const left = $derived(meter?.kind === 'out' && meter.until !== null ? countdown(meter.until - now) : null);
  /** Under the sentence: the account when the sentence did not name it, the wait when one is known. */
  const note = $derived(meter?.kind === 'low' ? (meter.accounts > 1 ? null : meter.account)
    : left ? fill(strings.app.rail.limitsBack, { time: left }) : null);
  /**
   * The ring's share, 0 to 1. Low: what is left. Out: how far the wait has gone, from the window's length when its
   * label gives one, full when it does not.
   */
  const share = $derived.by(() => {
    if (!meter) return 0;
    if (meter.kind === 'low') return Math.max(0.04, meter.left / 100);
    const span = meter.untilWindow === null ? null : windowSpan(meter.untilWindow);
    if (meter.until === null || span === null) return 1;
    return Math.min(1, Math.max(0.04, 1 - (meter.until - now) / span));
  });
  const RADIUS = 8;
  const CIRCLE = 2 * Math.PI * RADIUS;
  /** The name card: the limits' sentence, then a line each for its note and the leak; the leak alone while the limits say nothing. */
  const title = $derived(!meter && leakText ? leakText : text);
  const next = $derived(meter?.until && meter.untilAccount && meter.untilWindow
    ? [meter.untilAccount, quotaLimitName(meter.untilWindow), quotaResetTime(meter.until, now)].join(' · ') : null);
  const lines = $derived([note, next, meter ? leakText : null].filter((line): line is string => !!line));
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
  <div class="limits" class:counting={left !== null} class:low={meter?.kind === 'low'} class:out={meter?.kind === 'out'} class:leak={leak !== null}>
  <Menu variant="ghost" testid="nav-limits" popupTestid="limits-glance"
    {label} titled={!name} panelLabel={strings.quotas.glance} beforeopen={beforeOpen}
    oncontextmenu={(event) => controlMenu(event, store, 'sidebar.limits')}>
    {#snippet panel(close, _rows, open)}
      <Deferred part={parts.LimitsGlance}>{#snippet children(Glance)}<Glance {store} {close} {open} />{/snippet}</Deferred>
    {/snippet}
    <span class="glyph">
      {#if meter}
        <svg class="ring" viewBox="0 0 24 24" aria-hidden="true" data-testid="limits-gauge" data-left={meter.left} data-limit={meter.kind} data-share={share.toFixed(2)}>
          <circle class="track" cx="12" cy="12" r={RADIUS} />
          <circle class="arc" cx="12" cy="12" r={RADIUS} stroke-dasharray={`${CIRCLE * share} ${CIRCLE}`} />
        </svg>
      {:else}
        <Gauge size={19} strokeWidth={1.75} aria-hidden="true" />
      {/if}
      {#if leak}<span class="dot" aria-hidden="true" data-testid="limits-leak"></span>{/if}
    </span>
    {#if left}<span class="countdown" aria-hidden="true" data-testid="limits-countdown">{left}</span>{/if}
  </Menu>
  </div>
  {@render name?.(title, lines)}
{/if}

<style>
  /* The glyph, and out the time left beside it on its centre line, as the foot's other figures sit. */
  .limits :global(.trigger) { position: relative; flex: none; gap: 5px; }
  .limits.counting :global(.trigger) { width: auto; padding: 0 7px 0 5px; }
  .glyph { position: relative; display: grid; place-items: center; }
  .ring { width: 21px; height: 21px; transform: rotate(-90deg); overflow: visible; }
  .ring circle { fill: none; stroke-width: 2.5; }
  .ring .track { stroke: color-mix(in srgb, currentColor 22%, transparent); }
  .ring .arc { stroke-linecap: round; transition: stroke-dasharray var(--dur-3) var(--ease-out-quint); }
  .limits.low :global(.trigger) { color: var(--color-caution); }
  .limits.out :global(.trigger) { color: var(--color-danger); }
  .limits.low .arc { stroke: var(--color-caution); }
  .limits.out .arc { stroke: var(--color-danger); }
  /* On the glyph's shoulder, not the button's corner: the button's hover fill and focus ring stay clear of it. */
  .dot { position: absolute; width: 7px; height: 7px; right: -3px; top: -2px; border-radius: 50%; background: var(--color-danger); box-shadow: 0 0 0 2px var(--color-frame); }
  /* The time left, beside the ring: the one figure worth reading without a hover. */
  .countdown { color: var(--color-danger); font-size: var(--foot-figure, var(--text-xs)); font-weight: 600; line-height: 1; font-variant-numeric: tabular-nums; pointer-events: none; }
  @media (prefers-reduced-motion: reduce) { .ring .arc { transition: none; } }
</style>
