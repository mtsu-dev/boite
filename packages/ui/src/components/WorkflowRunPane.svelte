<script lang="ts">
  import Notice from './Notice.svelte';
  import { ArrowLeft, Pause, Play, RotateCcw, Square, Workflow, CircleAlert, CirclePause, StepForward } from '@lucide/svelte';
  import type { WorkflowRun } from '@boite/contracts';
  import { confirm } from '../lib/confirm.svelte';
  import { fill, strings } from '../lib/strings';
  import type { Store } from '../lib/store.svelte';
  import { clockTime, fullTime } from '../lib/format';
  import { heldSteps, isLive, retryable, runProgress, runTiming, stepsLabel, workflowError, workflowTokenLabel } from '../lib/workflow-view';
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
  let held = $derived(heldSteps(run));
  let timing = $derived(runTiming(run));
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

  /** A step opens its detail here first: what it was asked and what it answered, then a way into its conversation. */
  function pick(id: string): void {
    selectedId = id;
  }

  /** The Stop confirmation open for this run, answered Cancel once the run ends under it: there is nothing left to stop. */
  let asking = $state.raw<object | null>(null);
  $effect(() => {
    if (asking && !isLive(run) && confirm.current === asking) confirm.answer(false);
  });

  async function stop(event: MouseEvent): Promise<void> {
    // A click does not focus a button in WebKit: focused now, the dialog hands focus back here and not to the
    // composer, where the next Escape would stop the conversation's turn.
    (event.currentTarget as HTMLButtonElement).focus();
    const request = { title: fill(strings.workflow.stopTitle, { name: run.name }), body: strings.workflow.stopBody, confirmLabel: strings.workflow.stop, cancelLabel: strings.common.cancel, danger: true };
    const answer = confirm.ask(request);
    // The request as the store keeps it, which the effect above compares.
    const mine = confirm.current;
    asking = mine;
    const ok = await answer.finally(() => { if (asking === mine) asking = null; });
    if (ok && isLive(run)) await store.controlWorkflow(run, 'stop');
  }
</script>

