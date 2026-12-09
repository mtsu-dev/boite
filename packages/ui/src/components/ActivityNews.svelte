<script lang="ts">
  import { ChevronRight, ExternalLink } from '@lucide/svelte';
  import { announcements, type ShownAnnouncement } from '../lib/announcements.svelte';
  import { minuteClock } from '../lib/clock.svelte';
  import { ago, longDay } from '../lib/format';
  import { openExternal } from '../lib/links';
  import type { Client } from '../lib/client';
  import type { Store } from '../lib/store.svelte';
  import { fill, strings } from '../lib/strings';
  import ActivityKind from './ActivityKind.svelte';

  /**
   * Activity's first rows: the Boite team's messages (docs/announcements.md),
   * newest first, on the desktop page (ActivityList.svelte) and the phone's
   * (MobileNavigation.svelte). Each is an Activity card (ContactInboxRows.svelte's
   * form): its kind ("News") and since when, its title, then its text on one
   * line. Pressing the title opens the card: the whole text, its line breaks
   * kept, and Read more when it has a link. Opening an unread card marks it
   * read on the core, so the dot leaves every device; the move to Release is
   * marked through the app's updater (lib/announcements.svelte.ts). Unread
   * cards carry the accent dot, and nothing here adds to the Needs you count.
   * The newest one and every unread one show; the older ones wait behind a
   * fold. Nothing to list, no section, unless the admin policy stops the fetch:
   * then the section says so even empty, so the reader knows why no news comes.
   */
  let { store }: { store: Store } = $props();
  $effect(() => { announcements.follow(store.client, store.connection === 'ready', store.returns); });

  const NEWEST = 1;
  const uid = $props.id();
  const items = $derived(announcements.items);
  const current = $derived(announcements.state);
  const now = $derived(minuteClock.now);
  /**
   * What the reader unfolded, for the core shown: `opened`, the cards open now; `kept`, the cards opened since,
   * which stay where they were once read instead of leaving behind the fold; `all`, the fold open. Two machines
   * may list the same id: another core shown starts closed.
   */
  interface Unfolded { client: Client | null; opened: string[]; kept: string[]; all: boolean }
  let unfolded = $state.raw<Unfolded>({ client: null, opened: [], kept: [], all: false });
  const view = $derived<Unfolded>(unfolded.client === store.client ? unfolded : { client: store.client, opened: [], kept: [], all: false });
  const folded = $derived(items.filter((item, index) => index < NEWEST || !item.read || view.kept.includes(item.id)));
  const shown = $derived(view.all ? items : folded);
  const extra = $derived(items.length - folded.length);

  function toggle(item: ShownAnnouncement) {
    const { opened, kept } = view;
    if (opened.includes(item.id)) { unfolded = { ...view, opened: opened.filter(id => id !== item.id) }; return; }
    unfolded = { ...view, opened: [...opened, item.id], kept: kept.includes(item.id) ? kept : [...kept, item.id] };
    if (!item.read) void announcements.markRead([item]);
  }

  function follow(event: MouseEvent, url: string) {
    event.preventDefault();
    void openExternal(url);
  }
</script>

