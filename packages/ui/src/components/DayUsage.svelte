<script lang="ts" module>
  import type { UsageHistory } from '@boite/contracts';
  import type { Store } from '../lib/store.svelte';
  import { hourEdges, readHistory, topThreads, totalTokens } from '../lib/usage';

  function summarize(histories: UsageHistory[], edges: number[], stores: Store[]) {
    const hours = edges.slice(1, -1).map(() => 0);
    const models = new Map<string, number>();
    const days = [0, 0].map(() => ({ tokens: 0, missing: 0, reported: 0 }));
    for (const { rows } of histories) for (const row of rows) {
      const day = days[row.bucket === 0 ? 0 : 1]!;
      day.missing += row.turns - row.reported;
      day.reported += row.reported;
      if (!row.reported) continue;
      const tokens = totalTokens(row.usage);
      day.tokens += tokens;
      if (row.bucket === 0) continue;
      hours[row.bucket - 1] = (hours[row.bucket - 1] ?? 0) + tokens;
      const provider = stores.flatMap(store => store.providers ?? []).find(item => item.id === row.providerId);
      const model = provider?.models.find(item => item.id === row.model)?.name ?? row.model;
      const name = [provider?.name ?? row.providerId, model].filter(Boolean).join(' · ');
      models.set(name, (models.get(name) ?? 0) + tokens);
    }
    const ranked = [...models].sort((a, b) => b[1] - a[1]);
    return { days, hours, peak: Math.max(1, ...hours), models: ranked.slice(0, 3),
      others: ranked.slice(3).reduce((sum, [, count]) => sum + count, 0),
      threads: topThreads(histories.flatMap(history => history.threads), 'tokens', 2) };
  }
</script>

<script lang="ts">
  import { machineName, workspace } from '../lib/workspace.svelte';
  import { formatTokens } from '../lib/format';
  import { fill, strings } from '../lib/strings';
  import PrivateText from './PrivateText.svelte';

  let { stores, showMachine = false, provider = null, projectId }: {
    stores: Store[]; showMachine?: boolean; provider?: string | null; projectId?: string | null;
  } = $props();

  const machine = $derived(showMachine && workspace.machines.find(entry => entry.store === stores[0]));
  const scope = $derived(machine ? machineName(machine) : stores[0]?.core?.hostname ?? strings.machines.local);

  const edges = hourEdges();
  const reading = $derived.by(() => {
    const clients = stores.map(store => store.connection === 'ready' ? store.client : null);
    if (!clients.length || clients.some(client => !client)) return null;
    return Promise.all(clients.map(client => readHistory(client!, edges, provider, projectId))).then(results => summarize(results, edges, stores));
  });
</script>

<span class="daily" aria-live="off" data-testid="daily-usage">
  {#if showMachine}<strong>{scope}</strong>{/if}
  {#if reading}
    {#await reading}
      {strings.usage.loading}
    {:then view}
      {#each [1, 0] as index (index)}
        {@const day = view.days[index]!}
        <span class="line"><strong>{index ? strings.usage.today : strings.usage.yesterday}</strong>
          <b>{day.missing && !day.reported ? strings.usage.noUsage : formatTokens(day.tokens)}</b></span>
        {#if day.missing}<small>{fill(strings.usage.gaps.tokens, { count: String(day.missing) })}</small>{/if}
      {/each}
      {#if view.days[1]!.reported}
        <span class="hours" role="img" aria-label={strings.usage.localHour}>
          {#each view.hours as tokens, hour (hour)}
            <span style:height={tokens ? Math.max(4, tokens / view.peak * 100) + '%' : '0'}></span>
          {/each}
        </span>
        <small class="line"><span>00</span>{strings.usage.localHour}<span>24</span></small>
        <small>{strings.usage.modelsToday}</small>
        {#each view.models as [model, tokens] (model)}
          <span class="line"><span>{model}</span><b>{formatTokens(tokens)}</b></span>
        {/each}
        {#if view.others}<span class="line">{strings.usage.others}<b>{formatTokens(view.others)}</b></span>{/if}
      {/if}
      {#if view.threads.length && stores.length === 1}
        <small>{strings.usage.topTwoDays}</small>
        {#each view.threads as thread, i (i)}
          <span class="line"><span><PrivateText text={thread.title || strings.usage.untitled} /></span><b>{formatTokens(thread.value)}</b></span>
        {/each}
      {/if}
    {:catch}{strings.usage.noUsage}{/await}
  {:else}{strings.usage.offline}{/if}
</span>

<style>
  .daily { display: grid; width: min(270px, 100vw - 56px); max-width: 100%; gap: var(--space-1); white-space: normal; font-size: var(--text-sm); font-variant-numeric: tabular-nums; }
  /* A phone opens it in a sheet as wide as the screen: the numbers stand at its right edge. */
  @media (max-width: 720px), (pointer: coarse) and (max-width: 960px) and (max-height: 500px) { .daily { width: 100%; } }
  .line { display: flex; justify-content: space-between; gap: var(--space-2); min-width: 0; }
  .line span, strong { overflow: hidden; white-space: nowrap; text-overflow: ellipsis; }
  small { font-size: var(--text-meta); color: var(--color-muted-foreground); }
  .hours { height: 44px; display: flex; align-items: flex-end; gap: 2px; border-bottom: 1px solid currentColor; }
  .hours span { flex: 1; background: var(--color-accent); border-radius: var(--radius-sm) var(--radius-sm) 0 0; }
</style>
