<script lang="ts">
  import SyncMark from './SyncMark.svelte';
  import InfoTip from './InfoTip.svelte';
  import { untrack } from 'svelte';
  import type { ThreadId } from '@boite/contracts';
  import { bytes, count, duration, gigabytes } from '../lib/format';
  import { fill, strings } from '../lib/strings';
  import type { Store } from '../lib/store.svelte';
  import { recall } from '../lib/page-memory';
  import StatusMark from './StatusMark.svelte';
  import SaveStatus from './SaveStatus.svelte';
  import { Autosave, toggled, typed, whole } from '../lib/autosave.svelte';
  import { threadTone } from '../lib/status-tone';

  let { store }: { store: Store } = $props();
  const uid = $props.id();

  let cpuCap = $state(untrack(() => store.settings?.agentCpuCapPercent ?? 75));
  let memoryCap = $state(untrack(() => store.settings?.threadMemoryCapMb ?? 0));
  let memoryBudget = $state(untrack(() => store.settings?.agentMemoryBudgetPercent ?? 60));
  let memoryReserve = $state(untrack(() => store.settings?.memoryReserveMb ?? 0));
  const resources = $derived([...store.resources].sort((a, b) => b.load.memoryBytes - a.load.memoryBytes));
  const memoryEnabled = $derived(store.settings?.memoryProtection !== false);
  /** Only Windows caps the agents' CPU (a Job Object): elsewhere the field says so and stays put. */
  const offWindows = $derived(!!store.core && store.core.os !== 'windows');
  let confirming = $state<ThreadId | null>(null);
  /** The lines a field derives (its MB, Auto) are the core's, for the saved value: hidden while the field holds another. */
  const budgetSaved = $derived(memoryBudget === (store.settings?.agentMemoryBudgetPercent ?? 60));
  /** Each field's range, the core's own (`settings-validation.ts`): the reserve also takes 0 for automatic. */
  type LimitKey = 'cpu' | 'budget' | 'cap' | 'reserve';
  const RANGES: Record<LimitKey, { min: number; max: number }> = { cpu: { min: 0, max: 100 }, budget: { min: 10, max: 90 }, cap: { min: 0, max: 1048576 }, reserve: { min: 256, max: 1048576 } };
  const valueOf = (key: LimitKey): unknown => key === 'cpu' ? cpuCap : key === 'budget' ? memoryBudget : key === 'cap' ? memoryCap : memoryReserve;
  const inRange = (key: LimitKey) => whole(valueOf(key), RANGES[key].min, RANGES[key].max) || (key === 'reserve' && memoryReserve === 0);
  const rangeText = (key: LimitKey) => key === 'reserve'
    ? fill(strings.settings.reserveRange, { min: String(RANGES.reserve.min), max: String(RANGES.reserve.max) })
    : fill(strings.settings.numberRange, { min: String(RANGES[key].min), max: String(RANGES[key].max) });
  /** A value a field refused when it was left: the field went back to the saved number, and says what was refused under it. */
  let refused = $state<{ key: LimitKey; value: string } | null>(null);
  /** Left with a value it refuses, a field goes back to what the core has, so the other fields keep saving. */
  function leave(key: LimitKey, input: HTMLInputElement) {
    const settings = store.settings;
    if (!settings || (inRange(key) && !input.validity?.badInput)) return;
    refused = { key, value: input.validity?.badInput ? '' : input.value };
    if (key === 'cpu') cpuCap = settings.agentCpuCapPercent ?? 75;
    else if (key === 'budget') memoryBudget = settings.agentMemoryBudgetPercent ?? 60;
    else if (key === 'cap') memoryCap = settings.threadMemoryCapMb ?? 0;
    else memoryReserve = settings.memoryReserveMb ?? 0;
    // The bound number may not have changed, so letters would stay on screen; an automatic cap shows empty.
    input.value = key === 'cap' && memoryCap === 0 ? '' : String(valueOf(key));
  }

  /** The machine's memory, read once: what the three fields resolve against. */
  let totalBytes: number | null = $state(recall(() => store, 'memory', () => totalBytes));
  let unreadable = $state(false);
  /** Until the machine answers, the figures of one of this size take their room unseen: nothing under them goes down. */
  const UNREAD_BYTES = 32 * 1024 ** 3;
  $effect(() => {
    const client = store.client;
    if (store.connection !== 'ready' || !client || untrack(() => totalBytes) !== null) return;
    let stale = false;
    client.call('resources.machine', {}).then((snapshot) => { if (!stale) totalBytes = snapshot.memory.totalBytes; }, () => { if (!stale) unreadable = true; });
    return () => { stale = true; };
  });
  const MB = 1024 * 1024;
  /**
   * The limits the fields give, as the core resolves them
   * (`core/src/memory-limits.ts`), so each reads in gigabytes as it is typed.
   * Nothing is saved from here: the fields' own save does that.
   */
  const live = $derived.by(() => {
    if (!memoryEnabled || (totalBytes === null && unreadable) || !whole(memoryBudget, 10, 90) || !whole(memoryCap, 0) || !whole(memoryReserve, 0)) return null;
    const totalMb = (totalBytes ?? UNREAD_BYTES) / MB;
    const budgetMb = Math.floor(totalMb * memoryBudget / 100);
    return {
      totalMb,
      budgetMb,
      capMb: Math.min(memoryCap || Math.floor(budgetMb / 2), budgetMb),
      reserveMb: memoryReserve || Math.max(totalMb * 0.1, Math.min(3072, totalMb / 4))
    };
  });
  const share = (mb: number, totalMb: number) => `${Math.min(100, (mb / totalMb) * 100).toFixed(2)}%`;
  const limitsSave = new Autosave(async () => {
    if (!await store.saveSettings({ agentCpuCapPercent: cpuCap, ...(memoryEnabled ? { agentMemoryBudgetPercent: memoryBudget, threadMemoryCapMb: memoryCap, memoryReserveMb: memoryReserve } : {}) })) throw new Error('');
  }, () => inRange('cpu') && (!memoryEnabled || inRange('budget') && inRange('cap') && inRange('reserve')) ? null : strings.settings.autosave.invalid);
  $effect(() => () => void limitsSave.flush());
  /** A window closing may not tear the page down: a typed limit is sent as the page hides. */
  const hide = () => { if (document.visibilityState === 'hidden') void limitsSave.flush(); };

  async function kill(threadId: ThreadId) {
    confirming = null;
    await store.killTree(threadId);
  }

  // A task manager is live: while the page is open and seen, it reads again
  // every two seconds, and each read ticks the durations with it.
  const POLL_MS = 2000;
  $effect(() => {
    if (store.connection !== 'ready') return;
    let timer: ReturnType<typeof setTimeout> | undefined;
    let stopped = false;
    const tick = async () => {
      if (stopped) return;
      if (document.visibilityState === 'visible') await store.refreshResources();
      if (!stopped) timer = setTimeout(tick, POLL_MS);
    };
    timer = setTimeout(tick, POLL_MS);
    return () => { stopped = true; clearTimeout(timer); };
  });
  const cpu = (percent: number) => `${Math.round(percent)} %`;
  const mb = (value: number) => count(Math.round(value));
  /** A derived limit not read yet keeps its line. */
  const UNREAD_LINE = '\u00a0';
  /** A reading of the machine's memory over its limit, once each is known. */
  const reading = (used: number | null | undefined, limitMb: number | undefined) =>
    (used == null ? strings.resources.unknown : bytes(used)) + (memoryEnabled && limitMb !== undefined ? ` / ${bytes(limitMb * MB)}` : '');
  /**
   * The open conversation's last stop, by the limits that make it: the memory
   * notice leads here, and a reading of "enough memory" alone would not say
   * which limit to raise.
   */
  const lastStop = $derived.by(() => {
    const event = store.openThread?.memoryEvents?.findLast(stopped => stopped.kind === 'killed');
    if (!event || event.kind !== 'killed') return null;
    const what = [event.exe?.split(/[\\/]/).pop(), event.bytes !== undefined ? bytes(event.bytes) : null].filter(Boolean).join(', ');
    return strings.resources.lastStop(what || strings.resources.unknown, strings.resources.killReason[event.reason](bytes(event.limitBytes)));
  });
