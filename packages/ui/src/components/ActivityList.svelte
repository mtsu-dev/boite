<script lang="ts" module>
  /** The rows' measured heights, kept while a thread is on screen: the way back finds its scroll and its row. */
  const measured = { needs: new Map<string, number>(), updates: new Map<string, number>() };
</script>

<script lang="ts">
  import type { Store } from '../lib/store.svelte';
  import { workspace } from '../lib/workspace.svelte';
  import { activityFeed, feedGroups, feedTarget } from '../lib/activity-feed';
  import { contactsShownAnywhere } from '../lib/contacts-anywhere';
  import { contactsParts } from '../lib/contacts-entry';
  import { feedPlace, inbox } from '../lib/inbox.svelte';
  import { listEntries } from '../lib/list-entry';
  import { ProjectHold } from '../lib/project-hold.svelte';
  import { minuteClock } from '../lib/clock.svelte';
  import { strings } from '../lib/strings';
  import ActivityFilters from './ActivityFilters.svelte';
  import ActivityUpdates from './ActivityUpdates.svelte';
  import ActivityFile from './ActivityFile.svelte';
  import { count } from '../lib/format';
  import ActivityRow from './ActivityRow.svelte';
  import WindowList from './WindowList.svelte';
  import EmptyState from './EmptyState.svelte';
  import Deferred from './Deferred.svelte';
  import { parts } from '../lib/deferred-parts';
  import { restoreActivity } from '../lib/activity-return.svelte';

  /**
   * Desktop Activity, the main card's page while the rail has it on
   * (App.svelte), as triage in two sections: Needs you (what contacts ask,
   * then the threads that ask or failed), then Updates (finished or stopped
   * short), the Boite team's news under them, each with what it asks, whole, and since when, as the phone's Activity lists them
   * (lib/activity-feed.ts), one row per event (ActivityRow.svelte), in the chat's column. Every machine, as the
   * rail's count. It loads on its own, out of the entry chunk.
   */
  let { store }: { store: Store } = $props();
  const machines = $derived(workspace.machinesOr(store));
  const rows = $derived(activityFeed(listEntries(machines, 'awake'), feedPlace));
  const needs = $derived(feedGroups(rows.filter(row => row.section === 'needs')));
  /**
   * The rows stay where they are while the mouse is over them: a request that comes would put another one's button
   * under it. A new one goes last in the whole page, and one that changes section keeps its place until the mouse leaves.
   */
  const hold = new ProjectHold();
  type Entry = (typeof needs)[number];
  const keyOf = ({ row }: Entry) => `${row.machine.id}:${row.thread.id}`;
  let sections = new Map<string, string>();
  const drawn = $derived.by(() => {
    const all = [...needs, ...feedGroups(rows.filter(row => row.section === 'updates'))];
    const was = hold.held ? sections : null;
    sections = new Map(all.map(entry => [keyOf(entry), was?.get(keyOf(entry)) ?? entry.row.section]));
    const page = hold.order('page', all, keyOf, '', true);
    const cut = page.findIndex(entry => sections.get(keyOf(entry)) === 'updates');
    return cut < 0 ? { above: page, below: [] } : { above: page.slice(0, cut), below: page.slice(cut) };
  });
  /** The section's number, the rail's badge's: its rows (a sub-agent counts on its parent) and what contacts ask. */
  const needsCount = $derived(needs.length + inbox.contacts);

  const kind = $derived(inbox.kind);
  const above = $derived(kind === 'all' ? drawn.above : [...drawn.above, ...drawn.below].filter(({ row, helpers }) => row.section === 'needs' && feedTarget(row, helpers).kind === kind));
  /** Nothing needs the user: the head's room under it, which waits for the mouse too. */
  let wasCalm = false;
  const calm = $derived.by(() => hold.held ? wasCalm : (wasCalm = needsCount === 0));
  const now = $derived(minuteClock.now);

  let ContactInboxRows = $state<typeof import('./home/ContactInboxRows.svelte').default>();
  $effect(() => {
    if (!contactsParts || !contactsShownAnywhere(store) || ContactInboxRows) return;
    void contactsParts.ContactInboxRows().then(module => { ContactInboxRows = module.default; }).catch(() => {});
  });

  // A thread or another draft opened from anywhere (a row here, the list, the palette, a notification) takes the card back.
  let last: readonly unknown[] | undefined;
  $effect(() => {
    const next = [store, store.openThread?.id, store.draft?.id] as const;
    if (last && next.some((value, index) => value !== last![index]) && (next[1] || next[2])) inbox.open = false;
    last = next;
  });
  // Back from a thread an action opened: the scroll it had and the keyboard where the user was.
  let page = $state<HTMLElement>();
  $effect(() => { if (page) void restoreActivity(page); });
  $effect(() => page ? hold.follow(page) : undefined);
  /** Out of Activity into a fresh draft, as the list's New thread. */
  function newThread() {
    inbox.open = false;
    store.startDraft(undefined, { fresh: true });
  }
  /** A new thread asked for by its key may land on the draft already behind the page: it leaves the page all the same. */
  function onkeydown(event: KeyboardEvent) {
    if (store.commandForKey(event) === 'new-thread') inbox.open = false;
  }
</script>

<svelte:window onkeydowncapture={onkeydown} />

