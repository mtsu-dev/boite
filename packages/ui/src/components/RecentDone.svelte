<script lang="ts">
  import { untrack } from 'svelte';
  import type { ProjectEntry } from '../lib/project-view.svelte';
  import type { ThreadId, ThreadSummary } from '@boite/contracts';
  import type { Store } from '../lib/store.svelte';
  import { archivedThreads, archivedTime } from '../lib/archive';
  import { projectName } from '../lib/format';
  import { severalConnected } from '../lib/machine-host';
  import { strings } from '../lib/strings';
  import { archiveCount, archiveKindOf, type ArchiveKind } from '../lib/project-threads.svelte';
  import RecentGroup from './RecentGroup.svelte';
  import WindowList from './WindowList.svelte';

  let { entries, kind = 'done', scrollRoot, now, query = '', open = $bindable(false), header = true, cap, onopen, onrows }: {
    entries: ProjectEntry[];
    /** Done threads (marked done, PR merged) or those archived by hand. */
    kind?: ArchiveKind;
    scrollRoot?: HTMLElement;
    now: number;
    query?: string;
    open?: boolean;
    header?: boolean;
    /** A project's own list stays short: past this many rows it scrolls in a box of its own, so 74 done threads never push the next card out of the list. */
    cap?: number;
    onopen?: () => void;
    onrows?: (rows: { store: Store; threadId: ThreadId }[]) => void;
  } = $props();
  type Entry = ProjectEntry & { thread: ThreadSummary };
  /** The row loads with the first rows, out of the entry chunk: most screens never unfold Done. */
  let DoneThread = $state.raw<typeof import('./DoneThread.svelte').default>();
  let loaded = $state.raw(new Map<string, Entry[]>());
  let loading = $state(false);
  let failed = $state(false);
  let retry = $state(0);
  let revision = 0;
  const measurements = new Map<string, number>();
  /** The capped list's own scroll box: its rows are windowed against it, not against the list around it. */
  let box = $state<HTMLDivElement>();
  /** The height of its first `cap` rows, whatever each holds (a row with a pull request line is taller): read at the list's top, where those rows are the ones drawn. */
  let capHeight = $state<number>();
  $effect(() => {
    const node = box, limit = cap;
    if (!node || !limit) return;
    const measure = () => {
      if (node.scrollTop > 0) return;
      const slots = node.querySelectorAll<HTMLElement>('[data-window-key]');
      const first = slots[0], last = slots[limit - 1];
      if (!first || !last || slots.length <= limit) { capHeight = undefined; return; }
      const height = last.getBoundingClientRect().bottom - first.getBoundingClientRect().top;
      capHeight = height > 0 ? Math.ceil(height) : undefined;
    };
    const resized = typeof ResizeObserver === 'undefined' ? null : new ResizeObserver(measure);
    if (resized) for (const child of node.children) resized.observe(child);
    else measure();
    return () => resized?.disconnect();
  });
  const count = $derived(entries.reduce((total, { project }) => total + archiveCount(project, kind), 0));
  const placeOf = (machineId: string, projectId: string) => JSON.stringify([machineId, projectId]);
  /** Rows keep the entry they were read under; a project renamed since shows under its current name. */
  const current = $derived(new Map(entries.map(entry => [placeOf(entry.machine.id, entry.project.id), entry])));
  /** A prompt can finish after its archive was loaded. Follow each owning store's live summaries without rereading history. */
  const live = $derived(new Map([...new Set(entries.map(entry => entry.machine.store))].map(store => [store, new Map(store.threads.map(thread => [thread.id, thread]))])));
  const cached = $derived([...new Map(entries.map(({ machine }) => [machine.store, machine])).values()].flatMap(machine =>
    machine.store.startupHistory.flatMap(thread => {
      if (thread.projectId === null) return [];
      const key = placeOf(machine.id, thread.projectId), entry = current.get(key);
      return entry && !loaded.has(key) ? [{ ...entry, thread }] : [];
    })));
  const rows = $derived([...loaded.values()].flat().concat(cached).flatMap(entry => {
    const now = current.get(placeOf(entry.machine.id, entry.project.id));
    if (!now) return [];
    const thread = live.get(now.machine.store)?.get(entry.thread.id) ?? entry.thread;
    return thread.archived && archiveKindOf(thread) === kind ? [{ ...now, thread }] : [];
  }).filter(({ thread, project, machine }) => !query || [thread.title, projectName(project), thread.branch, machine.label].some(value => value?.toLocaleLowerCase().includes(query)))
    .sort((a, b) => archivedTime(b.thread) - archivedTime(a.thread)));
  /** A machine icon on a row only once two machines are connected (lib/machine-host.ts): with one, it tells nothing apart. */
  const multi = $derived(severalConnected([...new Map(entries.map(entry => [entry.machine.id, entry.machine])).values()]));
  /** Under one project's header its name would only repeat it; the Recent list of every project names it. */
  const spans = $derived(entries.length > 1);
  $effect(() => {
    const notify = onrows;
    const visible = open ? rows.map(entry => ({ store: entry.machine.store, threadId: entry.thread.id })) : [];
    untrack(() => notify?.(visible));
  });
  $effect(() => {
    const notify = onrows;
    return () => { notify?.([]); };
  });

  /**
   * What the read depends on. A prompt in any thread rebuilds `entries` (the Recent groups re-sort, a project entry is a new
   * object), which must not read every archived thread again: only the places, their archive counts and the connections do.
   */
  const loadKey = $derived(JSON.stringify(entries.map(entry => [entry.machine.id, entry.project.id, archiveCount(entry.project, kind),
    entry.machine.store.clientGeneration, entry.machine.store.connection])));
  /** The places the rows on screen were read for: a read for the same places keeps them until its answer lands. */
  let loadedScope = '';

  $effect(() => {
    void loadKey;
    void retry;
    const current = ++revision;
    if (!open || count === 0) { loaded = new Map(); loadedScope = ''; return; }
    untrack(() => {
      const sources = entries.map(entry => ({ ...entry, client: entry.machine.store.client, generation: entry.machine.store.clientGeneration, connection: entry.machine.store.connection }));
      void load(sources, current);
    });
    return () => { revision++; };
  });

  async function load(sources: (ProjectEntry & { client: unknown; generation: number; connection: string })[], current: number): Promise<void> {
    loading = true;
    failed = false;
    const scope = JSON.stringify(sources.map(entry => [placeOf(entry.machine.id, entry.project.id), entry.generation]));
    if (scope !== loadedScope) { loaded = new Map(); loadedScope = scope; }
    const machines = new Map(sources.map(entry => [entry.machine.store, entry]));
    const row = DoneThread ? Promise.resolve(true) : import('./DoneThread.svelte').then(module => { DoneThread = module.default; return true; }, () => false);
    const results = await Promise.allSettled([...machines].map(async ([owner, source]) => {
      if (!source.client || source.connection !== 'ready') return [];
      const projects = new Map(sources.filter(entry => entry.machine.store === owner).map(entry => [entry.project.id, entry.project]));
      const threads = await archivedThreads(owner, projects.size === 1 ? source.project.id : undefined);
      if (revision !== current || source.client !== owner.client || source.generation !== owner.clientGeneration) return [];
      owner.rememberStartupHistory([...projects.keys()], threads.filter(thread => thread.projectId !== null && projects.has(thread.projectId)));
      const groups = new Map([...projects].map(([id, project]) => [id, { key: placeOf(source.machine.id, id), project, rows: [] as Entry[] }]));
      for (const thread of threads) {
        const group = thread.projectId === null ? undefined : groups.get(thread.projectId);
        if (group && archiveKindOf(thread) === kind) group.rows.push({ machine: source.machine, project: group.project, thread });
      }
      return [...groups.values()].map(({ key, rows }) => [key, rows] as const);
    }));
    const drawn = await row;
    if (revision !== current) return;
    loaded = new Map(results.flatMap(result => result.status === 'fulfilled' ? result.value : []));
    failed = !drawn || results.some(result => result.status === 'rejected');
    loading = false;
  }
