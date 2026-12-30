<script lang="ts" module>
  import { markFeature } from '@boite/contracts';

  markFeature('boite-feature:work-details');
</script>

<script lang="ts">
  import { Check, Circle, CircleDot, ListTree } from '@lucide/svelte';
  import type { MessagePart, Thread } from '@boite/contracts';
  import type { Store } from '../lib/store.svelte';
  import { secondClock } from '../lib/clock.svelte';
  import { elapsed } from '../lib/format';
  import { fill, strings } from '../lib/strings';
  import ToolCard from './ToolCard.svelte';
  import WindowCaptureCard from './WindowCaptureCard.svelte';
  import ChatFile from './ChatFile.svelte';
  import GoneFile from './GoneFile.svelte';

  let { store, thread, close }: { store: Store; thread: Thread; close: () => void } = $props();

  const trace = $derived(store.owner && store.connection === 'ready');
  $effect(() => {
    if (trace && store.openThread?.id === thread.id) return store.watchTrace();
  });
  const process = $derived(trace ? store.trace.find(record => record.threadId === thread.id && record.exitedAt === null) : null);

  const tasks = $derived(thread.activity?.tasksDismissed ? [] : thread.activity?.tasks ?? []);
  const running = $derived(thread.background ?? []);
  // Only the loaded turn. A queued prompt may already follow the running turn.
  const turn = $derived(thread.progress?.turnId ?? thread.turns.findLast(t => t.status === 'running')?.id ??
    (thread.status === 'idle' || thread.status === 'error' ? thread.turns.at(-1)?.id : undefined));
  type Entry<T extends MessagePart['type']> = { messageId: string; index: number; part: Extract<MessagePart, { type: T }> };
  const { calls, files } = $derived.by(() => {
    const calls: Entry<'tool'>[] = [];
    const files: Entry<'file' | 'artifact' | 'window_capture'>[] = [];
    if (!turn) return { calls, files };
    for (const message of thread.messages) {
      if (message.role === 'user' || message.turnId !== turn) continue;
      message.parts.forEach((part, index) => {
        if (part.type === 'tool') calls.push({ messageId: message.id, index, part });
        if (part.type === 'file' || part.type === 'window_capture' || (part.type === 'artifact' && !part.windowCapture)) {
          files.push({ messageId: message.id, index, part });
        }
      });
    }
    return { calls: calls.reverse(), files: files.reverse() };
  });
  // Keep the oldest visible entry mounted when a new tool starts above it.
  const key = (entry: Entry<'tool'>) => entry.messageId + ':' + entry.index;
  let oldest = $state('');
  const shown = $derived(Math.max(6, calls.findIndex(entry => key(entry) === oldest) + 1));
  $effect.pre(() => {
    if (calls.length && shown === 6) oldest = key(calls[Math.min(6, calls.length) - 1]!);
  });
  function more() {
    oldest = key(calls[Math.min(shown + 6, calls.length) - 1]!);
  }
</script>

{#if tasks.length}
  <h3>{fill(strings.activity.taskCount, { done: String(tasks.filter(task => task.status === 'completed').length), total: String(tasks.length) })}</h3>
  {#each tasks as task (task.id)}
    <div class="task" class:current={task.status === 'in_progress'}>
      <span role="img" aria-label={strings.activity[task.status]} title={strings.activity[task.status]}>
        {#if task.status === 'completed'}<Check size={14} />{:else if task.status === 'in_progress'}<CircleDot size={14} />{:else}<Circle size={14} />{/if}
      </span>
      <span>{task.text}</span>
    </div>
  {/each}
{/if}
{#each running as task (task.id)}
  <div class="task">
    <CircleDot size={14} /><span>{task.description}</span>
    {#if store.connectionShown === 'ready'}<span class="time">{elapsed(secondClock.now - task.startedAt)}</span>{/if}
  </div>
{/each}
{#if files.length}
  <h3>{strings.thread.workResults}</h3>
  {#each files as { messageId, index, part } (messageId + ':' + index)}
    {#if part.type === 'window_capture'}
      <WindowCaptureCard {part} {store} threadId={thread.id} {messageId} />
    {:else if part.gone}
      <GoneFile name={part.name} mimeType={part.mimeType} />
    {:else}
      <ChatFile file={part} {store} threadId={thread.id} {messageId} partIndex={index} />
    {/if}
  {/each}
{/if}
{#if calls.length}
  <h3>{strings.thread.workLog}</h3>
  <div class="logs">
    {#each calls.slice(0, shown) as { messageId, index, part } (messageId + ':' + index)}
      <ToolCard name={part.name} input={part.input} inputText={part.inputText} output={part.output}
        outputDeferred={part.outputDeferred} inputDeferred={part.inputDeferred} documentsDeferred={part.documentsDeferred} gone={part.gone}
        acquireOutput={() => store.acquireToolOutput(thread.id, messageId, part.toolId)}
        status={part.status} exitCode={part.exitCode} documents={part.documents}
        startedAt={part.startedAt} finishedAt={part.finishedAt} background={running.some(task => task.toolId === part.toolId)}
        nested {store} threadId={thread.id} />
    {/each}
  </div>
  {#if calls.length > shown}
    <button class="ghost small" type="button" onclick={more}>{strings.thread.workMore}</button>
  {/if}
{/if}
{#if trace}
  <button type="button" class="ghost trace" data-testid="work-trace" onclick={() => { close(); store.panel.open('trace'); }}>
    <ListTree size={15} />{strings.thread.trace}
    {#if process}<span class="exe ui-label">{process.exe.split(/[\\/]/).at(-1)}</span>{/if}
    {#if thread.load}<span class="time">{strings.trace.active(thread.load.processes)}</span>{/if}
  </button>
{/if}

<style>
  h3 { margin: var(--space-3) 0 var(--space-1); font-size: var(--text-sm); font-weight: 600; }
  .task, .trace { display: flex; align-items: center; gap: var(--space-2); color: var(--color-muted-foreground); }
  .task { padding: var(--space-1) 0; }
  .logs :global(.took.settled) { opacity: 1; }
  .task :global(svg) { flex: none; }
  .current { color: var(--color-foreground); }
  .current :global(svg) { color: var(--color-accent); }
  .time { margin-left: auto; font-size: var(--text-xs); font-variant-numeric: tabular-nums; white-space: nowrap; }
  .exe { overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
  .trace { margin-top: var(--space-3); width: 100%; }
</style>