</script>

{#snippet fieldError(key: LimitKey)}
  {#if !inRange(key)}<span class="field-error" data-testid="limit-error-{key}">{rangeText(key)}</span>
  {:else if refused?.key === key}<span class="field-error" role="alert" data-testid="limit-error-{key}">{refused.value ? fill(strings.settings.numberRefused, { value: refused.value, saved: String(valueOf(key)) }) : fill(strings.settings.numberNotWhole, { saved: String(valueOf(key)) })} {rangeText(key)}</span>{/if}
{/snippet}

<svelte:document onvisibilitychange={hide} />
<svelte:window onpagehide={() => void limitsSave.flush()} />

<!-- Settings' header names the page, on a desktop and a phone alike. -->
<div class="page" data-testid="resources-page">

  <section class="card" class:unread={totalBytes === null} id="settings-limits">
    <h2 class="ui-label-box"><span class="ui-label">{strings.protection.limits}</span><InfoTip gather topic={strings.protection.limits} text="" testid="section-info" /><SaveStatus save={limitsSave} /></h2>
    <label for="{uid}-memory-protection" class="switch-row">
      <span class="text"><span class="ui-label-box"><span class="ui-label" id="{uid}-memory-protection-name">{strings.settings.memoryProtection}</span><InfoTip topic={strings.settings.memoryProtection} text={strings.settings.memoryProtectionHint} /></span><span class="hint" id="{uid}-memory-protection-effect">{strings.settings.effects.memoryProtection}</span></span>
      <input id="{uid}-memory-protection" aria-labelledby="{uid}-memory-protection-name" aria-describedby="{uid}-memory-protection-effect" type="checkbox" role="switch" data-testid="setting-memory-protection" checked={memoryEnabled} onchange={async (event) => {
        const input = event.currentTarget;
        if (!await store.saveSettings({ memoryProtection: input.checked })) input.checked = memoryEnabled;
      }} />
    </label>
    {#if memoryEnabled && lastStop}<p class="hint" data-testid="memory-last-stop">{lastStop}</p>{/if}
    <form onsubmit={(event) => { event.preventDefault(); void limitsSave.flush(); }} {...typed(limitsSave)}>
      <label><span class="name"><span class="ui-label">{strings.settings.agentCpuCapPercent}</span><InfoTip topic={strings.settings.agentCpuCapPercent} text={strings.settings.agentCpuCapHint} /></span><input disabled={offWindows} aria-label={strings.settings.agentCpuCapPercent} data-testid="cpu-cap" aria-invalid={!inRange('cpu')} oninput={() => { refused = null; }} onchange={(event) => leave('cpu', event.currentTarget)} type="number" min="0" max="100" required bind:value={cpuCap} />
        {@render fieldError('cpu')}
        {#if offWindows}<span class="hint" data-testid="cpu-cap-windows-only">{strings.protection.windowsOnly}</span>{/if}
      </label>
      <label><span class="name"><span class="ui-label">{strings.settings.agentMemoryBudgetPercent}</span><InfoTip topic={strings.settings.agentMemoryBudgetPercent} text={strings.settings.agentMemoryBudgetHint} /></span><span class="field"><input disabled={!memoryEnabled} aria-label={strings.settings.agentMemoryBudgetPercent} data-testid="memory-budget" aria-invalid={!inRange('budget')} oninput={() => { refused = null; }} onchange={(event) => leave('budget', event.currentTarget)} type="number" min="10" max="90" step="1" required bind:value={memoryBudget} />{#if live}<span class="gb" data-testid="memory-budget-gb">{gigabytes(live.budgetMb * MB)}</span>{/if}</span>
        {@render fieldError('budget')}
        {#if memoryEnabled && budgetSaved}<span class="hint" data-testid="memory-budget-resolved">{store.memory ? strings.resources.resolved(mb(store.memory.limits.budgetMb)) : UNREAD_LINE}</span>{/if}
      </label>
      <label><span class="name"><span class="ui-label">{strings.settings.threadMemoryCapMb}</span><InfoTip topic={strings.settings.threadMemoryCapMb} text={strings.settings.threadMemoryCapHint} /></span><span class="field"><input disabled={!memoryEnabled} aria-label={strings.settings.threadMemoryCapMb} data-testid="memory-cap" aria-invalid={!inRange('cap')} oninput={(event) => { refused = null; if (event.currentTarget.validity.badInput) memoryCap = Number.NaN; }} onchange={(event) => leave('cap', event.currentTarget)} type="number" min="0" max="1048576" placeholder={store.memory ? strings.resources.auto(mb(store.memory.limits.threadMemoryCapMb)) : undefined} bind:value={() => memoryCap || null, (value) => { memoryCap = value ?? 0; }} />{#if live}<span class="gb" data-testid="memory-cap-gb">{gigabytes(live.capMb * MB)}</span>{/if}</span>
        {@render fieldError('cap')}
        {#if memoryEnabled && memoryCap === 0 && (store.settings?.threadMemoryCapMb ?? 0) === 0 && budgetSaved}<span class="hint" data-testid="memory-cap-auto">{store.memory ? strings.resources.auto(mb(store.memory.limits.threadMemoryCapMb)) : UNREAD_LINE}</span>
        {:else if memoryEnabled && store.memory && memoryCap > store.memory.limits.budgetMb}<span class="hint" data-testid="memory-cap-capped">{strings.resources.capped(mb(store.memory.limits.budgetMb))}</span>{/if}
      </label>
      <label><span class="name"><span class="ui-label">{strings.settings.memoryReserveMb}</span><InfoTip topic={strings.settings.memoryReserveMb} text={strings.settings.memoryReserveHint} /></span><span class="field"><input disabled={!memoryEnabled} aria-label={strings.settings.memoryReserveMb} data-testid="memory-reserve" aria-invalid={!inRange('reserve')} oninput={() => { refused = null; }} onchange={(event) => leave('reserve', event.currentTarget)} type="number" min="0" max="1048576" required bind:value={memoryReserve} />{#if live}<span class="gb reserve" data-testid="memory-reserve-gb">{gigabytes(live.reserveMb * MB)}</span>{/if}</span>
        {@render fieldError('reserve')}
        {#if memoryEnabled && memoryReserve === 0 && (store.settings?.memoryReserveMb ?? 0) === 0}<span class="hint" data-testid="memory-reserve-auto">{store.memory ? strings.resources.auto(mb(store.memory.limits.memoryReserveMb)) : UNREAD_LINE}</span>
        {:else if memoryEnabled && inRange('reserve') && store.memory?.availableBytes != null && memoryReserve * 1048576 > store.memory.availableBytes}<span class="hint" data-testid="memory-reserve-above">{strings.resources.reserveAbove(bytes(store.memory.availableBytes))}</span>{/if}
      </label>
    </form>
    {#if live}
      <!-- One bar for the machine: the agents' ceiling from its start, a conversation's limit inside it, the reserve kept free from its end. -->
      <div class="memory-map" data-testid="memory-bar">
        <div class="bar" role="img" aria-label="{fill(strings.resources.bar, { total: gigabytes(live.totalMb * MB) })}. {strings.resources.barBudget} {gigabytes(live.budgetMb * MB)}, {strings.resources.barCap} {gigabytes(live.capMb * MB)}, {strings.resources.barReserve} {gigabytes(live.reserveMb * MB)}.">
          <span class="budget" data-testid="memory-bar-budget" style:width={share(live.budgetMb, live.totalMb)}></span>
          <span class="cap" data-testid="memory-bar-cap" style:left={share(live.capMb, live.totalMb)}></span>
          <span class="reserve" data-testid="memory-bar-reserve" style:width={share(live.reserveMb, live.totalMb)}></span>
        </div>
        <div class="legend">
          <span class="key budget-key"><span class="ui-label">{strings.resources.barBudget}</span> <strong>{gigabytes(live.budgetMb * MB)}</strong></span>
          <span class="key cap-key"><span class="ui-label">{strings.resources.barCap}</span> <strong>{gigabytes(live.capMb * MB)}</strong></span>
          <span class="key reserve-key"><span class="ui-label">{strings.resources.barReserve}</span> <strong>{gigabytes(live.reserveMb * MB)}</strong></span>
          <span class="total"><span class="ui-label">{fill(strings.resources.bar, { total: gigabytes(live.totalMb * MB) })}</span><InfoTip topic={strings.resources.memory} text={strings.resources.barHint} /></span>
        </div>
      </div>
    {/if}
  </section>
  <section class="card" data-testid="memory-status">
    <h2>{strings.resources.memory}</h2>
    <dl class="memory-reading">
      <div><dt>{memoryEnabled ? strings.resources.agents : strings.resources.agentsOnly}</dt><dd>{reading(store.memory?.agentBytes, store.memory?.limits.budgetMb)}</dd></div>
      <div><dt>{memoryEnabled ? strings.resources.available : strings.resources.availableOnly}</dt><dd>{reading(store.memory?.availableBytes, store.memory?.limits.memoryReserveMb)}</dd></div>
      <div><dt>{strings.resources.state}</dt><dd data-state={memoryEnabled ? store.memoryState : 'ok'}>{memoryEnabled ? store.memory ? strings.resources.states[store.memoryState ?? store.memory.state] : strings.resources.unknown : strings.resources.protectionOff}</dd></div>
    </dl>
  </section>
  <!-- The live list, led by the switch that closes what a closed thread left running. -->
  <section class="card" id="settings-tasks">
    <h2 class="tasks-heading"><span class="ui-label">{strings.protection.tasks}</span><span class="live-dot" role="img" aria-label={strings.taskManager.live} title={strings.taskManager.live}></span></h2>
    <label for="{uid}-reap-orphans" class="switch-row">
      <span class="text"><span class="ui-label-box"><span class="ui-label" id="{uid}-reap-orphans-name">{strings.settings.reapOrphans}</span><InfoTip topic={strings.settings.reapOrphans} text={strings.settings.reapOrphansHint} /><SyncMark {store} key="reapOrphans" /></span><span class="hint" id="{uid}-reap-orphans-effect" data-testid={offWindows ? 'reap-orphans-windows-only' : undefined}>{offWindows ? strings.protection.windowsOnly : strings.settings.effects.reapOrphans}</span></span>
      <!-- Off Windows every traced process is the core's direct child, which the sweep never stops: the switch would do nothing. -->
      <input id="{uid}-reap-orphans" disabled={offWindows} aria-labelledby="{uid}-reap-orphans-name" aria-describedby="{uid}-reap-orphans-effect" type="checkbox" role="switch" data-testid="setting-reap-orphans" checked={store.settings?.reapOrphans ?? true} onchange={(event) => void toggled(event.currentTarget, reapOrphans => store.saveSettings({ reapOrphans }))} />
    </label>
    <label for="{uid}-keep-awake" class="switch-row">
      <span class="text"><span class="ui-label-box"><span class="ui-label" id="{uid}-keep-awake-name">{strings.settings.keepAwake}</span><InfoTip topic={strings.settings.keepAwake} text={strings.settings.keepAwakeHint} /></span><span class="hint" id="{uid}-keep-awake-effect" data-testid={store.keepAwake?.available === false ? 'keep-awake-unavailable' : undefined}>{store.keepAwake?.available === false ? strings.settings.keepAwakeUnavailable : strings.settings.effects.keepAwake}</span></span>
      <input id="{uid}-keep-awake" aria-labelledby="{uid}-keep-awake-name" aria-describedby="{uid}-keep-awake-effect" type="checkbox" role="switch" data-testid="setting-keep-awake" checked={store.settings?.keepAwake ?? true} onchange={(event) => void toggled(event.currentTarget, keepAwake => store.saveSettings({ keepAwake }))} />
    </label>
  </section>

  {#if store.resources.length === 0}
    <p class="empty" data-testid="resources-empty">{strings.resources.empty}</p>
  {/if}

  {#each resources as entry (entry.threadId)}
    <section class="card flush" data-testid="resource-row" data-thread-id={entry.threadId}>
      <div class="head">
        <StatusMark {...threadTone(entry.status)} />
        <button class="quiet title" data-preload-thread={entry.threadId} onclick={() => void store.open(entry.threadId)}><span class="ui-label">{entry.title}</span></button>
        <span class="load" data-testid="resource-load">
          <span>{entry.load.processes} {strings.resources.processes}</span>
          <span>{entry.loadAvailable?.cpu === false ? strings.resources.unknown : cpu(entry.load.cpuPercent)}</span>
          <span>{bytes(entry.load.memoryBytes)}</span>
        </span>
        {#if confirming === entry.threadId}
          <span class="confirm ui-label">{strings.resources.killConfirm}</span>
          <button class="danger" onclick={() => void kill(entry.threadId)}><span class="ui-label">{strings.resources.killConfirmYes}</span></button>
          <button class="quiet" onclick={() => (confirming = null)}><span class="ui-label">{strings.common.cancel}</span></button>
        {:else}
          <button class="danger" onclick={() => (confirming = entry.threadId)}><span class="ui-label">{strings.resources.killTree}</span></button>
        {/if}
      </div>
      <div class="process-table"><table>
        <thead>
          <tr>
            <th>{strings.trace.exe}</th>
            <th>{strings.trace.pid}</th>
            <th>{strings.trace.duration}</th>
          </tr>
        </thead>
        <tbody>
          {#each entry.live as record (record.pid)}
            <tr>
              <td class="mono" title={record.commandLine ?? record.exe}>{record.exe.split(/[\\/]/).pop()}</td>
              <td>{record.pid}</td>
              <td>{duration(record.startedAt, null)}</td>
            </tr>
          {/each}
        </tbody>
      </table></div>
    </section>
  {/each}
</div>

<style>
  /* The page reflows on its own width, which the settings sidebar narrows, not on the window's; contained, it never widens the panel. */
  .page { container: resources-page / inline-size; }
  .memory-reading { display: grid; grid-template-columns: repeat(auto-fit, minmax(160px, 1fr)); gap: 16px 32px; margin: 0; padding: var(--space-3) 0; font-size: var(--text-sm); }
  dt { color: var(--color-muted-foreground); }
  dd { margin: 6px 0 0; font-variant-numeric: tabular-nums; }
  dd[data-state="critical"] { color: var(--color-danger); }
  form { display: grid; grid-template-columns: repeat(2, minmax(0, 1fr)); gap: 20px; align-items: start; padding: var(--space-3) 0; }
  form label { display: grid; gap: 6px; justify-items: start; }
  /* A field that cannot act here (memory guard off, a CPU cap off Windows) reads as such, like a disabled switch. */
  form input:disabled { opacity: .45; cursor: not-allowed; }
  form input[aria-invalid='true'] { border-color: var(--color-danger); }
  .field-error { color: var(--color-danger); font-size: var(--text-sm); }
  .field { display: inline-flex; align-items: center; gap: var(--space-2); max-width: 100%; }
  .field input { min-width: 0; }
  form label:has(> .field) { grid-template-columns: minmax(0, 100%); }
  .gb { padding: 2px 8px; border: 1px solid var(--color-border); border-radius: var(--radius-full); color: var(--color-muted-foreground); font-size: var(--text-sm); font-variant-numeric: tabular-nums; white-space: nowrap; }
  .memory-map { display: grid; gap: var(--space-2); padding: 0 0 var(--space-3); }
  .bar { position: relative; height: 10px; overflow: hidden; border-radius: var(--radius-full); background: var(--color-surface-3); }
  .bar > span { position: absolute; top: 0; bottom: 0; }
  .bar .budget { left: 0; background: var(--color-accent); }
  .bar .reserve { right: 0; background: repeating-linear-gradient(135deg, var(--color-muted-foreground) 0 3px, transparent 3px 6px); }
  /* A conversation's own limit: a mark inside the ceiling, never a share of its own. */
  .bar .cap { width: 2px; margin-left: -1px; transition: none; background: var(--color-background); }
  .legend { display: flex; flex-wrap: wrap; align-items: center; gap: var(--space-1) var(--space-4); font-size: var(--text-sm); color: var(--color-muted-foreground); }
  .legend strong { color: var(--color-foreground); font-weight: 600; font-variant-numeric: tabular-nums; }
  .key::before { content: ''; display: inline-block; width: 10px; height: 10px; margin-right: 6px; border-radius: 3px; vertical-align: -1px; }
  .budget-key::before { background: var(--color-accent); }
  .cap-key::before { width: 2px; border-radius: 0; background: var(--color-foreground); }
  .reserve-key::before { background: repeating-linear-gradient(135deg, var(--color-muted-foreground) 0 2px, transparent 2px 4px); box-shadow: inset 0 0 0 1px var(--color-muted-foreground); }
  .unread :is(.gb, .memory-map) { visibility: hidden; }
  .legend .total { display: inline-flex; align-items: center; margin-left: auto; }
  form .name { display: inline-flex; align-items: center; font-size: var(--text-sm); color: var(--color-muted-foreground); }
  /* A PID and a run time are figures, not code: the sans in tabular figures, at the size of the name beside them. */
  td { font-size: var(--text-sm); }
  td:not(:first-child), th:not(:first-child) { text-align: right; font-variant-numeric: tabular-nums; }
  .process-table { overflow-x: auto; }
  @container resources-page (max-width: 620px) { form { grid-template-columns: minmax(0, 1fr); } .head { flex-wrap: wrap; } .load { margin-left: 0; flex-basis: 100%; order: 3; } }

  /* A thread's processes: its table runs to the card's edges, its head filled. */
  .flush {
    margin-bottom: 10px;
    overflow: hidden;
  }

  .head {
    display: flex;
    align-items: center;
    gap: 8px;
    padding: 8px 10px 8px 12px;
    border-bottom: 1px solid var(--color-border);
    background: var(--color-surface-2);
  }

  .title {
    font-weight: 600;
    padding: 0;
  }

  .title {
    min-width: 0;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }

  .load {
    margin-left: auto;
    display: flex;
    gap: 12px;
    color: var(--color-muted-foreground);
    font-size: var(--text-sm);
    font-variant-numeric: tabular-nums;
    white-space: nowrap;
  }

  /* The heading's dot says the list below is read live. */
  .tasks-heading {
    display: flex;
    align-items: center;
    gap: 8px;
  }

  .live-dot {
    width: 7px;
    height: 7px;
    border-radius: 50%;
    background: var(--color-success);
    animation: pulse 2s var(--ease-out-quint) infinite var(--loops);
  }

  @media (prefers-reduced-motion: reduce) { .live-dot { animation: none; } }

  .confirm {
    color: var(--color-danger);
    font-size: var(--text-sm);
  }

  /* A row under the pointer fills, the way every other list here answers. */
  tbody tr:hover td {
    background: var(--color-surface-2);
  }
</style>