{#snippet list(items: Entry[], measurements: Map<string, number>)}
  <WindowList {items} {keyOf} scrollRoot={page} estimate={137} whole {measurements}>
    {#snippet row(entry)}<ActivityRow row={entry.row} helpers={entry.helpers} {now} />{/snippet}
  </WindowList>
{/snippet}

<!-- The window's band names the page, in its empty state too: the card carries no second title. -->
<section class="activity-page" data-testid="activity-list" aria-label={strings.mobile.activity} tabindex="-1" bind:this={page}>
  <div class="column">
    <!-- The section names the mark its rows wear: the amber dot beside "Needs you", learned together. -->
    {#if needsCount > 0 || rows.length > 0}<div class="feed-head" class:calm>
      {#if needsCount > 0}<h2 class="section-label" data-testid="activity-needs" data-count={needsCount}><span class="dot" aria-hidden="true"></span>{strings.mobile.feed.needs}<span class="count">{count(needsCount)}</span></h2>
      {:else}<p class="all-done" data-testid="activity-all-done">{strings.mobile.nothingNeedsYou}</p>{/if}
      {#if kind === 'all'}<ActivityFile {rows} />{/if}
    </div>{/if}
    <ActivityFilters {needs} contacts={inbox.contacts} held={hold.held} />
    {#if ContactInboxRows && contactsShownAnywhere(store) && (kind === 'all' || kind === 'contacts')}<ContactInboxRows {store} />{/if}
    {#if above.length > 0}{@render list(above, measured.needs)}{/if}
    {#if kind === 'all' && drawn.below.length > 0}
      <ActivityUpdates />
      {@render list(drawn.below, measured.updates)}
    {/if}
    {#if kind === 'all' && rows.length === 0 && inbox.contacts === 0}
      <!-- Nothing waits: the app's one empty view, small, with the one thing left to do. -->
      <EmptyState line={strings.mobile.emptyActivity} testid="activity-empty" robot={null} small>
        {#snippet action()}<button type="button" class="primary" data-testid="activity-new-thread" onclick={newThread}>{strings.sidebar.newThread}</button>{/snippet}
      </EmptyState>
    {/if}
    {#if kind === 'all'}<Deferred part={parts.ActivityNews} quiet>{#snippet children(ActivityNews)}<ActivityNews {store} />{/snippet}</Deferred>{/if}
  </div>
</section>

<style>
  /* The chat's own column (MessageList.svelte): the same side room and gutters, then --content, so a thread and
     Activity read at one width, centred in the card. The page is the container its rows ask whether their
     decision pair fits beside their text. */
  .activity-page { flex: 1; min-height: 0; overflow-x: hidden; overflow-y: auto; scrollbar-gutter: stable both-edges; padding: 0 var(--outline-room); outline: none; container: activity / inline-size; }
  /* The thread's own reading measure, centred in the card, so a thread and Activity read at one width and the
     decision pairs stand on one edge; anchored at the card's top as a thread starts at its top. Only the empty
     state sits in the middle, with the news under it. */
  .column { display: flex; flex-direction: column; gap: 2px; width: 100%; max-width: var(--content); min-height: 100%; margin: 0 auto; padding: var(--space-6) 0 max(var(--space-6), 10vh); }
  .column:has(:global([data-testid=activity-empty])) { justify-content: center; }
  /* Every entry, in Needs you and in Updates, is one card: the card's ground, one step over the page (app.css ladder),
     4 px apart. */
  .column :global(:is(.thread.feed, .contact-row)) { background: var(--color-surface); border-radius: var(--radius-lg); }
  .column :global(:is(.thread.feed, .contact-row):hover) { background: var(--color-surface-2); }
  .column > :global(.contact-row + .contact-row) { margin-top: 4px; }
  /* The cards' gap is inside each windowed row, so its measured height holds it; the list takes the first one back. */
  .column > :global(.window-list) { margin-top: -6px; }
  .column > :global(.contact-row + .window-list) { margin-top: -2px; }
  .column :global([data-window-key]) { padding-top: 6px; }
  /* Room for the pair beside the text: the rows share three columns, the text, then one for every Deny, Skip and
     Refuse and one for every Allow once, Answer and Accept, each as wide as its widest word, so the pairs stand in
     one aligned column on the cards' right edge. */
  @container activity (min-width: 640px) {
    .column { display: grid; grid-template-columns: minmax(0, 1fr) auto auto; align-content: start; row-gap: 2px; }
    .column:has(:global([data-testid=activity-empty])) { align-content: center; }
    .column > :global(*), .column > :global(.window-list > *) { grid-column: 1 / -1; }
    .column > :global(.window-list), .column > :global(.window-list > [data-window-key]) { display: grid; grid-template-columns: subgrid; }
    .column :global([data-window-key] > *) { grid-column: 1 / -1; }
  }
  /* A section's name over its rows, from the rows' text edge; the next section stands off the last row. */
  /* From the rows' tile edge (ThreadCard's compact 10 px). */
  h2 { margin: 0 0 var(--space-2) 10px; }
  .feed-head { display: flex; align-items: center; min-width: 0; min-height: var(--control-sm); margin-bottom: var(--space-2); }
  .feed-head > :is(h2, .all-done) { margin-bottom: 0; }
  .feed-head.calm { margin-bottom: var(--space-4); }
  /* The section's count, the rail badge's number: amber marks it, the word stays grey. */
  h2 .count { margin-left: 6px; color: var(--color-live-text); font-variant-numeric: tabular-nums; }
  h2 { display: flex; align-items: center; }
  .dot { width: 8px; height: 8px; margin-right: 8px; flex: none; border-radius: var(--radius-full); background: var(--color-live); }
  /* Only updates left: one quiet line says nothing waits. */
  .all-done { display: flex; align-items: center; gap: 10px; margin: 0 0 var(--space-4) 10px; font-size: var(--text-sm); font-weight: 500; color: var(--color-muted-foreground); }
</style>
