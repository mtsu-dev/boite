<script lang="ts">
  import { tick, untrack } from 'svelte';
  import { MediaQuery } from 'svelte/reactivity';
  import WindowList from './WindowList.svelte';
  import ListDay from './ListDay.svelte';
  import { dayDate } from '../lib/day-breaks';
  import { ChevronRight, Ellipsis, FolderPlus, FolderX, GripVertical, LoaderCircle, PanelRightClose, PanelRightOpen, UserPlus } from '@lucide/svelte';
  import type { Project, ThreadId, ThreadSummary } from '@boite/contracts';
  import type { Store } from '../lib/store.svelte';
  import { workspace, type Machine } from '../lib/workspace.svelte';
  import { fill, strings } from '../lib/strings';
  import { projectName } from '../lib/format';
  import { compareRecent } from '../lib/thread-order';
  import { recentDays } from '../lib/recent-days';
  import { rowPlaces } from '../lib/row-place';
  import { hostName, projectHomonyms } from '../lib/machine-host';
  import { projectRollup, threadState } from '../lib/thread-state';
  import { foldQuiet } from '../lib/card-fold';
  import { storeNeeds } from '../lib/activity-feed';
  import { needsYou, rowAsks } from '../lib/status-order';
  import { groupWorkingThread, recentPreferences } from '../lib/recent.svelte';
  import { dropKey as threadDropKey, takesDrop, threadDrag } from '../lib/thread-move.svelte';
  import { altAlone, sidebarRows } from '../lib/sidebar-rows.svelte';
  import { projectMenu, renameProject } from '../lib/project-menu';
  import { work } from '../lib/work-prefs.svelte';
  import { machineFilter } from '../lib/machine-filter.svelte';
  import { ProjectHold } from '../lib/project-hold.svelte';
  import { ListFlip } from '../lib/list-flip';
  import { projectActivity, projectKey, projectView, type ProjectEntry } from '../lib/project-view.svelte';
  import { categoryDragKey, projectDrag, reorders, startProjectDrag } from '../lib/project-drag.svelte';
  import { categorize, categorizedOrder, categoriesShown, categoryChoice, categoryFolds, categoryKeys, categoryMenu, categoryCounts, looseGroup, moveCategory, placeProject, type CategoryGroup } from '../lib/project-categories.svelte';
  import { activeProject, archiveCount, projectListMap, projectSections, projectGroupOpen, toggleProjectGroup, toggleProject, projectThreadView, type ArchiveKind } from '../lib/project-threads.svelte';
  import ProjectViews from './ProjectViews.svelte';
  import SharedProjectThreads from './shared/SharedProjectThreadsLoader.svelte';
  import RecentGroup from './RecentGroup.svelte';
  import RecentDone from './RecentDone.svelte';
  import ProjectThreadCounters from './ProjectThreadCounters.svelte';
  import ProjectThreadCount from './ProjectThreadCount.svelte';
  import ProjectShelf from './ProjectShelf.svelte';
  import ProjectCardsSection from './ProjectCardsSection.svelte';
  import ThreadCard from './ThreadCard.svelte';
  import DraftRow from './DraftRow.svelte';
  import GroupLabel from './GroupLabel.svelte';
  import ProjectTile from './ProjectTile.svelte';
  import MachineIcon from './MachineIcon.svelte';
  import MachineOffline from './MachineOffline.svelte';
  import ThreadListNotice from './ThreadListNotice.svelte';
  import ProjectRollup from './ProjectRollup.svelte';
  import RailFrame from './RailFrame.svelte';
  import FoldMore from './FoldMore.svelte';
  import { minuteClock } from '../lib/clock.svelte';
  import { doneFilter } from '../lib/inbox.svelte';
  import { needsAnAI } from '../lib/first-run';
  import { listGone } from '../lib/list-absent';
  import { contactsRail, contactsShown } from '../lib/contacts-rail.svelte';
  import { contactsParts } from '../lib/contacts-entry';
  import SideHead from './agents/SideHead.svelte';
  import SidebarMochis from './SidebarMochis.svelte';
  let { store }: { store: Store; } = $props();
  const mobile = new MediaQuery('(max-width: 720px), (pointer: coarse) and (max-width: 960px) and (max-height: 500px)');
  let scrollRoot = $state<HTMLDivElement>();
  let savedScroll = 0;
  const measuredRows = new Map<string, Map<string, number>>();
  function measurements(key: string): Map<string, number> {
    if (!measuredRows.has(key)) measuredRows.set(key, new Map());
    return measuredRows.get(key)!;
  }
  const rowsWanted = $derived(mobile.current ? store.sidebarOpen : !store.sidebarCollapsed);
  /**
   * The rows stay drawn while the column folds away (RailFrame.svelte's one
   * motion), so the list leaves whole beside the panel coming in rather than
   * emptying on the first frame; they go once the motion is over.
   */
  let showRows = $state(untrack(() => rowsWanted));
  $effect(() => {
    if (rowsWanted) { showRows = true; return; }
    const token = scrollRoot ? getComputedStyle(scrollRoot).getPropertyValue('--motion-duration').trim() : '';
    const duration = parseFloat(token) * (token.endsWith('ms') ? 1 : 1000) || 0;
    if (duration <= 1) { showRows = false; return; }
    const timer = setTimeout(() => { showRows = false; }, duration);
    return () => clearTimeout(timer);
  });
  /**
   * On a desktop the Contacts page turns the list to its Contacts side, the
   * Bots column's other side (agents/SideHead.svelte), whose head folds the
   * contacts column on the right edge. Its rows load with the page.
   */
  const contactsSide = $derived(!mobile.current && store.page === 'home' && contactsShown(store));
  let ContactRows = $state<typeof import('./home/ContactRows.svelte').default>();
  $effect(() => {
    if (!contactsParts || !contactsSide || ContactRows) return;
    void contactsParts.ContactRows().then(module => { ContactRows = module.default; }).catch(() => {});
  });
  const foldLabel = $derived(contactsRail.folded ? strings.contacts.rail.show : strings.contacts.rail.hide);
  $effect(() => { if (showRows && scrollRoot) void tick().then(() => { if (scrollRoot && showRows) scrollRoot.scrollTop = savedScroll; }); });
  let machines = $derived(workspace.machinesOr(store));
  /** Only a change of thread or machine should pull the list back to the open row. */
  const openId = $derived(store.openThread?.id ?? null);
  const ownerId = $derived(machines.find(machine => machine.store === store)?.id);
  const retainKey = $derived(openId && ownerId ? JSON.stringify([ownerId, openId]) : null);
  // A thread just opened, a first message's new one included, brings its row into view: at the narrowest window it
  // could land under the fold. Defer past the main timeline's mount paint and skip when already inside scrollRoot.
  $effect(() => {
    const id = openId, owner = ownerId;
    if (!id || !owner) return;
    let frame = 0;
    let cancelled = false;
    void tick().then(() => {
      if (cancelled) return;
      frame = requestAnimationFrame(() => {
        frame = 0;
        if (cancelled || !scrollRoot) return;
        const row = scrollRoot.querySelector<HTMLElement>(`[data-testid=thread-row][data-machine-id="${CSS.escape(owner)}"][data-thread-id="${CSS.escape(id)}"]`);
        if (!row) return;
        const rootBox = scrollRoot.getBoundingClientRect();
        const rowBox = row.getBoundingClientRect();
        if (rootBox.height > 0 && rowBox.top >= rootBox.top && rowBox.bottom <= rootBox.bottom) return;
        row.scrollIntoView?.({ block: 'nearest' });
      });
    });
    return () => {
      cancelled = true;
      if (frame) cancelAnimationFrame(frame);
    };
  });
  /** The clock the rows' times read: a minute's precision is all they show. */
  const now = $derived(minuteClock.now);
  /** One machine says nothing about where a thread runs: its icon only shows once there are two. */
  let multi = $derived(machines.length > 1);
  /** The machine a card names (lib/machine-host.ts): another connected one once two are, an unreachable one always, with the word. */
  const host = (machine: Machine) => hostName(machine, machines, machines.find(entry => entry.store === workspace.primary)?.id);
  /** The display menu and the rail's machine button set it (machine-filter.svelte.ts). */
  let shownFilter = $derived(machineFilter.shown(machines));
  let visible = $derived(machines.filter((m) => shownFilter === null || m.id === shownFilter));
  let all = $derived(visible.flatMap((machine) => machine.store.projects.map((project) => ({ machine, project }))));
  const homonyms = $derived(projectHomonyms(all));
  /** An archived project leaves the list for the fold under it; its threads keep running. */
  let groups = $derived(projectView.sorted(all.filter(({ project }) => project.archived !== true)));
  /** Holds the cards in place while the mouse is over the list (lib/project-hold.svelte.ts). */
  const hold = new ProjectHold();
  $effect(() => scrollRoot ? hold.follow(scrollRoot) : undefined);
  /** The machines listed, for the categories each of them keeps. */
  const visibleStores = $derived(visible.map(machine => machine.store));
  /** With project categories in the custom order, the user's categories replace the sections: every project stays a card where it was put. */
  const grouped = $derived(categoriesShown() ? categorize(groups, visibleStores) : null);
  /** The category each drawn project sits in, '' for none. */
  const placedIn = $derived(grouped ? categoryKeys(grouped) : new Map<string, string>());
  /** At work on top when working grouping is on, open, then paused; idle projects go to their fold. Each stays a card when its grouping is off. */
  let sections = $derived(grouped
    ? { working: [], open: categorizedOrder(grouped), paused: [], idle: [] }
    : hold.apply(
      projectSections(groups, recentPreferences.groupOtherProjects, recentPreferences.groupWorking),
      JSON.stringify([projectView.order, projectView.keys, recentPreferences.groupOtherProjects, recentPreferences.groupWorking, shownFilter])
    ));
  /** The cards in drawn order, the folded sections included: Alt+digit skips the rows a folded section hides. */
  let activeGroups = $derived([...sections.working, ...sections.open, ...sections.paused]);
  /** The first card drawn, and the first open one: a prompt can lead either, the Working section sitting above the open cards. */
  const leaders = () => [activeGroups[0], sections.open[0]] as const;
  let previousLeaders: ({ key: string; activity: number } | undefined)[] = [];
  $effect(() => {
    const now = leaders().map(first => first && { entry: first, key: projectKey(first), activity: projectActivity(first) });
    const promoted = now.find((next, index) => {
      const before = previousLeaders[index];
      return next && before && next.key !== before.key && next.activity > before.activity;
    });
    previousLeaders = now.map(next => next && { key: next.key, activity: next.activity });
    // Follow a new prompt in the selected project; removing rows keeps the reading position. Leading the list, it brings
    // the list to its top; leading the open cards under a Working section, its card comes into view, wherever that is.
    if (promoted && workspace.view === 'projects' && projectView.order === 'recent'
      && untrack(() => promoted.entry.machine.store === workspace.active && promoted.entry.project.id === store.openProject?.id)) {
      const first = now[0]?.key === promoted.key;
      if (first) savedScroll = 0;
      void tick().then(() => {
        if (!scrollRoot || !leaders().some(leader => leader && projectKey(leader) === promoted.key)) return;
        if (first) scrollRoot.scrollTop = 0;
        else [...scrollRoot.querySelectorAll<HTMLElement>('section[data-testid=project]')].find(card => card.dataset['projectKey'] === promoted.key)?.scrollIntoView({ block: 'nearest' });
      });
    }
  });
  let shelved = $derived(all.filter(({ project }) => project.archived === true));
  let selected = $derived(projectView.selected(groups));
  let recentGroups = $derived(selected ? [selected] : groups);
  let recent = $derived(
    workspace.view === 'recent'
      ? recentGroups
          .flatMap(({ machine, project }) =>
            machine.store
              .threadsOf(project.id)
              .map((thread) => ({ machine, project, thread }))
          )
          .sort(compareRecent)
      : []
  );
  /** Recent's second line: where each row lives, once the tiles alone may not tell them apart; this app's own machine goes unsaid. */
  const places = $derived(showRows && workspace.view === 'recent' ? rowPlaces(recent, machines.find(machine => machine.store === workspace.primary)?.id) : () => undefined);
  let doneRows = $state.raw<{ store: Store; threadId: ThreadId }[]>([]);
  let archivedRows = $state.raw<{ store: Store; threadId: ThreadId }[]>([]);
  /** Conversations drawn under idle projects whose history is unfolded, after the listed projects. */
  let idleRows = $state.raw<{ store: Store; threadId: ThreadId }[]>([]);
  let projectDoneRows = $state.raw<Record<string, { store: Store; threadId: ThreadId }[]>>({});
  const doneObservers = new Map<string, (rows: { store: Store; threadId: ThreadId }[]) => void>();
  function doneObserver(entry: ProjectEntry, kind: ArchiveKind) {
    const key = JSON.stringify([kind, projectKey(entry)]);
    if (!doneObservers.has(key)) doneObservers.set(key, rows => rememberDoneRows(key, rows));
    return doneObservers.get(key)!;
  }
  function rememberDoneRows(key: string, rows: { store: Store; threadId: ThreadId }[]) {
    const previous = projectDoneRows[key] ?? [];
    if (previous.length === rows.length && previous.every((row, index) => row.store === rows[index]?.store && row.threadId === rows[index]?.threadId)) return;
    projectDoneRows = { ...projectDoneRows, [key]: rows };
  }
  let working = $derived(recentPreferences.groupWorking ? recent.filter(({ machine, thread }) => groupWorkingThread(machine.store, thread)) : []);
  /** Hidden until later: the threads put off from Recent's projects, soonest back first, in their own fold. */
  let snoozed = $derived(workspace.view === 'recent'
    ? recentGroups
        .flatMap(({ machine, project }) => machine.store.threadsOf(project.id, true).map(thread => ({ machine, project, thread })))
        .sort((a, b) => a.thread.snoozedUntil! - b.thread.snoozedUntil!)
    : []);
  let attention = $derived(recentPreferences.groupWorking ? recent.filter(({ machine, thread }) => !groupWorkingThread(machine.store, thread)) : recent);
  const listsFor = projectListMap(hold);
  /** A card's rows as drawn: what has something to say, then its quiet threads, folded on a big card until asked for.
      `folded` keeps naming the quiet threads once shown (`open`), so the card can fold them back. */
  function cardRows(entry: ProjectEntry, attention: ThreadSummary[]): { shown: ThreadSummary[]; folded: ThreadSummary[]; open: boolean } {
    const owner = entry.machine.store;
    // Held, the rows above the fold stay those drawn until the pointer leaves.
    const fold = hold.fold(projectKey(entry), attention, thread => thread.id, () => foldQuiet(attention, thread => thread.pinned === true
      || threadState(thread, rowAsks(owner, thread.id)) !== null || (owner === workspace.active && owner.openThread?.id === thread.id)));
    const open = projectGroupOpen(entry, 'quiet') && fold.folded.length > 0;
    return open ? { shown: attention, folded: fold.folded, open } : { ...fold, open };
  }
  /** A card lists its done threads under the display menu's switch, or once its own Done count is pressed. */
  const doneShown = (entry: ProjectEntry) => doneFilter.shown || projectGroupOpen(entry, 'done');
  /** Each listed project's sorted rows, shared by its section and by Alt+digit. */
  let projectLists = $derived(workspace.view === 'recent' ? listsFor([]) : listsFor(activeGroups));
  /** What the list draws, in order: a change slides the cards and rows from their old places (lib/list-flip.ts). */
  const layout = $derived(!showRows ? '' : workspace.view === 'recent'
    ? JSON.stringify([working, attention].map(rows => rows.map(({ machine, thread }) => [machine.id, thread.id])))
    : JSON.stringify([sections.working, sections.open, sections.paused, sections.idle].map(list => list.map(projectKey)).concat(
      [grouped ? [...grouped.categories.map(group => group.key), ''].map(key => `${categoryFolds.open(key) ? "+" : "-"}${key}`) : []],
      activeGroups.map(entry => { const lists = projectLists.get(projectKey(entry))?.lists; return lists ? [...lists.attention, ...lists.working].map(thread => thread.id) : []; }))));
  const flip = new ListFlip();
  $effect.pre(() => { if (!showRows) return; void layout; untrack(() => flip.measure(scrollRoot)); });
  $effect(() => { if (!showRows) return; void layout; untrack(() => flip.play(scrollRoot)); });
  /** The rows of the listed projects in drawn order, read only as far as the ninth: projects below it cost nothing. */
  function projectRows(limit: number): { store: Store; threadId: ThreadId }[] {
    const rows: { store: Store; threadId: ThreadId }[] = [];
    for (const entry of activeGroups) {
      if (rows.length >= limit) break;
      if (entry.machine.store.isCollapsed(entry.project.id)) continue;
      if (grouped && !categoryFolds.open(placedIn.get(projectKey(entry)) ?? '')) continue;
      const fold = sections.working.includes(entry) ? 'working' : sections.paused.includes(entry) ? 'paused' : null;
      if (fold && !projectThreadView.foldOpen(fold)) continue;
      const open = projectGroupOpen(entry, 'working');
      const { lists } = projectLists.get(projectKey(entry))!;
      const { shown } = cardRows(entry, lists.attention);
      for (const thread of open ? [...shown, ...lists.working] : shown) rows.push({ store: entry.machine.store, threadId: thread.id });
      if (doneShown(entry)) rows.push(...projectDoneRows[JSON.stringify(['done', projectKey(entry)])] ?? []);
      if (projectGroupOpen(entry, 'archived')) rows.push(...projectDoneRows[JSON.stringify(['archived', projectKey(entry)])] ?? []);
    }
    return rows;
  }
  // The lists are lazy. While collapsed only a shortcut reads them, in the same order as the visible rows.
  function computeRows(limit: number): { store: Store; threadId: ThreadId }[] {
    if (workspace.view !== 'recent') return projectRows(limit).concat(idleRows);
    return attention.map(({ machine, thread }) => ({ store: machine.store, threadId: thread.id })).concat(
      doneRows,
      (projectThreadView.recent.working ? working : []).map(({ machine, thread }) => ({ store: machine.store, threadId: thread.id })),
      (projectThreadView.recent.snoozed ? snoozed : []).map(({ machine, thread }) => ({ store: machine.store, threadId: thread.id })),
      archivedRows,
    );
  }
  // Resolve shortcuts from the full order, including rows outside the mounted window.
  $effect(() => sidebarRows.attach(computeRows));
  /** Alt down shows the rows' numbers and freezes where they lead; up, a lost focus or a hidden window lets them go. */
  function altDown(event: KeyboardEvent) {
    if (altAlone(event)) { if (!event.repeat) sidebarRows.hold(); }
    else if (!event.altKey && sidebarRows.held) sidebarRows.release();
  }
  function altUp(event: KeyboardEvent) { if (event.key === 'Alt' || !event.altKey) sidebarRows.release(); }
  /** The threads of a project that need the user, its header's count, and how many of them failed; a sub-agent's question counts for its parent. */
  function needsCount(entry: ProjectEntry): { count: number; failed: number } {
    const owner = entry.machine.store;
    // Activity's own count over the project's threads, a machine out of reach included as its last known state: the card and the rail's badge never disagree.
    return storeNeeds(owner, owner.threadsOf(entry.project.id));
  }
  const canAddProject = $derived(store.addsProjects && work.shows('sidebar.add-project'));
  /** Nothing listed yet: the list says why, and where the projects come from. */
  const loading = $derived(groups.length === 0 && visible.some(machine => machine.store.connection !== 'ready'));
  /**
   * `list` is the section the card sits in: a project moves among its neighbours there, as the sections place it themselves.
   * The card's head counts its archived threads (ProjectThreadCounters.svelte), so its menu leaves them out.
   */
  function openProjectMenu(event: MouseEvent, machine: Machine, project: Project, list: ProjectEntry[]) {
    const entry = { machine, project };
    const key = projectKey(entry);
    projectMenu(event, machine.store, project, projectView.order === 'manual' ? {
      up: list[0] !== undefined && projectKey(list[0]) !== key,
      down: list.at(-1) !== undefined && projectKey(list.at(-1)!) !== key,
      move: direction => projectView.step(list, key, direction)
    } : undefined, undefined, true, grouped ? categoryChoice(entry, grouped) : undefined);
  }
  /** A category's head dragged to a new place among the categories. */
  function dragCategory(event: PointerEvent, group: CategoryGroup, all: CategoryGroup[]) {
    startProjectDrag(event, {
      key: categoryDragKey(group.key),
      look: { name: group.name },
      target: 'category',
      order: () => all.map(each => categoryDragKey(each.key)),
      drop: (target, after) => void moveCategory(all, group.key, all.find(each => categoryDragKey(each.key) === target)?.key ?? '', after, visibleStores),
    });
  }
  /** A project header dragged to a new place among the cards of its section, in the manual order; idle projects sit in their fold as rows. */
  function dragProject(event: PointerEvent, entry: ProjectEntry, list: ProjectEntry[]) {
    const key = projectKey(entry);
    const look = { name: projectName(entry.project), project: entry.project, store: entry.machine.store };
    if (grouped) {
      // With categories a project goes anywhere in the list: dropped among another category's cards or on its head, it joins it.
      const all = sections.open, places = placedIn, categories = grouped.categories;
      const from = places.get(key) ?? '';
      const join = (category: string) => void placeProject(entry, categories.find(group => group.key === category)?.name ?? null);
      startProjectDrag(event, {
        key, look,
        order: () => all.map(projectKey),
        changes: (target, after) => (places.get(target) ?? '') !== from || reorders(all.map(projectKey), key, target, after),
        place: { current: from, drop: join },
        drop: (target, after) => {
          const to = places.get(target) ?? '';
          if (to !== from) join(to);
          projectView.move(all, key, target, after);
        },
      });
      return;
    }
    startProjectDrag(event, {
      key,
      look,
      order: () => list.map(projectKey),
      drop: (target, after) => projectView.move(list, key, target, after),
    });
  }
