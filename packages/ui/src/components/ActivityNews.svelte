<script lang="ts">
  import { tick } from 'svelte';
  import { activeLocale } from '../lib/i18n.svelte';
  import { ArrowLeft, CheckCheck, ChevronDown, ChevronRight, ExternalLink, History, Languages, Moon, Tag, X } from '@lucide/svelte';
  import { announcements, MOVED_ID, type ShownAnnouncement, type ShownVersion } from '../lib/announcements.svelte';
  import { minuteClock } from '../lib/clock.svelte';
  import { ago, longDay } from '../lib/format';
  import { openExternal } from '../lib/links';
  import type { Client } from '../lib/client';
  import type { Store } from '../lib/store.svelte';
  import { fill, strings } from '../lib/strings';
  import ActivityKind from './ActivityKind.svelte';

  /**
   * Activity's last section: the Boite team's messages (docs/announcements.md),
   * newest first, under Needs you and Updates on the desktop page
   * (ActivityList.svelte) and the phone's (MobileNavigation.svelte). Each is an
   * Activity card (ContactInboxRows.svelte's form): its kind ("News") and since
   * when, its title, then its text on one line. Pressing the title opens the
   * card: the whole text, its line breaks kept, and Read more when it has a
   * link. A card stays until it is dismissed, as an update stays until it is
   * read: its own Dismiss at the kind line's end, where the other cards keep
   * their menu, or Mark news as read. Dismissing marks it
   * read on the core, so it leaves every device; the move to Release is marked
   * through the app's updater (lib/announcements.svelte.ts). Nothing here adds
   * to the Needs you count. Marking news as read leaves finished threads
   * alone. The heading stays while there is version history to browse. When
   * the admin policy stops the fetch, the section says so even empty, so the
   * reader knows why no news comes.
   *
   * The notes of the versions installed (`announcements.versions`): the one
   * running, while unread, is the first card after the move to Release, its
   * first two changes shown and the rest a press away. Its X, always shown,
   * marks it read on the core and leaves Undo in its place for a few seconds,
   * on this client only. History, on the heading's line, swaps the news for
   * the list of notes in place, and a note for its whole text; reading one
   * there marks nothing. Back returns one step.
   */
  let { store }: { store: Store } = $props();
  $effect(() => { announcements.follow(store.client, store.connection === 'ready', store.returns); });

  const uid = $props.id();
  const current = $derived(announcements.state);
  const now = $derived(minuteClock.now);
  /** The cards open now, for the core shown: two machines may list the same id, and another core shown starts closed. */
  let unfolded = $state.raw<{ client: Client | null; opened: string[] }>({ client: null, opened: [] });
  const opened = $derived(unfolded.client === store.client ? unfolded.opened : []);

  function toggle(item: { id: string }) {
    unfolded = { client: store.client, opened: opened.includes(item.id) ? opened.filter(id => id !== item.id) : [...opened, item.id] };
  }

  const items = $derived(announcements.shown);
  const moved = $derived(items.filter(item => item.id === MOVED_ID));
  const others = $derived(items.filter(item => item.id !== MOVED_ID));
  const versions = $derived(announcements.versions);
  const card = $derived(announcements.versionCard);
  const hidden = $derived(announcements.hiddenNote);
  let root = $state<HTMLElement | null>(null);

  /** Where the section is, for the core shown: the news, the history, or one note of it, open or folded. */
  type Place = { page: 'news' } | { page: 'list' } | { page: 'note'; version: string; open: boolean };
  let place = $state.raw<{ client: Client | null; at: Place }>({ client: null, at: { page: 'news' } });
  const at = $derived.by((): Place => {
    const here = place.client === store.client ? place.at : { page: 'news' } as const;
    if (here.page === 'note' && !versions.some(note => note.version === here.version)) return versions.length > 0 ? { page: 'list' } : { page: 'news' };
    return here.page === 'list' && versions.length === 0 ? { page: 'news' } : here;
  });
  const selected = $derived(at.page === 'note' ? versions.find(note => note.version === at.version) ?? null : null);
  const heading = $derived(at.page === 'list' ? strings.announcements.versions.historyHeading : at.page === 'note' ? strings.announcements.versions.noteHeading : strings.announcements.heading);

  async function go(next: Place, focus: string) {
    place = { client: store.client, at: next };
    await tick();
    root?.querySelector<HTMLElement>(focus)?.focus({ preventScroll: true });
  }

  function back() {
    if (at.page === 'note') void go({ page: 'list' }, `[data-testid=version-row][data-version="${CSS.escape(at.version)}"]`);
    else void go({ page: 'news' }, '[data-testid=version-history]');
  }

  async function hide() {
    void announcements.hideVersion();
    await tick();
    root?.querySelector<HTMLElement>('[data-testid=version-undo]')?.focus({ preventScroll: true });
  }

  async function restore() {
    await announcements.undoHide();
    await tick();
    root?.querySelector<HTMLElement>('[data-testid=version-hide]')?.focus({ preventScroll: true });
  }

  type Translation = {
    client: Client; version: string; locale: Exclude<ReturnType<typeof activeLocale>, 'en'>;
    status: 'pending' | 'failed' | 'translated'; sections?: ShownVersion['sections'];
  };
  let translation = $state.raw<Translation | null>(null);
  const locale = $derived(activeLocale());

  async function translate(version: string) {
    if (locale === 'en' || !store.client) return;
    if (translation?.client === store.client && translation.version === version && translation.locale === locale) {
      if (translation.status === 'pending') return;
      if (translation.status === 'translated') { translation = null; return; }
    }
    const pending: Translation = { client: store.client, version, locale, status: 'pending' };
    translation = pending;
    try {
      const sections = await pending.client.call('announcements.translate', { version, locale });
      if (translation === pending) translation = { ...pending, status: 'translated', sections };
    } catch {
      if (translation === pending) translation = { ...pending, status: 'failed' };
    }
  }

  /** A note's changes as shown: all of them open; folded, the first heading's first two. `more` counts the folded rest. */
  function preview(sections: ShownVersion['sections'], open: boolean) {
    const first = sections[0]!;
    const changes = first.changes.slice(0, 2);
    const more = sections.reduce((sum, section) => sum + section.changes.length, 0) - changes.length;
    return { sections: open ? sections : [{ heading: first.heading, changes }], more };
  }

  function unfold(note: ShownVersion, home: boolean, open: boolean) {
    if (home) toggle(note);
    else place = { client: store.client, at: { page: 'note', version: note.version, open: !open } };
  }

  function follow(event: MouseEvent, url: string) {
    event.preventDefault();
    void openExternal(url);
  }
