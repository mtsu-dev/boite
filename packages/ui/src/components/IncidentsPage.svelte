<script lang="ts">
  import { ArrowLeft, Circle, CircleCheck, CircleDot, MessageSquare, Plus, Search, X } from '@lucide/svelte';
  import type { IncidentAction, IncidentPriority } from '@boite/contracts';
  import { untrack } from 'svelte';
  import { IncidentBoard, type IncidentRow } from '../lib/incident-board.svelte';
  import { workspace } from '../lib/workspace.svelte';
  import ChoiceSelect from './ChoiceSelect.svelte';
  import { ago } from '../lib/format';
  import { fill, strings } from '../lib/strings';
  import type { Store } from '../lib/store.svelte';
  import {
    DEFAULT_FILTER,
    PRIORITIES,
    RESOLUTION_MIN,
    countIncidents,
    incidentActions,
    incidentTags,
    matchesFilter,
    parseTags,
    sortIncidents,
    type Incident,
    type IncidentFilter
  } from '../lib/incidents';

  let { store, projectId, onopenthread }: { store: Store; projectId: string | null; onopenthread: () => void } = $props();
  const board = untrack(() => new IncidentBoard(store, projectId));
  const global = $derived(projectId === null);
  const projects = $derived(board.sources.map(({ id, name }) => ({ id, name })).sort((a, b) => a.name.localeCompare(b.name)));
  const projectFilter = $derived(store.incidentPage?.filter ?? '');
  const incidents = $derived(projectFilter ? board.rows.filter(row => row.source.id === projectFilter) : board.rows);
  const selectedSource = $derived(store.incidentPage?.source);
  let destination = $state('');
  const target = $derived(board.sources.find(source => source.id === destination));
  const selected = $derived(store.incidentPage?.incidentId);
  let filter = $state<IncidentFilter>(untrack(() => ({ ...DEFAULT_FILTER, state: selected ? 'all' : 'active' })));
  let cursor = $state(0);
  let composing = $state(false);
  let draft = $state({ title: '', body: '', priority: 'P2' as IncidentPriority, tags: '' });
  /** The resolution or reopening note being drafted. */
  let asking = $state<{ kind: 'resolve' | 'reopen'; text: string } | null>(null);
  let notice = $state<string | null>(null);
  let busy = $state(false);
  let searchField = $state<HTMLInputElement | null>(null);
  let root = $state<HTMLElement | null>(null);

  const counts = $derived(countIncidents(incidents, filter));
  const tags = $derived(incidentTags(incidents));
  const shown = $derived(sortIncidents(incidents.filter((incident) => matchesFilter(incident, filter))));
  const open = $derived(selected === undefined ? null : (board.rows.find(row =>
    row.id === selected && (!global || row.source.id === selectedSource)) ?? null));
  const filtered = $derived(filter.priority !== null || filter.tag !== null || filter.reporter !== null || filter.query.trim() !== '');
  const headParts = $derived([
    ...(counts.urgent ? [{ text: counts.urgent === 1 ? strings.incidents.headUrgentOne : fill(strings.incidents.headUrgent, { count: String(counts.urgent) }), urgent: true }] : []),
    { text: counts.active === 1 ? strings.incidents.headActiveOne : fill(strings.incidents.headActive, { count: String(counts.active) }), urgent: false }
  ]);

  $effect(() => {
    if (cursor >= shown.length) cursor = Math.max(0, shown.length - 1);
  });

  // Back and Forward can also change the selection without calling show().
  $effect(() => {
    void selected;
    void selectedSource;
    asking = null;
  });

  function show(row?: IncidentRow, scope = projectFilter): void {
    asking = null;
    notice = null;
    composing = false;
    store.showIncidents(projectId, row?.id, global ? { source: row?.source.id, filter: scope || undefined } : undefined);
  }

  function newIncident(): void {
    const next = !composing;
    show();
    if (next) destination = projectFilter || (projects.length === 1 ? projects[0]!.id : '');
    composing = next;
  }

  function priorityName(priority: IncidentPriority): string {
    return strings.incidents.priority[priority];
  }

  function historyLine(action: IncidentAction, name: string, to: string | undefined): string {
    const label = to && to in strings.incidents.status ? strings.incidents.status[to as Incident['status']] : (to ?? '');
    return fill(strings.incidents.actions[action], { name, to: label });
  }

  async function update(incident: IncidentRow, patch: { status?: Incident['status']; assign?: 'self' | null; resolution?: string; note?: string }): Promise<void> {
    const { machine, list, projectId } = incident.source;
    const client = machine.store.client;
    if (!client || busy) return;
    busy = true;
    try {
      const next = await client.call('incidents.update', { projectId, incidentId: incident.id, ...patch });
      list.put(next);
      if (open?.source.id === incident.source.id && selected === incident.id) asking = null;
    } catch (error) {
      machine.store.reportError(error);
    } finally {
      busy = false;
    }
  }

  function act(incident: IncidentRow, action: 'claim' | 'release' | 'resolve' | 'reopen'): void {
    if (action === 'claim') void update(incident, { assign: 'self' });
    else if (action === 'release') void update(incident, { assign: null });
    else asking = { kind: action, text: '' };
  }

  function confirm(incident: IncidentRow): void {
    if (!asking) return;
    const text = asking.text.trim();
    if (asking.kind === 'resolve') {
      if (text.length < RESOLUTION_MIN) return;
      void update(incident, { status: 'resolved', resolution: text });
    } else if (text) void update(incident, { status: 'open', note: text });
  }

  async function create(): Promise<void> {
    if (!target) return;
    const source = target;
    const client = source.machine.store.client;
    const title = draft.title.trim();
    if (!client || !title || busy) return;
    busy = true;
    try {
      const answer = await client.call('incidents.create', { projectId: source.projectId, title, body: draft.body.trim() || undefined, priority: draft.priority, tags: parseTags(draft.tags) });
      source.list.put(answer.incident);
      notice = answer.duplicate ? fill(strings.incidents.duplicate, { id: String(answer.incident.id) }) : null;
      draft = { title: '', body: '', priority: 'P2', tags: '' };
      composing = false;
      filter = { ...DEFAULT_FILTER };
      store.showIncidents(projectId, answer.incident.id, global ? { source: source.id, filter: projectFilter ? source.id : undefined } : undefined);
    } catch (error) {
      source.machine.store.reportError(error);
    } finally {
      busy = false;
    }
  }

  /** j and k or the arrows move, Enter opens, / searches, Escape steps back. Typing in a field is left alone. */
  function keys(event: KeyboardEvent): void {
    const typing = event.target instanceof HTMLInputElement || event.target instanceof HTMLTextAreaElement;
    if (event.defaultPrevented || (event.target instanceof Element && event.target.closest('[role="menu"]'))) return;
    if (event.key === 'Escape') {
      if (asking) asking = null;
      else if (composing) composing = false;
      else if (open) show(undefined);
      else store.showChat();
      event.preventDefault();
      return;
    }
    if (event.key === 'Enter' && event.target instanceof HTMLButtonElement) return;
    if (typing || event.metaKey || event.ctrlKey || event.altKey) return;
    if (event.key === '/' && !open) { event.preventDefault(); searchField?.focus(); return; }
    if (open || !shown.length) return;
    if (event.key === 'j' || event.key === 'ArrowDown') cursor = Math.min(shown.length - 1, cursor + 1);
    else if (event.key === 'k' || event.key === 'ArrowUp') cursor = Math.max(0, cursor - 1);
    else if (event.key === 'Enter' && shown[cursor]) show(shown[cursor]);
    else return;
    event.preventDefault();
    root?.focus({ preventScroll: true });
    root?.querySelector<HTMLElement>(`[data-row="${cursor}"]`)?.scrollIntoView({ block: 'nearest' });
  }