{#snippet notices()}
  {#if run.error && run.status !== 'done'}<div class="run-notice"><Notice icon={CircleAlert} tone="danger" testid="workflow-error" detail={workflowError(run.error, run)} actions={retryable(run) && store.owner ? retryAction : undefined} /></div>{/if}
  <!-- As a retry, letting the steps after a checkpoint start spends budget: the owner's call, never a phone's. -->
  {#if held.length}<div class="run-notice"><Notice icon={CirclePause} testid="workflow-held" detail={fill(strings.workflow.heldNotice, { steps: held.map(entry => entry.title).join(', ') })} actions={store.owner ? continueAction : undefined} /></div>{/if}
  {#if !run.delivered && run.deliveryError}<div class="run-notice"><Notice icon={CircleAlert} tone="danger" testid="workflow-delivery-error" detail={run.deliveryError} /></div>{/if}
{/snippet}

{#snippet continueAction()}
  <button type="button" class="small" data-testid="workflow-continue" onclick={() => void store.controlWorkflow(run, 'continue')}><StepForward /><span class="ui-label">{strings.workflow.continue}</span></button>
{/snippet}

{#snippet retryAction()}
  <!-- The header's retry glyph, said in words where the failure is read. -->
  <button type="button" class="small" data-testid="workflow-error-retry" onclick={() => void store.controlWorkflow(run, 'retry')}><RotateCcw /><span class="ui-label">{strings.workflow.retry}</span></button>
{/snippet}

<section class="run" data-testid="workflow-run" data-run-id={run.id}>
  <header class="run-head">
    <button type="button" class="ghost small icon" aria-label={strings.delegation.backToTeam} title={strings.delegation.backToTeam} data-testid="workflow-run-back" onclick={onback}><ArrowLeft size={15} strokeWidth={1.75} /></button>
    <h2 class="title"><Workflow size={15} strokeWidth={1.75} /><span class="ui-label" dir="auto" title={run.name} data-testid="workflow-run-name">{run.name}</span></h2>
    <!-- Each fact carries the dot before it; a line that wraps starts past the clip, so no line opens on a dot. -->
    <div class="meta-clip">
      <p class="meta" data-testid="workflow-meta">
        <span class="fact lead"><StatusMark {...workflowTone(run.status, true)} /><span class="ui-label">{strings.workflow.status[run.status]}</span></span>
        <span class="fact"><span class="dot" aria-hidden="true">·</span><span class="ui-label">{stepsLabel(progress)}</span></span>
        {#if timing.startedAt !== null}<span class="fact"><span class="dot" aria-hidden="true">·</span><Elapsed startedAt={timing.startedAt} finishedAt={timing.finishedAt} active={timing.active} /></span>{/if}
        <span class="fact"><span class="dot" aria-hidden="true">·</span><span class="ui-label" title={strings.workflow.tokensHelp}>{tokens}</span></span>
        <!-- Runs of one plan share a name: the start and the run id tell them apart, in plain text a phone reaches too. -->
        <span class="fact"><span class="dot" aria-hidden="true">·</span><span class="ui-label" title={fullTime(run.createdAt)} data-testid="workflow-started">{fill(strings.workflow.started, { time: clockTime(run.createdAt) })}</span></span>
        <span class="fact id"><span class="dot" aria-hidden="true">·</span><span class="ui-label run-id" data-testid="workflow-run-id">{run.id}</span></span>
      </p>
    </div>
    <div class="actions">
      <!-- Only the owner resumes, so only the owner is offered a pause: on a phone it would leave Stop alone. -->
      <!-- One button both ways: the pointer and the focus stay on it, so the label it shows is the action it now does. -->
      {#if (run.status === 'running' || run.status === 'paused') && store.owner}
        {@const pausing = run.status === 'running'}
        {@const label = pausing ? strings.workflow.pause : strings.workflow.resume}
        <!-- Named in words, not by a tooltip: a phone shows none, and a tooltip shown before the swap kept the old action. -->
        <button type="button" class="quiet small control" data-testid={pausing ? 'workflow-pause' : 'workflow-resume'} onclick={() => void store.controlWorkflow(run, pausing ? 'pause' : 'resume')}>{#if pausing}<Pause size={13} strokeWidth={1.75} />{:else}<Play size={13} strokeWidth={1.75} />{/if}<span class="ui-label">{label}</span></button>
      {/if}
      {#if retryable(run) && store.owner}
        <button type="button" class="ghost small icon" aria-label={strings.workflow.retry} title={strings.workflow.retry} data-testid="workflow-retry" onclick={() => void store.controlWorkflow(run, 'retry')}><RotateCcw size={13} strokeWidth={1.75} /></button>
      {/if}
      {#if isLive(run)}
        <button type="button" class="quiet small control stop" data-testid="workflow-stop" onclick={(event) => void stop(event)}><Square size={11} fill="currentColor" /><span class="ui-label">{strings.workflow.stop}</span></button>
      {/if}
    </div>
  </header>

  <!-- Over a step's detail the notices stay above it; in the graph they scroll with the cards, which they would cut on a short window. -->
  {#if node}<div class="over-detail">{@render notices()}</div>{/if}
  <div class="main">
    {#if node}
      <WorkflowDetail {store} {run} {node} {profiles} onback={() => (selectedId = null)} />
    {:else}
      <WorkflowGraph {store} {run} {profiles} {selectedId} onselect={pick} top={notices} />
    {/if}
  </div>
</section>

<style>
  .run { flex: 1; min-height: 0; display: flex; flex-direction: column; overflow: hidden; }
  /* The name and the actions share the first line; the facts get the full width under them, clear of the buttons. */
  .run-head { flex: none; padding: 10px 12px 11px; display: grid; grid-template-columns: auto minmax(0, 1fr) auto; align-items: center; gap: 4px 8px; border-bottom: 1px solid var(--color-border); }
  .title { grid-column: 2; display: flex; align-items: center; gap: 6px; min-width: 0; margin: 0; font-size: var(--text-sm); }
  .title span { overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
  .meta-clip { grid-column: 2 / -1; min-width: 0; overflow-x: clip; }
  .meta { --dot: 13px; margin: 0 0 0 calc(-1 * var(--dot)); display: flex; flex-wrap: wrap; align-items: center; row-gap: 5px; color: var(--color-muted-foreground); font-size: var(--text-xs); font-variant-numeric: tabular-nums; }
  .fact { display: inline-flex; align-items: center; min-width: 0; white-space: nowrap; }
  .fact.lead { margin-inline-start: var(--dot); gap: 5px; }
  .fact.id { white-space: normal; }
  .dot { flex: none; width: var(--dot); text-align: center; }
  .actions { flex: none; display: flex; align-items: center; gap: 4px; }
  .control { gap: 5px; }
  .stop { color: var(--color-danger); }
  .run-id { font-family: var(--font-mono); user-select: all; overflow-wrap: anywhere; }
  .actions { grid-column: 3; grid-row: 1; }
  /* Over a step's detail, a gap keeps the notice off the detail's own header. */
  .run-notice { flex: none; margin: 12px 16px 0; }
  .over-detail { flex: none; }
  .over-detail:has(.run-notice) { padding-bottom: 12px; }
  .main .run-notice { margin: 0 0 12px; }
  .main { flex: 1; min-height: 0; display: flex; flex-direction: column; overflow: hidden; }
  .main > :global(*) { flex: 1; }
</style>
