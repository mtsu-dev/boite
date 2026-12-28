<script lang="ts">
  import { untrack } from 'svelte';
  import { ChevronDown, UsersRound, Workflow } from '@lucide/svelte';
  import { confirm } from '../lib/confirm.svelte';
  import { fill, strings } from '../lib/strings';
  import type { Store } from '../lib/store.svelte';
  import Elapsed from './Elapsed.svelte';
  import ProviderLogo from './ProviderLogo.svelte';
  import Spinner from './Spinner.svelte';
  import { agentModel, agentProgress, askingAgents } from '../lib/delegation-progress';
  import { machineAway } from '../lib/machine-away';
  import { inStrip } from '../lib/one-status';
  import { openAgent } from '../lib/open-agent';
  import { wordFit } from '../lib/word-fit';
  import { isLive, runProgress, stepsLabel, workflowSteps } from '../lib/workflow-view';

  let { store, threadId, turn = false, open = false, ontoggle }: {
    store: Store;
    threadId: string;
    /** The line also stops the turn, and shows with nothing sent ("Working"): a question holds the field's button. */
    turn?: boolean;
    /** Unfolded: one row per run under the line (`ComposerFoot`). */
    open?: boolean;
    ontoggle?: () => void;
  } = $props();
  /**
   * The strip's line above the composer while this thread waits on work it
   * sent (`ComposerFoot`): one framed pill, a spinner, one mark for each
   * provider at work (the names in its tooltip), "Waiting on 4 subagents", or
   * the name of the only one, how long the oldest has run, a shortcut to the
   * Subagents tab and a Stop that names what it stops. The same on a desktop
   * and a phone. A tap unfolds one row per run, with its mark, title, model,
   * effort and time, a workflow's steps under its own row. The number is the
   * badge's (`workingChildren`): a workflow's steps count, the workflow does
   * not. A persistent agent's memory pass is the core's upkeep, not work it sent.
   */
  // The team and the runs are the root conversation's: a subagent's own line counts only the ones it sent, never itself, its siblings or the root's runs.
  let root = $derived((store.delegation?.rootThreadId ?? threadId) === threadId);
  let active = $derived((store.delegation?.agents ?? []).filter(agent => inStrip(store, agent) && (root || agent.thread.parentThreadId === threadId)));
  // A provider's own subagents and a command's agents: they are waited on too.
  let native = $derived(root ? (store.delegation?.nativeAgents ?? []).filter(agent => agent.status === 'running') : []);
  /** The steps at work of each workflow, by run: subagents like the others, which the core leaves out of the team's list. */
  let steps = $derived(new Map(store.workflowsOf(threadId).filter(run => run.rootThreadId === threadId).map(run => [run.id, workflowSteps(store, run)])));
  /** The running workflows, and one paused or ended whose step still works: that step is waited on too. */
  let runs = $derived(store.workflowsOf(threadId).filter(run => run.rootThreadId === threadId && (run.status === 'running' || !!steps.get(run.id)?.length)));
  let live = $derived(runs.filter(isLive));

  // Once this conversation is the open one, and again when the machine is back; the full
  // conversation replacing the row a click drew is no reason to ask.
  // `threadId` is read through the parent's conversation object: the derived compares the id alone.
  let id = $derived(threadId);
  let opened = $derived(store.openThread?.id === id);
  let opening = $derived(store.loadingThreadId === id);
  $effect(() => {
    const target = id;
    if (!opened || opening || store.connection !== 'ready') return;
    untrack(() => {
      void store.loadDelegation(target, { join: true });
      void store.loadWorkflows(target, { join: true });
    });
  });

  let agents = $derived(active.length + native.length + [...steps.values()].reduce((sum, of) => sum + of.length, 0));
  let count = $derived(agents + runs.length);
  // A provider's own subagent runs on the thread's provider; a workflow has no model of its own (`provider: null`, its glyph).
  let own = $derived(store.rowOf(threadId)?.providerId ?? store.openThread?.providerId ?? null);
  /** A child waiting on the user stands out in its row, as on the chat's card and in the panel, and comes first. */
  let asking = $derived(askingAgents(store, active));
  type Item = { id: string; name: string; provider: string | null; model: string | null; effort: string | null; asking: boolean; since: number; open: (() => void) | null; state?: string; run?: boolean; of?: string };
  const first = (a: Item, b: Item): number => Number(b.asking) - Number(a.asking);
  /** Each workflow with its steps under it, then the loose ones: each once, the way to its own view when it has one. */
  let items = $derived<Item[]>([
    ...runs.flatMap((run): Item[] => [
      { id: run.id, name: run.name, provider: null, model: null, effort: null, asking: false, since: run.createdAt, run: true, state: stepsLabel(runProgress(run)), open: () => { store.panel.openWorkflow(run.id); } },
      ...(steps.get(run.id) ?? []).map((step): Item => ({ ...step, of: run.name, open: () => { store.panel.openWorkflow(run.id); } })).sort(first)
    ]),
    ...active.map((agent): Item => {
      const { thread } = agent, progress = agentProgress(agent);
      return {
        id: thread.id, name: thread.title, ...agentModel(store, agent), asking: asking.has(thread.id),
        since: progress.startedAt, state: progress.status === 'background' ? strings.delegation.waitingStatus : undefined,
        open: () => openAgent(store, agent)
      };
    }).sort(first),
    ...native.map((agent): Item => ({ id: agent.id, name: agent.name ?? agent.task ?? agent.id, provider: own, model: agent.model ?? null, effort: agent.effort ?? null, asking: false, since: agent.startedAt, open: null }))
  ]);
  /** Those the words count: every subagent, or the workflows that have none at work yet. */
  let counted = $derived(items.filter(item => !agents || !item.run));
  let names = $derived(counted.map(item => item.name).join(', '));
  let working = $derived(count === 0 ? strings.chat.working : counted.length === 1 ? counted[0]!.of ?? counted[0]!.name
    : fill(agents ? strings.delegation.waiting : strings.delegation.waitingWorkflows, { count: String(counted.length) }));
  /** One mark for each provider: four marks of the same one say no more than the number beside them. */
  let marks = $derived([...new Set(counted.map(item => item.provider))]);
  let since = $derived(items.length ? Math.min(...items.map(item => item.since)) : null);

  // A provider's subagent ends with the turn that runs it; a command's agent follows its own process, which Stop never kills.
  let inTurn = $derived((turn || native.some(agent => agent.source !== 'process')) && store.openThread?.id === threadId);
  /** The machine is out of reach: the line is what it last ran, still, and nothing here can stop it. */
  let away = $derived(machineAway(store));
  let stoppable = $derived(!away && (active.length + live.length > 0 || inTurn));
  /** Stop's words say its reach, its tooltip the rest: the turn alone, the turn and what it waits on, or only the work it sent. */
  let stopKey = $derived<'stopAgent' | 'stopAll' | 'stopSent' | 'stopSubagents' | 'stopWorkflows'>(inTurn ? (count ? 'stopAll' : 'stopAgent')
    : active.length && live.length ? 'stopSent' : active.length ? 'stopSubagents' : 'stopWorkflows');

  let drawn = $derived(count > 0 || (turn && !away));
  /** Something to unfold: the runs one per row. */
  let foldable = $derived(!!ontoggle && count > 0);

  /** Stops what the line waits on: the subagents this thread sent, its running workflows, and the turn that runs a provider's own. */
  let stopping = $state(false);
  async function stop(event: MouseEvent): Promise<void> {
    if (stopping) return;
    // A run's Stop asks first in its header: stopping every run from here is no easier. Focused first, the button gets
    // the focus back when the dialog closes (a click does not focus it in WebKit), not the composer and its Escape.
    if (live.length) {
      (event.currentTarget as HTMLButtonElement).focus();
      const title = live.length === 1 ? fill(strings.workflow.stopTitle, { name: live[0]!.name }) : fill(strings.workflow.stopTitleMany, { count: String(live.length) });
      if (!await confirm.ask({ title, body: strings.workflow.stopBody, confirmLabel: strings.composer[stopKey], cancelLabel: strings.common.cancel, danger: true })) return;
    }
    stopping = true;
    try {
      await Promise.all([
        ...(root ? (active.length ? [store.stopDelegatedAgent()] : []) : active.map(agent => store.stopDelegatedAgent(agent.thread.id))),
        ...live.map(run => store.controlWorkflow(run, 'stop')),
        ...(inTurn ? [store.stop()] : [])
      ]);
    } finally { stopping = false; }
  }
