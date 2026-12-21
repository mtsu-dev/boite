<script lang="ts">
  import { namedWait } from '../lib/background';
  import WaitLine from './WaitLine.svelte';
  import { tick, untrack } from 'svelte';
  import AgentExecutionRow from './AgentExecutionRow.svelte';
  import MachineIcon from './MachineIcon.svelte';
  import SearchField from './SearchField.svelte';
  import { MessageSquare, Pause, Play, Plus, RotateCcw, Settings, Square, Trash2 } from '@lucide/svelte';
  import { DEFAULT_DELEGATION_CONFIG, threadActive, type DelegationConfig, type DelegationProfile } from '@boite/contracts';
  import type { BoundPanel, Surface } from '../lib/right-panel.svelte';
  import { fill, strings } from '../lib/strings';
  import type { Choice, PickPatch, Store } from '../lib/store.svelte';
  import { totalTokens } from '../lib/usage';
  import { clockTime, fullTime } from '../lib/format';
  import { executionRoute } from '../lib/execution-route';
  import { executionTokenLabel, isLive, runProgress, runTiming, stepsLabel } from '../lib/workflow-view';
  import EffortSlider from './EffortSlider.svelte';
  import ModelPicker from './ModelPicker.svelte';
  import { threadTone, workflowTone } from '../lib/status-tone';
  import NativeAgents from './NativeAgents.svelte';
  import WorkflowRunPane from './WorkflowRunPane.svelte';
  import { panelTools } from '../lib/panel-tools.svelte';
  import { contextMenu } from '../lib/context-menu.svelte';
  import { longPress } from '../lib/long-press';
  import { separator } from '../lib/menu';
  import { ADD_MENTION, addMentionFromPanel, mentionItems, startMentionDrag, type MentionSource } from '../lib/composer-mention.svelte';
  import { agentProgress } from '../lib/delegation-progress';
  import { machineName, workspace, type Machine } from '../lib/workspace.svelte';
  import { councilsOf, followCouncil } from '../lib/council.svelte';

  /**
   * What this conversation handed out: its workflow runs, its subagents and the
   * provider's own. A run opens its graph here; a subagent opens in the chat,
   * whose header names the parent above it. Nothing is launched from here; the
   * agent does that.
   */
  let { store, surface, panel }: { store: Store; surface: Surface; panel: BoundPanel } = $props();
  let settings = $state(false);

  let view = $derived(store.delegation);
  let config = $derived(view?.config ?? DEFAULT_DELEGATION_CONFIG);
  let openThreadId = $derived(store.openThread?.id ?? null);
  /** A council's members are no subagents: they answer in its salon, which an empty list points to. */
  const councils = $derived(openThreadId ? councilsOf(store, openThreadId) : null);
  followCouncil(() => councils);
  const council = $derived(councils?.value?.[0] ?? null);
  let runs = $derived(openThreadId ? store.workflowsOf(openThreadId) : []);
  let run = $derived(runs.find(entry => entry.id === surface.runId) ?? null);
  /** A subagent's tab: the core answers with its parent's team, of which it owns none, nor the team's controls. */
  let child = $derived(!!store.openThread?.parentThreadId);
  let agents = $derived((view?.agents ?? []).filter(agent => !child || agent.thread.parentThreadId === openThreadId));
  let native = $derived((view?.nativeAgents ?? []).filter(agent => agent.source !== 'process'));
  let processes = $derived((view?.nativeAgents ?? []).filter(agent => agent.source === 'process'));
  let liveAgents = $derived(agents.filter(agent => agentProgress(agent).active));
  /** Finished subagents, the most recent first: the one that just reported is the one to read. */
  let doneAgents = $derived(agents.filter(agent => !agentProgress(agent).active).sort((a, b) => endOf(b) - endOf(a)));
  let liveRuns = $derived(runs.filter(isLive));
  let doneRuns = $derived(runs.filter(entry => !isLive(entry)));
  /** A long list takes a filter on titles: a hundred children leave no other way to find one. The head keeps counting them all. */
  const FILTER_FROM = 6;
  let filter = $state('');
  let filtering = $derived(agents.length + runs.length >= FILTER_FROM);
  let needle = $derived(filtering ? filter.trim().toLocaleLowerCase() : '');
  const shown = <T,>(list: T[], title: (entry: T) => string): T[] => needle ? list.filter(entry => title(entry).toLocaleLowerCase().includes(needle)) : list;
  let liveRunsShown = $derived(shown(liveRuns, entry => entry.name));
  let liveAgentsShown = $derived(shown(liveAgents, agent => agent.thread.title));
  let doneRunsShown = $derived(shown(doneRuns, entry => entry.name));
  let doneAgentsShown = $derived(shown(doneAgents, agent => agent.thread.title));
  /** How each ended one ended, as its row says it: done, failed, or stopped (stopped by hand or interrupted). */
  const ending = (status: string): 'done' | 'failed' | 'stopped' => status === 'done' ? 'done' : status === 'error' || status === 'failed' ? 'failed' : 'stopped';
  /** "2 at work, 3 done, 1 stopped": the head's words, the panel's own name being on its door. A stopped or failed one is not done. */
  let headParts = $derived.by(() => {
    const ended = [...doneAgents.map(agent => ending(agentProgress(agent).status)), ...doneRuns.map(entry => ending(entry.status))];
    const of = (state: 'done' | 'failed' | 'stopped') => ended.filter(end => end === state).length;
    // A paused run waits for a resume: it is not at work, and the head says so apart.
    const paused = liveRuns.filter(entry => entry.status === 'paused').length;
    const live = liveAgents.length + liveRuns.length - paused, done = of('done'), failed = of('failed'), stopped = of('stopped');
    const parts = [
      live && fill(strings.delegation.headLive, { count: String(live) }),
      paused && fill(strings.delegation.headPaused, { count: String(paused) }),
      done && fill(done === 1 ? strings.delegation.headDoneOne : strings.delegation.headDone, { count: String(done) }),
      failed && fill(strings.delegation.failed, { count: String(failed) }),
      stopped && fill(stopped === 1 ? strings.delegation.stoppedOne : strings.delegation.stopped, { count: String(stopped) })
    ].filter(Boolean) as string[];
    // Nothing yet: the body's one sentence says so, the head adds no second "none".
    return parts;
  });
  let headline = $derived(headParts.join(', '));
  /** A desktop panel's strip is above the bar: there the bar keeps one line (see the style). */
  const tools = panelTools();
  /** Stop all ends PR watches too. A team that only watches stops without a pause. */
  let busy = $derived(liveAgents.length > 0 || runs.some(entry => entry.status === 'running'));
  /** The interrupted subagents a Resume was just sent to: the button stays off until the core answers. */
  let resuming = $state(new Set<string>());

  $effect(() => {
    const threadId = openThreadId;
    settings = false;
    filter = '';
    // Loaded again when the machine is back. The loads read the open conversation itself: tracked, its
    // full copy replacing the row a click drew would ask for both a second time.
    if (!threadId || store.connection !== 'ready') return;
    untrack(() => {
      void store.loadDelegation(threadId, { join: true });
      void store.loadWorkflows(threadId, { join: true });
    });
  });

  function showRun(runId: string | undefined): void {
    panel.update(surface.id, { runId });
  }

  function save(patch: Partial<DelegationConfig>): void {
    if (!store.owner) return;
    void store.configureDelegation({ ...config, ...patch });
  }

  let profilesBox = $state<HTMLElement>();

  /** The new row opens in view: at the bottom of a short window it would be cut by the panel's edge. */
  async function addProfile(): Promise<void> {
    const choice = store.defaultChoice();
    if (!choice?.model || !store.owner) return;
    const profile: DelegationProfile = {
      id: `agent-${Date.now().toString(36)}`,
      name: fill(strings.delegation.profileName, { count: String(config.profiles.length + 1) }),
      providerId: choice.providerId,
      accountId: choice.accountId,
      model: choice.model,
      effort: choice.effort
    };
    await store.configureDelegation({ ...config, profiles: [...config.profiles, profile] });
    await tick();
    profilesBox?.querySelector(`[data-profile-id="${profile.id}"]`)?.scrollIntoView?.({ block: 'nearest' });
  }

  function patchProfile(profile: DelegationProfile, patch: Partial<DelegationProfile>): void {
    save({ profiles: config.profiles.map(entry => entry.id === profile.id ? { ...entry, ...patch } : entry) });
  }

  function profileChoice(profile: DelegationProfile): Choice {
    return { providerId: profile.providerId, accountId: profile.accountId, model: profile.model, effort: profile.effort, permissionMode: 'default', speed: null };
  }

  /** The owner's one route for every conversation and mochi, when the agent names no model: unset, each conversation's own. */
  let defaultRoute = $derived(view?.defaultRoute ?? null);
  let defaultChoice = $derived<Choice | null>(defaultRoute ? { ...defaultRoute, permissionMode: 'default', speed: null } : null);

  function chooseDefault(): void {
    const choice = store.defaultChoice();
    if (!choice?.model) return;
    void store.setDefaultSubagentRoute({ providerId: choice.providerId, accountId: choice.accountId, model: choice.model, effort: choice.effort });
  }

  function pickDefault(patch: PickPatch): void {
    if (!defaultRoute) return;
    const providerId = patch.providerId ?? defaultRoute.providerId;
    const accountId = patch.accountId ?? defaultRoute.accountId;
    const provider = store.providerOf(providerId);
    const model = patch.model ?? (providerId === defaultRoute.providerId ? defaultRoute.model : provider ? store.defaultModelOf(provider, accountId) : defaultRoute.model);
    if (!model) return;
    void store.setDefaultSubagentRoute({ providerId, accountId, model, effort: patch.effort ?? store.defaultEffortOf(providerId, accountId, model) });
  }

  function pickProfile(profile: DelegationProfile, patch: PickPatch): void {
    const providerId = patch.providerId ?? profile.providerId;
    const accountId = patch.accountId ?? profile.accountId;
    const provider = store.providerOf(providerId);
    const model = patch.model ?? (providerId === profile.providerId ? profile.model : provider ? store.defaultModelOf(provider, accountId) : profile.model);
    if (!model) return;
    patchProfile(profile, { providerId, accountId, model, effort: patch.effort ?? store.defaultEffortOf(providerId, accountId, model) });
  }

  type Agent = (typeof agents)[number];

  function endOf(agent: Agent): number {
    const progress = agentProgress(agent);
    return progress.finishedAt ?? progress.startedAt;
  }

  /** Completed goes without saying under Ended; a stop, a failure or an interruption does not. */
  function outcomeOf(agent: Agent): string | null {
    const status = agentProgress(agent).status;
    return status === 'stopped' ? strings.delegation.stoppedStatus : status === 'error' ? strings.delegation.failedStatus
      : status === 'interrupted' ? strings.delegation.interruptedStatus : status === 'background' ? strings.delegation.waitingStatus : null;
  }

  /** At work in its turn, or waiting on its own background work: the mark shows it running either way. */
  function markOf(agent: Agent) {
    return threadActive(agent.thread.status) ? threadTone(agent.thread.status) : { tone: 'running' as const, label: strings.delegation.waitingStatus };
  }

  /** Sends an interrupted subagent the note that wakes it, once: its next turn clears the interruption. */
  async function resume(agent: Agent): Promise<void> {
    const wait = agent.thread.backgroundWait;
    if (wait?.state !== 'interrupted' || resuming.has(agent.thread.id)) return;
    resuming = new Set([...resuming, agent.thread.id]);
    try {
      await store.messageDelegatedAgent(agent.thread.id, fill(strings.delegation.resumeAgentText, { what: wait.for, reason: strings.sidebar.state.interruption[wait.reason] }));
    } finally {
      resuming = new Set([...resuming].filter(id => id !== agent.thread.id));
    }
  }

  /**
   * A subagent on another machine of the group: that machine as this window
   * lists it, and its Store once connected here. Thread ids collide between
   * machines, so such a child opens only on its own machine's Store, never on
   * this one. Null for a child here.
   */
  function remoteOf(agent: Agent): { name: string; machine: Machine | null; store: Store | null } | null {
    if (!agent.machine) return null;
    const machine = workspace.machineOf(agent.machine.coreId);
    return { name: machine ? machineName(machine) : agent.machine.name, machine, store: machine?.store.connection === 'ready' ? machine.store : null };
  }

  /** A subagent reads like any conversation: it opens in the chat, not in this panel, on the machine that runs it. */
  function openChild(agent: Agent): void {
    const there = remoteOf(agent);
    if (!there) void store.open(agent.thread.id);
    else if (there.store) void workspace.select(there.store, agent.thread.id);
  }

  /** A subagent named in the message box as its conversation, on the machine that runs it. */
  function mentionOf(agent: Agent): MentionSource {
    return { kind: 'thread', store, threadId: agent.thread.id, coreId: agent.machine?.coreId ?? null, title: agent.thread.title };
  }

  /** A row's menu, from a right click, a long press or the menu key: open it, or name it in the message. */
  function memberMenu(event: MouseEvent, agent: Agent): void {
    const source = mentionOf(agent);
    const there = remoteOf(agent);
    contextMenu.open(event, [
      { id: 'open', label: strings.common.open, glyph: MessageSquare, disabled: there !== null && there.store === null },
      ...mentionItems(store, source).flatMap((item) => [separator('sep-mention'), item])
    ], (action) => {
      if (action === 'open') openChild(agent);
      else if (action === ADD_MENTION) addMentionFromPanel(store, source, panel);
    });
  }
