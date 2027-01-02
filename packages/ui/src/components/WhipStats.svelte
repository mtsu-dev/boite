<script lang="ts">
  import { RpcErrorCode, type WhipStats as WhipAnswer } from '@boite/contracts';
  import { untrack } from 'svelte';
  import { ChevronRight } from '@lucide/svelte';
  import { errorText } from '../lib/errors';
  import { DateFormat } from '../lib/date-format';
  import { formatLocale } from '../lib/i18n.svelte';
  import { relativeTime } from '../lib/format';
  import { RpcFailure } from '../lib/rpc-error';
  import { fill, strings } from '../lib/strings';
  import { dayEdges, modelName, providerColor, type UsageBucket, type UsageRange } from '../lib/usage';
  import { bestDay, mergeWhipStats, streak } from '../lib/whip/stats';
  import { whipTally } from '../lib/whip/tally.svelte';
  import type { Machine } from '../lib/workspace.svelte';
  import ProviderLogo from './ProviderLogo.svelte';
  import SettingsSection from './SettingsSection.svelte';
  import UsageChart from './UsageChart.svelte';

  /**
   * Usage, Whip: the cracks of the Whip over the range, per day, conversation
   * and model, from every machine the page reads (`whips.stats`,
   * docs/usage.md#the-whip).
   */
  let { sources, range, refresh, showMachine, providerName, modelNames, onopen }: {
    sources: Machine[];
    range: UsageRange;
    /** Moves when the page's refresh is pressed or a machine comes back. */
    refresh: number;
    showMachine: boolean;
    providerName: (providerId: string) => string;
    modelNames: Map<string, string>;
    /** Opens a conversation still in its machine's list; null leaves the rows unclickable. */
    onopen: ((machine: Machine, threadId: string) => void) | null;
  } = $props();

  let parts = $state.raw(new Map<Machine, WhipAnswer>());
  let failed = $state.raw(new Map<Machine, string>());
  let reading = $state(false);
  let edges = $state.raw<number[]>([]);
  let latest = 0;
  const CRACK_SETTLE_MS = 400;

  function load(from: Machine[], days: number) {
    const request = ++latest;
    const at = dayEdges(days);
    // Another range is another set of days: an answer over the old ones would draw the wrong columns.
    if (at[0] !== edges[0] || at.length !== edges.length) parts = new Map();
    // A machine left out of the scope leaves the tally and its failure line with it.
    else if ([...parts.keys()].some(machine => !from.includes(machine))) parts = new Map([...parts].filter(([machine]) => from.includes(machine)));
    if ([...failed.keys()].some(machine => !from.includes(machine))) failed = new Map([...failed].filter(([machine]) => from.includes(machine)));
    edges = at;
    reading = true;
    void Promise.all(from.map(async (machine) => {
      const client = machine.store.client;
      try {
        if (!client) throw new Error(strings.usage.offline);
        const answer = await client.call('whips.stats', { edges: at });
        if (request !== latest) return;
        parts = new Map(parts).set(machine, answer);
        if (failed.has(machine)) failed = new Map([...failed].filter(([key]) => key !== machine));
      } catch (error) {
        if (request !== latest) return;
        const next = new Map(parts);
        next.delete(machine);
        parts = next;
        const message = error instanceof RpcFailure && error.code === RpcErrorCode.MethodNotFound ? strings.whips.unsupported : errorText(error);
        failed = new Map(failed).set(machine, from.length > 1 ? `${machine.label}: ${message}` : message);
      }
    })).finally(() => { if (request === latest) reading = false; });
  }

  $effect(() => {
    const from = sources;
    const days = range;
    void refresh;
    for (const source of from) void source.store.client;
    untrack(() => load(from, days));
    return () => { latest += 1; };
  });

  // A crack thrown over this page lands in the tally a moment later: a flurry reads once.
  const cracksAtOpen = untrack(() => whipTally.cracks);
  $effect(() => {
    if (whipTally.cracks === cracksAtOpen) return;
    const timer = setTimeout(() => untrack(() => load(sources, range)), CRACK_SETTLE_MS);
    return () => clearTimeout(timer);
  });

  let tally = $derived(parts.size === 0 ? null : mergeWhipStats(edges, [...parts].map(([machine, stats]) => ({ machine, stats }))));
  let buckets = $derived<UsageBucket[]>(tally === null ? [] : tally.buckets.map((count, index) => ({
    start: edges[index]!, end: edges[index + 1]!, values: { whips: count }, total: count, turns: count, reported: count, priced: count,
    coverage: { whips: { turns: count, reported: count, priced: count } },
  })));
  let today = $derived(tally?.buckets.at(-1) ?? 0);
  let best = $derived(tally === null ? null : bestDay(edges, tally.buckets));
  let row = $derived(tally === null ? 0 : streak(tally.buckets));
  let threadPeak = $derived(tally?.threads[0]?.count ?? 0);
  let modelPeak = $derived(tally?.models[0]?.count ?? 0);

  const number = $derived(new Intl.NumberFormat(formatLocale()));
  const dayMonth = $derived(new DateFormat(formatLocale(), { day: 'numeric', month: 'short' }));

  function plural(forms: { one: string; many: string }, count: number): string {
    return fill(count === 1 ? forms.one : forms.many, { count: number.format(count), days: String(range) });
  }

  function known(machine: Machine, threadId: string): boolean {
    return machine.store.rowOf(threadId) !== undefined;
  }
