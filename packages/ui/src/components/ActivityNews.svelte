<script lang="ts">
  import { ExternalLink, X } from '@lucide/svelte';
  import { announcements, type ShownAnnouncement } from '../lib/announcements.svelte';
  import { minuteClock } from '../lib/clock.svelte';
  import { ago, longDay } from '../lib/format';
  import { openExternal } from '../lib/links';
  import type { Client } from '../lib/client';
  import type { Store } from '../lib/store.svelte';
  import { strings } from '../lib/strings';
  import ActivityKind from './ActivityKind.svelte';
  import MarkAllRead from './MarkAllRead.svelte';

  /**
   * Activity's last section: the Boite team's messages (docs/announcements.md),
   * newest first, under Needs you and Updates on the desktop page
   * (ActivityList.svelte) and the phone's (MobileNavigation.svelte). Each is an
   * Activity card (ContactInboxRows.svelte's form): its kind ("News") and since
   * when, its title, then its text on one line. Pressing the title opens the
   * card: the whole text, its line breaks kept, and Read more when it has a
   * link. A card stays until it is dismissed, as an update stays until it is
   * read: its own Dismiss at the kind line's end, where the other cards keep
   * their menu, or Mark all as read (MarkAllRead.svelte). Dismissing marks it
   * read on the core, so it leaves every device; the move to Release is marked
   * through the app's updater (lib/announcements.svelte.ts). Nothing here adds
   * to the Needs you count. Nothing left to read, no section. With no thread
   * line above it (`markAll`), its heading is the page's first line and carries
   * Mark all as read, as the first line does whichever it is. When the admin
   * policy stops the fetch, the section says so even empty, so the reader knows
   * why no news comes.
   */
  let { store, markAll = false }: { store: Store; markAll?: boolean } = $props();
  $effect(() => { announcements.follow(store.client, store.connection === 'ready', store.returns); });

  const uid = $props.id();
  const items = $derived(announcements.shown);
  const current = $derived(announcements.state);
  const now = $derived(minuteClock.now);
  /** The cards open now, for the core shown: two machines may list the same id, and another core shown starts closed. */
  let unfolded = $state.raw<{ client: Client | null; opened: string[] }>({ client: null, opened: [] });
  const opened = $derived(unfolded.client === store.client ? unfolded.opened : []);

  function toggle(item: ShownAnnouncement) {
    unfolded = { client: store.client, opened: opened.includes(item.id) ? opened.filter(id => id !== item.id) : [...opened, item.id] };
  }

  function follow(event: MouseEvent, url: string) {
    event.preventDefault();
    void openExternal(url);
  }
</script>