</script>

{#snippet runRow(entry: (typeof runs)[number])}
  {@const progress = runProgress(entry)}
  <!-- Runs of one plan share a name: the start time tells them apart, the full date and the run id in the title. -->
  <button type="button" class="member" data-testid="delegation-run" data-run-id={entry.id} title={fill(strings.workflow.runTitle, { name: entry.name, time: fullTime(entry.createdAt), id: entry.id })} onclick={() => showRun(entry.id)}>
    <AgentExecutionRow title={entry.name} mark={workflowTone(entry.status, true)}
      subtitle={fill(strings.workflow.runLine, { steps: stepsLabel(progress), time: clockTime(entry.createdAt) })}
      outcome={isLive(entry) ? null : strings.workflow.status[entry.status]} status={entry.status}
      {...runTiming(entry)} />
  </button>
{/snippet}

{#snippet member(agent: Agent)}
  {@const progress = agentProgress(agent)}
  {@const usage = agent.lastTurn?.usage}
  {@const outcome = outcomeOf(agent)}
  {@const wait = agent.thread.backgroundWait ?? null}
  {@const there = remoteOf(agent)}
  {@const away = there && !there.store ? fill(strings.delegation.machineAway, { machine: there.name }) : null}
  <button type="button" class="member" class:away={away !== null} data-testid="delegation-member" data-agent-id={agent.thread.id} data-status={progress.status}
    data-preload-thread={away === null ? agent.thread.id : undefined} data-machine-id={there?.store ? there.machine!.id : undefined}
    aria-disabled={away === null ? undefined : 'true'} title={away ?? undefined} onclick={() => openChild(agent)}
    oncontextmenu={(event) => memberMenu(event, agent)} use:longPress
    onpointerdown={(event) => startMentionDrag(event, store, mentionOf(agent), { label: agent.thread.title, kind: 'thread' })}>
    <AgentExecutionRow title={agent.thread.title} route={executionRoute(there?.store ?? store, agent.thread)}
      context={agent.thread.contextMode} mark={progress.active ? markOf(agent) : undefined}
      {outcome} status={progress.status} startedAt={progress.startedAt} finishedAt={progress.finishedAt} active={progress.active}
      tokens={usage ? executionTokenLabel(totalTokens(usage)) : null}
      routeTestId="delegation-member-route" contextTestId="delegation-member-context">
      {#snippet chips()}
        {#if there}<span class="machine" title={fill(strings.delegation.runsOn, { machine: there.name })}><MachineIcon icon={there.machine?.icon} os={there.machine?.store.core?.os} size={12} /><span class="ui-label" data-testid="delegation-member-machine">{there.name}</span></span>{/if}
      {/snippet}
      {#if wait?.state === 'waiting'}
        <span class="note"><WaitLine wait={namedWait(wait.for, wait.since)} testid="delegation-member-wait" /></span>
      {:else if wait?.state === 'interrupted'}
        <span class="note interrupted" data-testid="delegation-member-wait"><span class="ui-label">{fill(strings.sidebar.state.interruptedBy, { what: wait.for, reason: strings.sidebar.state.interruption[wait.reason] })}</span></span>
      {/if}
      {#if away}<span class="note away-note" data-testid="delegation-member-away"><span class="ui-label">{away}</span></span>{/if}
      {#if agent.result}<span class="result" data-testid="delegation-member-result"><span><strong class="result-label">{strings.delegation.resultLabel}</strong>{' '}{agent.result}</span></span>{/if}
    </AgentExecutionRow>
  </button>
  {#if wait?.state === 'interrupted'}
    <div class="resume-row">
      <button type="button" class="quiet small" data-testid="delegation-resume" title={strings.delegation.resumeAgentHint} disabled={resuming.has(agent.thread.id)} onclick={() => void resume(agent)}><RotateCcw size={12} /><span class="ui-label">{strings.delegation.resumeAgent}</span></button>
    </div>
  {/if}
{/snippet}

<section class="delegation" data-testid="delegation-surface">
  {#if run}
    <WorkflowRunPane {store} {run} onback={() => showRun(undefined)} />
  {:else}
    <!-- Its head says what it holds (the door already names the panel), then its one set of actions: a bar of its own under the strip. -->
    <div class="panel-toolbar" class:desk={!!tools?.slot} data-testid="delegation-bar">
      {#if headParts.length}<h2 class="ui-label delegation-head" title={headline} data-testid="delegation-head"><span class="head-first">{headParts[0]}</span>{#if headParts.length > 1}<span class="head-rest">{`, ${headParts.slice(1).join(', ')}`}</span>{/if}</h2>{/if}
      {#if view && !child && (!config.enabled || config.paused)}<span class="state ui-label-box" data-testid="delegation-state"><span class="ui-label">{config.enabled ? strings.delegation.paused : strings.delegation.off}</span></span>{/if}
      <span class="spacer"></span>
      {#if busy && !child}
        <button type="button" class="quiet small stop-all" aria-label={strings.composer.stopSubagents} title={strings.composer.stopSubagentsHint} data-testid="delegation-stop-all" onclick={() => void store.stopDelegatedAgent()}><Square size={11} fill="currentColor" /><span class="ui-label">{strings.composer.stopSubagents}</span></button>
      {/if}
      {#if store.owner && view && !child}
        <button type="button" class="ghost small icon" class:on={settings} aria-label={strings.delegation.configure} title={strings.delegation.configure} aria-pressed={settings} data-testid="delegation-settings-toggle" onclick={() => (settings = !settings)}><Settings size={15} strokeWidth={1.75} /></button>
      {/if}
    </div>
    <!-- Under the bar, never beneath it: the list, the settings and the errors scroll in their own box. -->
    <div class="scroll" data-testid="delegation-scroll">

      {#if settings && view && store.owner}
        <div class="settings" data-testid="delegation-settings">
          <label class="switch-row">
            <span><strong>{strings.delegation.enabled}</strong><small>{strings.delegation.enabledHint}</small></span>
            <input type="checkbox" role="switch" checked={config.enabled} disabled={store.delegationSaving} onchange={(event) => save({ enabled: event.currentTarget.checked, paused: false })} />
          </label>
          {#if config.enabled}
            <label class="switch-row">
              <span><strong>{strings.delegation.anyModel}</strong><small>{strings.delegation.anyModelHint}</small></span>
              <input type="checkbox" role="switch" data-testid="delegation-any-model" checked={config.anyModel !== false} disabled={store.delegationSaving} onchange={(event) => save({ anyModel: event.currentTarget.checked })} />
            </label>
          {/if}

          <div class="profiles-head">
            <span><strong class="ui-label">{strings.delegation.profiles}</strong><small>{strings.delegation.profilesHint}</small></span>
            <button type="button" class="quiet small" data-testid="delegation-add-profile" disabled={store.delegationSaving} onclick={() => void addProfile()}><Plus size={14} /><span class="ui-label">{strings.delegation.addProfile}</span></button>
          </div>
          <div class="profiles" bind:this={profilesBox}>
            {#each config.profiles as profile (profile.id)}
              {@const choice = profileChoice(profile)}
              {@const model = store.modelOf(choice)}
              <div class="profile" data-testid="delegation-profile" data-profile-id={profile.id}>
                <input aria-label={strings.delegation.profileLabel} value={profile.name} maxlength="80" onchange={(event) => patchProfile(profile, { name: event.currentTarget.value })} />
                <ModelPicker {store} {choice} onpick={(patch) => pickProfile(profile, patch)} disabled={store.delegationSaving} />
                {#if model?.effort?.levels.length}
                  <EffortSlider levels={model.effort.levels} active={profile.effort ?? model.effort.default ?? null} onpick={(effort) => patchProfile(profile, { effort })} />
                {/if}
                <button type="button" class="ghost small icon" aria-label={strings.delegation.removeProfile} onclick={() => save({ profiles: config.profiles.filter(entry => entry.id !== profile.id)})}><Trash2 size={14} /></button>
              </div>
            {/each}
          </div>

          <!-- One route for the whole machine, not this conversation's: it sits apart, under its own head. An older core has none. -->
          {#if view.defaultRoute !== undefined}
          <div class="profiles-head" data-testid="delegation-default-route">
            <span><strong class="ui-label">{strings.delegation.defaultModel}</strong><small>{strings.delegation.defaultModelHint}</small></span>
            {#if !defaultRoute}
              <button type="button" class="quiet small" data-testid="delegation-default-choose" disabled={store.delegationSaving || !store.defaultChoice()?.model} onclick={chooseDefault}><Plus size={14} /><span class="ui-label">{strings.delegation.defaultModelChoose}</span></button>
            {/if}
          </div>
          {#if defaultRoute && defaultChoice}
            {@const model = store.modelOf(defaultChoice)}
            <div class="profiles">
              <div class="profile default-route" data-testid="delegation-default-picked">
                <ModelPicker {store} choice={defaultChoice} onpick={pickDefault} disabled={store.delegationSaving} />
                {#if model?.effort?.levels.length}
                  <EffortSlider levels={model.effort.levels} active={defaultRoute.effort ?? model.effort.default ?? null} onpick={(effort) => void store.setDefaultSubagentRoute({ ...defaultRoute, effort })} />
                {:else}<span></span>{/if}
                <button type="button" class="quiet small" data-testid="delegation-default-clear" disabled={store.delegationSaving} onclick={() => void store.setDefaultSubagentRoute(null)}><span class="ui-label">{strings.delegation.defaultModelClear}</span></button>
              </div>
            </div>
          {:else}
            <p class="unset" data-testid="delegation-default-unset">{strings.delegation.defaultModelUnset}</p>
          {/if}
          {/if}

          {#if config.enabled}
            <button type="button" class="quiet pause" data-testid="delegation-pause" disabled={store.delegationSaving} onclick={() => config.paused ? void store.resumeDelegation() : save({ paused: true })}>
              {#if config.paused}<Play size={14} /><span class="ui-label">{strings.delegation.resume}</span>{:else}<Pause size={14} /><span class="ui-label">{strings.delegation.pause}</span>{/if}
            </button>
          {/if}
        </div>
      {/if}
      <!-- Resume subagents is the owner's, in the settings above: a paired device that stopped the team reads where to start it again. -->
      {#if view && !child && config.enabled && config.paused && !store.owner}<p class="empty guest" data-testid="delegation-guest-paused">{strings.delegation.resumeOnComputer}</p>{/if}
      <!-- The settings sit above the list, never in its place: a child stays listed while the switch turns subagents off. -->
      {#if view}
        {#if filtering}<div class="filter"><SearchField bind:value={filter} placeholder={strings.delegation.filter} compact data-testid="delegation-filter" /></div>{/if}
        <div class="team">
          <div class="members" aria-label={strings.delegation.heading}>
            {#if liveRunsShown.length || liveAgentsShown.length}
              <section class="group" data-testid="delegation-active">
                <h3 class="group-head"><span class="ui-label">{strings.delegation.activeSection}</span><span class="count">{liveRunsShown.length + liveAgentsShown.length}</span></h3>
                {#each liveRunsShown as entry (entry.id)}{@render runRow(entry)}{/each}
                {#each liveAgentsShown as agent (agent.thread.id)}{@render member(agent)}{/each}
              </section>
            {/if}
            {#if doneRunsShown.length || doneAgentsShown.length}
              <section class="group" data-testid="delegation-finished">
                <h3 class="group-head"><span class="ui-label">{strings.delegation.finishedSection}</span><span class="count">{doneRunsShown.length + doneAgentsShown.length}</span></h3>
                {#each doneRunsShown as entry (entry.id)}{@render runRow(entry)}{/each}
                {#each doneAgentsShown as agent (agent.thread.id)}{@render member(agent)}{/each}
              </section>
            {/if}
            {#if needle && !liveRunsShown.length && !liveAgentsShown.length && !doneRunsShown.length && !doneAgentsShown.length}<p class="empty" data-testid="delegation-no-match">{strings.delegation.noMatch}</p>{/if}
          </div>

        </div>
        {#if !settings && !agents.length && !runs.length && !native.length && !processes.length}<p class="empty" data-testid="delegation-empty">{config.enabled ? strings.delegation.empty : strings.delegation.enabledHint}</p>
          {#if council}<p class="empty council" data-testid="delegation-council"><span>{strings.delegation.councilElsewhere}</span>
            <button type="button" class="small" onclick={() => store.panel.openCouncil(council.id, council.request)} data-testid="delegation-council-open">{strings.council.open}</button></p>{/if}
        {/if}
        {#if native.length}<NativeAgents agents={native} />{/if}
        {#if processes.length}<NativeAgents agents={processes} source="process" />{/if}
      {/if}

      {#if store.delegationError}<p class="error" role="alert">{store.delegationError}</p>{/if}
      {#if store.workflowsError}<p class="error" role="alert">{store.workflowsError}</p>{/if}
    </div>
  {/if}
</section>

<style>
  .delegation { container-type: inline-size; height: 100%; min-height: 0; display: flex; flex-direction: column; overflow-x: hidden; overflow-y: auto; }
  /* The bar stays put above it (issue 1318): its actions, and a row the keyboard reaches, are never under the other. A run's detail scrolls the surface as before. */
  .scroll { flex: 1; min-height: 0; display: flex; flex-direction: column; overflow-x: hidden; overflow-y: auto; }
  h2 { min-width: 0; margin: 0; color: var(--color-foreground); font-size: inherit; font-weight: 500; }
  /* Its head stays out of the panel's strip (issue 1318): there the French count wrapped over the window's caption
     buttons, then took the tabs' room and the close's. Under a desktop strip its bar keeps one line, "1 at work"
     whole and the rest cut at its end. Stop subagents, named as on the line over the message box, cuts its words
     before they push the gear out; only at the panel's narrowest (300 px) is it its square, named by its tooltip.
     A phone's toolbar wraps and keeps the words. */
  .desk h2 { display: flex; flex: 1 1 auto; white-space: nowrap; }
  .desk .head-first { flex: none; }
  .desk .head-rest { width: 0; flex: 1 1 auto; overflow: hidden; text-overflow: ellipsis; }
  .desk .spacer { display: none; }
  .desk .stop-all { flex: 0 1 auto; min-width: 0; }
  .desk .stop-all .ui-label { min-width: 0; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
  @container (max-width: 300px) { .desk .stop-all .ui-label { display: none; } }
  .on { background: var(--color-active); color: var(--color-foreground); }
  .state { flex: none; white-space: nowrap; padding: 1px 7px; border-radius: 999px; background: var(--color-surface-3); color: var(--color-muted-foreground); font-size: var(--text-xs); }
  .spacer { flex: 1; }
  .settings { flex: none; padding: 4px 16px 14px; border-bottom: 1px solid var(--color-border); }
  .profiles-head { margin-top: 12px; display: flex; align-items: center; justify-content: space-between; gap: 12px; }
  .error { margin: 12px 16px; }
  .switch-row { min-height: var(--control-lg); padding: 6px 0; display: flex; align-items: center; gap: 14px; }
  .switch-row > span, .profiles-head > span { flex: 1; min-width: 0; }
  .switch-row small, .profiles-head small { display: block; margin-top: 2px; color: var(--color-muted-foreground); font-size: var(--text-xs); line-height: 1.4; font-weight: normal; }
  .filter { flex: none; padding: 8px 16px 0; }
  .empty { margin: 16px; color: var(--color-muted-foreground); font-size: var(--text-sm); line-height: 1.5; }
  .empty.guest { margin-bottom: 0; }
  .empty.council { display: flex; flex-wrap: wrap; align-items: center; gap: 8px; margin-top: 0; }
  .profiles { margin-top: 7px; display: grid; gap: 5px; }
  .profile { display: grid; grid-template-columns: minmax(90px, .8fr) minmax(140px, 1fr) auto var(--control-sm); gap: 6px; align-items: center; }
  .profile > input { min-width: 0; }
  .profile.default-route { grid-template-columns: minmax(140px, 1fr) auto auto; }
  .unset { margin: 6px 0 0; color: var(--color-muted-foreground); font-size: var(--text-xs); }
  .pause { margin-top: 10px; }
  .team { flex: none; display: grid; grid-template-columns: 1fr; }
  .members { min-height: 0; padding: 4px 8px 10px; overflow-x: hidden; overflow-y: auto; }
  .group + .group { margin-top: 6px; padding-top: 6px; border-top: 1px solid var(--color-border); }
  .group-head { padding: 10px 9px 6px; display: flex; align-items: center; gap: 6px; color: var(--color-muted-foreground); font-size: var(--text-xs); font-weight: 600; }
  .group-head .count { color: var(--color-subtle); font-variant-numeric: tabular-nums; font-weight: 500; }
  /* The panels' one row form (the changes list's): a quiet fill on hover, no frame. */
  .member { width: 100%; height: auto; padding: 8px 9px; border: 1px solid transparent; border-radius: var(--radius-sm); background: transparent; text-align: left; }
  .member + .member { margin-top: 2px; }
  .member:hover { background: var(--color-hover); }
  /* Inside the row: the list's scroll box would cut a ring drawn outside at the panel's edge. */
  .member:focus-visible { outline-offset: -2px; }
  /* On a machine this window is not connected to: it reads, it does not open. */
  .member.away { cursor: default; }
  .member.away:hover { background: transparent; border-color: transparent; }
  /* The machine of the group that runs it, beside the model it runs on. */
  .machine { flex: 0 1 auto; min-width: 0; max-width: 16ch; padding: 2px 6px; display: inline-flex; align-items: center; gap: 4px; border: 1px solid var(--color-border); border-radius: var(--radius-sm); color: var(--color-muted-foreground); }
  .machine :global(svg) { flex: none; }
  .machine > .ui-label { overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
  /* What a subagent at rest waits on, or what ended without waking it. */
  .note { grid-column: 2 / -1; margin-top: 8px; display: flex; align-items: baseline; gap: 6px; min-width: 0; color: var(--color-muted-foreground); font-size: var(--text-xs); }
  .note > .ui-label { min-width: 0; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
  .note.interrupted { color: var(--color-danger); }
  .note.interrupted > .ui-label { white-space: normal; }
  /* Why the row does not open: a tooltip with a pointer, written out where there is no hover. */
  .note.away-note { display: none; color: var(--color-muted-foreground); }
  .note.away-note > .ui-label { white-space: normal; }
  @media (max-width: 720px), (hover: none) { .note.away-note { display: flex; } }
  .resume-row { padding: 0 9px 6px 49px; }
  .result { grid-column: 2 / -1; margin-top: 8px; padding: 6px 9px; border-radius: var(--radius-sm); background: var(--color-surface-2); color: var(--color-subtle); font-size: var(--text-xs); line-height: 1.45; }
  .result-label { color: var(--color-muted-foreground); font-weight: 600; }
  .result > span { display: -webkit-box; -webkit-box-orient: vertical; line-clamp: 3; -webkit-line-clamp: 3; overflow: hidden; white-space: pre-wrap; overflow-wrap: anywhere; }
  @container (max-width: 520px) {
    .profile { grid-template-columns: minmax(0, 1fr) auto; }
    .profile > :global(.picker) { grid-column: 1 / -1; }
    .profile.default-route { grid-template-columns: minmax(0, 1fr) auto; }
  }
</style>
