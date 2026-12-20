<script lang="ts" module>
  import type { UsageHistory } from '@boite/contracts';
  import type { Store } from '../lib/store.svelte';
  import { hourEdges, providerColor, readHistory, totalTokens } from '../lib/usage';
  import { strings } from '../lib/strings';

  const WIDTH = 240;
  const HEIGHT = 56;

  /** Today's tokens per local hour and per provider, every machine added up. Yesterday's bucket is left out. */
  function summarize(histories: UsageHistory[], hourCount: number, stores: Store[]) {
    const hours = Array.from({ length: hourCount }, () => 0);
    const providers = new Map<string, number>();
    let missing = 0;
    let reported = 0;
    for (const { rows } of histories) for (const row of rows) {
      if (row.bucket === 0) continue;
      missing += row.turns - row.reported;
      reported += row.reported;
      if (!row.reported) continue;
      const tokens = totalTokens(row.usage);
      hours[row.bucket - 1] = (hours[row.bucket - 1] ?? 0) + tokens;
      providers.set(row.providerId, (providers.get(row.providerId) ?? 0) + tokens);
    }
    const total = hours.reduce((sum, tokens) => sum + tokens, 0);
    const name = (id: string) => !id.trim() ? strings.usage.unknownProvider
      : stores.flatMap(store => store.providers ?? []).find(item => item.id === id)?.name ?? id;
    const ranked = [...providers].filter(([, tokens]) => tokens > 0).sort((a, b) => b[1] - a[1])
      .map(([id, tokens]) => ({ id, name: name(id), tokens, color: providerColor(id) }));
    return { total, hours, missing, reported, providers: ranked };
  }

  /**
   * The hours up to the current one as a smooth line through each hour's middle, and the area under it. Monotone
   * (Fritsch-Carlson, harmonic tangents), so the line never dips below zero or bumps past a peak between two hours.
   */
  function curve(hours: number[], upTo: number) {
    const shown = hours.slice(0, upTo + 1);
    const peak = Math.max(1, ...shown);
    const step = WIDTH / hours.length;
    const points = shown.map((tokens, hour) => [(hour + 0.5) * step, HEIGHT - 2 - tokens / peak * (HEIGHT - 4)] as const);
    const first = points[0]!;
    const last = points[points.length - 1]!;
    const slopes = points.slice(1).map(([x, y], index) => (y - points[index]![1]) / (x - points[index]![0]));
    const tangents = points.map((_, index) => {
      const before = slopes[index - 1];
      const after = slopes[index];
      if (before === undefined) return after ?? 0;
      if (after === undefined) return before;
      return before * after <= 0 ? 0 : 2 / (1 / before + 1 / after);
    });
    let line = `M0,${first[1]}L${first[0]},${first[1]}`;
    for (let index = 1; index < points.length; index++) {
      const [x0, y0] = points[index - 1]!;
      const [x1, y1] = points[index]!;
      const third = (x1 - x0) / 3;
      line += `C${x0 + third},${y0 + tangents[index - 1]! * third} ${x1 - third},${y1 - tangents[index]! * third} ${x1},${y1}`;
    }
    return { line, area: `${line}L${last[0]},${HEIGHT}L0,${HEIGHT}Z` };
  }
</script>

<script lang="ts">
  import { fill } from '../lib/strings';
  import { formatTokens, percent } from '../lib/format';

  /** The foot's day: what every connected machine burned today, its curve over the local day, and by which provider. */
  let { stores }: { stores: Store[] } = $props();

  const edges = hourEdges();
  const hourCount = edges.length - 2;
  // The hour under way, counted in today's buckets, so the line stops at now instead of falling to zero ahead of it.
  const nowHour = Math.min(hourCount - 1, Math.max(0, edges.findLastIndex(edge => edge <= Date.now()) - 1));
  const reading = $derived.by(() => {
    const clients = stores.map(store => store.connection === 'ready' ? store.client : null);
    if (!clients.length || clients.some(client => !client)) return null;
    return Promise.all(clients.map(client => readHistory(client!, edges))).then(results => summarize(results, hourCount, stores));
  });
</script>

<div class="today" data-testid="today-tokens">
  {#if reading}
    {#await reading}
      <small>{strings.usage.loading}</small>
    {:then view}
      {@const shape = curve(view.hours, nowHour)}
      <b class="total" data-testid="today-total">{view.missing && !view.reported ? strings.usage.noUsage : formatTokens(view.total)}</b>
      <svg viewBox="0 0 {WIDTH} {HEIGHT}" preserveAspectRatio="none" role="img" aria-label={strings.usage.localHour} data-testid="today-curve">
        <path class="area" d={shape.area} />
        <path class="line" d={shape.line} vector-effect="non-scaling-stroke" />
      </svg>
      <small class="axis" aria-hidden="true"><span>00</span><span>06</span><span>12</span><span>18</span><span>24</span></small>
      {#if view.providers.length}
        <span class="share" role="img" aria-label={strings.usage.shareBar}>
          {#each view.providers as provider (provider.id)}<span style:flex-grow={provider.tokens} style:background={provider.color}></span>{/each}
        </span>
        <ul data-testid="today-providers">
          {#each view.providers as provider (provider.id)}
            <li><span class="dot" style:background={provider.color}></span><span class="name">{provider.name}</span>
              <small>{percent(provider.tokens / view.total * 100)}</small><b>{formatTokens(provider.tokens)}</b></li>
          {/each}
        </ul>
      {/if}
      {#if view.missing}<small>{fill(strings.usage.gaps.tokens, { count: String(view.missing) })}</small>{/if}
    {:catch}<small>{strings.usage.noUsage}</small>{/await}
  {:else}<small>{strings.usage.offline}</small>{/if}
</div>

<style>
  .today { display: grid; gap: var(--space-1); font-size: var(--text-sm); font-variant-numeric: tabular-nums; }
  small { font-size: var(--text-meta); color: var(--color-muted-foreground); }
  .total { font-size: var(--text-lg); font-weight: 600; line-height: 1.2; }
  svg { display: block; width: 100%; height: 56px; overflow: visible; }
  .area { fill: color-mix(in oklab, var(--color-accent) 22%, transparent); }
  .line { fill: none; stroke: var(--color-accent); stroke-width: 2; stroke-linejoin: round; stroke-linecap: round; }
  .axis { display: flex; justify-content: space-between; }
  .share { display: flex; height: 6px; gap: 2px; margin-top: var(--space-1); }
  .share span { min-width: 2px; border-radius: var(--radius-full); }
  ul { display: grid; gap: 2px; margin: 0; padding: 0; list-style: none; }
  li { display: flex; align-items: center; gap: var(--space-2); min-width: 0; }
  .dot { width: 8px; height: 8px; flex: none; border-radius: var(--radius-full); }
  .name { flex: 1; min-width: 0; overflow: hidden; white-space: nowrap; text-overflow: ellipsis; }
</style>