{#if items.length > 0 || current?.blocked}
  <section class="activity-news" aria-labelledby="{uid}-heading" data-testid="activity-news" data-unread={announcements.unread}>
    <div class="news-head"><h2 class="section-label" id="{uid}-heading">{strings.announcements.heading}</h2>{#if markAll}<MarkAllRead rows={[]} />{/if}</div>
    {#if current?.blocked}
      <p class="note" data-testid="announcements-blocked" title={current.blocked.message}>{strings.announcements.blocked}</p>
    {:else if current?.error}
      <p class="note" data-testid="announcements-failed" title={current.error}>{strings.announcements.failed}</p>
    {/if}
    {#each items as item (item.id)}
      {@const open = opened.includes(item.id)}
      <article class="news-row" class:open data-testid="announcement" data-id={item.id}>
        <div class="lines">
          <ActivityKind kind="news">{#if Number.isFinite(item.at)}<time datetime={new Date(item.at).toISOString()} title={longDay(item.at)}>{ago(item.at, now)}</time>{/if}</ActivityKind>
          <!-- The title opens the card in place; its whole line is the target. -->
          <h3 class="head"><button type="button" class="ghost title" aria-expanded={open} aria-controls="{uid}-{item.id}" onclick={() => toggle(item)} data-testid="announcement-open"
            ><span class="clamp">{item.title}</span></button></h3>
        </div>
        <button type="button" class="ghost small icon dismiss" aria-label="{strings.announcements.dismiss}: {item.title}" title={strings.announcements.dismiss}
          onclick={() => void announcements.markRead([item])} data-testid="announcement-dismiss"><X size={14} aria-hidden="true" /></button>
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
  </section>
{/if}

<style>
  /* The page's last section, standing off Updates as Updates stands off Needs you; its cards are Activity's
     (ContactInboxRows.svelte): 12 px in, the kind line, then the title and the text on the kind word's edge (`--gutter`). */
  .activity-news { display: flex; flex-direction: column; min-width: 0; margin-top: var(--space-6); }
  .activity-news:first-child { margin-top: 0; }
  .news-head { display: flex; align-items: center; justify-content: space-between; gap: var(--space-2); min-width: 0; margin: 0 0 var(--space-2) 10px; }
  .news-head > h2 { margin: 0; min-width: 0; }
  .note { margin: -2px 0 var(--space-2) 10px; font-size: var(--text-xs); line-height: 1.45; color: var(--color-muted-foreground); }
  .news-row { --feed-pad: 12px; --pad-x: 12px; --gutter: 19px; --act: max(32px, var(--control-sm)); --menu-h: 20px;
    position: relative; display: flex; flex-direction: column; padding: var(--feed-pad) var(--pad-x); border-radius: var(--radius-lg); background: var(--color-surface); }
  .news-row + .news-row { margin-top: 4px; }
  .news-row:hover { background: var(--color-surface-2); }
  .lines { display: flex; flex-direction: column; gap: 4px; min-width: 0; }
  .lines > :global(.activity-kind) { margin: 0 20px 8px 0; }
  /* Dismiss: at the kind line's end, where a thread card keeps its menu (ThreadCard.svelte's `.feed .actions`), its
     glyph on the card's right text edge; shown on hover or focus as the menu is, over the title's hit area. */
  .dismiss { position: absolute; z-index: 2; top: calc(var(--feed-pad) + 8px - var(--menu-h) / 2); right: calc(var(--pad-x) - (var(--act) - 14px) / 2);
    width: var(--act); height: var(--menu-h); min-height: 0; padding: 0; color: var(--color-muted-foreground); opacity: 0; }
  .dismiss:hover:not(:disabled) { color: var(--color-foreground); }
  .news-row:is(:hover, :focus-within) .dismiss { opacity: 1; }
  .head { margin: -4px 0 0 var(--gutter); font: inherit; }
  /* The title, a thread card's strongest line, two lines before any ellipsis. Its hit area is the card's whole width. */
  .title { position: static; display: block; width: 100%; height: auto; padding: 0; margin: 0; border: 0; text-box: normal; background: none; white-space: normal; text-align: start; font-size: var(--text-head); font-weight: var(--weight-title); line-height: 20px; color: var(--color-foreground); }
  .title::after { content: ''; position: absolute; inset: 0; border-radius: inherit; }
  .title:hover:not(:disabled) { background: none; }
  /* The keyboard's ring around the card the title opens, not around the title's words. */
  .title:focus-visible { outline: none; }
  .title:focus-visible::after { outline: var(--focus-ring); outline-offset: -2px; }
  .clamp { display: -webkit-box; -webkit-box-orient: vertical; -webkit-line-clamp: 2; line-clamp: 2; overflow: hidden; overflow-wrap: anywhere; }
  .content { display: flex; flex-direction: column; align-items: flex-start; gap: 6px; min-width: 0; padding: 6px 0 0 var(--gutter); }
  /* Closed, the text's first line; open, the whole of it with its line breaks. */
  .body { margin: 0; max-width: 100%; font-size: var(--text-sm); line-height: 20px; color: var(--color-muted-foreground); white-space: nowrap; overflow: hidden; text-overflow: ellipsis; }
  /* Open, the text sits over the title's hit area: it can be selected, and a press on it keeps the card open. */
  .open .content { position: relative; z-index: 1; }
  .open .body { white-space: pre-line; overflow-wrap: anywhere; overflow: visible; color: var(--color-foreground); }
  a { display: inline-flex; align-items: center; gap: 4px; font-size: var(--text-sm); color: var(--color-accent); text-decoration: none; }
  a:hover { text-decoration: underline; }
  @media (max-width: 720px), (pointer: coarse) and (max-width: 960px) and (max-height: 500px) {
    /* The phone's Activity (MobileNavigation.svelte): its sections 12 px in, the text at reading size. */
    .activity-news { margin-top: 12px; }
    .news-head { margin: 8px 6px 4px 12px; }
    .note { margin: 0 12px 6px; }
    .news-row:hover { background: var(--color-surface); }
    .news-row:active { background: var(--color-surface-2); }
    .head { margin-top: -7px; }
    .title { font-size: var(--text-reading); line-height: 1.4; }
    .body { font-size: var(--text-sm); line-height: 1.4; }
    a { min-height: var(--touch-target); }
    /* No pointer to wait for: Dismiss always shows, a finger's height around its glyph. */
    .dismiss { opacity: 1; height: var(--touch-target); top: calc(var(--feed-pad) + 8px - var(--touch-target) / 2); }
  }
  @media (hover: hover) and (max-width: 720px) {
    .news-row:hover { background: var(--color-surface-2); }
  }
</style>