{#if announcements.available && (items.length > 0 || current?.blocked)}
  <section class="activity-news" aria-labelledby="{uid}-heading" data-testid="activity-news" data-unread={announcements.unread}>
    <h2 class="section-label" id="{uid}-heading">{strings.announcements.heading}</h2>
    {#if current?.blocked}
      <p class="note" data-testid="announcements-blocked" title={current.blocked.message}>{strings.announcements.blocked}</p>
    {:else if current?.error}
      <p class="note" data-testid="announcements-failed" title={current.error}>{strings.announcements.failed}</p>
    {/if}
    {#each shown as item (item.id)}
      {@const open = view.opened.includes(item.id)}
      <article class="news-row" class:open data-testid="announcement" data-id={item.id} data-unread={!item.read || undefined}>
        <div class="lines">
          <ActivityKind kind="news">{#if Number.isFinite(item.at)}<time datetime={new Date(item.at).toISOString()} title={longDay(item.at)}>{ago(item.at, now)}</time>{/if}</ActivityKind>
          <!-- The title opens the card in place; its whole line is the target. -->
          <h3 class="head"><button type="button" class="ghost title" aria-expanded={open} aria-controls="{uid}-{item.id}" onclick={() => toggle(item)} data-testid="announcement-open"
            ><span class="clamp">{item.title}</span>{#if !item.read}<span class="visually-hidden">, {strings.announcements.unread}</span>{/if}</button></h3>
        </div>
        {#if !item.read}<span class="unread" aria-hidden="true" data-testid="announcement-unread"></span>{/if}
        <div class="content" id="{uid}-{item.id}">
          <!-- Plain text: the file's body is never read as HTML or Markdown. -->
          <p class="body" data-testid="announcement-body">{item.body}</p>
          {#if open && item.url}
            <a href={item.url} target="_blank" rel="noopener noreferrer" onclick={(event) => follow(event, item.url!)} data-testid="announcement-link">
              <span class="ui-label">{strings.announcements.open}</span><ExternalLink size={12} strokeWidth={2} aria-hidden="true" />
            </a>
          {/if}
        </div>
      </article>
    {/each}
    {#if extra > 0}
      <button type="button" class="ghost fold" aria-expanded={view.all} onclick={() => { unfolded = { ...view, all: !view.all }; }} data-testid="announcements-fold"
        ><ChevronRight size={13} aria-hidden="true" /><span class="ui-label">{view.all ? strings.announcements.fewer : fill(strings.announcements.earlier, { count: String(extra) })}</span></button>
    {/if}
  </section>
{/if}

<style>
  /* The page's first section, standing off Needs you as Updates does; its cards are Activity's (ContactInboxRows.svelte):
     12 px in, the kind line, then the title and the text on the kind word's edge (`--gutter`). */
  .activity-news { display: flex; flex-direction: column; min-width: 0; margin-bottom: var(--space-6); }
  .activity-news > h2 { margin: 0 0 var(--space-2) 10px; }
  .note { margin: -2px 0 var(--space-2) 10px; font-size: var(--text-xs); line-height: 1.45; color: var(--color-muted-foreground); }
  .news-row { --feed-pad: 12px; --pad-x: 12px; --gutter: 19px;
    position: relative; display: flex; flex-direction: column; padding: var(--feed-pad) var(--pad-x); border-radius: var(--radius-lg); background: var(--color-surface); }
  .news-row + .news-row { margin-top: 4px; }
  .news-row:hover { background: var(--color-surface-2); }
  .lines { display: flex; flex-direction: column; gap: 4px; min-width: 0; }
  .lines > :global(.activity-kind) { margin: 0 20px 8px 0; }
  /* Unread: the accent dot at the kind line's end, where the other cards keep their menu; a thread's unread mark. */
  .unread { position: absolute; top: calc(var(--feed-pad) + 4px); right: var(--pad-x); width: 8px; height: 8px; border-radius: var(--radius-full); background: var(--color-accent); pointer-events: none; }
  .head { margin: -4px 0 0 var(--gutter); font: inherit; }
  /* The title, a thread card's strongest line, two lines before any ellipsis. Its hit area is the card's whole width. */
  .title { position: static; display: block; width: 100%; height: auto; padding: 0; margin: 0; border: 0; text-box: normal; background: none; white-space: normal; text-align: start; font-size: var(--text-head); font-weight: var(--weight-title); line-height: 20px; color: var(--color-foreground); }
  .title::after { content: ''; position: absolute; inset: 0; border-radius: inherit; }
  .title:hover:not(:disabled) { background: none; }
  /* The keyboard's ring around the card the title opens, not around the title's words. */
  .title:focus-visible { outline: none; }
  .title:focus-visible::after { outline: var(--focus-ring); outline-offset: -2px; }
  .clamp { display: -webkit-box; -webkit-box-orient: vertical; -webkit-line-clamp: 2; line-clamp: 2; overflow: hidden; overflow-wrap: anywhere; }
  .news-row[data-unread] .title { font-weight: 600; }
  .content { display: flex; flex-direction: column; align-items: flex-start; gap: 6px; min-width: 0; padding: 6px 0 0 var(--gutter); }
  /* Closed, the text's first line; open, the whole of it with its line breaks. */
  .body { margin: 0; max-width: 100%; font-size: var(--text-sm); line-height: 20px; color: var(--color-muted-foreground); white-space: nowrap; overflow: hidden; text-overflow: ellipsis; }
  /* Open, the text sits over the title's hit area: it can be selected, and a press on it keeps the card open. */
  .open .content { position: relative; z-index: 1; }
  .open .body { white-space: pre-line; overflow-wrap: anywhere; overflow: visible; color: var(--color-foreground); }
  a { display: inline-flex; align-items: center; gap: 4px; font-size: var(--text-sm); color: var(--color-accent); text-decoration: none; }
  a:hover { text-decoration: underline; }
  .fold { display: flex; align-items: center; gap: 4px; align-self: flex-start; height: 24px; padding: 0 6px; margin: 6px 0 0 4px; background: none; font-size: var(--text-xs); font-weight: 400; color: var(--color-subtle); }
  .fold:hover:not(:disabled) { color: var(--color-muted-foreground); background: none; }
  .fold :global(svg) { flex: none; transition: rotate var(--dur-2) var(--ease-out-quint); }
  .fold[aria-expanded='true'] :global(svg) { rotate: 90deg; }
  @media (prefers-reduced-motion: reduce) { .fold :global(svg) { transition: none; } }
  @media (max-width: 720px) {
    /* The phone's Activity (MobileNavigation.svelte): its sections 12 px in, the text at reading size, a finger's fold. */
    .activity-news { margin-bottom: 12px; }
    .activity-news > h2 { margin: 8px 12px 4px; }
    .note { margin: 0 12px 6px; }
    .news-row:hover { background: var(--color-surface); }
    .news-row:active { background: var(--color-surface-2); }
    .head { margin-top: -7px; }
    .title { font-size: var(--text-reading); line-height: 1.4; }
    .body { font-size: var(--text-sm); line-height: 1.4; }
    a { min-height: var(--touch-target); }
    .fold { min-height: var(--touch-target); font-size: var(--text-sm); }
  }
  @media (hover: hover) and (max-width: 720px) {
    .news-row:hover { background: var(--color-surface-2); }
  }
</style>
