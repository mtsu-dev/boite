<script lang="ts" module>
  import { markFeature } from '@boite/contracts';
  import type { Store } from '../lib/store.svelte';
  import { LazyComponent } from '../lib/lazy-component.svelte';

  markFeature('boite-feature:work-details');
  const details = new LazyComponent(() => import('./WorkDetails.svelte'));
  // A list opens the conversation first. Only the matching header may consume the request.
  const request = $state<{ store: Store | null; id: string | null }>({ store: null, id: null });
</script>

<script lang="ts">
  import { tick, untrack } from 'svelte';
  import { Activity, X } from '@lucide/svelte';
  import { childrenWorked, threadActive, type ThreadSummary } from '@boite/contracts';
  import { watchStatus } from '../lib/pull-request-watch';
  import { openExternal } from '../lib/links';
  import { threadWait } from '../lib/background';
  import { Closing } from '../lib/closing.svelte';
  import { secondClock } from '../lib/clock.svelte';
  import { bytes, elapsed, percent } from '../lib/format';
  import { floating } from '../lib/floating';
  import { fill, strings } from '../lib/strings';
  import { ListViewer } from '../lib/list-viewer.svelte';
  import { parts } from '../lib/deferred-parts';
  import Deferred from './Deferred.svelte';

  let { store, thread, onopen }: {
    store: Store;
    thread: ThreadSummary;
    /** A list row selects this thread on its own machine. The header already has it open. */
    onopen?: () => void | Promise<void>;
  } = $props();

  const id = $props.id();
  let preview = $state(new Closing());
  const panel = new Closing();
  // The viewer portals to the page. Release the top layer while a picture is open.
  const viewer = untrack(() => onopen ? null : new ListViewer());
  $effect(() => {
    if (viewer?.viewing) panel.hide();
  });
  let trigger = $state<HTMLButtonElement>();
  let box = $state<HTMLElement>();
  let closeButton = $state<HTMLButtonElement>();
  const ready = $derived(store.connectionShown === 'ready');
  const wait = $derived(ready ? threadWait(thread, store) : null);
  const live = $derived(!thread.archived && (threadActive(thread.status) || wait !== null));
  const progress = $derived(ready && thread.status === 'running' ? thread.progress : null);
  const phase = $derived(!ready ? strings.connection.offline : wait?.label ??
    (thread.status === 'queued' ? strings.sidebar.state.queued :
      progress ? strings.chat.progress[progress.phase] : live ? strings.chat.working :
      thread.status === 'error' ? strings.sidebar.state.error : strings.thread.workEnded));
  const detail = $derived(wait ? wait.detail : progress?.detail?.trim());
  const now = $derived(secondClock.now + (store.clockOffset ?? 0));
  const since = $derived(ready && live ? thread.runningSince ?? wait?.since : null);
  const next = $derived(!ready ? null : thread.status === 'waiting' ? strings.thread.nextAnswer :
    progress?.phase === 'tool' ? strings.thread.nextTool : progress?.phase === 'waiting' ? strings.thread.nextProvider : null);
  const watches = $derived(ready ? thread.pullRequestWatches ?? [] : []);
  /** Several agents at work add up their time: the oldest one's clock alone says little. */
  const worked = $derived(since === wait?.since && wait?.children && wait.children.count > 1 ? childrenWorked(wait.children, now) : null);
  const spent = $derived(worked !== null ? fill(strings.thread.workTotal, { time: elapsed(worked) }) : since == null ? null :
    wait?.children ? elapsed(now - since) : fill(thread.runningSince != null ? strings.thread.workTurn : strings.thread.workWait, { time: elapsed(Math.max(0, now - since)) }));

  // The trigger can disappear without a pointerleave or blur between turns.
  $effect(() => {
    if ((!live || !ready) && preview.shown) preview = new Closing();
  });

  function peek() {
    if (!panel.shown) preview.show();
  }

  function close(restore = false) {
    if (restore && panel.open) trigger?.focus({ preventScroll: true });
    preview.hide();
    panel.hide();
  }

  async function pin() {
    preview.hide();
    panel.show();
    await tick();
    if (panel.open) closeButton?.focus({ preventScroll: true });
  }

  async function activate() {
    if (panel.open) return close();
    if (!onopen) return pin();
    const owner = store, target = thread.id;
    preview.hide();
    await onopen();
    if (owner.openThread?.id !== target) return;
    request.store = owner;
    request.id = target;
    await tick();
    request.store = null;
    request.id = null;
  }

  $effect(() => {
    if (!onopen && request.store === store && request.id === thread.id) void pin();
  });

  $effect(() => {
    if (!preview.open && !panel.open) return;
    const escape = (event: KeyboardEvent) => {
      if (event.key !== 'Escape') return;
      event.stopPropagation();
      event.preventDefault();
      close(true);
    };
    const outside = (event: PointerEvent) => {
      if (event.target instanceof Node && !trigger?.contains(event.target) && !box?.contains(event.target)) close();
    };
    window.addEventListener('keydown', escape, true);
    document.addEventListener('pointerdown', outside, true);
    return () => {
      window.removeEventListener('keydown', escape, true);
      document.removeEventListener('pointerdown', outside, true);
    };
  });