</script>

<svelte:window onkeydown={altDown} onkeyup={altUp} onblur={() => sidebarRows.release()} />
<svelte:document onvisibilitychange={() => { if (document.hidden) sidebarRows.release(); }} />

<RailFrame {store} kind="sidebar" label={strings.sidebar.threads} testid="sidebar" drawer absent={listGone(store, mobile.current)} bind:scroller={scrollRoot} onscroll={() => { if (showRows && scrollRoot) savedScroll = scrollRoot.scrollTop; }}>
  {#snippet head()}
    {#if contactsSide}
      <SideHead {store} current="home">
        {#snippet actions()}
          <button type="button" class="icon-button" title={strings.contacts.add} aria-label={strings.contacts.add} data-testid="side-contacts-add" onclick={() => store.showHome()}><UserPlus size={16} /></button>
          <button type="button" class="icon-button" title={foldLabel} aria-label={foldLabel} aria-expanded={!contactsRail.folded} data-testid="contacts-toggle" onclick={() => contactsRail.toggle()}>
            {#if contactsRail.folded}<PanelRightOpen size={16} />{:else}<PanelRightClose size={16} />{/if}
          </button>
        {/snippet}
      </SideHead>
    {:else}
      <ProjectViews entries={groups} {store} quiet={groups.length === 0 && needsAnAI(store) && !loading} />
      {#if showRows}<ThreadListNotice machines={visible} />{/if}
    {/if}
  {/snippet}
    {#if contactsSide}
      {#if ContactRows}<div class="contact-rows" data-testid="side-contact-rows"><ContactRows {store} /></div>{/if}
    {:else if showRows}
    {#if !mobile.current}<SidebarMochis {store} />{/if}
    {#if groups.length === 0 && !(needsAnAI(store) && !loading)}
      <div class="empty" data-testid="sidebar-empty" role={loading ? 'status' : undefined}>
        {#if loading}<LoaderCircle size={16} class="spinner" aria-hidden="true" /><span class="ui-label">{strings.sidebar.loadingProjects}</span>
        {:else}
          <span class="ui-label">{strings.sidebar.noProjects}</span>
          {#if canAddProject}<button type="button" class="ghost small add" data-testid="add-project" data-preload-view="project" onclick={() => { store.projectPickerOpen = true; }}><FolderPlus size={14} /><span class="ui-label">{strings.sidebar.addProject}</span></button>{/if}
        {/if}
      </div>
    {/if}
    {#if workspace.view === 'recent'}
      {#each visible as machine (machine.id)}
        {#each machine.store.draftEntries.filter(entry => !selected || (selected.machine.id === machine.id && selected.project.id === entry.projectId)) as entry (entry.id)}
          <DraftRow owner={machine.store} {entry} />
        {/each}
      {/each}
      <!-- One history, newest first under the pins (lib/thread-order.ts compareRecent): the marks say what needs you. -->
      <WindowList {retainKey} items={recentDays(attention)} keyOf={entry => 'day' in entry ? `day:${dayDate(entry.day)}` : JSON.stringify([entry.machine.id, entry.thread.id])} {scrollRoot} estimate={62} measurements={measurements('recent')}>
        {#snippet row(entry)}{#if 'day' in entry}<ListDay at={entry.day} {now} />{:else}<ThreadCard {...entry} {now} classic showDone where={places(entry)} />{/if}{/snippet}
      </WindowList>
      <!-- Done is the display menu's filter: on, the finished threads follow the live ones. -->
      {#if doneFilter.shown}
        <div class="recent-done" data-testid="recent-done-rows">
          <RecentDone entries={recentGroups} {scrollRoot} {now} open header={false} onrows={rows => doneRows = rows} />
        </div>
      {/if}
      {#if groups.length > 0 && recent.length === 0 && snoozed.length === 0 && !recentGroups.some(entry => entry.project.archivedThreads)}<p class="none">
          {strings.sidebar.noThreads}
        </p>{/if}
      <div class="recent-folds">
        {#if working.length > 0}
          <RecentGroup kind="working" count={working.length} bind:open={projectThreadView.recent.working}>
            <WindowList {retainKey} items={working} keyOf={entry => JSON.stringify([entry.machine.id, entry.thread.id])} {scrollRoot} estimate={34} measurements={measurements('recent-working')}>
              {#snippet row(entry)}<ThreadCard {...entry} {now} classic showDone where={places(entry)} />{/snippet}
            </WindowList>
          </RecentGroup>
        {/if}
        {#if snoozed.length > 0}
          <RecentGroup kind="snoozed" count={snoozed.length} bind:open={projectThreadView.recent.snoozed}>
            <WindowList {retainKey} items={snoozed} keyOf={entry => JSON.stringify([entry.machine.id, entry.thread.id])} {scrollRoot} estimate={46} measurements={measurements('recent-snoozed')}>
              {#snippet row(entry)}<ThreadCard {...entry} {now} classic where={places(entry)} />{/snippet}
            </WindowList>
          </RecentGroup>
        {/if}
        <RecentDone kind="archived" bind:open={projectThreadView.recent.archived} entries={recentGroups} {scrollRoot} {now} onrows={rows => archivedRows = rows} />
      </div>
    {:else}
      {#each visible as machine (machine.id)}
        {#each machine.store.draftEntries.filter(entry => entry.projectId === null) as entry (entry.id)}
          <DraftRow owner={machine.store} {entry} />
        {/each}
      {/each}
      {#snippet card(entry: ProjectEntry, list: ProjectEntry[])}
        {@const { machine, project } = entry}
        {@const owner = machine.store}
        {@const workingOpen = projectGroupOpen(entry, 'working')}
        {@const doneOpen = archiveCount(project, 'done') > 0 && doneShown(entry)}
        {@const archivedOpen = archiveCount(project, 'archived') > 0 && projectGroupOpen(entry, 'archived')}
        {@const { lists } = projectLists.get(projectKey(entry))!}
        {@const fold = cardRows(entry, lists.attention)}
        {@const controls = `sidebar-project-${encodeURIComponent(projectKey(entry))}`}
        {@const collapsed = owner.isCollapsed(project.id)}
        {@const listed = collapsed ? 0 : fold.shown.filter(thread => needsYou(threadState(thread, rowAsks(owner, thread.id)))).length}
        {@const away = owner.connection !== 'ready'}
        {@const needs = needsCount(entry)}
        {@const rollup = collapsed && !away ? projectRollup(owner.threadsOf(project.id), thread => rowAsks(owner, thread.id)) : null}
        {@const draftsHere = owner.draftEntries.filter(entry => entry.projectId === project.id)}
        {@const dropKey = threadDropKey(machine.id, project.id)}
        {@const key = projectKey(entry)}
        <section
          class="project"
          class:inactive={!activeProject(entry)}
          class:drop={threadDrag.over === dropKey}
          class:candidate={takesDrop(threadDrag.current, machine.id, project.id)}
          class:lifted={projectDrag.current === key}
          class:insert-before={projectDrag.over === key && !projectDrag.after}
          class:insert-after={projectDrag.over === key && projectDrag.after}
          data-testid="project"
          data-thread-drop
          data-project-id={project.id}
          data-machine-id={machine.id}
          data-project-key={key}
          data-project-name={projectName(project)}
          aria-label={threadDrag.over === dropKey ? fill(strings.threadMove.dropHere, { project: projectName(project) }) : undefined}
        >
          <!-- svelte-ignore a11y_no_static_element_interactions -->
          <div class="head" class:collapsed oncontextmenu={(e) => openProjectMenu(e, machine, project, list)}>
            <button
              class="ghost toggle"
              class:grab={projectView.order === 'manual'}
              data-testid="project-row"
              data-project-id={project.id}
              onpointerdown={(event) => dragProject(event, entry, list)}
              ondragstart={(event) => event.preventDefault()}
              aria-expanded={!collapsed}
              aria-controls="{controls}-body"
              onclick={() => toggleProject(entry, lists, draftsHere.length)}
              onkeydown={(event) => { if (event.key === 'F2' && !event.shiftKey && !event.ctrlKey && !event.metaKey && !event.altKey) { event.preventDefault(); event.stopPropagation(); void renameProject(owner, project); } }}
            >
              {#if projectView.order === 'manual'}<GripVertical size={12} />{/if}<ProjectTile {project} store={owner} size={18} />
              {#if multi}<span class="host" data-testid="project-host" class:away={owner.connection !== 'ready'}
                title={`${machine.label} · ${strings.connection[owner.connection]}`} aria-label={machine.label}><MachineIcon icon={machine.icon} os={owner.core?.os} size={14} /></span>{/if}
              <span class="names">
                <span class="name project-title" class:gone={project.missing === true} title={`${projectName(project)}\n${multi ? `${project.path} · ${machine.label}` : project.path}`}>{projectName(project)}</span>
                {#if multi && homonyms.has(projectName(project))}<span class="host-name" data-testid="project-host-name" aria-hidden="true">{machine.label}</span>{/if}
              </span>
              <span class="fold-caret" class:open={!collapsed} aria-hidden="true"><ChevronRight size={16} /></span>
              {#if collapsed}<ProjectThreadCount {entry} />{/if}{#if project.missing === true}<span class="missing" data-testid="project-missing" title={strings.sidebar.projectMissing} aria-label={strings.sidebar.projectMissing}><FolderX size={13} aria-hidden="true" /></span>{/if}{#if rollup && !needsYou(rollup.kind) && rollup.kind !== 'done' && lists.working.length === 0}<ProjectRollup {rollup} />{/if}
            </button>
            <ProjectThreadCounters {entry} working={lists.working.length} waiting={needs.count} failed={needs.failed} {listed} {controls} {collapsed} {away} />
            <button
              class="ghost small icon project-actions"
              data-testid="project-menu"
              title={strings.sidebar.projectMenu}
              aria-label={strings.sidebar.projectMenu}
              onclick={(e) => openProjectMenu(e, machine, project, list)}><Ellipsis size={15} /></button
            >
          </div>
          <!-- Offline, said once under the name with its next step; the rows below dim as last seen. A reconnect
               in progress says nothing here: the rows dim and the machine's icon says it, so a blip does not jump the list. -->
          {#if owner.connection === 'closed'}<div class="offline"><MachineOffline store={owner} label={machine.label} /></div>{/if}
          <div id="{controls}-body" class="disclosure-fold" class:open={!collapsed} inert={collapsed}>
            <div>
              <SharedProjectThreads store={owner} projectId={project.id} active={!collapsed && !away}>
              {#each draftsHere as draft (draft.id)}<DraftRow {owner} entry={draft} />{/each}
              <WindowList {retainKey} items={fold.shown} keyOf={thread => JSON.stringify([machine.id, thread.id])} {scrollRoot} active={!collapsed} estimate={36} measurements={measurements(JSON.stringify([machine.id, project.id]))}>
                {#snippet row(thread)}<ThreadCard {machine} {project} {thread} {now} classic showDone placed={!!host(machine)?.away} />{/snippet}
              </WindowList>
              {#if fold.folded.length}<FoldMore count={fold.folded.length} open={fold.open} ontoggle={() => toggleProjectGroup(entry, 'quiet')} />{/if}
              <ProjectThreadCounters {entry} working={lists.working.length} waiting={needs.count} {controls} {collapsed} {away} place="fold" />
              <div id="{controls}-working" hidden={!workingOpen || lists.working.length === 0} data-testid="project-working">
                {#if workingOpen && lists.working.length > 0}
                  <WindowList {retainKey} items={lists.working} keyOf={thread => JSON.stringify([machine.id, thread.id])} {scrollRoot} active={!collapsed} estimate={36} measurements={measurements(JSON.stringify([machine.id, project.id, 'working']))}>
                    {#snippet row(thread)}<ThreadCard {machine} {project} {thread} {now} classic showDone placed={!!host(machine)?.away} />{/snippet}
                  </WindowList>
                {/if}
              </div>
              <div id="{controls}-done" hidden={!doneOpen} data-testid="project-done">
                {#if doneOpen}<GroupLabel kind="done" count={archiveCount(project, 'done')} />{/if}
                <RecentDone entries={[entry]} {scrollRoot} {now} open={doneOpen && !collapsed} header={false} cap={10}
                  onrows={doneObserver(entry, 'done')} />
              </div>
              <ProjectThreadCounters {entry} working={lists.working.length} {controls} {collapsed} {away} place="archived" />
              <div id="{controls}-archived" hidden={!archivedOpen} data-testid="project-archived">
                {#if archivedOpen}<div class="archived-label"><GroupLabel kind="archived" count={archiveCount(project, 'archived')} /></div>{/if}
                <RecentDone kind="archived" entries={[entry]} {scrollRoot} {now} open={archivedOpen && !collapsed} header={false} cap={10}
                  onrows={doneObserver(entry, 'archived')} />
              </div>
              {#if lists.attention.length === 0 && lists.working.length === 0 && !project.archivedThreads && draftsHere.length === 0}<!-- svelte-ignore a11y_no_noninteractive_element_interactions --><p class="none" oncontextmenu={(e) => openProjectMenu(e, machine, project, list)}>{strings.sidebar.noThreads}</p>{/if}
              </SharedProjectThreads>
            </div>
          </div>
        </section>
      {/snippet}
      {#if grouped}
        <!-- Project categories: each category the user made, in their order, then the projects in none; no automatic section. -->
        {#each grouped.categories as group (group.key)}
          {@const open = categoryFolds.open(group.key)}
          {@const all = grouped.categories}
          <ProjectCardsSection kind="category" count={group.entries.length} category={{
            key: group.key, name: group.name, open,
            ontoggle: () => categoryFolds.toggle(group.key),
            ongrab: event => dragCategory(event, group, all),
            onmenu: event => categoryMenu(event, group, all, visibleStores),
            target: projectDrag.category === group.key,
            lifted: projectDrag.current === categoryDragKey(group.key),
            insert: projectDrag.over === categoryDragKey(group.key) ? (projectDrag.after ? 'after' : 'before') : null,
            counts: open ? null : categoryCounts(group)
          }}>
            {#each group.entries as entry (projectKey(entry))}{@render card(entry, group.entries)}{/each}
            {#if group.entries.length === 0}<p class="none" data-testid="category-empty">{strings.sidebar.emptyCategory}</p>{/if}
          </ProjectCardsSection>
        {/each}
        {@const loose = looseGroup(grouped)}
        {#if loose}
          {@const open = categoryFolds.open('')}
          <ProjectCardsSection kind="category" count={loose.entries.length} category={{
            key: '', name: loose.name, open, loose: true,
            ontoggle: () => categoryFolds.toggle(''),
            target: projectDrag.category === '',
            counts: open ? null : categoryCounts(loose)
          }}>
            {#each loose.entries as entry (projectKey(entry))}{@render card(entry, loose.entries)}{/each}
          </ProjectCardsSection>
        {:else}
          {#each grouped.loose as entry (projectKey(entry))}{@render card(entry, grouped.loose)}{/each}
        {/if}
        {#if grouped.loose.length === 0 && projectDrag.current !== null && (placedIn.get(projectDrag.current) ?? '') !== ''}
          <div class="no-category ui-label" class:target={projectDrag.category === ''} data-category-head data-category-key="" data-testid="no-category-drop">{strings.sidebar.dropNoCategory}</div>
        {/if}
        <div class="project-folds">
          <ProjectShelf kind="archived" projects={shelved} {homonyms} {multi} {now} {scrollRoot} />
        </div>
      {:else}
      <!-- Idle projects sit in their fold below, headers without rows, so Alt+digit and reordering count only the cards above. -->
      {#if sections.working.length > 0}
        <ProjectCardsSection kind="working" count={sections.working.length}>
          {#each sections.working as entry (projectKey(entry))}{@render card(entry, sections.working)}{/each}
        </ProjectCardsSection>
      {/if}
      {#each sections.open as entry (projectKey(entry))}{@render card(entry, sections.open)}{/each}
      {#if groups.length > 0 && sections.working.length + sections.open.length === 0}<p class="none">{strings.sidebar.noActiveProjects}</p>{/if}
      <div class="project-folds">
        {#if sections.paused.length > 0}
          <ProjectCardsSection kind="paused" count={sections.paused.length}>
            {#each sections.paused as entry (projectKey(entry))}{@render card(entry, sections.paused)}{/each}
          </ProjectCardsSection>
        {/if}
        <ProjectShelf projects={sections.idle} {homonyms} {multi} {now} {scrollRoot} onrows={rows => idleRows = rows} />
        <ProjectShelf kind="archived" projects={shelved} {homonyms} {multi} {now} {scrollRoot} />
      </div>
      {/if}
    {/if}
    {/if}
</RailFrame>

<style>
  /* `sidebar` is the container RailFrame.svelte declares on the column. */
  .recent-folds { margin-top: auto; padding-top: 12px; }
  .contact-rows { display: flex; flex-direction: column; gap: 2px; }
  .recent-done { margin-top: 8px; padding-top: 8px; border-top: 1px solid var(--color-border); }
  .project-folds { margin-top: auto; }
  /* Where a project dragged out of its category lands when no project sits outside one. */
  .no-category {
    margin: 8px 0;
    padding: 10px;
    border: 1px dashed var(--color-edge);
    border-radius: var(--radius-lg);
    color: var(--color-muted-foreground);
    font-size: var(--text-sm);
    text-align: center;
  }
  .no-category.target { border-style: solid; border-color: var(--color-muted-foreground); background: var(--color-active); color: var(--color-foreground); }
  /* A card is a quiet surface on the inset panel, with no edge of its own: the panel is the one frame. */
  .project {
    margin-bottom: 8px;
    padding: 4px;
    border-radius: var(--radius-lg);
    background: var(--color-surface);
  }
  /* Recent's label between the threads with something to say and the ones at rest: a word, not a bare rule, on
     the titles' edge in the label's ink, a hairline running on to the row's end. */
  .empty {
    display: flex;
    flex-direction: column;
    align-items: center;
    gap: 10px;
    padding: 28px 12px;
    color: var(--color-subtle);
    font-size: var(--text-sm);
    text-align: center;
  }
  .empty .add { gap: 6px; color: var(--color-muted-foreground); }
  .empty .add:hover { color: var(--color-foreground); }
  .empty :global(.spinner) { color: var(--color-accent); animation: spin 1s steps(60) infinite var(--loops); }
  @media (prefers-reduced-motion: reduce) { .empty :global(.spinner) { animation: none; } }
  .project {
    transition:
      outline-color var(--dur-2) var(--ease-out-quint),
      background var(--dur-2) var(--ease-out-quint),
      box-shadow var(--dur-2) var(--ease-out-quint),
      opacity var(--dur-2) var(--ease-out-quint);
  }
  /* While a thread row travels, every project it can land on shows a dashed edge; the others step back. */
  :global(html.thread-dragging) .project:not(.candidate) {
    opacity: 0.6;
  }
  .project.candidate {
    outline: 1px dashed var(--color-edge);
    outline-offset: -1px;
  }
  /* The one under the mouse takes the row: a solid edge and the selection fill. */
  .project.drop {
    outline: 1px solid var(--color-muted-foreground);
    background: var(--color-active);
  }
  /* A project on the move leaves a faded slot; a line between two sections says where it lands. */
  .project { position: relative; }
  .project.lifted { opacity: 0.4; }
  .project.insert-before::before,
  .project.insert-after::after {
    content: '';
    position: absolute;
    left: 6px;
    right: 6px;
    height: 2px;
    border-radius: var(--radius-full);
    background: var(--color-foreground);
    pointer-events: none;
    animation: insert-in var(--dur-2) var(--ease-out-quint);
  }
  /* Centred in the gap between two cards. */
  .project.insert-before::before { top: -7px; }
  .project.insert-after::after { bottom: -7px; }
  @keyframes insert-in { from { opacity: 0; transform: scaleX(0.6); } }
  /* In the manual order the header is a handle: a grab hand, and no phone callout on the long press that lifts it. */
  .toggle.grab { cursor: grab; -webkit-touch-callout: none; user-select: none; }
  :global(html.project-dragging),
  :global(html.project-dragging *) {
    cursor: grabbing !important;
    user-select: none;
  }
  /* The card's head stays at the list's top while its threads scroll under it, on the card's own ground so no
     row reads through, and the next card's head pushes it off: the card bounds it. */
  .head {
    position: sticky;
    /* At the scroll box's very edge, over its 3 px top inset (RailFrame.svelte), so no row shows above it. */
    top: calc(-1 * var(--fade-top, 0px));
    z-index: 2;
    display: flex;
    align-items: center;
    gap: 2px;
    height: 38px;
    background: var(--color-surface);
  }
  .project.drop .head { background: transparent; }
  /* The machine's state under the name, its dot on the name's edge: the toggle's 4 px, the 18 px tile and its 8 px gap.
     A machine out of reach marks its icon `away`: this block's padding stays off it. */
  .offline { padding: 0 8px 6px 30px; }
  /* A row passing under it melts into the head instead of being sliced; over the card's own ground it shows nothing. */
  .head::after { content: ''; position: absolute; inset: 100% 0 auto; height: 6px; background: linear-gradient(var(--color-surface), transparent); pointer-events: none; }
  /* Stuck over rows (a scroll-state query on the head itself), the shared eased edge under it, as the phone's
     heading: the list comes to rest with a whole row under the head (the snap below), so the fade only softens
     the row passing under it in motion and covers nothing but that row's top padding at rest. */
  .head { container-type: scroll-state; }
  @container scroll-state(stuck: top) {
    .head::after { height: var(--scroll-edge); background: linear-gradient(var(--color-surface), color-mix(in oklab, var(--color-surface) 45%, transparent) 50%, transparent); }
  }
  /* Where a card or row brought into view lands (a row reached from the keyboard, a followed card): a card's top, its
     head whole, or a row's top right under the stuck head (38 px, pinned 3 px over the scroll box's edge), never a row
     sliced by the head. Both offsets undo the box's scroll padding (`--fade-top` + 4 px). */
  .project { scroll-margin-top: 4px; }
  .project :global(:is([data-testid=thread-row], [data-testid=draft-row])) { scroll-margin-top: calc(38px - 2 * var(--fade-top, 0px) - 4px); }
  .project.drop .head::after { display: none; }
  /* The tile, name and fold chevron are one target, including on touch screens. */
  .toggle {
    flex: 1 1 auto;
    min-width: 0;
    height: 38px;
    padding: 0 4px;
    justify-content: flex-start;
    gap: 8px;
  }
  /* The grip and machine icon share the space next to the tile. */
  .toggle.grab:has(.host) { gap: 4px; padding-right: 0; }
  .toggle:hover:not(:disabled) { background: transparent; }
  /* The rows' ring, inside the header: the list's scroll edge would clip one outside it. */
  .toggle:focus-visible { outline-offset: -2px; }
  .toggle:active:not(:disabled) { transform: none; }
  /* If the counters leave too little room for both names, put the machine below the project. */
  .names { display: flex; flex-wrap: wrap; align-items: center; min-width: 0; gap: 2px 8px; }
  /* Two complete lines fit the sticky header, including the letters below the baseline. */
  .name, .host-name {
    min-width: 0;
    line-height: 1.15;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .name {
    text-align: left;
    /* A full size step over the rows' 14 px: the card reads as a place, its rows as what is in it. */
    font-size: var(--text-title);
    font-weight: var(--weight-title);
    letter-spacing: -0.01em;
    color: var(--color-foreground);
  }
  /* Its folder left the disk: the name steps back and a mark says why. */
  .name.gone { color: var(--color-muted-foreground); }
  .missing { display: flex; flex: none; color: var(--color-danger); }
  .toggle .fold-caret { color: var(--color-muted-foreground); }
  /* The machine, once two are listed: its icon before the name, its name and state in the tooltip. */
  .host { display: flex; flex: none; color: var(--color-muted-foreground); }
  .host-name { color: var(--color-muted-foreground); font-size: var(--text-xs); }
  /* The rows under it carry no machine icon, so the header says the machine is unreachable. */
  .host.away { color: var(--color-danger); }
  /* Reserve the numbers first. Give spare room to their words before stretching the toggle:
     shrinking both from max-content can truncate the project name by a fraction of a pixel. */
  .head :global(.counters) { flex: 1000 0 min-content; max-width: max-content; }
  /* A folded card adds the total beside the chevron. If the numbers would crowd out the
     names, let them wrap together. The menu keeps its slot on the first line. */
  .head.collapsed { height: auto; flex-wrap: wrap; row-gap: 0; padding-right: calc(var(--icon-button-target) + 4px); }
  .collapsed .toggle { flex: 2 1 min-content; }
  .collapsed .names { width: 44px; flex: auto; max-width: max-content; }
  .head.collapsed :global(.counters) { flex-grow: 1; margin-left: auto; }
  .collapsed .project-actions { position: absolute; right: 2px; top: 3px; margin-right: 0; }
  @container sidebar (max-width: 280px) {
    .toggle { gap: 4px; padding-right: 0; }
    .offline { padding-left: 26px; }
    .archived-label { display: none; }
  }
  /* The menu keeps its slot at the right end even while hidden, so it sits at the same place on every project and
     the counters never move under the pointer. */
  .project-actions {
    flex: none;
    margin-right: 2px;
    opacity: 0;
  }
  /* Its ring inside its own slot, never over the count beside it. */
  .project-actions:focus-visible { outline-offset: -2px; }
  .head:hover .project-actions,
  .head:focus-within .project-actions {
    opacity: 1;
  }
  /* A list narrowed to its floor has no slot to spare: the name takes it and the menu shows over the counts. */
  @container sidebar (max-width: 239px) {
    .project-actions { position: absolute; right: 2px; top: 6px; margin-right: 0; background: var(--color-surface); }
  }
  .none {
    padding: 4px 10px;
    color: var(--color-muted-foreground);
    font-size: var(--text-sm);
  }
  @keyframes leave {
    to {
      opacity: 0;
      transform: translateY(4px);
    }
  }
  @media (max-width: 720px), (pointer: coarse) and (max-width: 960px) and (max-height: 500px) {
    .project-actions {
      opacity: 1;
    }
  }
</style>