</script>

<!-- svelte-ignore a11y_no_noninteractive_tabindex, a11y_no_noninteractive_element_interactions -->
<div class="register" bind:this={root} tabindex="0" role="region" aria-label={strings.rightPanel.incidents} onkeydown={keys} data-testid="incidents-page">
  <header class="page-head">
    <button class="ghost icon-button leave" type="button" aria-label={strings.common.close} onclick={() => store.showChat()} data-testid="incidents-close"><ArrowLeft size={17} /></button>
    <div class="heading">
      <h1>{strings.rightPanel.incidents}</h1>
      {#if global}
        <div class="scope">
          <ChoiceSelect label={strings.incidents.chooseProject} testid="incidents-project-filter" optionTestid={() => 'incidents-project-option'}
            options={[{ id: '', name: strings.incidents.allProjects }, ...projects]} value={projectFilter}
            onpick={id => { show(undefined, id); cursor = 0; }} />
        </div>
      {:else}
        <span class="project">{projects[0]?.name}</span>
        <button type="button" class="ghost all-projects" onclick={() => store.showIncidents()}>{strings.incidents.allProjects}</button>
      {/if}
    </div>
    <span class="head-line" data-testid="incidents-head">
      {#each headParts as part (part.text)}<span class:urgent={part.urgent}>{part.text}</span>{/each}
    </span>
    <button type="button" class="primary new" aria-label={strings.incidents.new} aria-expanded={composing} data-testid="incidents-new" disabled={!projects.length} onclick={newIncident}>
      <Plus size={15} strokeWidth={1.75} /><span>{strings.incidents.new}</span>
    </button>
  </header>
  {#if notice}<p class="notice" role="status">{notice}</p>{/if}
  {#if board.failed.length}
    <p class="notice" role="status">{global ? strings.incidents.incomplete : strings.incidents.failed}
      <button type="button" class="ghost" onclick={() => { for (const feed of board.failed) feed.list.retry?.(); }}>{strings.incidents.retry}</button>
    </p>
  {/if}
  {#if selected && !open && !board.loading && !board.failed.length}<p class="notice" role="status">{strings.incidents.missing}</p>{/if}
  <div class="columns" class:detail={!!open}>
    <div class="incidents">
    {#if composing}
      <form class="compose" onsubmit={(event) => { event.preventDefault(); void create(); }} data-testid="incident-form">
        {#if global}
          <ChoiceSelect label={strings.incidents.chooseProject} testid="incident-destination" optionTestid={() => 'incident-destination-option'}
            options={[{ id: '', name: strings.incidents.chooseProject, disabled: true }, ...projects]} value={target?.id ?? ''}
            onpick={id => destination = id} />
        {/if}
        <!-- svelte-ignore a11y_autofocus -->
        <input type="text" placeholder={strings.incidents.titleLabel} aria-label={strings.incidents.titleLabel} maxlength="200" autofocus bind:value={draft.title} data-testid="incident-title" />
        <textarea rows="2" placeholder={strings.incidents.bodyLabel} aria-label={strings.incidents.bodyLabel} bind:value={draft.body}></textarea>
        <div class="compose-row">
          <div class="segmented" role="radiogroup" aria-label={strings.incidents.priorityFilter}>
            {#each PRIORITIES as priority (priority)}
              <button type="button" role="radio" aria-checked={draft.priority === priority} class:on={draft.priority === priority} data-priority={priority} title={priorityName(priority)} onclick={() => (draft.priority = priority)}>{priority}</button>
            {/each}
          </div>
          <input type="text" class="tags-field" placeholder={strings.incidents.tagsLabel} aria-label={strings.incidents.tagsLabel} bind:value={draft.tags} />
        </div>
        <div class="ask-row">
          <button type="button" class="ghost" onclick={() => (composing = false)}>{strings.incidents.cancel}</button>
          <button type="submit" class="primary" disabled={busy || !target || !draft.title.trim()} data-testid="incident-create">{strings.incidents.create}</button>
        </div>
      </form>
    {/if}

    <div class="tools">
    <div class="tabs" role="tablist">
      {#each [['active', strings.incidents.active, counts.active], ['resolved', strings.incidents.resolved, counts.resolved], ['all', strings.incidents.all, counts.active + counts.resolved]] as const as [state, name, count] (state)}
        <button type="button" role="tab" aria-selected={filter.state === state} class:on={filter.state === state} onclick={() => { show(undefined); filter = { ...filter, state }; cursor = 0; }} data-testid={`incidents-tab-${state}`}>
          <span>{name}</span><span class="count">{count}</span>
        </button>
      {/each}
    </div>

    <div class="search">
      <Search size={13} strokeWidth={1.75} />
      <input type="search" bind:this={searchField} bind:value={filter.query} placeholder={strings.incidents.search} aria-label={strings.incidents.search} title={strings.incidents.searchHint} data-testid="incidents-search" />
    </div>
    </div>
    <div class="chips">
      {#each PRIORITIES as priority (priority)}
        <button type="button" class="chip" class:on={filter.priority === priority} data-priority={priority} title={priorityName(priority)} aria-pressed={filter.priority === priority} onclick={() => (filter = { ...filter, priority: filter.priority === priority ? null : priority })}>{priority}</button>
      {/each}
      <span class="gap" aria-hidden="true"></span>
      {#each [['owner', strings.incidents.byOwner], ['agent', strings.incidents.byAgent]] as const as [who, name] (who)}
        <button type="button" class="chip" class:on={filter.reporter === who} aria-pressed={filter.reporter === who} title={strings.incidents.reporterFilter} onclick={() => (filter = { ...filter, reporter: filter.reporter === who ? null : who })}>{name}</button>
      {/each}
      {#each tags.slice(0, 6) as tag (tag)}
        <button type="button" class="chip tag-chip" class:on={filter.tag === tag} aria-pressed={filter.tag === tag} title={strings.incidents.tagFilter} onclick={() => (filter = { ...filter, tag: filter.tag === tag ? null : tag })}>{tag}</button>
      {/each}
      {#if filtered}
        <button type="button" class="chip clear" title={strings.incidents.clearFilters} aria-label={strings.incidents.clearFilters} onclick={() => (filter = { ...DEFAULT_FILTER, state: filter.state })}><X size={12} strokeWidth={2} /></button>
      {/if}
    </div>

    {#if board.loading}<p class="loading" role="status">{strings.incidents.loading}</p>{/if}
    {#if !board.loading && (projectFilter && !projects.some(option => option.id === projectFilter) || !board.feeds.length)}
      <p class="empty">{strings.incidents.unavailable}
        {#if projectFilter}<button type="button" class="ghost" onclick={() => show(undefined, '')}>{strings.incidents.allProjects}</button>{/if}
      </p>
    {:else if shown.length === 0 && !board.loading && !board.failed.length}
      <p class="empty" data-testid="incidents-empty">{filtered ? strings.incidents.emptyFiltered : filter.state === 'resolved' ? strings.incidents.emptyResolved : strings.incidents.emptyActive}</p>
    {:else}
      <ul class="rows">
        {#each shown as incident, index (JSON.stringify([incident.source.id, incident.id]))}
          <li>
            <button type="button" class="row" class:cursor={index === cursor} aria-current={incident === open ? 'true' : undefined} data-project={incident.projectId} data-id={incident.id} data-row={index} data-status={incident.status} data-testid="incident-row" onclick={() => show(incident)} onfocus={() => (cursor = index)}>
              <span class="ring" data-status={incident.status} title={strings.incidents.status[incident.status]}>
                {#if incident.status === 'resolved'}<CircleCheck size={14} strokeWidth={1.75} />{:else if incident.status === 'in_progress'}<CircleDot size={14} strokeWidth={1.75} />{:else}<Circle size={14} strokeWidth={1.75} />{/if}
              </span>
              <span class="main">
                <span class="line"><span class="number">!{incident.id}</span><span class="title">{incident.title}</span></span>
                <span class="meta line">
                  {#if global}<span class="origin">{incident.source.name}</span>{/if}
                  {#each incident.tags.slice(0, 3) as tag (tag)}<span class="tag">{tag}</span>{/each}
                  <span class="who">{incident.resolution?.by.label ?? incident.assignee?.label ?? incident.reporter.label}</span>
                  {#if incident.machine}<span class="machine">{incident.machine}</span>{/if}
                  {#if incident.reports > 1}<span class="reports">×{incident.reports}</span>{/if}
                </span>
              </span>
              <span class="side">
                <span class="signal" data-priority={incident.priority} title={priorityName(incident.priority)}><i></i><i></i><i></i><i></i></span>
                <span class="meta">{ago(incident.resolvedAt ?? incident.updatedAt)}</span>
              </span>
            </button>
          </li>
        {/each}
      </ul>
      <p class="keys meta">{strings.incidents.keys}</p>
    {/if}
    </div>
    {#if open}
      {@const incident = open}
      {#key JSON.stringify([incident.source.id, incident.id])}
    <article class="fiche" data-testid="incident-fiche" data-status={incident.status}>
      <button type="button" class="ghost back" onclick={() => show(undefined)} data-testid="incident-back">
        <ArrowLeft size={14} strokeWidth={1.75} /><span>{strings.incidents.back}</span>
      </button>
      <header>
        <div class="fiche-line">
          <span class="number">!{incident.id}</span>
          <span class="status" data-status={incident.status}>{strings.incidents.status[incident.status]}</span>
          <span class="signal" data-priority={incident.priority} title={priorityName(incident.priority)}><i></i><i></i><i></i><i></i></span>
          <span class="meta">{priorityName(incident.priority)}</span>
        </div>
        <h3>{incident.title}</h3>
        {#if incident.tags.length}<div class="tags">{#each incident.tags as tag (tag)}<span class="tag">{tag}</span>{/each}</div>{/if}
        <p class="meta people">
          <span>{fill(strings.incidents.reportedBy, { name: incident.reporter.label })}</span>
          {#if incident.assignee && incident.status !== 'resolved'}<span>{fill(strings.incidents.takenBy, { name: incident.assignee.label })}</span>{/if}
          {#if incident.machine}<span>{fill(strings.incidents.onMachine, { machine: incident.machine })}</span>{/if}
          {#if incident.reports > 1}<span>{fill(strings.incidents.reports, { count: String(incident.reports) })}</span>{/if}
          <span>{fill(strings.incidents.project, { name: incident.source.name })}</span>
        </p>
        {#if incident.threadId}
          <button type="button" class="ghost thread-link" onclick={() => { onopenthread(); void workspace.select(incident.source.machine.store, incident.threadId!); }} data-testid="incident-thread">
            <MessageSquare size={13} strokeWidth={1.75} /><span>{strings.incidents.openThread}</span>
          </button>
        {/if}
      </header>

      <p class="body" class:empty-body={!incident.body}>{incident.body || strings.incidents.noBody}</p>

      {#if incident.resolution}
        <section class="resolution" data-testid="incident-resolution">
          <h4 class="ui-label">{strings.incidents.resolution}</h4>
          <p>{incident.resolution.text}</p>
          <p class="meta">{fill(strings.incidents.resolvedBy, { name: incident.resolution.by.label })} · {ago(incident.resolution.at)}</p>
        </section>
      {/if}

      {#if asking}
        {@const short = asking.kind === 'resolve' && asking.text.trim().length < RESOLUTION_MIN}
        <form class="ask" onsubmit={(event) => { event.preventDefault(); confirm(incident); }} data-testid="incident-ask">
          <label class="ui-label" for="incident-ask-{incident.id}">{asking.kind === 'resolve' ? strings.incidents.resolutionLabel : strings.incidents.reopenLabel}</label>
          <!-- svelte-ignore a11y_autofocus -->
          <textarea id="incident-ask-{incident.id}" rows="3" autofocus bind:value={asking.text} maxlength="4000"></textarea>
          <div class="ask-row">
            {#if asking.kind === 'resolve'}<span class="meta" class:short>{fill(strings.incidents.resolutionShort, { count: String(RESOLUTION_MIN) })}</span>{/if}
            <button type="button" class="ghost" onclick={() => (asking = null)}>{strings.incidents.cancel}</button>
            <button type="submit" class="primary" disabled={busy || short || !asking.text.trim()} data-testid="incident-confirm">
              {asking.kind === 'resolve' ? strings.incidents.confirmResolve : strings.incidents.confirmReopen}
            </button>
          </div>
        </form>
      {:else}
        <div class="actions">
          {#each incidentActions(incident) as action (action)}
            <button type="button" class={action === 'resolve' ? 'primary' : 'ghost'} disabled={busy} onclick={() => act(incident, action)} data-testid={`incident-${action}`}>
              {action === 'claim' ? strings.incidents.take : action === 'release' ? strings.incidents.release : action === 'resolve' ? strings.incidents.resolve : strings.incidents.reopen}
            </button>
          {/each}
        </div>
      {/if}

      <section class="history">
        <h4 class="ui-label">{strings.incidents.history}</h4>
        <ol>
          {#each [...incident.history].reverse() as entry, index (index)}
            <li data-action={entry.action}>
              <span class="when">{ago(entry.at)}</span>
              <span class="what">{historyLine(entry.action, entry.actor.label, entry.to)}{#if entry.note && (entry.action !== 'resolved' || incident.resolution?.at !== entry.at)}<span class="note">{entry.note}</span>{/if}</span>
            </li>
          {/each}
        </ol>
      </section>
    </article>
      {/key}
    {/if}
  </div>
</div>

<style>
  .head-line { display: flex; align-items: center; gap: .35em; min-width: 0; margin: 0; overflow: hidden; white-space: nowrap; color: var(--color-foreground); font-size: var(--text-sm); font-weight: 500; }
  .head-line .urgent { color: var(--color-danger); font-weight: 600; }
  .register { display: flex; flex: 1; min-height: 0; min-width: 0; flex-direction: column; outline: none; container: register / inline-size; }
  .page-head, .columns { width: 100%; max-width: 1160px; margin-inline: auto; }
  .page-head { display: flex; align-items: center; gap: var(--space-3); padding: var(--space-5) var(--space-5) var(--space-4); }
  .heading, .new { display: flex; align-items: center; gap: var(--space-2); }
  .heading { flex: 1; min-width: 0; align-items: center; }
  h1 { margin: 0; font-size: var(--text-lg); font-weight: 600; }
  .scope { min-width: 0; max-width: 100%; }
  .origin { flex: none; max-width: 45%; text-overflow: ellipsis; overflow: hidden; color: var(--color-foreground); }
  .loading, .all-projects { font-size: var(--text-sm); color: var(--color-muted-foreground); }
  .loading { margin: 0; padding: var(--space-2); }
  .project { overflow: hidden; white-space: nowrap; text-overflow: ellipsis; font-size: var(--text-sm); color: var(--color-muted-foreground); }
  .new, .leave { flex: none; }
  .head-line { gap: var(--space-3); }
  .columns { display: grid; grid-template-columns: minmax(0, 1fr); min-height: 0; flex: 1; }
  .columns.detail { grid-template-columns: minmax(0, 1.08fr) minmax(0, 1fr); }
  .tools { display: flex; gap: var(--space-2); flex-wrap: wrap; }
  .tabs, .search { flex: 1 1 220px; min-width: 0; }
  .fiche { overflow: auto; min-height: 0; padding: var(--space-3) var(--space-5) var(--space-6); border-inline-start: 1px solid var(--color-border); }
  .fiche .people, .history .what { overflow-wrap: anywhere; min-width: 0; }
  .row[aria-current] { background: var(--color-accent-soft); }
  @container register (max-width: 790px) {
    .columns.detail { grid-template-columns: minmax(0, 1fr); }
    .detail .incidents, .head-line { display: none; }
    .fiche { border: 0; padding: var(--space-3); }
    .page-head { padding: var(--space-3); gap: var(--space-2); }
  }
  @container register (max-width: 460px) {
    .heading { flex-wrap: wrap; }
    .meta.line:has(.origin) { flex-wrap: wrap; row-gap: 2px; }
    .new span { display: none; }
    .new { width: var(--control-touch); justify-content: center; padding: 0; }
  }

  .incidents { min-width: 0; display: flex; flex-direction: column; gap: var(--space-2); height: 100%; min-height: 0; overflow-x: hidden; overflow-y: auto; padding: var(--space-2) var(--space-3) var(--space-4); outline: none; }
  .meta { color: var(--color-muted-foreground); font-size: var(--text-xs); line-height: 1.4; }
  .empty { margin: var(--space-6) 0; text-align: center; color: var(--color-muted-foreground); font-size: var(--text-sm); }
  .notice { margin: 0; padding: var(--space-2) var(--space-3); border-radius: var(--radius-md); background: var(--color-accent-soft); color: var(--color-foreground); font-size: var(--text-sm); }

  /* The tabs: one pill track, the chosen one filled. */
  .tabs { display: flex; gap: 2px; padding: 2px; border-radius: var(--radius-md); background: var(--color-surface-2); }
  .tabs button { flex: 1; display: inline-flex; align-items: center; justify-content: center; gap: var(--space-1); height: var(--control-sm); border-radius: var(--radius-sm); color: var(--color-muted-foreground); font-size: var(--text-sm); transition: background var(--dur-1), color var(--dur-1); }
  .tabs button.on { background: var(--color-surface-3); color: var(--color-foreground); font-weight: 500; }
  .count { font-variant-numeric: tabular-nums; color: var(--color-muted-foreground); font-size: var(--text-xs); }

  .search { display: flex; align-items: center; gap: var(--space-2); padding-inline: var(--space-2); border-radius: var(--radius-md); background: var(--color-control-surface); color: var(--color-muted-foreground); }
  .search input { flex: 1; min-width: 0; border: 0; background: transparent; box-shadow: none; padding-inline: 0; }

  .chips { display: flex; flex-wrap: wrap; align-items: center; gap: var(--space-1); }
  .chips .gap { width: var(--space-1); }
  .chip { height: 22px; padding: 0 8px; border-radius: var(--radius-full); background: var(--color-surface-2); color: var(--color-muted-foreground); font-size: var(--text-xs); font-variant-numeric: tabular-nums; transition: background var(--dur-1), color var(--dur-1); }
  .chip:hover { background: var(--color-hover); color: var(--color-foreground); }
  .chip.on { background: var(--color-accent-soft); color: var(--color-foreground); }
  .chip.on[data-priority='P0'], .chip.on[data-priority='P1'] { background: color-mix(in srgb, var(--color-danger) 22%, transparent); }

  .rows { list-style: none; margin: 0; padding: 0; display: flex; flex-direction: column; gap: 2px; }
  .row { height: auto; min-height: 60px; display: flex; border: 0; background: transparent; box-shadow: none; align-items: flex-start; gap: var(--space-2); width: 100%; padding: 7px var(--space-2); border-radius: var(--radius-md); text-align: start; color: var(--color-foreground); transition: background var(--dur-1); }
  .row:hover, .row.cursor:focus-visible, .incidents:focus-within .row.cursor { background: var(--color-hover); }
  .row[data-status='resolved'] .title { color: var(--color-muted-foreground); }
  .ring { flex: none; display: grid; place-items: center; height: 18px; color: var(--color-muted-foreground); }
  .ring[data-status='in_progress'] { color: var(--color-accent); }
  .ring[data-status='resolved'] { color: var(--color-success); }
  .main { flex: 1; min-width: 0; display: flex; flex-direction: column; gap: 2px; }
  .line { line-height: 1.5; display: flex; align-items: baseline; gap: var(--space-2); min-width: 0; overflow: hidden; white-space: nowrap; }
  .number { flex: none; font-family: var(--font-mono); font-size: var(--text-xs); color: var(--color-muted-foreground); }
  .title { min-width: 0; overflow: hidden; text-overflow: ellipsis; font-size: var(--text-sm); }
  .tag { flex: none; padding: 0 6px; border-radius: var(--radius-sm); background: var(--color-surface-2); color: var(--color-muted-foreground); font-size: var(--text-xs); line-height: 18px; }
  .who, .machine { min-width: 0; overflow: hidden; text-overflow: ellipsis; }
  .machine { color: var(--color-muted-foreground); }
  .reports { color: var(--color-caution); font-variant-numeric: tabular-nums; }
  .side { flex: none; display: flex; flex-direction: column; align-items: flex-end; gap: 4px; padding-top: 3px; }

  /* Priority as a signal meter: four ticks for P0, one for P3; the urgent two in the alert colour. */
  .signal { display: inline-flex; align-items: flex-end; gap: 2px; height: 10px; }
  .signal i { width: 3px; border-radius: 1px; background: var(--color-faint); opacity: .45; }
  .signal i:nth-child(1) { height: 4px; } .signal i:nth-child(2) { height: 6px; } .signal i:nth-child(3) { height: 8px; } .signal i:nth-child(4) { height: 10px; }
  .signal[data-priority='P3'] i:nth-child(-n + 1),
  .signal[data-priority='P2'] i:nth-child(-n + 2) { background: var(--color-muted-foreground); opacity: 1; }
  .signal[data-priority='P1'] i:nth-child(-n + 3),
  .signal[data-priority='P0'] i { background: var(--color-danger); opacity: 1; }
  .keys { margin: var(--space-2) 0 0; text-align: center; }

  .compose, .ask { display: flex; flex-direction: column; gap: var(--space-2); padding: var(--space-3); border-radius: var(--radius-lg); background: var(--color-surface-2); }
  .compose-row { display: flex; gap: var(--space-2); align-items: center; flex-wrap: wrap; }
  .tags-field { flex: 1; min-width: 120px; }
  .segmented button { padding: 0 8px; font-size: var(--text-xs); font-variant-numeric: tabular-nums; }
  .ask-row { display: flex; align-items: center; justify-content: flex-end; gap: var(--space-2); }
  .ask-row .meta { margin-inline-end: auto; }
  .ask-row .meta.short { color: var(--color-caution); }

  .fiche { display: flex; flex-direction: column; gap: var(--space-3); }
  .back { align-self: flex-start; display: inline-flex; align-items: center; gap: var(--space-1); height: var(--control-sm); padding-inline: 6px; color: var(--color-muted-foreground); font-size: var(--text-sm); }
  .fiche header { display: flex; flex-direction: column; gap: var(--space-2); }
  .fiche-line { display: flex; align-items: center; gap: var(--space-2); }
  .status { padding: 0 8px; border-radius: var(--radius-full); font-size: var(--text-xs); line-height: 20px; background: var(--color-surface-2); color: var(--color-muted-foreground); }
  .status[data-status='in_progress'] { background: var(--color-accent-soft); color: var(--color-foreground); }
  .status[data-status='resolved'] { background: color-mix(in srgb, var(--color-success) 20%, transparent); color: var(--color-foreground); }
  h3 { margin: 0; font-size: var(--text-lg); font-weight: 600; line-height: 1.3; overflow-wrap: anywhere; }
  h4 { margin: 0 0 var(--space-1); color: var(--color-muted-foreground); font-size: var(--text-xs); font-weight: 500; }
  .tags { display: flex; flex-wrap: wrap; gap: var(--space-1); }
  .people { display: flex; flex-wrap: wrap; gap: 2px var(--space-3); margin: 0; }
  .thread-link { align-self: flex-start; display: inline-flex; align-items: center; gap: var(--space-1); height: var(--control-sm); padding-inline: 6px; color: var(--color-accent); font-size: var(--text-sm); }
  .body { margin: 0; white-space: pre-wrap; overflow-wrap: anywhere; font-size: var(--text-sm); line-height: 1.5; }
  .empty-body { color: var(--color-muted-foreground); }
  .resolution { padding: var(--space-3); border-radius: var(--radius-lg); background: color-mix(in srgb, var(--color-success) 12%, transparent); }
  .resolution p { margin: 0 0 var(--space-1); font-size: var(--text-sm); white-space: pre-wrap; overflow-wrap: anywhere; }
  .resolution p.meta { margin: 0; font-size: var(--text-xs); }
  .actions { display: flex; flex-wrap: wrap; gap: var(--space-2); }
  .history ol { list-style: none; margin: 0; padding: 0; display: flex; flex-direction: column; gap: var(--space-1); }
  .history li { display: grid; grid-template-columns: 3.5em 1fr; gap: var(--space-2); font-size: var(--text-xs); color: var(--color-muted-foreground); }
  .history .when { font-variant-numeric: tabular-nums; }
  .history .note { display: block; margin-top: 2px; color: var(--color-foreground); white-space: pre-wrap; overflow-wrap: anywhere; }
  .history li[data-action='resolved'] .what { color: var(--color-success); }
  .history li[data-action='reopened'] .what { color: var(--color-caution); }

  @media (max-width: 720px), (pointer: coarse) and (max-width: 960px) and (max-height: 500px) {
    .columns.detail { grid-template-columns: minmax(0, 1fr); }
    .detail .incidents, .head-line, .leave, .heading h1, .fiche .back { display: none; }
    .fiche { border: 0; padding: var(--space-3); }
    .page-head { padding: var(--space-3); gap: var(--space-2); }
    .new { min-height: var(--control-touch); }
    .row, .tabs button, .back, .thread-link { min-height: var(--control-touch); }
    .chip { height: 28px; padding: 0 10px; }
    .keys { display: none; }
  }
  @media (prefers-reduced-motion: reduce) {
    .tabs button, .chip, .row { transition: none; }
  }
</style>