</script>

{#snippet status()}
  <div class="summary">
    <strong>{phase}</strong>
    {#if spent}<span class="time">{spent}</span>{/if}
  </div>
  {#if live && ready && store.owner && thread.load}
    <div class="resources" data-testid="work-load">
      <span>{strings.trace.cpu} {store.core?.os === 'macos' ? strings.resources.unknown : percent(thread.load.cpuPercent)}</span>
      <span>{strings.trace.currentMemory} {bytes(thread.load.memoryBytes)}</span>
    </div>
  {/if}
  {#if detail}<div class="detail">{detail}</div>{/if}
  {#if wait?.since != null && thread.runningSince != null}
    <div class="detail">{fill(strings.thread.workWait, { time: elapsed(Math.max(0, now - wait.since)) })}</div>
  {:else if !wait && progress?.since != null}
    <div class="detail">{fill(strings.thread.workStep, { time: elapsed(Math.max(0, now - progress.since)) })}</div>
  {/if}
  {#if progress}<div class="detail">{fill(strings.thread.workChange, { time: elapsed(Math.max(0, now - progress.at)) })}</div>{/if}
  {#if next}<div class="detail">{next}</div>{/if}
  {#each watches as watch (watch.url)}
    <div class="detail">
      <strong>#{watch.number}</strong> · {watchStatus(watch)}
      {#if watch.seen} · {fill(strings.thread.workChecked, { time: elapsed(Math.max(0, now - watch.seen.checkedAt)) })}{/if}
      {#if !watch.paused && watch.seen?.checks.running} · {strings.thread.nextCheck}
      {:else if !watch.paused && watch.seen?.queue} · {strings.thread.nextQueue}{/if}
    </div>
  {/each}
{/snippet}

{#if (live && ready) || panel.shown}
  <button type="button" class="ghost work" class:row={!!onopen} data-testid="thread-work"
    aria-label={fill(strings.thread.workOf, { title: thread.title })} aria-haspopup="dialog"
    aria-expanded={panel.open} aria-describedby={preview.open ? id : undefined}
    bind:this={trigger} onclick={activate}
    onpointerenter={event => { if (event.pointerType === 'mouse') peek(); }}
    onpointerleave={() => { if (!trigger?.matches(':focus-visible')) preview.hide(); }}
    onfocus={event => { if (event.currentTarget.matches(':focus-visible')) peek(); }}
    onblur={() => preview.hide()}>
    <Activity size={16} strokeWidth={1.8} />
    {#if !onopen}<span class="ui-label">{strings.thread.work}</span>{/if}
  </button>
  {#if preview.shown && !panel.shown}
    <div {id} role="tooltip" class="peek tooltip-surface" class:closing={preview.closing}
      use:preview.attach use:floating={{ anchor: () => trigger ?? null, sheet: false }}
      onanimationend={preview.end}>
      {@render status()}
      <span class="hint">{strings.thread.workHint}</span>
    </div>
  {/if}
  {#if panel.shown && store.openThread?.id === thread.id}
    {@const open = store.openThread}
    <div bind:this={box} role="dialog" aria-label={strings.thread.work} data-testid="work-details"
      class="work-panel" class:closing={panel.closing} use:panel.attach onanimationend={panel.end}
      use:floating={{ anchor: () => trigger ?? null, align: 'end', cap: 580, dismiss: () => close(true) }}>
      <header>
        <Activity size={16} /><strong>{strings.thread.work}</strong>
        <button type="button" class="ghost icon" aria-label={strings.common.close} bind:this={closeButton} onclick={() => close(true)}><X size={16} /></button>
      </header>
      <div class="scroll">
        <div class="current">{@render status()}</div>
        {#each watches as watch (watch.url)}
          <button type="button" class="ghost small" data-testid="work-checks" onclick={() => void openExternal(watch.url + '/checks')}>{strings.thread.openChecks} #{watch.number}</button>
        {/each}
        <Deferred part={details}>{#snippet children(Details)}
          <Details {store} thread={open} close={() => close()} />
        {/snippet}</Deferred>
      </div>
    </div>
  {/if}
{/if}

{#if viewer?.viewing}
  {@const view = viewer.viewing}
  <Deferred part={parts.ImageViewer} floating>{#snippet children(ImageViewer)}
    <ImageViewer items={view.items} index={view.index} onclose={() => { viewer?.close(); if (store.page !== 'settings') void pin(); }} />
  {/snippet}</Deferred>
{/if}

<style>
  .work { flex: none; gap: 6px; padding: 0 8px; color: var(--color-foreground); font-size: var(--text-sm); }
  .work.row :global(svg) { color: var(--color-muted-foreground); }
  .work :global(svg), header :global(svg) { color: var(--color-accent); }
  .work.row { width: 32px; height: 32px; padding: 0; }
  .work:is(:hover, :focus-visible, [aria-expanded=true]) { background: var(--color-active); }
  .peek, .work-panel {
    width: min(320px, 100vw - 24px);
    padding: var(--space-3);
    font-size: var(--text-sm);
    line-height: 1.45;
    white-space: normal;
    text-align: left;
    overflow-wrap: anywhere;
    animation: pop var(--dur-2) var(--ease-out-quint) var(--motion-lead);
  }
  .resources { display: flex; flex-wrap: wrap; gap: 2px var(--space-3); font-variant-numeric: tabular-nums; font-size: var(--text-xs); }
  .peek { pointer-events: none; }
  .peek .detail, .peek strong { display: -webkit-box; -webkit-line-clamp: 3; line-clamp: 3; -webkit-box-orient: vertical; overflow: hidden; }
  .peek.closing, .work-panel.closing { animation-name: pop-out; pointer-events: none; }
  .work-panel {
    padding: 0;
    width: min(450px, 100vw - 24px);
    display: flex;
    flex-direction: column;
    border-radius: var(--radius-lg);
    border: 1px solid var(--color-border);
    color: var(--color-foreground);
    background: var(--color-surface-2);
    box-shadow: var(--shadow-overlay);
    overflow: hidden;
  }
  header, .summary { display: flex; align-items: center; gap: var(--space-2); }
  header { padding: var(--space-1) var(--space-2) var(--space-1) var(--space-3); border-bottom: 1px solid var(--color-border); }
  header button, .time { margin-left: auto; }
  header button :global(svg) { color: var(--color-foreground); }
  .scroll { padding: var(--space-3); overflow-x: hidden; overflow-y: auto; overscroll-behavior: contain; }
  .current { padding: var(--space-3); border-radius: var(--radius-md); background: var(--color-active); }
  .time { font-variant-numeric: tabular-nums; white-space: nowrap; }
  .detail { margin-top: var(--space-1); }
  .hint { color: var(--color-muted-foreground); display: block; margin-top: var(--space-2); font-size: var(--text-xs); }
  @media (max-width: 720px), (pointer: coarse) and (max-width: 960px) and (max-height: 500px) {
    .work, .work.row { width: var(--touch-target); height: var(--touch-target); padding: 0; }
    .work .ui-label { display: none; }
    .work-panel { border-radius: var(--radius-lg) var(--radius-lg) 0 0; padding-bottom: env(safe-area-inset-bottom); }
  }
</style>
