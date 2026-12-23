<script lang="ts">
  import { Info } from '@lucide/svelte';
  import { fill, strings } from '../lib/strings';
  import { machineName, workspace, type Machine } from '../lib/workspace.svelte';

  /**
   * What the picked machine has to say above its settings page, under the header
   * whose scope line picks it: one that follows its group's default machine says so,
   * and each setting changed on it anyway carries a star (`SyncMark.svelte`).
   */
  let { machine }: { machine: Machine } = $props();
  let home = $derived(workspace.settingsSync.sourceName(machine));
  let connected = $derived(workspace.settingsSync.source(machine) !== undefined);
  /** The default machine itself, while others follow it. */
  let isHome = $derived(home === undefined && machine.store.group?.settingsHome === machine.store.group?.self && machine.store.group?.settingsHome !== undefined
    && (machine.store.group?.cores.length ?? 0) > 1);
</script>

<div class="machine-bar" data-testid="settings-machine-bar">
  {#if home !== undefined}
    <p class="info" role="note" data-testid="settings-follows">
      <Info size={15} aria-hidden="true" />
      <span>{fill(strings.machines.follows, { machine: machineName(machine), home })}{#if !connected}{' '}{fill(strings.machines.followsAway, { home })}{/if}</span>
    </p>
  {:else if isHome}
    <p class="info quiet" role="note" data-testid="settings-is-home">
      <Info size={15} aria-hidden="true" />
      <span>{fill(strings.machines.isHome, { machine: machineName(machine) })}</span>
    </p>
  {/if}
</div>

<style>
  .machine-bar {
    display: flex;
    flex-direction: column;
    align-items: flex-start;
    gap: 10px;
    max-width: var(--settings-width);
  }
  /* With no note it takes no room: Svelte's anchors keep it from matching `:empty`. */
  .machine-bar:not(:has(> *)) { display: none; }
  .info {
    display: flex;
    align-items: flex-start;
    gap: 10px;
    width: 100%;
    margin: 0;
    padding: 10px 14px;
    border: 1px solid var(--color-border);
    border-radius: var(--radius-md);
    background: var(--color-surface-2);
    color: var(--color-foreground);
    font-size: var(--text-sm);
    line-height: 1.5;
  }
  .info :global(svg) { flex: none; margin-top: 2px; color: var(--color-muted-foreground); }
  .info.quiet { border-color: var(--color-border); background: var(--color-surface); color: var(--color-muted-foreground); }
  .info.quiet :global(svg) { color: var(--color-muted-foreground); }
</style>
