<script lang="ts">
  import { ArrowLeft, MessageSquare, Play, RotateCcw, SkipForward } from '@lucide/svelte';
  import { SKIPPED_ON_REQUEST, type DelegationProfile, type WorkflowNode, type WorkflowRun } from '@boite/contracts';
  import { fill, strings } from '../lib/strings';
  import type { Store } from '../lib/store.svelte';
  import { conditionLabel, heldSteps, loopsOf, shown, skippable, stepTitle, workflowError } from '../lib/workflow-view';
  import WorkflowExecutionRow from './WorkflowExecutionRow.svelte';
  import { tick } from 'svelte';

  /** One step: where it sits in the plan, its executions, what the one picked was asked and answered, and a way into its chat. */
  let { store, run, node, profiles, onback }: { store: Store; run: WorkflowRun; node: WorkflowNode; profiles: DelegationProfile[]; onback: () => void } = $props();

  let picked = $state<string | null>(null);
  let instancesList = $state<HTMLElement>();

  /** The executions are one listbox: the arrows, Home and End pick and follow, Escape goes back as the arrow does. */
  function instanceKey(event: KeyboardEvent): void {
    if (event.ctrlKey || event.metaKey || event.altKey) return;
    if (event.key === 'Escape') { event.preventDefault(); event.stopPropagation(); onback(); return; }
    const at = executions.findIndex(entry => entry.id === chosen?.id), last = executions.length - 1;
    const next = event.key === 'ArrowDown' || event.key === 'ArrowRight' ? Math.min(at + 1, last)
      : event.key === 'ArrowUp' || event.key === 'ArrowLeft' ? Math.max(at - 1, 0)
      : event.key === 'Home' ? 0 : event.key === 'End' ? last : -1;
    if (next < 0) return;
    event.preventDefault();
    picked = executions[next]!.id;
    void tick().then(() => instancesList?.querySelectorAll<HTMLElement>('[role=option]')[next]?.focus());
  }
  let step = $derived(run.plan.steps.find(entry => entry.id === node.id));
  let loop = $derived(loopsOf(run).find(entry => entry.body.includes(node.id)));
  const titleOf = (id: string) => {
    const step = run.nodes.find(n => n.id === id);
    return step ? stepTitle(step) : id;
  };
  /**
   * Every execution the step keeps: in a loop past its first round, the last round's beside this one's, each with its
   * round, so the earlier output stays readable here. A key repeats across rounds; `id` is unique.
   */
  let executions = $derived.by(() => {
    const round = node.round ?? 1;
    const earlier = loop ? (node.previous ?? []).map(inst => ({ id: `${round - 1}:${inst.key}`, inst, round: round - 1 })) : [];
    return [...node.instances.map(inst => ({ id: `${round}:${inst.key}`, inst, round })), ...earlier];
  });
  /** The execution shown: the one picked, else the first still running or failed, else the first. */
  let chosen = $derived(
    executions.find(entry => entry.id === picked)
    ?? executions.find(entry => entry.inst.status === 'running' || entry.inst.status === 'failed')
    ?? executions[0]
    ?? null
  );
  let instance = $derived(chosen?.inst ?? null);
  /** An execution of a stopped step that never started reads as not started, without the run's stop as its error. */
  let neverRan = $derived(node.status === 'stopped' && (chosen?.inst.startedAt ?? null) === null);
  /** A checkpoint that ended and holds the steps after it: the owner lets them start. */
  let canContinue = $derived(store.owner && heldSteps(run).includes(node));
  /** Skipping a checkpoint releases the steps after it, just like Continue. */
  let canSkip = $derived((!step?.checkpoint || store.owner) && skippable(run, node));
  let skippedOnRequest = $derived(node.status === 'skipped' && node.error === SKIPPED_ON_REQUEST);
  let canRetry = $derived(store.owner && run.status !== 'done' && (node.status === 'failed' || node.status === 'stopped' || node.instances.some(inst => inst.status === 'failed' || inst.status === 'stopped')));

  // Keyed on the id: a reload hands a new node object for the same step.
  let nodeId = $derived(node.id);
  $effect(() => {
    void nodeId;
    picked = null;
  });

</script>