</script>

<div class="whips settings-stack" data-testid="whip-stats" aria-busy={reading}>
  {#each [...failed] as [machine, failure] (machine)}
    <p class="failure" role="alert">{fill(strings.usage.failed, { error: failure })}</p>
  {/each}

  {#if tally === null}
    {#if failed.size === 0}<section class="card"><p class="muted">{strings.whips.loading}</p></section>{/if}
  {:else}
    <section class="card overview" class:stale={reading}>
      <div class="hero">
        <span class="mark" aria-hidden="true">
          <svg width="30" height="30" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round">
            <path d="m3 20 5-5 3 3-5 5zM10 16c-3-5-1-12 4-12 6 0 8 7 3 8-3 1-5-2-2-4 3-2 7 1 6 5" />
          </svg>
        </span>
        <strong data-testid="whip-total">{number.format(tally.total)}</strong>
        <span class="caption">{plural(strings.whips.total, tally.total)}</span>
      </div>
      <dl class="facts">
        <div class:lit={today > 0}><dt>{strings.whips.today}</dt><dd data-testid="whip-today">{number.format(today)}</dd></div>
        <div><dt>{strings.whips.bestDay}</dt><dd data-testid="whip-best">{#if best}{number.format(best.count)} <small>{dayMonth.format(best.start)}</small>{:else}{strings.whips.none}{/if}</dd></div>
        <div><dt>{strings.whips.streak}</dt><dd data-testid="whip-streak">{plural(strings.whips.streakDays, row)}</dd></div>
        <div><dt>{strings.whips.allTime}</dt><dd data-testid="whip-all-time">{number.format(tally.allTime)}</dd></div>
      </dl>
      <div class="chart">
        {#if tally.total === 0}
          <p class="muted" data-testid="whip-empty">{fill(strings.whips.empty, { days: String(range) })}</p>
        {:else}
          <UsageChart {buckets} series={[{ key: 'whips', color: 'var(--color-accent)', label: strings.whips.series }]} metric="turns" days={range} label={strings.whips.chartLabel} />
        {/if}
      </div>
    </section>

    {#if tally.total > 0}
      <SettingsSection title={strings.whips.threads} testid="whip-threads">
        <ol class="ranking">
          {#each tally.threads as entry, index (`${entry.machine.id}\u0000${entry.threadId}`)}
            {@const open = onopen !== null && known(entry.machine, entry.threadId)}
            <li class:first={index === 0}>
              <button type="button" class="ghost line" disabled={!open} aria-label={fill(strings.whips.open, { thread: entry.title || strings.usage.untitled })}
                onclick={() => onopen?.(entry.machine, entry.threadId)}>
                <span class="logo" style:--tint={providerColor(entry.providerId)}><ProviderLogo providerId={entry.providerId} size={index === 0 ? 20 : 16} /></span>
                <span class="title">
                  {#if index === 0}<span class="badge">{strings.whips.top}</span>{/if}
                  <span class="name">{entry.title || strings.usage.untitled}</span>
                  <small>{modelName(entry.model, modelNames, entry.providerId)} · {fill(strings.whips.lastCrack, { when: relativeTime(entry.lastAt) })}{#if showMachine} · {entry.machine.label}{/if}</small>
                </span>
                <span class="amount">
                  <span class="value">{plural(strings.whips.cracks, entry.count)}</span>
                  <span class="bar"><span style:width="{threadPeak > 0 ? (entry.count / threadPeak) * 100 : 0}%"></span></span>
                </span>
                {#if open}<ChevronRight size={14} class="chevron" />{:else}<span></span>{/if}
              </button>
            </li>
          {/each}
        </ol>
        {#if tally.unattributed > 0}<p class="aside" data-testid="whip-unattributed">{plural(strings.whips.unattributed, tally.unattributed)}</p>{/if}
      </SettingsSection>

      {#if tally.models.length > 0}
        <SettingsSection title={strings.whips.models} testid="whip-models">
          <ol class="ranking">
            {#each tally.models as entry (`${entry.providerId}\u0000${entry.model ?? ''}`)}
              <li>
                <div class="line model">
                  <span class="logo" style:--tint={providerColor(entry.providerId)}><ProviderLogo providerId={entry.providerId} size={16} /></span>
                  <span class="title">
                    <span class="name">{modelName(entry.model, modelNames, entry.providerId)}</span>
                    <small>{providerName(entry.providerId)}</small>
                  </span>
                  <span class="amount">
                    <span class="value">{plural(strings.whips.cracks, entry.count)}</span>
                    <span class="bar"><span style:width="{modelPeak > 0 ? (entry.count / modelPeak) * 100 : 0}%" style:background={providerColor(entry.providerId)}></span></span>
                  </span>
                  <span></span>
                </div>
              </li>
            {/each}
          </ol>
        </SettingsSection>
      {/if}
    {/if}
  {/if}
</div>

<style>
  /* A settings stack, as the usage body: its cards take the settings card's inset and air. */
  /* Words on the accent's tint take the accent toward the text, readable in a light and a dark theme (accent-ink is for a full accent fill). */
  .whips { max-width: var(--settings-width); }
  .failure { margin: 0; color: var(--color-danger); font-size: var(--text-sm); }
  .muted, .aside { color: var(--color-muted-foreground); font-size: var(--text-sm); }
  .aside { margin: 10px 0 0; }
  .overview { transition: opacity var(--dur-2) var(--ease-out-quint); }
  .overview.stale { opacity: 0.6; }

  .hero { display: grid; grid-template-columns: auto 1fr; grid-template-rows: auto auto; column-gap: 14px; align-items: center; padding-top: 12px; }
  .mark {
    grid-row: 1 / 3; display: grid; place-items: center; width: 56px; height: 56px; border-radius: var(--radius-lg);
    background: var(--color-accent-soft); color: color-mix(in oklch, var(--color-accent) 70%, var(--color-foreground));
  }
  .hero strong { font-size: calc(var(--text-lg) * 1.9); line-height: 1.05; font-weight: 650; font-variant-numeric: tabular-nums; letter-spacing: -0.02em; }
  .caption { color: var(--color-muted-foreground); font-size: var(--text-sm); }

  .facts { display: grid; grid-template-columns: repeat(4, minmax(0, 1fr)); gap: 8px; margin: 18px 0 0; }
  .facts div { display: grid; gap: 2px; padding: 10px 12px; border-radius: var(--radius-md); background: color-mix(in oklch, var(--color-foreground) 5%, var(--card-fill)); min-width: 0; }
  .facts div.lit { background: var(--color-accent-soft); }
  .facts div.lit dd { color: color-mix(in oklch, var(--color-accent-text) 70%, var(--color-foreground)); }
  .facts dt { color: var(--color-muted-foreground); font-size: var(--text-xs); }
  .facts dd { margin: 0; font-size: var(--text-lg); font-weight: 650; font-variant-numeric: tabular-nums; white-space: nowrap; overflow: hidden; text-overflow: ellipsis; }
  .facts small { color: var(--color-muted-foreground); font-size: var(--text-xs); font-weight: 400; }
  .chart { margin-top: 18px; padding: 16px 0 12px; border-top: 1px solid var(--color-border); }

  .ranking { display: grid; gap: 2px; margin: 0 -8px; padding: 0; list-style: none; }
  .line {
    display: grid; grid-template-columns: 28px minmax(0, 1fr) minmax(96px, 160px) 14px; align-items: center; gap: 10px;
    width: 100%; height: auto; min-height: var(--row); padding: 6px 8px; border-radius: var(--radius-md);
    color: var(--color-foreground); text-align: left; font-weight: 400;
  }
  .line:disabled { opacity: 1; cursor: default; }
  .line :global(.chevron) { color: var(--color-muted-foreground); opacity: 0; transition: opacity var(--dur-1) var(--ease-out-quint), transform var(--dur-1) var(--ease-out-quint); }
  .line:hover :global(.chevron), .line:focus-visible :global(.chevron) { opacity: 1; transform: translateX(2px); }
  .logo { display: grid; place-items: center; width: 28px; height: 28px; border-radius: var(--radius-sm); background: color-mix(in oklch, var(--tint) 20%, transparent); }
  .title { display: grid; min-width: 0; }
  .title .name { overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
  .title small { color: var(--color-muted-foreground); font-size: var(--text-xs); overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
  .amount { display: grid; gap: 4px; justify-items: end; }
  .value { font-variant-numeric: tabular-nums; font-weight: 600; white-space: nowrap; }
  .bar { display: block; width: 100%; height: 4px; border-radius: 2px; background: var(--color-surface-3); overflow: hidden; }
  .bar span { display: block; height: 100%; border-radius: 2px; background: var(--color-accent); transition: width var(--dur-3) var(--ease-out-quint); }
  /* The favourite target leads: larger, on the accent. */
  .ranking li.first { margin-bottom: 6px; }
  .ranking li.first .line { grid-template-columns: 40px minmax(0, 1fr) minmax(110px, 180px) 14px; padding: 12px; background: var(--color-accent-soft); border: 1px solid var(--color-border); }
  .ranking li.first .logo { width: 40px; height: 40px; border-radius: var(--radius-md); }
  .ranking li.first .name { font-size: var(--text-base); font-weight: 600; white-space: normal; overflow-wrap: anywhere; }
  .ranking li.first .value { font-size: var(--text-lg); color: color-mix(in oklch, var(--color-accent-text) 70%, var(--color-foreground)); }
  .ranking li.first .bar { height: 6px; }
  .badge { justify-self: start; margin-bottom: 2px; font-size: var(--text-xs); color: color-mix(in oklch, var(--color-accent-text) 70%, var(--color-foreground)); font-weight: 600; }

  @media (max-width: 720px), (pointer: coarse) and (max-width: 960px) and (max-height: 500px) {
    .hero strong { font-size: calc(var(--text-lg) * 1.5); }
    .facts { grid-template-columns: repeat(2, minmax(0, 1fr)); }
    .line { grid-template-columns: 28px minmax(0, 1fr) 88px; }
    .line :global(.chevron), .line > span:last-child:empty { display: none; }
    .ranking li.first .line { grid-template-columns: 40px minmax(0, 1fr); }
    .ranking li.first .amount { grid-column: 1 / -1; justify-items: stretch; }
    .ranking li.first .value { justify-self: end; }
  }
</style>