</script>

{#snippet words()}
  <span class="spin"><Spinner size={12} stale={away} /></span>
  {#if !open && marks.length}
    <span class="marks" data-testid="agent-dock-names" title={names}>{#each marks as provider (provider)}<span class="logo" data-testid="agent-dock-mark" aria-hidden="true">{#if provider}<ProviderLogo providerId={provider} size={13} />{:else}<Workflow size={12} strokeWidth={1.75} />{/if}</span>{/each}{#if counted.length > 1}<span class="visually-hidden">{names}</span>{/if}</span>
  {/if}
  <span class="label ui-label" data-testid="agent-dock-label" use:wordFit={working}></span>
  {#if !open && counted.some(item => item.asking)}<span class="asking" data-testid="agent-dock-asks" role="img" aria-label={strings.delegation.rowState.asking} title={strings.delegation.rowState.asking}></span>{/if}
  {#if since !== null && !away}<span class="since" aria-hidden="true">·</span><span class="since"><Elapsed startedAt={since} finishedAt={null} active /></span>{/if}
{/snippet}

{#snippet runRow(item: (typeof items)[number])}
  <span class="logo" aria-hidden="true">{#if item.provider}<ProviderLogo providerId={item.provider} size={13} />{:else}<Workflow size={12} strokeWidth={1.75} />{/if}</span>
  <span class="details">
    <span class="words" data-text={item.name} use:wordFit={item.name}></span>
    {#if item.state}<span class="model ui-label" data-testid="agent-dock-state">{item.state}</span>{/if}
    {#if item.model}<span class="model ui-label" data-testid="agent-dock-model">{item.model}</span>{/if}
    {#if item.effort}<span class="effort ui-label" data-testid="agent-dock-effort" title={fill(strings.delegation.effortTitle, { level: item.effort })}>{item.effort}</span>{/if}
  </span>
  {#if item.asking}<span class="asking" data-testid="agent-dock-asking" role="img" aria-label={strings.delegation.rowState.asking} title={strings.delegation.rowState.asking}></span>{/if}
  <span class="since"><Elapsed startedAt={item.since} finishedAt={null} active={!away} /></span>
{/snippet}

{#if drawn}
  <!-- Over the line, never under it: the line stays where it was clicked, so a second click folds it rather than opening the row that took its place. -->
  {#if open && items.length}
    <ul class="runs" data-testid="agent-dock-rows">
      {#each items as item (item.id)}
        <li class="foot-row run" class:step={item.of}>
          {#if item.open}
            <button type="button" class="ghost open" data-testid="agent-dock-row" title={item.name} onclick={item.open}>{@render runRow(item)}</button>
          {:else}<span class="open" data-testid="agent-dock-row" title={item.name}>{@render runRow(item)}</span>{/if}
        </li>
      {/each}
    </ul>
  {/if}
  <div class="foot-row waiting" data-testid="agent-dock" data-count={agents} data-runs={runs.length} role="status">
    {#if foldable}
      <button type="button" class="ghost pill fold" data-testid="composer-foot-fold" aria-expanded={open} title={`${working} · ${open ? strings.composer.stripClose : strings.composer.stripOpen}`} onclick={ontoggle}>
        {@render words()}
        <ChevronDown size={14} class={open ? 'chevron' : 'chevron turned'} aria-hidden="true" />
      </button>
    {:else}
      <span class="pill" class:bare={count === 0} title={working}>{@render words()}</span>
    {/if}
    <div class="actions">
      {#if count > 0}
        <button type="button" class="small ghost view" data-testid="agent-dock-panel" aria-label={strings.delegation.showTeam} title={strings.delegation.showTeam} onclick={() => store.showTeam()}>
          <UsersRound size={16} strokeWidth={1.75} aria-hidden="true" /><span class="ui-label">{strings.delegation.showTeam}</span>
        </button>
      {/if}
      {#if stoppable}
        <button type="button" class="small ghost stop" data-testid="agent-dock-stop" title={strings.composer[`${stopKey}Hint`]} disabled={stopping} onclick={(event) => void stop(event)}>
          <span class="stop-mark" aria-hidden="true"></span><span class="ui-label">{strings.composer[stopKey]}</span>
        </button>
      {/if}
    </div>
  </div>
{/if}

<style>
  /* The line stands a little taller than the strip's other rows: it holds a framed pill. On the chat card's
     ground, its rows too, so a transcript line under a short pane never shows through them. Its width hides View's words first (below). */
  div.foot-row.waiting { container: dock / inline-size; height: auto; min-height: calc(var(--foot-row) + 8px); padding-left: 0; background: var(--color-background); color: var(--color-muted-foreground); }
  /* The pill: one framed button on the page's ground, the line's words in the foreground ink, small. */
  .pill { display: inline-flex; align-items: center; gap: 7px; flex: 0 1 auto; min-width: 0; height: var(--control); padding: 0 10px; border: 1px solid var(--color-border); border-radius: var(--radius-lg); background: var(--color-surface); color: var(--color-foreground); font: inherit; font-size: var(--text-sm); text-align: left; }
  button.pill { justify-content: flex-start; transition: background var(--motion-duration) var(--motion-curve), border-color var(--motion-duration) var(--motion-curve); }
  @media (hover: hover) { button.pill:hover { border-color: var(--color-edge); background: var(--color-surface-2); } }
  /* A turn alone ("Working"): nothing to open, so no frame. */
  .pill.bare { padding: 0 2px 0 14px; border-color: transparent; background: none; color: inherit; }
  .spin { display: inline-flex; align-items: center; justify-content: center; flex: none; width: 14px; }
  /* Each subagent's model mark, ringed in the pill's ground so the next one reads apart. */
  .marks { display: inline-flex; align-items: center; flex: none; }
  .logo { display: inline-flex; align-items: center; justify-content: center; flex: none; width: 20px; height: 20px; border-radius: var(--radius-full); background: var(--color-surface-3); box-shadow: 0 0 0 1.5px var(--color-surface); color: var(--color-muted-foreground); }
  .marks .logo + .logo { margin-left: -5px; }
  /* Stop always fits: on a narrow row the label gives way first, cut between words on the line it stood on
     (lib/word-fit.ts keeps its whole text in the box). A block: a flex box takes no `text-box`, and its cut stood 5 px too high. */
  .label { display: block; flex: 0 1 auto; min-width: 0; overflow: hidden; white-space: nowrap; font-weight: 500; }
  .since { flex: none; color: var(--color-subtle); font-variant-numeric: tabular-nums; }
  .actions { display: flex; flex: none; align-items: center; gap: 4px; margin-inline-start: auto; }
  .stop, .view { flex: none; gap: 5px; }
  /* A narrow desktop line keeps its count's words before View's: the icon stays, named by its tooltip. A phone wraps the actions onto a line of their own instead. */
  @media (min-width: 961px), (min-width: 721px) and (min-height: 501px), (min-width: 721px) and (pointer: fine) { @container dock (max-width: 520px) { .view .ui-label { display: none; } } }
  /* French says all three in 700 px (html[lang], lib/strings.ts). */
  @media (min-width: 961px), (min-width: 721px) and (min-height: 501px), (min-width: 721px) and (pointer: fine) { @container dock (max-width: 700px) { :global(html:lang(fr)) .view .ui-label { display: none; } } }
  /* On a phone's line of their own the two do not fit the narrowest screens in French: View gives up its words there too. */
  @container dock (max-width: 330px) { :global(html:lang(fr)) .view .ui-label { display: none; } }
  /* The time gives way before the count is cut: it is on each row once unfolded. */
  @container dock (max-width: 500px) { .pill > .since { display: none; } }
  @container dock (max-width: 600px) { :global(html:lang(fr)) .pill > .since { display: none; } }
  .pill > :global(svg.chevron) { flex: none; color: var(--color-subtle); transition: transform var(--motion-duration) var(--motion-curve); }
  .pill > :global(svg.turned) { transform: rotate(180deg); }
  @media (prefers-reduced-motion: reduce) { button.pill, .pill > :global(svg.chevron) { transition: none; } }
  /* A media stop, the square in a ring, drawn here: a bare square reads as a checkbox, and an icon would weigh on the first load. */
  .stop-mark { position: relative; flex: none; width: 14px; height: 14px; border: 1.5px solid currentColor; border-radius: var(--radius-full); }
  .stop-mark::after { content: ''; position: absolute; inset: 3px; background: currentColor; }
  /* One row per run over the pill. Four and a half rows at most, or a quarter of the chat card on a short
     window, so the message box stays in view; the half row says the list scrolls. */
  .runs { display: flex; flex-direction: column; max-height: min(calc(var(--control) * 4.5 + 4px), 25cqh); margin: 0; padding: 4px 0 0; overflow-x: hidden; overflow-y: auto; overscroll-behavior: contain; scrollbar-width: thin; background: var(--color-background); list-style: none; }
  li.foot-row.run { flex: none; height: auto; padding-left: 4px; }
  /* A workflow's step stands under its name. */
  li.foot-row.run.step { padding-left: 24px; }
  .open { display: flex; flex: 1 1 auto; gap: 8px; min-width: 0; height: var(--control); padding: 0 8px; align-items: center; justify-content: flex-start; border: none; border-radius: var(--radius-sm); color: var(--color-muted-foreground); font: inherit; }
  .open .logo { box-shadow: none; }
  @media (hover: hover) { button.open:hover { background: var(--color-surface-2); color: var(--color-foreground); } }
  /* Only the first flex line is visible. The mark and time stay alongside it
     while effort, then model, wrap out of view. */
  .details { display: flex; flex: 1; flex-wrap: wrap; align-items: center; align-content: flex-start; gap: 8px; min-width: 0; height: var(--control); overflow: hidden; }
  .words { flex: 1 1 auto; min-width: 0; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; text-align: left; line-height: var(--control); }
  /* Keep the width of the full name in the wrap calculation after word-fit cuts it. */
  .words::before { display: block; content: attr(data-text); height: 0; padding-inline-end: 2px; overflow: hidden; visibility: hidden; }
  .model { flex: none; color: var(--color-subtle); }
  /* A child waiting on the user, as the chat's card and the panel mark it. */
  .asking { flex: none; width: 7px; height: 7px; border-radius: var(--radius-full); background: var(--color-live); }
  .effort { flex: none; margin-block: 0; padding: 2px 6px; border-radius: var(--radius-sm); background: var(--color-surface-3); color: var(--color-muted-foreground); }
  @media (max-width: 720px), (pointer: coarse) and (max-width: 960px) and (max-height: 500px) {
    .pill:not(.bare) { height: 36px; padding-inline: 6px; gap: 4px; }
    /* A phone keeps the words whole: Stop takes a line of its own under a pill too long to share one, and the time is on each row once unfolded. */
    div.foot-row.waiting { flex-wrap: wrap; row-gap: 2px; }
    .pill:has(.marks) > .spin { display: none; }
    .pill > .since { display: none; }
    .pill.bare { padding-left: 12px; }
    .open { height: 40px; }
    .runs { max-height: min(calc(40px * 4.5 + 4px), 25cqh); }
    .stop { position: relative; }
    .stop:not(:first-child) { padding-inline: 4px; }
    .stop::after { content: ''; position: absolute; inset: -8px -2px; }
  }
</style>
