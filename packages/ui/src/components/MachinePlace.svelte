<script lang="ts">
  import { strings } from '../lib/strings';
  import type { HostMark } from '../lib/machine-host';
  import MachineIcon from './MachineIcon.svelte';

  /**
   * A machine named as a place wherever it stands beside a project or a thread (the palette, a phone's rows, an
   * Activity card's place line): its own icon, as every list draws it, then its name. Out of reach, its state follows
   * as a small mark of its own, never run into the name.
   */
  let { host }: { host: HostMark } = $props();
</script>

<span class="machine-place" class:offline={host.away} data-state={host.state} title={host.text}>
  <span class="on"><MachineIcon icon={host.icon} os={host.os} size={12} /><span class="ui-label">{host.label}</span></span>{#if host.away}<span class="away" data-testid="machine-away">{host.state === 'connecting' ? strings.connection.connecting : strings.connection.offline}</span>{/if}
</span>

<style>
  .machine-place { display: inline-flex; align-items: center; gap: 6px; min-width: 0; font-size: var(--text-xs); font-weight: 400; color: var(--color-subtle); white-space: nowrap; }
  .on { display: inline-flex; align-items: center; gap: 4px; min-width: 0; }
  .on > :global(svg) { flex: none; }
  .on > .ui-label { overflow: hidden; text-overflow: ellipsis; }
  /* Its state, a small mark beside the name in the readable secondary ink: the name stays the place. */
  .away { flex: none; padding: 1px 6px; border: 1px solid var(--color-edge); border-radius: var(--radius-sm); color: var(--color-muted-foreground); line-height: 1.3; }
</style>
