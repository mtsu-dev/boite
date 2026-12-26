<script lang="ts">
  import { Check, Copy, GitFork, Pencil, Puzzle, RotateCcw } from '@lucide/svelte';
  import { copyText } from '../lib/clipboard';
  import { pluginUi } from '../lib/plugin-ui.svelte';
  import { contextMenu } from '../lib/context-menu.svelte';
  import { clockTime, fullTime } from '../lib/format';
  import type { Store } from '../lib/store.svelte';
  import { fill, strings } from '../lib/strings';

  /**
   * The small buttons and send time a message shows under itself while the
   * pointer is on it, or with its time under a finger: copy what it says, and for a turn the ways back
   * into it. Each action is offered only when its caller hands it over.
   */
  let {
    text,
    at,
    edit,
    fork,
    retry,
    plugin,
    store
  }: {
    /**
     * What the copy button puts on the clipboard; empty hides it. A function is
     * read at the click, so a streaming answer is not joined on every token.
     */
    text: string | (() => string);
    /** When the message was sent, shown as a clock and read in full on hover. */
    at?: number;
    /** Puts the prompt back in the composer to send again from before it. */
    edit?: () => void;
    /** Starts a new thread from here, in the same checkout or a worktree of its own. */
    fork?: (worktree: boolean) => void;
    /** Sends the same prompt again in place of this answer. */
    retry?: () => void;
    /** The message plugin actions act on; absent where plugins add none (another machine's thread). */
    plugin?: { threadId: string; messageId: string; role: 'user' | 'assistant' };
    /** Where a refused copy is reported. */
    store?: Store;
  } = $props();

  let copied = $state(false);
  let reset = 0;

  async function copy(): Promise<void> {
    copied = await copyText(typeof text === 'function' ? text() : text);
    clearTimeout(reset);
    if (!copied) { store?.reportError(strings.errors.clipboard, 'minor'); return; }
    reset = window.setTimeout(() => { copied = false; }, 1500);
  }

  $effect(() => () => clearTimeout(reset));

  function openFork(event: MouseEvent): void {
    contextMenu.open(event, [
      { id: 'here', label: strings.chat.forkHere },
      { id: 'worktree', label: strings.chat.forkWorktree }
    ], (id) => fork?.(id === 'worktree'));
  }

  /** The actions plugin interfaces add, behind one button. */
  function openPlugins(event: MouseEvent): void {
    const target = plugin;
    if (!target) return;
    const entries = pluginUi.messageActions;
    contextMenu.open(event, entries.map((entry) => ({ id: entry.key, label: entry.label, hint: pluginUi.name(entry.plugin) })), (key) => {
      const entry = pluginUi.messageActions.find((one) => one.key === key);
      entry?.run({ ...target, text: typeof text === 'function' ? text() : text });
    });
  }

  const actions = $derived([
    { id: 'copy', label: copied ? strings.chat.copied : strings.chat.copyMessage, icon: copied ? Check : Copy, run: text ? copy : undefined },
    { id: 'edit', label: strings.chat.editMessage, icon: Pencil, run: edit },
    { id: 'retry', label: strings.chat.retry, icon: RotateCcw, run: retry },
    { id: 'fork', label: strings.chat.fork, icon: GitFork, run: fork ? openFork : undefined },
    { id: 'plugins', label: strings.pluginUi.more, icon: Puzzle, run: plugin && pluginUi.messageActions.length > 0 ? openPlugins : undefined }
  ].filter(action => action.run));
</script>

<span class="message-actions" data-testid="message-actions">
  {#if at !== undefined}
    {@const full = fullTime(at)}
    <time class="stamp" data-testid="message-time" datetime={new Date(at).toISOString()} title={fill(strings.chat.sentAt, { time: full })}>{clockTime(at)}</time>
  {/if}
  {#each actions as action (action.id)}
    <button type="button" class="act icon-button" data-testid={`message-${action.id}`} title={action.label} aria-label={action.label} aria-haspopup={action.id === 'fork' || action.id === 'plugins' ? 'menu' : undefined} onclick={action.run}><action.icon size={14} /></button>
  {/each}
</span>

<style>
  /* Out of the way until the message is pointed at or reached by the keyboard. */
  .message-actions {
    display: inline-flex;
    align-items: center;
    gap: 2px;
  }

  /* The send time is read when wanted, like the buttons. */
  .act, .stamp { opacity: 0; transition: opacity var(--dur-2); }

  :global(.message:hover) .act,
  :global(.message:hover) .stamp,
  .message-actions:has(:focus-visible) .act,
  .message-actions:has(:focus-visible) .stamp,
  /* With no button to reach, a keyboard could never show the time: it stays. */
  .message-actions:not(:has(.act)) .stamp {
    opacity: 1;
  }

  /* A finger has no hover: the buttons and the clock show together, so a button never stands alone under a
     message (a phone shows them under the latest messages and the one tapped, app.css). */
  @media (hover: none) {
    .act, .stamp { opacity: 1; }
  }

  .stamp {
    order: 1;
    margin: 0 4px;
    font-size: var(--text-sm);
    color: var(--color-muted-foreground);
    font-variant-numeric: tabular-nums;
    white-space: nowrap;
  }

  /* The app's one icon button (app.css `button.icon-button`): its drawn box overhangs the row under the
     message, which keeps the gap's height, and its target reaches the gaps around it.
     The overhang stays on top: the next message's model line waits for the pointer at opacity 0, which paints it in a
     layer of its own above an unranked button, and it took the clicks on the button's lower part. */
  .act { z-index: 1; margin-block: calc((var(--chat-message-gap) - var(--icon-button)) / 2); }

  /* Give the target its own box so surrounding message content cannot cut into it and thumbs hit reliably. */
  @media (pointer: coarse), (max-width: 720px) {
    .message-actions { gap: 4px; }
    .act { width: var(--icon-button-target); height: var(--icon-button-target); margin-block: 0; }
    .act :global(svg) { width: 16px; height: 16px; }
    .act::before { inset: 0; }
  }
</style>
