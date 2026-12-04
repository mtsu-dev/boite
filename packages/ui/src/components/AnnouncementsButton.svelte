<script lang="ts">
  import { tick, untrack, type Snippet } from 'svelte';
  import { ExternalLink, Megaphone, X } from '@lucide/svelte';
  import { announcements, type ShownAnnouncement } from '../lib/announcements.svelte';
  import { Closing } from '../lib/closing.svelte';
  import { floating } from '../lib/floating';
  import { longDay } from '../lib/format';
  import { openExternal } from '../lib/links';
  import type { Store } from '../lib/store.svelte';
  import { fill, strings } from '../lib/strings';
  import { workspace } from '../lib/workspace.svelte';

  /**
   * The Boite team's messages (docs/announcements.md): a megaphone beside the
   * update button, with a dot while something is unread, opening a card of the
   * messages newest first. Opening it marks what it shows read; what was new
   * keeps its mark until the card closes. On a phone the card is a sheet;
   * `mobile` draws it at the size of the phone header's icons.
   */
  let { store, name, mobile = false }: { store?: Store; name?: Snippet<[string, string | null]>; mobile?: boolean } = $props();
  const card = new Closing();
  let trigger = $state<HTMLButtonElement>();
  let content = $state<HTMLDivElement>();
  /** The core that answers: the one this rail serves, else the first machine. */
  let source = $derived(store ?? workspace.machines[0]?.store);
  $effect(() => { announcements.follow(source?.client ?? null, source?.connection === 'ready'); });

  let items = $derived(announcements.items);
  let unread = $derived(announcements.unread);
  let label = $derived(unread === 0 ? strings.announcements.trigger
    : unread === 1 ? strings.announcements.unreadOne : fill(strings.announcements.unreadMany, { count: String(unread) }));
  /** The ids that were unread when the card opened, marked New while it stays open. */
  let fresh = $state.raw<ReadonlySet<string>>(new Set());
  let current = $derived(announcements.state);

  function close() {
    card.hide();
    trigger?.focus({ preventScroll: true });
  }

  async function toggle() {
    if (card.open) return close();
    fresh = new Set();
    card.show();
    await tick();
    content?.focus({ preventScroll: true });
  }

  // Opening marks what the card shows read, and one that arrives while it is open too; each keeps its New mark until it closes.
  $effect(() => {
    if (!card.open) return;
    const unreadNow: ShownAnnouncement[] = items.filter(item => !item.read);
    if (unreadNow.length === 0) return;
    untrack(() => { fresh = new Set([...fresh, ...unreadNow.map(item => item.id)]); });
    void announcements.markRead(unreadNow);
  });

  // A press anywhere else puts it away.
  $effect(() => {
    if (!card.open) return;
    const onpress = (event: PointerEvent) => {
      const target = event.target as Node | null;
      if (target && (trigger?.contains(target) || content?.contains(target))) return;
      card.hide();
    };
    document.addEventListener('pointerdown', onpress, true);
    return () => document.removeEventListener('pointerdown', onpress, true);
  });

  function onkeydown(event: KeyboardEvent) {
    if (event.key !== 'Escape' || !card.open) return;
    event.preventDefault();
    event.stopPropagation();
    close();
  }

  function open(event: MouseEvent, url: string) {
    event.preventDefault();
    void openExternal(url);
  }
</script>

