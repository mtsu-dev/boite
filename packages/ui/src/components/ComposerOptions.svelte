<script lang="ts">
  // The composer's one "+": actions only, every way to add to the message
  // (files, a file mention, a command) and the draft's worktree switch, on
  // both widths. The permission and the context are items of the row.
  import { AtSign, FolderUp, GitBranch, Paperclip, Plus, SquareSlash } from '@lucide/svelte';
  import { tick } from 'svelte';
  import { Closing } from '../lib/closing.svelte';
  import { floating } from '../lib/floating';
  import { isTab } from '../lib/focus';
  import { strings } from '../lib/strings';
  import SheetHead from './SheetHead.svelte';

  let { worktree, canAttach, onattach, onattachfolder, onworktree, onmention, oncommand, attachKey = null }: {
    /** The draft's worktree switch, or null where a thread keeps its folder. */
    worktree: boolean | null;
    canAttach: boolean;
    onattach: () => void;
    /** Picks a whole folder, where the system chooser can: each file in it is attached. */
    onattachfolder?: () => void;
    onworktree: () => void;
    onmention?: () => void;
    oncommand?: () => void;
    /** The key of Attach files, when the user gave it one. */
    attachKey?: string | null;
  } = $props();
  const panel = new Closing();
  let trigger = $state<HTMLButtonElement>();
  let content = $state<HTMLDivElement>();
  let empty = $derived(!canAttach && !onmention && !oncommand && worktree === null);
  function close() { panel.hide(); trigger?.focus({ preventScroll: true }); }
  async function open() {
    panel.show();
    await tick();
    // Closed before the rows drew: the focus stays where the close put it.
    if (!panel.open) return;
    content?.querySelector<HTMLButtonElement>('button')?.focus({ preventScroll: true });
  }
  function run(action: () => void) { panel.hide(); action(); }
  function keydown(event: KeyboardEvent) {
    if (!panel.open || !content) return;
    if (event.key === 'Escape') {
      event.preventDefault(); event.stopPropagation();
      close();
      return;
    }
    // Tab moves the focus on: the menu closes behind it rather than stay open out of reach.
    if (isTab(event)) { panel.hide(); return; }
    if (event.key !== 'ArrowDown' && event.key !== 'ArrowUp') return;
    event.preventDefault();
    const rows = [...content.querySelectorAll<HTMLButtonElement>('button:not(:disabled)')];
    const here = rows.indexOf(document.activeElement as HTMLButtonElement);
    rows[(here + (event.key === 'ArrowDown' ? 1 : -1) + rows.length) % rows.length]?.focus();
  }
  function outside(event: PointerEvent) {
    if (!panel.open || !(event.target instanceof Node)) return;
    if (trigger?.contains(event.target) || content?.contains(event.target)) return;
    panel.hide();
  }
</script>

<svelte:window onpointerdown={outside} />

{#if !empty}
<div class="options">
  <button type="button" class="icon-button opener" bind:this={trigger} data-testid="composer-options" aria-label={strings.composer.options} title={panel.open ? undefined : strings.composer.options} aria-haspopup="menu" aria-expanded={panel.open} onclick={() => panel.open ? close() : void open()}><Plus size={16} strokeWidth={1.75} /></button>
  {#if panel.shown}
    <div class="options-menu" class:closing={panel.closing} bind:this={content} role="menu" tabindex="-1" aria-label={strings.composer.options} data-testid="composer-options-sheet" onkeydown={keydown}
      use:panel.attach onanimationend={panel.end} use:floating={{ anchor: () => trigger ?? null, placement: 'top', dismiss: close }}>
      <SheetHead title={strings.composer.options} />
      {#if canAttach}
        <button class="row" role="menuitem" data-testid="composer-attach" onclick={() => run(onattach)}><Paperclip size={16} strokeWidth={1.75} /><span class="ui-label">{strings.composer.attach}</span>{#if attachKey}<kbd class="key" data-testid="composer-attach-key">{attachKey}</kbd>{/if}</button>
        {#if onattachfolder}
          <button class="row" role="menuitem" data-testid="composer-attach-folder" onclick={() => run(onattachfolder)}><FolderUp size={16} strokeWidth={1.75} /><span class="ui-label">{strings.composer.attachFolder}</span></button>
        {/if}
      {/if}
      {#if onmention}
        <button class="row" role="menuitem" data-testid="composer-mention" onclick={() => run(onmention)}><AtSign size={16} strokeWidth={1.75} /><span class="ui-label">{strings.composer.mentionFile}</span><kbd class="key">@</kbd></button>
      {/if}
      {#if oncommand}
        <button class="row" role="menuitem" data-testid="composer-commands" onclick={() => run(oncommand)}><SquareSlash size={16} strokeWidth={1.75} /><span class="ui-label">{strings.composer.commands}</span><kbd class="key">/</kbd></button>
      {/if}
      {#if worktree !== null}
        <button class="row worktree" role="menuitemcheckbox" aria-checked={worktree} data-testid="composer-worktree" title={worktree ? strings.composer.worktreeOn : strings.composer.worktreeOff} onclick={onworktree}><GitBranch size={16} strokeWidth={1.75} /><span class="ui-label">{strings.composer.worktree}</span><span class="switch" class:on={worktree}></span></button>
      {/if}
    </div>
  {/if}
</div>
{/if}

<style>
  .options { display: flex; flex: none; }
  /* The shared icon button (app.css), its box as large as its target so the row keeps its place. */
  .opener { margin: calc((var(--icon-button-target) - var(--icon-button)) / 2); }
  /* Every menu's one edge, radius and shadow. */
  .options-menu { min-width: 220px; padding: 6px; color: var(--color-foreground); background: var(--overlay-surface); border: 1px solid var(--overlay-edge); border-radius: var(--radius-overlay); box-shadow: var(--shadow-overlay); overflow-x: hidden; overflow-y: auto; animation: pop var(--dur-2) var(--ease-out-quint) var(--motion-lead); }
  .options-menu.closing { animation-name: pop-out; pointer-events: none; }
  .row { display: flex; align-items: center; justify-content: flex-start; gap: 10px; width: 100%; min-height: var(--row); padding: 4px 10px; border: none; border-radius: var(--radius-sm); background: transparent; color: var(--color-foreground); font-size: var(--text-sm); text-align: left; }
  .row :global(svg) { flex: none; color: var(--color-muted-foreground); }
  .row:hover, .row:focus-visible { background: var(--color-hover); }
  .worktree .ui-label, .row:has(.key) .ui-label { flex: 1; }
  /* The key that does the same from the box: read, never pressed here. */
  .key { margin-left: 12px; font-family: var(--font-mono); font-size: var(--text-xs); color: var(--color-subtle); }
  /* The shared switch (app.css), at the size of the row's text. */
  .switch { --switch-width: 28px; --switch-height: 16px; }

  @media (max-width: 720px), (pointer: coarse) and (max-width: 960px) and (max-height: 500px) {
    .options-menu { padding: 8px; }
    .row { min-height: var(--touch-target); gap: 12px; font-size: var(--text-base); }
    .key { display: none; }
  }
</style>
