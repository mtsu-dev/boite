<script lang="ts">
  import type { MemoryEvent } from '@boite/contracts';
  import { strings } from '../lib/strings';
  import { bytes } from '../lib/format';
  import { TriangleAlert } from '@lucide/svelte';
  import Notice from './Notice.svelte';

  /**
   * A memory stop or limit as one line of the thread: what was stopped, how
   * much, the limit it crossed, and the way to the memory settings. Several
   * stops list their processes behind the "i". In the notification corner
   * (MemoryCorner) it also puts itself away.
   */
  let { event, events = [event], onconfigure, ondismiss }: { event: MemoryEvent; events?: MemoryEvent[]; onconfigure?: () => void; ondismiss?: () => void } = $props();
  function describeNotice(notice: MemoryEvent): string {
    if (notice.kind === 'killed') return strings.resources.killReason[notice.reason](bytes(notice.limitBytes));
    if (notice.kind === 'throttled') return strings.resources.throttled(bytes(notice.limitBytes));
    if (notice.kind === 'thread-cap') return strings.resources.threadCap;
    if (notice.kind === 'budget') return strings.resources.budget;
    return strings.resources.states[notice.state];
  }
  const processOf = (stopped: MemoryEvent) => stopped.exe?.split(/[\\/]/).pop() ?? null;
  const reason = $derived(describeNotice(event));
  const killed = $derived(event.kind === 'killed');
  /** A plain first line says what happened to the user's work; the process and its size follow, quieter. */
  const title = $derived(!killed ? undefined : events.length > 1 ? strings.resources.killCount(events.length) : strings.resources.killTitle);
  /** One stop names its process and size, then the limit it crossed: why it happened is never hidden. */
  const what = $derived(!killed || events.length > 1 ? '' : [processOf(event), event.bytes !== undefined ? bytes(event.bytes) : null].filter(Boolean).join(', '));
  const detail = $derived(what ? `${what}. ${reason}` : reason);
  /** Several stops list each process and its size behind the "i". */
  const info = $derived(!killed || events.length === 1 ? undefined
    : events.map((stopped) => `${processOf(stopped) ?? strings.resources.unknown}${stopped.bytes !== undefined ? ` (${bytes(stopped.bytes)})` : ''}`).join(', '));
</script>

{#snippet actions()}
  <!-- The way to the memory settings: a small text button beside the words, in the row and in the corner card. -->
  {#if onconfigure}<button type="button" class="small configure" onclick={onconfigure}><span class="ui-label">{strings.resources.memorySettings}</span></button>{/if}
{/snippet}
<Notice icon={TriangleAlert} tone="caution" testid="memory-row" kind={event.kind} {title} {detail} {info} floating={!!ondismiss} actions={onconfigure ? actions : undefined} {ondismiss} dismissId="memory-row-dismiss" />
