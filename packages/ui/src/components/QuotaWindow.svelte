<script lang="ts">
  import { RotateCcw } from '@lucide/svelte';
  import type { QuotaWindow } from '@boite/contracts';
  import { fill, strings } from '../lib/strings';
  import { exactTime, quotaResetTime, quotaWindowName, tenth } from '../lib/format';
  import { quotaTone, remainingPercent } from '../lib/quota-reader.svelte';

  /**
   * One limit window as every quota view lists it: its translated name and
   * what is left, the bar, then when it resets. `owner` names the bar for a
   * screen reader; `busy` greys it while the next reading loads and `stale`
   * dims a reading that is not a fresh one. `detail` replaces the share left
   * with an amount, for a credit counted in its own unit. `lead` is the
   * window an account is judged by, larger, and `mini` the one line of a
   * folded row: its name (a model's window by the model) and its bar, the rest on hover.
   */
  let { limit, owner, busy = false, stale = false, lead = false, mini = false, detail }: { limit: QuotaWindow; owner: string; busy?: boolean; stale?: boolean; lead?: boolean; mini?: boolean; detail?: string } = $props();

  let left = $derived(remainingPercent(limit.usedPercent));
  let name = $derived(quotaWindowName(limit.label));
  let said = $derived(detail ?? fill(strings.quotas.remaining, { percent: tenth(left) }));
</script>

<div class="window" class:lead class:mini data-tone={quotaTone(limit.usedPercent)} data-window-id={limit.id} title={mini ? `${name}: ${said}` : undefined}>
  <span class="window-name ui-label">{mini ? name.split(' · ').slice(1).join(' · ') || name : name}</span>
  {#if !mini}<span class="window-left ui-label">{said}</span>{/if}
  <span class="track" class:stale role="meter" aria-valuemin={0} aria-valuemax={100} aria-valuenow={left} aria-label="{owner} {name}: {said}" aria-busy={busy}><span class="fill" style:width="{left}%"></span></span>
  {#if !mini && (lead || limit.resetsAt !== null)}<small class="reset" title={limit.resetsAt === null ? undefined : exactTime(limit.resetsAt)}><RotateCcw size={11} aria-hidden="true" /><span class="ui-label">{limit.resetsAt === null ? strings.quotas.noReset : fill(strings.quotas.resets, { time: quotaResetTime(limit.resetsAt) })}</span></small>{/if}
</div>

<style>
  .window { display: grid; grid-template-columns: minmax(0, 1fr) auto; align-items: center; gap: 5px 8px; font-size: var(--text-sm); }
  .window-name { min-width: 0; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; font-weight: 500; }
  .window-left { font-variant-numeric: tabular-nums; white-space: nowrap; font-weight: 600; }
  .track, .reset { grid-column: 1 / -1; }
  .lead { --quota-bar: 10px; gap: 8px; }
  .lead .window-left { font-size: var(--text-lg); font-weight: 650; }
  /* A folded row: the name in a column of its own, so the bars of two lines start together. */
  .mini { --quota-bar: 7px; grid-template-columns: 4.5em minmax(0, 1fr); font-size: var(--text-xs); }
  .mini .track { grid-column: auto; }
  .mini:not(.lead) .window-name { color: var(--color-muted-foreground); font-weight: 400; }
  .track { display: block; height: var(--quota-bar, 5px); border-radius: var(--radius-sm); background: var(--color-surface-3); overflow: hidden; filter: saturate(1); transition: filter var(--dur-3) var(--ease-out-quint); }
  .fill { display: block; height: 100%; border-radius: var(--radius-sm); background: var(--color-success); transition: width var(--dur-3) var(--ease-out-quint), background-color var(--dur-3) var(--ease-out-quint); }
  [data-tone='low'] .window-left { color: var(--color-caution); }
  [data-tone='low'] .fill { background: var(--color-caution); }
  [data-tone='out'] .window-left { color: var(--color-danger); }
  [data-tone='out'] .track { background: color-mix(in srgb, var(--color-danger) 35%, var(--color-surface-3)); }
  .reset { display: flex; align-items: center; gap: 5px; color: var(--color-muted-foreground); font-size: var(--text-xs); }
  .reset :global(svg) { flex: none; opacity: 0.7; }
  /* The reading on screen is the previous one until the new one lands: grey, breathing. */
  .track[aria-busy='true'] { filter: saturate(0.15); }
  .track[aria-busy='true'] .fill { animation: breathe 1.1s ease-in-out infinite alternate var(--loops); }
  .track.stale { opacity: 0.45; }
  @media (prefers-reduced-motion: reduce) {
    .track, .fill { transition: none; }
    .track[aria-busy='true'] .fill { animation: none; }
  }
  :global(html[data-motion='reduced']) .track[aria-busy='true'] .fill { animation: none; }
</style>