{#if announcements.available}
  <button type="button" class="ghost icon announcements-trigger" class:lit={unread > 0} class:mobile bind:this={trigger}
    title={name ? undefined : label} aria-label={label} aria-haspopup="dialog" aria-expanded={card.open} onclick={() => void toggle()} data-testid="nav-announcements">
    <Megaphone size={mobile ? 20 : 16} strokeWidth={1.75} />
    {#if unread > 0}<span class="dot" data-testid="nav-announcements-dot"></span>{/if}
  </button>
  {@render name?.(label, null)}
{/if}

{#if card.shown && announcements.available}
  <div class="announcements-card" class:closing={card.closing} bind:this={content} role="dialog" tabindex="-1" aria-labelledby="announcements-heading"
    {onkeydown} data-testid="announcements-card" use:card.attach onanimationend={card.end}
    use:floating={{ anchor: () => trigger?.closest<HTMLElement>('.slot') ?? trigger ?? null, side: 'right', sideAnchor: () => trigger?.closest<HTMLElement>('.app-rail, .rail') ?? null, align: 'end', dismiss: close }}>
    <header>
      <span class="glyph" aria-hidden="true"><Megaphone size={18} strokeWidth={1.75} /></span>
      <h2 id="announcements-heading">{strings.announcements.heading}</h2>
      <button type="button" class="ghost icon small close" title={strings.announcements.close} aria-label={strings.announcements.close} onclick={close} data-testid="announcements-close"><X size={14} /></button>
    </header>
    {#if current?.blocked}
      <p class="note" data-testid="announcements-blocked" title={current.blocked.message}>{strings.announcements.blocked}</p>
    {:else if current?.error}
      <p class="note" data-testid="announcements-failed" title={current.error}>{strings.announcements.failed}</p>
    {/if}
    {#if items.length === 0}
      <p class="empty" data-testid="announcements-empty">{strings.announcements.empty}</p>
    {:else}
      <ul>
        {#each items as item (item.id)}
          <li data-testid="announcement" data-id={item.id} data-new={fresh.has(item.id) || undefined}>
            <div class="top">
              <h3>{item.title}</h3>
              {#if fresh.has(item.id)}<span class="new">{strings.announcements.newItem}</span>{/if}
            </div>
            {#if Number.isFinite(item.at)}<time datetime={new Date(item.at).toISOString()}>{longDay(item.at)}</time>{/if}
            <!-- Plain text: the file's body is never read as HTML or Markdown. -->
            <p class="body">{item.body}</p>
            {#if item.url}
              <a href={item.url} target="_blank" rel="noopener noreferrer" onclick={(event) => open(event, item.url!)} data-testid="announcement-link">
                <span>{strings.announcements.open}</span><ExternalLink size={12} strokeWidth={2} />
              </a>
            {/if}
          </li>
        {/each}
      </ul>
    {/if}
  </div>
{/if}

<style>
  .announcements-trigger { position: relative; flex: none; }
  .announcements-trigger.lit { color: var(--color-foreground); }
  .dot { position: absolute; width: 6px; height: 6px; right: 3px; top: 3px; border-radius: 50%; background: var(--color-accent); box-shadow: 0 0 0 2px var(--color-frame); }

  .mobile .dot { top: 9px; right: 8px; width: 7px; height: 7px; box-shadow: 0 0 0 2px var(--color-background); }

  .announcements-card { display: flex; flex-direction: column; width: 360px; max-width: calc(100vw - 24px); max-height: min(560px, calc(100vh - 48px)); padding: 0; color: var(--color-foreground); background: var(--overlay-surface); border-radius: var(--radius-overlay); box-shadow: var(--shadow-overlay); overflow: hidden; transform-origin: bottom left; animation: pop var(--dur-2) var(--ease-out-quint); border: 1px solid var(--overlay-edge); }
  .announcements-card:focus { outline: none; }
  .announcements-card.closing { animation-name: pop-out; pointer-events: none; }

  header { display: flex; align-items: center; gap: 10px; padding: 12px 14px 10px; }
  .glyph { display: grid; place-items: center; flex: none; width: 32px; height: 32px; border-radius: var(--radius-md); color: var(--color-foreground); background: var(--color-active); }
  h2 { flex: 1; min-width: 0; margin: 0; font-size: var(--text-sm); font-weight: 600; }
  .close { flex: none; color: var(--color-muted-foreground); }

  .note { margin: 0 14px 8px; font-size: var(--text-xs); line-height: 1.45; color: var(--color-muted-foreground); }
  .empty { margin: 4px 14px 16px; font-size: var(--text-sm); line-height: 1.45; color: var(--color-muted-foreground); }

  ul { list-style: none; margin: 0; padding: 0 6px 8px; overflow-y: auto; min-height: 0; }
  li { padding: 8px 8px 10px; border-radius: var(--radius-md); }
  li + li { border-top: 1px solid var(--color-border); border-radius: 0; }
  .top { display: flex; align-items: baseline; gap: 8px; }
  h3 { flex: 1; min-width: 0; margin: 0; font-size: var(--text-sm); font-weight: 600; overflow-wrap: anywhere; }
  .new { flex: none; font-size: var(--text-xs); font-weight: 500; color: var(--color-accent); }
  time { display: block; margin-top: 2px; font-size: var(--text-xs); color: var(--color-subtle); }
  .body { margin: 6px 0 0; font-size: var(--text-xs); line-height: 1.5; color: var(--color-muted-foreground); white-space: pre-line; overflow-wrap: anywhere; }
  a { display: inline-flex; align-items: center; gap: 4px; margin-top: 6px; font-size: var(--text-xs); color: var(--color-accent); text-decoration: none; }
  a:hover { text-decoration: underline; }
</style>
