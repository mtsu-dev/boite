<script lang="ts">
  import { untrack } from 'svelte';
  import { ChevronRight, SquareTerminal } from '@lucide/svelte';
  import type { MessageId, ThreadId } from '@boite/contracts';
  import { errorText } from '../lib/errors';
  import { count, elapsed } from '../lib/format';
  import { fill, strings } from '../lib/strings';
  import { runCommandOf, type UserRunPart } from '../lib/user-run';
  import type { Store } from '../lib/store.svelte';

  /**
   * A command the user ran from the composer after `!`: the command, how it
   * ended and what it printed, open at once since reading it is why it ran.
   * The agent did not run it, so it is not one of its steps.
   */
  let { store, threadId, messageId, part }: { store: Store; threadId: ThreadId; messageId: MessageId; part: UserRunPart } = $props();

  let open = $state(true);
  let loadError = $state<string | null>(null);
  let command = $derived(runCommandOf(part));
  let took = $derived(part.startedAt != null && part.finishedAt != null && part.finishedAt - part.startedAt >= 1000 ? elapsed(part.finishedAt - part.startedAt) : '');
  let ending = $derived(part.userRun.stopped === 'timeout' ? strings.terminal.run.timedOut
    : part.userRun.stopped === 'user' ? strings.terminal.run.stopped
    : part.exitCode != null && part.exitCode !== 0 ? fill(strings.chat.toolExitCode, { code: String(part.exitCode) }) : '');

  // A page that left the output on the core fetches it while the body shows.
  $effect(() => {
    if (!open || !part.outputDeferred) return;
    const held = untrack(() => store.acquireToolOutput(threadId, messageId, part.toolId));
    let current = true;
    loadError = null;
    void held.ready.catch(reason => { if (current) loadError = errorText(reason); });
    return () => { current = false; held.release(); };
  });
</script>

<div class="user-run" data-testid="user-run" data-status={part.status}>
  <button type="button" class="ghost head" data-testid="user-run-toggle" aria-expanded={open} onclick={() => (open = !open)}>
    <span class="glyph"><SquareTerminal size={15} strokeWidth={1.75} /></span>
    <span class="who ui-label">{strings.terminal.run.ran}</span>
    <code class="command" title={command}>{command}</code>
    {#if took}<span class="took ui-label">{took}</span>{/if}
    {#if ending}<span class="ending ui-label" class:failed={part.status === 'error'} data-testid="user-run-ending"><span class="dot" aria-hidden="true"></span>{ending}</span>{/if}
    <span class="fold-caret" class:open aria-hidden="true"><ChevronRight size={12} /></span>
  </button>
  {#if open}
    <div class="body">
      {#if loadError}<p class="error" role="alert">{loadError}</p>{/if}
      {#if part.userRun.omitted}<p class="omitted" data-testid="user-run-omitted">{fill(strings.terminal.run.omitted, { count: count(part.userRun.omitted) })}</p>{/if}
      {#if !part.outputDeferred}
        <pre class="mono" data-testid="user-run-output">{part.output?.replace(/\n$/, '') || strings.chat.noOutput}</pre>
      {/if}
    </div>
  {/if}
</div>

<style>
  .user-run { max-width: 100%; min-width: 0; }
  .head {
    display: flex;
    align-items: center;
    gap: var(--activity-gap);
    width: 100%;
    min-height: var(--control);
    height: auto;
    padding: var(--activity-padding);
    border-radius: var(--radius-sm);
    color: var(--color-muted-foreground);
    font-size: var(--text-sm);
    font-weight: 400;
    letter-spacing: normal;
    justify-content: flex-start;
  }
  .head:hover { background: var(--color-surface-2); color: var(--color-foreground); }
  .head:active { transform: none; background: var(--color-surface-3); }
  .glyph { display: inline-flex; flex: none; width: var(--activity-glyph); justify-content: center; color: var(--color-subtle); }
  .who { flex: none; }
  .command {
    flex: 0 1 auto;
    min-width: 0;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
    color: var(--color-foreground);
    font-size: var(--text-sm);
    text-align: left;
  }
  .took { flex: none; font-variant-numeric: tabular-nums; }
  /* A phone has no room for one line: the command wraps rather than hiding its end. */
  @media (max-width: 720px), (pointer: coarse) and (max-width: 960px) and (max-height: 500px) { .command { white-space: normal; overflow-wrap: anywhere; } }
  .ending { display: inline-flex; align-items: center; gap: 5px; flex: none; }
  .ending .dot { width: 6px; height: 6px; border-radius: 50%; background: currentColor; }
  .ending.failed { color: var(--color-danger); }
  .body { padding: 4px var(--activity-padding) 8px var(--activity-indent); display: flex; flex-direction: column; gap: 4px; }
  .omitted, .error { margin: 0; font-size: var(--text-sm); color: var(--color-muted-foreground); }
  .error { color: var(--color-danger); }
  pre {
    margin: 0;
    padding: 8px 10px;
    background: var(--color-surface-2);
    border: 1px solid var(--color-border);
    border-radius: var(--radius-sm);
    max-height: 320px;
    overflow-x: hidden;
    overflow-y: auto;
    white-space: pre-wrap;
    overflow-wrap: anywhere;
    font-size: var(--text-sm);
  }
</style>