<article class="detail" data-testid="workflow-detail" data-node-id={node.id}>
  <header>
    <button type="button" class="ghost small icon" aria-label={strings.workflow.back} title={strings.workflow.back} data-testid="workflow-back" onclick={onback}><ArrowLeft size={15} strokeWidth={1.75} /></button>
    <div class="title" title={node.id}>
      <WorkflowExecutionRow {store} {node} {profiles} {step} compact held={heldSteps(run).includes(node)} showOutcome />
    </div>
    {#if canContinue}
      <button type="button" class="quiet small" data-testid="workflow-continue-step" onclick={() => void store.controlWorkflow(run, 'continue', node.id)}><Play size={13} strokeWidth={1.75} /><span class="ui-label">{strings.workflow.continue}</span></button>
    {/if}
    {#if canSkip}
      <button type="button" class="quiet small" data-testid="workflow-skip-step" onclick={() => void store.controlWorkflow(run, 'skip', node.id)}><SkipForward size={13} strokeWidth={1.75} /><span class="ui-label">{strings.workflow.skip}</span></button>
    {/if}
    {#if canRetry}
      <button type="button" class="quiet small" data-testid="workflow-retry-step" onclick={() => void store.controlWorkflow(run, 'retry', node.id)}><RotateCcw size={13} strokeWidth={1.75} /><span class="ui-label">{strings.workflow.retry}</span></button>
    {/if}
  </header>

  <div class="body">
    {#if node.after.length || step?.forEach || step?.when || step?.checkpoint || loop}
      <ul class="facts">
        {#if node.after.length}<li>{fill(strings.workflow.after, { steps: node.after.map(titleOf).join(', ') })}</li>{/if}
        {#if step?.forEach}<li>{fill(strings.workflow.forEach, { path: step.forEach })}</li>{/if}
        {#if step?.checkpoint}<li data-testid="workflow-detail-checkpoint">{strings.workflow.checkpoint}</li>{/if}
        {#if step?.when}<li>{fill(strings.workflow.condition, { condition: conditionLabel(step.when) })}</li>{/if}
        {#if loop?.to === node.id}<li>{fill(strings.workflow.loop, { step: titleOf(loop.from), condition: conditionLabel(loop.until), max: String(loop.max) })}</li>
        {:else if loop}<li>{fill(strings.workflow.inLoop, { step: titleOf(loop.to) })}</li>{/if}
        {#if loop && (node.round ?? 1) > 1}<li data-testid="workflow-detail-round">{fill(strings.workflow.round, { round: String(node.round), max: String(loop.max) })}</li>{/if}
      </ul>
    {/if}
    {#if node.error && !neverRan && !skippedOnRequest}<p class="error" role="alert">{workflowError(node.error, run, node)}</p>{/if}

    {#if executions.length > 1}
      <p class="section-label">{strings.workflow.items}</p>
      <div class="instances" role="listbox" tabindex="-1" aria-label={strings.workflow.items} bind:this={instancesList} onkeydown={instanceKey}>
        {#each executions as entry (entry.id)}
          <button type="button" class="instance" class:chosen={entry.id === chosen?.id} role="option" aria-selected={entry.id === chosen?.id} tabindex={entry.id === chosen?.id ? 0 : -1} data-testid="workflow-instance" data-round={entry.round} onclick={() => (picked = entry.id)}>
            {#if loop}<span class="round ui-label">{fill(strings.workflow.round, { round: String(entry.round), max: String(loop.max) })}</span>{/if}
            <WorkflowExecutionRow {store} {node} {profiles} {step} instance={entry.inst} />
          </button>
        {/each}
      </div>
    {/if}

    {#if node.status === 'skipped'}
      <p class="muted" data-testid="workflow-skipped">{skippedOnRequest ? strings.workflow.errors.skippedOnRequest : strings.workflow.skipped}</p>
    {:else if !instance || neverRan}
      <p class="muted">{strings.workflow.notStarted}</p>
      {#if step}<p class="section-label">{strings.workflow.task}</p><pre class="well">{step.task}</pre>{/if}
    {:else}
      {#if instance.error && instance.error !== node.error}<p class="error" role="alert">{workflowError(instance.error, run, node)}</p>{/if}
      {#if instance.task ?? step?.task}<p class="section-label">{strings.workflow.task}</p><pre class="well" data-testid="workflow-task">{instance.task ?? step?.task}</pre>{/if}
      {#if instance.output !== null && instance.output !== undefined}
        <p class="section-label">{strings.workflow.output}</p>
        <pre class="well mono" data-testid="workflow-output">{shown(instance.output)}</pre>
      {:else if instance.result}
        <p class="section-label">{strings.workflow.result}</p>
        <pre class="well" data-testid="workflow-result">{instance.result}</pre>
      {/if}
      {#if instance.threadId}
        <button type="button" class="quiet open" data-testid="workflow-open-thread" data-preload-thread={instance.threadId} onclick={() => void store.open(instance.threadId!)}><MessageSquare size={14} strokeWidth={1.75} /><span class="ui-label">{strings.workflow.openThread}</span></button>
      {:else}
        <p class="muted">{strings.workflow.notStarted}</p>
      {/if}
    {/if}
  </div>
</article>

<style>
  .detail { min-height: 0; display: flex; flex-direction: column; }
  header { flex: none; min-height: 52px; padding: 10px 12px 10px 10px; display: flex; align-items: center; gap: 8px; border-bottom: 1px solid var(--color-border); }
  .title { flex: 1; min-width: 0; }
  .body { flex: 1; min-height: 0; padding: 14px 16px 20px; display: flex; flex-direction: column; gap: 10px; overflow-x: hidden; overflow-y: auto; }
  .facts { margin: 0; padding: 0; list-style: none; display: grid; gap: 5px; color: var(--color-muted-foreground); font-size: var(--text-sm); }
  .facts li { overflow-wrap: anywhere; }
  .section-label { margin: 6px 0 0; }
  .instances { display: grid; gap: 2px; }
  .instance { width: 100%; height: auto; min-height: var(--row); padding: 8px; border-radius: var(--radius-sm); background: transparent; color: var(--color-foreground); font-weight: 400; text-align: left; }
  .instance:hover, .instance:focus-visible { background: var(--color-hover); }
  .instance.chosen { background: var(--color-active); }
  .round { display: block; flex: none; color: var(--color-muted-foreground); font-size: var(--text-xs); }
  .well { margin: 0; max-height: 220px; padding: 10px 12px; overflow-x: hidden; overflow-y: auto; border-radius: var(--radius-lg); background: var(--color-surface-2); white-space: pre-wrap; overflow-wrap: anywhere; font-family: inherit; font-size: var(--text-sm); }
  .well.mono { font-family: var(--font-mono); font-size: 13px; }
  .open { align-self: flex-start; margin-top: 6px; gap: 6px; }
  .muted { margin: 0; color: var(--color-muted-foreground); font-size: var(--text-sm); }
  .error { margin: 0; }
</style>