</script>

{#snippet newsCard(item: ShownAnnouncement)}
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
{/snippet}

{#snippet versionNote(note: ShownVersion, home: boolean)}
  {@const open = home ? opened.includes(note.id) : at.page === 'note' && at.open}
  {@const translated = translation?.client === store.client && translation.version === note.version && translation.locale === locale ? translation : null}
  {@const shown = preview(translated?.sections ?? note.sections, open)}
  <article class="version" data-testid="version-note" data-version={note.version} aria-labelledby="{uid}-{note.id}-title">
    <div class="version-title">
      {#if note.release}<Tag size={20} strokeWidth={1.75} aria-hidden="true" />{:else}<Moon size={20} strokeWidth={1.75} aria-hidden="true" />{/if}
      <h3 id="{uid}-{note.id}-title" data-testid="version-title">{note.title}</h3>
    </div>
    <div class="version-meta">
      <p class="version-line" data-testid="version-line">{note.line}</p>
      {#if locale !== 'en'}
        <button type="button" class="ghost small translate" data-testid="version-translate"
          aria-busy={translated?.status === 'pending'} disabled={translated?.status === 'pending'} onclick={() => void translate(note.version)}>
          <Languages size={15} aria-hidden="true" />
          {translated?.status === 'pending' ? strings.announcements.versions.translating : translated?.sections ? strings.announcements.versions.original : strings.announcements.versions.translate}
        </button>
      {/if}
    </div>
    {#if translated?.status === 'failed'}
      <p class="translation-error" role="status">{strings.announcements.versions.translationFailed}</p>
    {/if}
    {#if home}
      <button type="button" class="ghost icon hide" aria-label={strings.announcements.versions.hide} title={strings.announcements.versions.hide}
        onclick={hide} data-testid="version-hide"><X size={18} strokeWidth={1.75} aria-hidden="true" /></button>
    {/if}
    <div class="changes" lang={translated?.sections ? locale : 'en'} id="{uid}-{note.id}-changes">
      {#each shown.sections as section, index (index)}
        <section class="rubric-block">
          <h4 class="rubric" data-testid="version-heading">{section.heading}</h4>
          <ul>
            {#each section.changes as change, line (line)}<li data-testid="version-change"><span class="dash" aria-hidden="true">-</span><span>{change}</span></li>{/each}
          </ul>
        </section>
      {/each}
    </div>
    {#if shown.more > 0}
      <div class="foot">
        <button type="button" class="ghost more" aria-expanded={open} aria-controls="{uid}-{note.id}-changes" data-testid="version-more"
          onclick={() => unfold(note, home, open)}>
          {open ? strings.announcements.versions.less : shown.more === 1 ? strings.announcements.versions.moreOne : fill(strings.announcements.versions.moreMany, { count: String(shown.more) })}
          <ChevronDown size={16} strokeWidth={1.75} aria-hidden="true" />
        </button>
      </div>
    {/if}
  </article>
{/snippet}

{#if items.length > 0 || versions.length > 0 || current?.blocked}
  <section class="activity-news" bind:this={root} aria-labelledby="{uid}-heading" data-testid="activity-news" data-unread={announcements.unread} data-page={at.page}>
    <div class="news-head">
      <h2 class="section-label" id="{uid}-heading">{heading}</h2>
      <div class="head-actions">
        {#if at.page === 'news'}
          {#if announcements.unread > 0}
            <button type="button" class="ghost small step" data-testid="activity-mark-all-read"
              onclick={() => void announcements.dismissAll()}><CheckCheck size={14} strokeWidth={1.75} aria-hidden="true" /><span class="ui-label">{strings.mobile.feed.markAllRead}</span></button>
          {/if}
          {#if versions.length > 0}
            <button type="button" class="ghost small step" data-testid="version-history"
              onclick={() => void go({ page: 'list' }, '[data-testid=version-row]')}><History size={14} strokeWidth={1.75} aria-hidden="true" /><span class="ui-label">{strings.announcements.versions.history}</span></button>
          {/if}
        {:else}
          <button type="button" class="ghost small step" data-testid="version-back" onclick={back}><ArrowLeft size={14} strokeWidth={1.75} aria-hidden="true" /><span class="ui-label">{strings.announcements.versions.back}</span></button>
        {/if}
      </div>
    </div>
    {#if at.page === 'news'}
      {#if current?.blocked}
        <p class="note" data-testid="announcements-blocked" title={current.blocked.message}>{strings.announcements.blocked}</p>
      {:else if current?.error}
        <p class="note" data-testid="announcements-failed" title={current.error}>{strings.announcements.failed}</p>
      {/if}
      {#each moved as item (item.id)}{@render newsCard(item)}{/each}
      {#if card}
        {@render versionNote(card, true)}
      {:else if hidden}
        <div class="version-hidden" data-testid="version-hidden">
          <span role="status">{strings.announcements.versions.hidden}</span>
          <button type="button" class="ghost more" onclick={restore} data-testid="version-undo">{strings.announcements.versions.undo}</button>
        </div>
      {/if}
      {#each others as item (item.id)}{@render newsCard(item)}{/each}
    {:else if at.page === 'list'}
      <div class="version-list">
        {#each versions as note (note.id)}
          <button type="button" class="ghost version-row" data-testid="version-row" data-version={note.version}
            onclick={() => void go({ page: 'note', version: note.version, open: true }, '[data-testid=version-back]')}>
            <span class="row-text"><span class="row-title">{note.title}</span><small>{note.sections.map(section => section.heading).join(' · ')}</small></span>
            <ChevronRight size={16} strokeWidth={1.75} aria-hidden="true" />
          </button>
        {/each}
      </div>
    {:else if selected}
      {@render versionNote(selected, false)}
    {/if}
  </section>
{/if}

<style>
  /* The page's last section, standing off Updates as Updates stands off Needs you; its cards are Activity's
     (ContactInboxRows.svelte): 12 px in, the kind line, then the title and the text on the kind word's edge (`--gutter`). */
  .activity-news { display: flex; flex-direction: column; min-width: 0; margin-top: var(--space-6); }
  .activity-news:first-child { margin-top: 0; }
  .news-head { display: flex; flex-wrap: wrap; align-items: center; column-gap: var(--space-2); min-width: 0; margin: 0 0 var(--space-2) 10px; }
  .news-head > h2 { margin: 0; min-width: 0; }
  .note { margin: -2px 0 var(--space-2) 10px; font-size: var(--text-xs); line-height: 1.45; color: var(--color-muted-foreground); }
  .news-row { --feed-pad: 12px; --pad-x: 12px; --gutter: 19px; --act: max(32px, var(--control-sm)); --menu-h: 20px;
    position: relative; display: flex; flex-direction: column; padding: var(--feed-pad) var(--pad-x); border-radius: var(--radius-lg); background: var(--color-surface); }
  .activity-news > :is(.news-row, .version, .version-hidden) + :is(.news-row, .version, .version-hidden) { margin-top: 4px; }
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
  a { display: inline-flex; align-items: center; gap: 4px; font-size: var(--text-sm); color: var(--color-accent-text); text-decoration: none; }
  a:hover { text-decoration: underline; }
  .head-actions { display: flex; flex-wrap: wrap; align-items: center; justify-content: flex-end; gap: 4px; margin-left: auto; }
  .step { gap: 6px; padding: 0 8px; font-size: var(--text-xs); }

  /* A version's note (.boite/views/versions.html): an Activity card's paper, a larger title over its exact number, its
     changes in bracketed headings under a rule, one dash per change. Its X never hides behind a hover. */
  .version { position: relative; display: flex; flex-direction: column; min-width: 0; padding: 20px 24px 8px; border-radius: var(--radius-lg); background: var(--color-surface); }
  .version-title { display: flex; align-items: center; gap: 10px; min-width: 0; padding-right: 24px; color: var(--color-accent-text); }
  .version-title :global(svg) { flex: none; }
  .version-title h3 { margin: 0; min-width: 0; font-size: 21px; line-height: 1.25; font-weight: var(--weight-title); letter-spacing: -0.03em; color: var(--color-foreground); overflow-wrap: anywhere; }
  .version-meta { display: flex; flex-wrap: wrap; align-items: center; gap: 0 12px; margin-top: 5px; }
  .translate { gap: 6px; margin: -4px 0; min-height: 32px; font-size: var(--text-xs); }
  .translation-error { margin: 8px 0 0; font-size: var(--text-xs); color: var(--color-muted-foreground); }
  .version-line { margin: 0; font: 12px/1.5 var(--font-mono); font-variant-numeric: tabular-nums; color: var(--color-muted-foreground); overflow-wrap: anywhere; }
  .hide { position: absolute; top: 10px; right: 10px; width: 44px; height: 44px; min-height: 44px; padding: 0; color: var(--color-muted-foreground); }
  .changes { margin-top: 16px; border-top: 1px solid var(--color-border); }
  .rubric-block { padding-top: 16px; }
  .rubric { margin: 0 0 6px; font-size: var(--text-xs); font-weight: 600; line-height: 1.5; letter-spacing: 0.04em; text-transform: uppercase; }
  .rubric::before { content: '[ ' / ''; }
  .rubric::after { content: ' ]' / ''; }
  ul { margin: 0; padding: 0; list-style: none; }
  li { display: flex; align-items: baseline; gap: 10px; margin: 0; font-size: var(--text-body); line-height: 1.55; text-wrap: pretty; overflow-wrap: anywhere; }
  li + li { margin-top: 4px; }
  .dash { flex: none; color: var(--color-muted-foreground); }
  .foot { margin-top: 8px; }
  .more { gap: 8px; height: auto; min-height: 40px; margin-left: -8px; padding: 4px 8px; font-size: var(--text-xs); font-weight: 500; white-space: normal; color: color-mix(in oklch, var(--color-accent-text) 45%, var(--color-foreground)); }
  .more:hover:not(:disabled) { color: var(--color-foreground); }
  .more :global(svg) { transition: transform var(--dur-2) var(--ease-out-quint); }
  .more[aria-expanded='true'] :global(svg) { transform: rotate(180deg); }
  .version-hidden { display: flex; align-items: center; justify-content: space-between; gap: var(--space-2); min-width: 0; padding: 8px 16px; border-radius: var(--radius-lg); background: var(--color-surface); font-size: var(--text-sm); }
  .version-hidden .more { margin-left: 0; }

  /* The history: one row per note, its title over its headings, as wide as the cards. */
  .version-list { display: grid; gap: 4px; }
  .version-row { display: flex; align-items: center; justify-content: space-between; gap: var(--space-2); width: 100%; height: auto; min-height: 40px; padding: 12px;
    border-radius: var(--radius-lg); background: var(--color-surface); color: var(--color-foreground); text-align: start; white-space: normal; font-size: var(--text-xs); font-weight: 500; line-height: 1.35; }
  .version-row:hover:not(:disabled) { background: var(--color-surface-2); color: var(--color-foreground); }
  .version-row :global(svg) { flex: none; color: var(--color-muted-foreground); }
  .row-text { display: flex; flex-direction: column; min-width: 0; }
  .row-text small { margin-top: 3px; font-size: 12px; font-weight: 400; line-height: 1.45; color: var(--color-muted-foreground); overflow-wrap: anywhere; }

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
    .more, .version-row { min-height: var(--touch-target); }
    .head-actions :global(button) { min-height: var(--touch-target); height: auto; padding: 4px; gap: 5px; }
    .version { padding: 16px 14px 6px; }
    .version-title { gap: 7px; padding-right: 27px; }
    .version-title :global(svg) { width: 17px; height: 17px; }
    .version-title h3 { font-size: 17px; }
    .version-line { font-size: 11px; }
    .version-meta { column-gap: 6px; }
    .translate { min-height: var(--touch-target); margin: 2px 0 -10px; padding: 0 4px; }
    .hide { top: 0; right: 1px; }
    .changes { margin-top: 12px; }
    .rubric-block { padding-top: 14px; }
    li { gap: 8px; line-height: 1.45; }
    li + li { margin-top: 6px; }
    .version-row:hover:not(:disabled) { background: var(--color-surface); }
    .version-row:active:not(:disabled) { background: var(--color-surface-2); }
  }
  @media (hover: hover) and (max-width: 720px) {
    .news-row:hover, .version-row:hover:not(:disabled) { background: var(--color-surface-2); }
  }
</style>