</script>

{#snippet completedRows()}
    {#if loading && !rows.length}<p class="hint" role="status"><span class="ui-label">{strings.app.loading}</span></p>{/if}
    {#if failed}<div class="hint" role="status"><span class="ui-label">{kind === 'archived' ? strings.sidebar.archivedLoadFailed : strings.sidebar.doneLoadFailed}</span><button type="button" class="ghost small" data-testid="recent-done-retry" onclick={() => retry++}><span class="ui-label">{strings.common.retry}</span></button></div>{/if}
    <WindowList items={rows} keyOf={entry => JSON.stringify([entry.machine.id, entry.thread.id])} scrollRoot={cap ? box : scrollRoot} estimate={44} {measurements}>
      {#snippet row(entry)}{#if DoneThread}<DoneThread owner={entry.machine.store} thread={entry.thread} {now} machine={multi ? entry.machine : undefined} project={spans ? entry.project : undefined} {onopen} />{/if}{/snippet}
    </WindowList>
    {#if !loading && !failed && !rows.length}<p class="hint"><span class="ui-label">{strings.sidebar.noMatch}</span></p>{/if}
{/snippet}

{#if count > 0}
  {#if header}<RecentGroup {kind} {count} bind:open>{@render completedRows()}</RecentGroup>
  {:else if open}
    {#if cap}<div class="capped scroll-edges" data-testid="done-cap" style:--cap={cap} style:--cap-height={capHeight === undefined ? undefined : `${capHeight}px`} bind:this={box}>{@render completedRows()}</div>
    {:else}{@render completedRows()}{/if}
  {/if}
{/if}

<style>
  /* The height of its first rows (measured above; a done row with its place line until then), then the list scrolls
     in place; its edges fade on the card's ground while rows run past them (app.css `.scroll-edges`). */
  .capped { max-height: var(--cap-height, calc(var(--cap) * 54px)); overflow-x: hidden; overflow-y: auto; --scroll-edge: 22px; --scroll-edge-ground: var(--color-surface); }
  .hint { display: flex; align-items: center; justify-content: space-between; gap: 8px; margin: 0; padding: 10px; color: var(--color-subtle); font-size: var(--text-xs); }
</style>
