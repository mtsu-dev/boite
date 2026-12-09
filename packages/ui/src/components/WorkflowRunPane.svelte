<script lang="ts">
  import Notice from './Notice.svelte';
  import { ArrowLeft, Pause, Play, RotateCcw, Square, Workflow, CircleAlert } from '@lucide/svelte';
  import type { WorkflowRun } from '@boite/contracts';
  import { confirm } from '../lib/confirm.svelte';
  import { fill, strings } from '../lib/strings';
  import type { Store } from '../lib/store.svelte';
  import { isLive, loopsOf, retryable, runProgress, workflowError, workflowTokenLabel } from '../lib/workflow-view';
  import Elapsed from './Elapsed.svelte';
  import WorkflowDetail from './WorkflowDetail.svelte';
  import WorkflowGraph from './WorkflowGraph.svelte';
  import StatusMark from './StatusMark.svelte';
  import { workflowTone } from '../lib/status-tone';

  /** One run inside the subagents surface: its graph, and one step's detail over it once picked. */
  let { store, run, onback }: { store: Store; run: WorkflowRun; onback: () => void } = $props();

  let selectedId = $state<string | null>(null);
  let node = $derived(run.nodes.find(entry => entry.id === selectedId) ?? null);
  let profiles = $derived(store.delegation?.config.profiles ?? []);
  let progress = $derived(runProgress(run));
  let tokens = $derived(workflowTokenLabel(run.nodes.flatMap(entry => entry.instances), run.usage, {
    measured: run.nodes.some(node => node.usage !== undefined),
    partial: run.nodes.some(node => node.usagePartial === true),
  }));

  // A reload hands a new object per run; only the id says it is another run.
  let runId = $derived(run.id);
  // Another run, another graph: a step picked in the last one means nothing here.
  $effect(() => {
    void runId;
    selectedId = null;
  });

  /**
   * A step run by one subagent opens its conversation in the chat; a step with
   * several items, one in a loop (its rounds, its condition), or none started,
   * opens its detail here.
   */
  function pick(id: string): void {
    const instances = run.nodes.find(entry => entry.id === id)?.instances ?? [];
    const looped = loopsOf(run).some(loop => loop.body.includes(id));
    const threadId = instances.length === 1 && !looped ? instances[0]!.threadId : null;
    if (threadId) void store.open(threadId);
    else selectedId = id;
  }

  async function stop(): Promise<void> {
    const ok = await confirm.ask({ title: fill(strings.workflow.stopTitle, { name: run.name }), body: strings.workflow.stopBody, confirmLabel: strings.workflow.stop, cancelLabel: strings.common.cancel, danger: true });
    if (ok) await store.controlWorkflow(run, 'stop');
  }
</script>

{#snippet retryAction()}
  <!-- The header's retry glyph, said in words where the failure is read. -->
  <button type="button" class="small" data-testid="workflow-error-retry" onclick={() => void store.controlWorkflow(run, 'retry')}><RotateCcw /><span class="ui-label">{strings.workflow.retry}</span></button>
{/snippet}

<section class="run" data-testid="workflow-run" data-run-id={run.id}>
  <header class="run-head">
    <button type="button" class="ghost small icon" aria-label={strings.delegation.backToTeam} title={strings.delegation.backToTeam} data-testid="workflow-run-back" onclick={onback}><ArrowLeft size={15} strokeWidth={1.75} /></button>
    <div class="title">
      <h2><Workflow size={15} strokeWidth={1.75} /><span class="ui-label">{run.name}</span></h2>
      <p class="meta" data-testid="workflow-meta">
        <StatusMark {...workflowTone(run.status, true)} />
        <span class="ui-label">{strings.workflow.status[run.status]}</span>
        <span class="ui-label">·</span><span class="ui-label">{fill(strings.workflow.steps, { done: String(progress.done), total: String(progress.total) })}</span>
        <span class="ui-label">·</span><Elapsed startedAt={run.createdAt} finishedAt={run.finishedAt} active={run.status === 'running'} />
        <span class="ui-label">·</span><span class="ui-label" title={strings.workflow.tokensHelp}>{tokens}</span>
      </p>
    </div>
    <div class="actions">
      <!-- Only the owner resumes, so only the owner is offered a pause: on a phone it would leave Stop alone. -->
      <!-- One button both ways: the pointer and the focus stay on it, so the label it shows is the action it now does. -->
      {#if (run.status === 'running' || run.status === 'paused') && store.owner}
        {@const pausing = run.status === 'running'}
        {@const label = pausing ? strings.workflow.pause : strings.workflow.resume}
        <button type="button" class="ghost small icon" aria-label={label} title={label} data-testid={pausing ? 'workflow-pause' : 'workflow-resume'} onclick={() => void store.controlWorkflow(run, pausing ? 'pause' : 'resume')}>{#if pausing}<Pause size={13} strokeWidth={1.75} />{:else}<Play size={13} strokeWidth={1.75} />{/if}</button>
      {/if}
      {#if retryable(run) && store.owner}
        <button type="button" class="ghost small icon" aria-label={strings.workflow.retry} title={strings.workflow.retry} data-testid="workflow-retry" onclick={() => void store.controlWorkflow(run, 'retry')}><RotateCcw size={13} strokeWidth={1.75} /></button>
      {/if}
      {#if isLive(run)}
        <button type="button" class="ghost small icon stop" aria-label={strings.workflow.stop} title={strings.workflow.stop} data-testid="workflow-stop" onclick={() => void stop()}><Square size={11} fill="currentColor" /></button>
      {/if}
    </div>
  </header>

  {#if run.error && run.status !== 'done'}<div class="run-notice"><Notice icon={CircleAlert} tone="danger" testid="workflow-error" detail={workflowError(run.error, run)} actions={retryable(run) && store.owner ? retryAction : undefined} /></div>{/if}
  {#if !run.delivered && run.deliveryError}<div class="run-notice"><Notice icon={CircleAlert} tone="danger" testid="workflow-delivery-error" detail={run.deliveryError} /></div>{/if}

  <div class="main">
    {#if node}
      <WorkflowDetail {store} {run} {node} {profiles} onback={() => (selectedId = null)} />
    {:else}
      <WorkflowGraph {store} {run} {profiles} {selectedId} onselect={pick} />
    {/if}
  </div>
</section>

<style>
  .run { flex: 1; min-height: 0; display: flex; flex-direction: column; overflow: hidden; }
  .run-head { flex: none; padding: 8px 10px; display: flex; align-items: center; gap: 8px; border-bottom: 1px solid var(--color-border); }
  .title { flex: 1; min-width: 0; }
  .title h2 { display: flex; align-items: center; gap: 6px; min-width: 0; margin: 0; font-size: var(--text-sm); }
  .title h2 span { overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
  .meta { margin: 3px 0 0; display: flex; flex-wrap: wrap; align-items: center; gap: 4px 5px; color: var(--color-muted-foreground); font-size: var(--text-xs); font-variant-numeric: tabular-nums; }
  .actions { flex: none; display: flex; align-items: center; gap: 4px; }
  .stop { color: var(--color-danger); }
  .run-notice { flex: none; margin: 10px 16px 0; }
  .main { flex: 1; min-height: 0; display: flex; flex-direction: column; overflow: hidden; }
  .main > :global(*) { flex: 1; }
</style>
