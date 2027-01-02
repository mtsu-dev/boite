<script lang="ts">
  import { LoaderCircle, SquareTerminal, X } from '@lucide/svelte';
  import { strings } from '../lib/strings';
  import type { PendingRun } from '../lib/composer-run.svelte';

  /**
   * Above the box: what a `!` will do while one is typed, and each command it
   * started that is still running, with a way to stop it. The output lands in
   * the conversation once the command ends. A paired device runs none, and
   * says so while one is typed rather than after the send.
   */
  let { command, owner, runs, onstop }: { command: boolean; owner: boolean; runs: PendingRun[]; onstop: (run: PendingRun) => void } = $props();
</script>

{#if command}
  <div class="intent" data-testid="composer-run-intent">
    <SquareTerminal size={13} />
    <span class="ui-label">{owner ? strings.terminal.run.intent : strings.terminal.run.ownerOnly}</span>
  </div>
{/if}
{#each runs as run (run.runId)}
  <div class="run" role="status" data-testid="composer-run">
    <LoaderCircle class="spinner" size={14} />
    <span class="label ui-label">{run.stopping ? strings.terminal.run.stopping : strings.terminal.run.running}</span>
    <code class="command" title={run.command}>{run.command}</code>
    <button type="button" class="ghost small icon" data-testid="composer-run-stop" disabled={run.stopping} title={strings.terminal.run.stop} aria-label={strings.terminal.run.stop} onclick={() => onstop(run)}><X size={13} /></button>
  </div>
{/each}

<style>
  .intent, .run {
    display: flex;
    align-items: center;
    gap: 8px;
    padding: 6px 6px 0 14px;
    font-size: var(--text-xs);
    min-width: 0;
  }
  .intent { color: var(--color-accent-text); }
  .intent span { flex: 1; min-width: 0; }
  .run { color: var(--color-muted-foreground); }
  .label { flex: none; }
  .command { flex: 1; min-width: 0; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; color: var(--color-foreground); }
  .run :global(.spinner) { flex: none; animation: spin 1s linear infinite var(--loops); }
  @media (prefers-reduced-motion: reduce) { .run :global(.spinner) { animation: none; } }
</style>
