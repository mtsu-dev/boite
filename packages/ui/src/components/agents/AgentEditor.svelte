<script lang="ts">
  import { errorText } from '../../lib/errors';
  import { secureId } from '../../lib/secure-id';
  import { onMount, untrack } from 'svelte';
  import { Dices, ImagePlus, Lock, Palette, RotateCcw } from '@lucide/svelte';
  import { AGENT_NAME_MAX, AGENT_PICTURE_MAX_BYTES, AGENT_PICTURE_TYPES, isAgentPicture, joinMergedInstructions, mergedInstructionsParts, type AgentProfile, type AgentRights as Rights, type AgentSelection as ExecutionSelection, type RpcParams } from '@boite/contracts';
  import { agentPictures, pictureDataUrl } from '../../lib/agent-pictures.svelte';
  import { Autosave, TYPING_MS } from '../../lib/autosave.svelte';
  import { fill, strings } from '../../lib/strings';
  import { modeHint, modeLabel, modeWord } from '../../lib/permission-modes';
  import { confirmArchive, takeNameAsk } from '../../lib/agent-menu';
  import { openAgent, resetBuiltin, type AgentsView } from '../../lib/agents.svelte';
  import type { Store } from '../../lib/store.svelte';
  import type { MenuItem } from '../../lib/menu';
  import { listedName, machineName, workspace } from '../../lib/workspace.svelte';
  import { botsHost } from '../../lib/operator';
  import ModelPicker from '../ModelPicker.svelte';
  import EffortSlider from '../EffortSlider.svelte';
  import Menu from '../Menu.svelte';
  import SaveStatus from '../SaveStatus.svelte';
  import { encodeRobot, robotOf, seededRobot, shuffledRobot } from '../../lib/robots';
  import AgentAvatar from './AgentAvatar.svelte';
  import { avatarLit } from '../../lib/avatar-lit';
  import RobotPicker from './RobotPicker.svelte';
  import AgentMachine from './AgentMachine.svelte';
  import AgentConnectors from './AgentConnectors.svelte';
  import AgentWhenItWrites from './AgentWhenItWrites.svelte';
  import AgentHostAccess from './AgentHostAccess.svelte';
  import AgentRights from './AgentRights.svelte';
  import AgentProjectPicker from './AgentProjectPicker.svelte';
  import AgentDomains from './AgentDomains.svelte';
  import type { PickerProject } from '../../lib/agent-project-picker';

  /**
   * Creates an agent with its Create button, or edits one in its settings (`embedded`), where
   * every change saves by itself. An agent's model, effort and permissions are edited beside it in
   * `AgentRuntimeSettings`, which owns the allowed routes.
   */
  let { view, record = null, embedded = false, ondone, oncancel, onnotebook }: {
    view: AgentsView;
    record?: AgentProfile | null;
    embedded?: boolean;
    ondone: (agent: AgentProfile) => void;
    oncancel: () => void;
    /** A merged mochi's domain card leads to its notebook in the brain. */
    onnotebook?: (names: string[]) => void;
  } = $props();
  const initial = untrack(() => ({ record }));
  const profile = initial.record;
  /** A bot Boite ships: its role and instructions are Boite's, shown but not editable, and Reset stands where Archive was. */
  const builtin = profile?.builtin;
  /**
   * A new bot starts on the first available account of the machine it will run on, with that account's default model,
   * free to act: full access, the mode a thread calls Auto. The owner may still pick another.
   */
  function defaultSelection(on: Store, permissionMode: ExecutionSelection['permissionMode'] = 'bypassPermissions'): ExecutionSelection {
    const account = on.accounts.find(a => on.providerOf(a.providerId)?.available);
    const models = account ? on.modelsOf(account.providerId, account.id) : [];
    return { providerId: account?.providerId ?? '', accountId: account?.id ?? '', model: models.find(m => m.default)?.id ?? models[0]?.id ?? null, effort: null, permissionMode };
  }
  const PERMISSIONS = ['default', 'acceptEdits', 'plan', 'bypassPermissions', 'yolo', 'dontAsk'] as const;

  let name = $state(profile?.name ?? '');
  let domain = $state(profile?.domain ?? '');
  let instructions = $state(profile?.instructions ?? '');
  /**
   * A merged mochi's instructions start with what Boite wrote at the merge: who it is and each domain's notebook.
   * The field holds what the owner writes for every domain after it, and Boite's start stays folded below, read
   * only; the mochi still reads both, as one text. Instructions that no longer start that way show whole.
   */
  const mergeText = profile ? mergedInstructionsParts(profile.instructions) : null;
  let ownRules = $state(mergeText?.own ?? '');
  /** Its domains as `AgentDomains` read them: a mochi merged on another machine has them without Boite's start. */
  let domainCount = $state(0);
  const merged = $derived(mergeText !== null || domainCount > 0);
  /**
   * The machine a new agent lives on. Agents belong to one core: its accounts, memory and planned
   * tasks stay there. A new one starts on the group's Bots machine while it is connected, else on
   * the machine this page shows; another one creates the agent on that core and then opens it there.
   */
  let host = $state<Store>(untrack(() => (initial.record ? null : botsHost(view.store, workspace.machines.map(m => m.store))) ?? view.store));
  let moving = $state(false);
  let selection = $state<ExecutionSelection>({ ...(profile?.selection ?? untrack(() => defaultSelection(host))) });
  /** A new agent gets a robot of its own at once; an existing one shows the robot it wears. */
  let robot = $state(robotOf(profile?.id ?? '', profile?.avatar ?? '') ?? seededRobot(profile?.id ?? secureId()));
  let robotTouched = $state(!profile);
  /** The picture the owner imported (`img:<hash>`), worn in place of the robot; null while it wears a robot. */
  let picture = $state<string | null>(profile && isAgentPicture(profile.avatar) ? profile.avatar.trim() : null);
  let importing = $state(false);
  /** Bumped by every avatar choice: an import that lands after a robot was picked meanwhile leaves that robot on. */
  let avatarChoice = 0;
  let pictureInput = $state<HTMLInputElement | null>(null);
  let nameField = $state<HTMLInputElement | null>(null);
  let dressing = $state(false);
  let status = $state(profile?.status ?? 'active');
  let saving = $state(false);
  /** The projects the owner entrusts to the agent. */
  let projectIds = $state(profile?.projectIds ?? []);
  /** A new mochi's three lists, from the proposed ones (AgentRights); a saved mochi's save themselves there. */
  let rights = $state<Rights>();
  const projectKey = (ids: readonly string[] | undefined) => JSON.stringify([...(ids ?? [])].sort());
  /** The agent's projects this form last read: what tells an edit here from a change made elsewhere. */
  let projectsRead = projectKey(profile?.projectIds);
  /** The name and status this form last read, followed the same way: the list's menu renames, pauses and archives too. */
  let nameRead = profile?.name ?? '';
  let statusRead = profile?.status ?? 'active';
  let revisionRead = profile?.revision ?? 0;

  const labels = $derived(strings.agents);
  const creating = !initial.record;
  /** A paired device reads a mochi's identity and saves none of it (`agents.profile.save` is the owner's), as AgentRuntimeSettings locks its part. */
  const locked = $derived(!creating && !view.store.owner);
  const provider = $derived(host.providerOf(selection.providerId));
  const effort = $derived(host.modelOf(selection)?.effort);
  const hostMachine = $derived(workspace.machines.find(m => m.store === host));
  const hostItems = $derived<MenuItem[]>(workspace.machines.map(m => {
    const offline = m.store.connection !== 'ready';
    const usable = !offline && m.store.owner;
    return { id: m.id, label: listedName(m), checked: m.store === host, radio: true, disabled: !usable, ...(usable ? {} : { hint: offline ? labels.machineOffline : labels.machineNotOwner }) };
  }));
  const busy = $derived(view.pending || moving || saving || importing);
  /** The avatar the form saves: the imported picture, the robot once touched, else what the agent wears. */
  const avatar = () => picture ?? (robotTouched ? encodeRobot(robot) : profile?.avatar ?? '');
  /** Back to a robot: dice, the customizer and dropping the picture all leave the picture. */
  function wearRobot(next: typeof robot) { robot = next; robotTouched = true; picture = null; avatarChoice++; edited(); }
  /** The owner entrusts local ids here and <core-id>/<project-id> on other members of the bot's group. */
  const projectMachines = $derived.by(() => {
    const local = {
      id: 'local', name: hostMachine ? machineName(hostMachine) : strings.machines.local, reason: null as string | null,
      projects: host.projects.filter(p => p.kind !== 'drafts'),
    };
    const members = (host.group?.cores ?? []).filter(core => core.coreId !== host.group?.self);
    const coreIds = new Set(members.map(core => core.coreId));
    for (const id of projectIds) if (id.includes('/')) coreIds.add(id.slice(0, id.indexOf('/')));
    const others = [...coreIds].map(coreId => {
      const member = members.find(core => core.coreId === coreId);
      const machine = workspace.machineOf(coreId);
      const target = machine?.store;
      const reason = !member ? labels.projectsOutsideGroup
        : target?.connection !== 'ready' ? labels.machineOffline
        : target.settings?.groupBots !== true ? fill(labels.projectsBotsOff, { setting: strings.machines.groupBots, page: strings.settings.tabs.machines }) : null;
      const prefix = `${coreId}/`;
      const projects: PickerProject[] = (member ? target?.projects ?? [] : []).filter(p => p.kind !== 'drafts').map(p => ({ id: prefix + p.id, name: p.name, path: p.path }));
      // A cached list can be missing after a reconnect: keep existing grants visible and removable.
      for (const id of projectIds) if (id.startsWith(prefix) && !projects.some(p => p.id === id)) projects.push({ id, name: id.slice(prefix.length) });
      return { id: coreId, name: machine ? machineName(machine) : member?.name ?? coreId, reason, projects };
    });
    return [local, ...others];
  });

  function pickHost(id: string) {
    const next = workspace.machines.find(m => m.id === id)?.store;
    if (!next || next === host) return;
    host = next;
    selection = defaultSelection(next, selection.permissionMode);
    // The form's local project ids belong to the host it was showing.
    projectIds = [];
  }

  /** Creates the agent on another machine's core, then shows it there. */
  async function createOn(target: Store, value: RpcParams<'agents.profile.save'>['value']) {
    if (moving) return;
    moving = true; view.error = '';
    let created: AgentProfile;
    try {
      if (!target.client || target.connection !== 'ready') throw new Error(fill(strings.agents.machineUnreachable, { name: workspace.machines.find(m => m.store === target)?.label ?? strings.machines.local }));
      // A picture imported before another machine was picked: the same bytes give that machine the same avatar.
      const image = isAgentPicture(value.avatar) ? agentPictures.url(value.avatar) : null;
      if (image) await target.client.call('agents.picture.put', { dataUrl: image });
      created = await target.client.call('agents.profile.save', { value: $state.snapshot(value) as typeof value });
    } catch (error) {
      view.error = errorText(error);
      moving = false;
      return;
    }
    // Showing the other machine replaces this page, form and all: nothing here is touched after it.
    workspace.showAgents(target);
    await openAgent(target, created.id);
  }

  /**
   * An agent's projects change outside this form too: a card in a thread
   * applied, or the snapshot this page drew first was older. So do its name
   * and status, from the list's menu or the header's. The form follows each
   * while its own field is untouched, and keeps an edit in progress.
   */
  $effect(() => {
    const latest = stored();
    if (!latest) return;
    const next = projectKey(latest.projectIds);
    untrack(() => {
      if (latest.revision <= revisionRead) return;
      revisionRead = latest.revision;
      if (latest.name !== nameRead) { if (name === nameRead) name = latest.name; nameRead = latest.name; }
      if (latest.status !== statusRead) { if (status === statusRead) status = latest.status; statusRead = latest.status; }
      if (next === projectsRead) return;
      if (projectKey(projectIds) === projectsRead) projectIds = [...(latest.projectIds ?? [])];
      projectsRead = next;
    });
  });


  type Send = (params: () => RpcParams<'agents.profile.save'>) => Promise<AgentProfile | null>;
  /** The record as the core last returned it to this form. */
  let base = initial.record;
  /** The fields' own bounds, read from the data: a form leaving the page flushes after its inputs are gone. */
  function problem(): string | null {
    return name.trim() ? null : strings.settings.autosave.invalid;
  }
  const autosave = new Autosave(write, problem);
  // Leaving the tab sends a change still waiting for a typing pause.
  onMount(() => {
    if (!creating && !locked && takeNameAsk(initial.record!.id)) { nameField?.focus(); nameField?.select(); }
    return () => { if (!creating) void autosave.flush(); };
  });

  /** An edit to an existing record: a typed field waits for a pause, anything else saves now. */
  function edited(delay = 0) { if (!creating) autosave.change('', delay); }
  function typing(event: Event) {
    const field = event.target as HTMLInputElement;
    if (field.type !== 'checkbox' && field.type !== 'radio') edited(TYPING_MS);
  }
  function committed(event: Event) {
    const field = event.target as HTMLInputElement;
    if (field.type === 'checkbox' || field.type === 'radio') edited(); else if (!creating) void autosave.flush();
  }
  /** Archiving stops the agent: it still asks, and only a confirmed archive is saved. */
  async function pickStatus(next: AgentProfile['status']) {
    const existing = stored();
    if (existing && next === 'archived' && status !== 'archived' && !await confirmArchive(existing.name)) return;

    status = next;
    edited();
  }

  function stored(): AgentProfile | undefined {
    const id = initial.record?.id;
    return id ? view.snapshot?.profiles.find(r => r.id === id) : undefined;
  }

  /**
   * The record's save, its params built when `send` runs them. A profile's Settings tab saves beside
   * the runtime card, which may have moved the revision and the model since this form last saved:
   * keep the current route and revision, but only while every field this form edits is unchanged.
   * Anything else keeps the revision it read, so a stale form is refused rather than written over
   * newer values.
   */
  function save(send: Send): Promise<AgentProfile | null> {
    const fields = (r: AgentProfile) => JSON.stringify([r.name, r.domain, r.instructions, r.avatar, r.status]);
    return send(() => {
      const latest = stored();
      // Projects, a name and a status this form followed from elsewhere count as read, not as a stale copy.
      const projects = (r: AgentProfile) => projectKey(r.projectIds) === projectsRead || projectKey(r.projectIds) === projectKey(base?.projectIds);
      const unchanged = (r: AgentProfile, now: AgentProfile) => fields(now) === fields(r) || now.revision > r.revision && fields(now) === fields({ ...r, name: nameRead, status: statusRead });
      const rebase = !!latest && !!base && unchanged(base, latest) && projects(latest);
      const version = base ? { id: base.id, expectedRevision: (rebase ? latest! : base).revision } : {};
      return { ...version, value: { name, domain, instructions, avatar: avatar(), selection: creating || !rebase ? selection : latest!.selection, status, projectIds, ...(creating && rights ? { rights } : {}) } };
    });
  }
  async function create() {
    if (busy) return;
    saving = true;
    try {
      if (host !== view.store) return await createOn(host, { name, domain, instructions, avatar: avatar(), selection, status, projectIds, ...(rights ? { rights } : {}) });
      const result = await save(params => view.call('agents.profile.save', params()));
      if (result) ondone(result);
    } finally { saving = false; }
  }
  /** Reset, confirmed in the app's dialog; the form then shows what Boite put back. */
  async function reset() {
    const latest = stored() ?? profile;
    if (!latest) return;
    await autosave.flush();
    const result = await resetBuiltin(view, latest);
    if (!result) return;
    base = result;
    revisionRead = result.revision;
    nameRead = result.name; statusRead = result.status;
    ({ name, domain, instructions, status } = result);
    robot = robotOf(result.id, result.avatar) ?? seededRobot(result.id);
    robotTouched = false;
    picture = isAgentPicture(result.avatar) ? result.avatar.trim() : null;
    avatarChoice++;
  }
  /**
   * The image the owner picked becomes the agent's picture: shrunk here
   * (`pictureDataUrl`), stored by the core the agent lives on, then saved like
   * a robot. A new agent stores it on the machine picked so far; `createOn`
   * gives it to another one picked after.
   */
  async function importPicture(file: File | undefined) {
    if (!file || importing) return;
    importing = true; view.error = '';
    const choice = ++avatarChoice;
    try {
      const target = creating ? host : view.store;
      if (!target.client || target.connection !== 'ready') throw new Error(fill(strings.agents.machineUnreachable, { name: workspace.machines.find(m => m.store === target)?.label ?? strings.machines.local }));
      const dataUrl = await pictureDataUrl(file, AGENT_PICTURE_MAX_BYTES).catch(() => { throw new Error(labels.robot.pictureUnreadable); });
      const stored = await target.client.call('agents.picture.put', { dataUrl });
      agentPictures.remember(stored.avatar, dataUrl);
      if (choice !== avatarChoice) return;
      picture = stored.avatar;
      dressing = false;
      edited();
    } catch (error) {
      if (choice === avatarChoice) view.error = errorText(error);
    } finally {
      importing = false;
    }
  }
  async function write() {
    const result = await save(params => view.save('agents.profile.save', params));
    if (!result) return;
    base = result;
    // What its own save wrote is what the form last read.
    nameRead = result.name; statusRead = result.status;
  }
</script>

{#snippet actions()}
  <div class="agent-form-actions">
    <button class="primary" type="submit" disabled={busy || !name.trim() || !selection.accountId || !selection.model} data-testid="agent-save"><span class="ui-label">{labels.createAction}</span></button>
    <button type="button" class="ghost" onclick={oncancel}><span class="ui-label">{strings.common.cancel}</span></button>
  </div>
{/snippet}

<!-- Escape leaves the New mochi form as Cancel does; an open menu inside keeps its own Escape. -->
<!-- svelte-ignore a11y_no_noninteractive_element_interactions -->
<form class="agents-form" onsubmit={event => { event.preventDefault(); if (creating) void create(); else void autosave.flush(); }} oninput={typing} onchange={committed}
  onkeydown={event => { if (creating && event.key === 'Escape' && !event.defaultPrevented && !event.isComposing) { event.preventDefault(); event.stopPropagation(); oncancel(); } }} data-testid="agent-editor">
  <section class="card">
    {#if embedded}<h2>{labels.identity}{#if !creating}<SaveStatus save={autosave} />{/if}</h2>{/if}
    <!-- The robot and the name read as one identity: the picture beside the field that names it. -->
    <div class="agent-identity">
      <div class="agent-portrait">
        <AgentAvatar kind="profile" id={profile?.id ?? ''} {name} avatar={avatar()} size={72} lit={avatarLit({ open: true })} />
        <div class="agent-portrait-tools">
          <button type="button" class="ghost icon small" disabled={locked} title={labels.robot.shuffle} aria-label={labels.robot.shuffle} onclick={() => wearRobot(shuffledRobot(secureId(), robot.family))} data-testid="robot-shuffle"><Dices size={15} strokeWidth={1.75} /></button>
          <button type="button" class="ghost icon small" class:active={dressing} aria-pressed={dressing} disabled={locked} title={labels.robot.customize} aria-label={labels.robot.customize} onclick={() => { dressing = !dressing; }} data-testid="robot-customize"><Palette size={15} strokeWidth={1.75} /></button>
          <!-- Any image of the owner's in place of the robot: a file on the desktop, the gallery or the camera on a phone. -->
          <button type="button" class="ghost icon small" class:active={!!picture} disabled={importing || locked} title={labels.robot.picture} aria-label={labels.robot.picture} onclick={() => pictureInput?.click()} data-testid="agent-picture"><ImagePlus size={15} strokeWidth={1.75} /></button>
          <input bind:this={pictureInput} class="agent-picture-input" type="file" accept={AGENT_PICTURE_TYPES.join(',')} tabindex="-1" aria-hidden="true"
            oninput={event => event.stopPropagation()}
            onchange={event => { event.stopPropagation(); const input = event.currentTarget; const file = input.files?.[0]; input.value = ''; void importPicture(file); }}
            data-testid="agent-picture-input" />
        </div>
      </div>
      <label class="agent-field agent-identity-name">{labels.name}<input bind:this={nameField} required maxlength={AGENT_NAME_MAX} bind:value={name} placeholder={labels.namePlaceholder} readonly={locked} class:agent-locked-field={locked} data-testid="agent-name" /></label>
    </div>
    {#if dressing}
      <div class="agent-dressing">
        <RobotPicker {robot} onpick={wearRobot} />
        <button type="button" class="ghost small agent-add" onclick={() => { dressing = false; }}>{labels.robot.done}</button>
      </div>
    {/if}

    {#if embedded}<label class="agent-field">{#if merged}<span>{labels.domain}<small class="hint">{labels.roleHint}</small></span>{:else}{labels.domain}{/if}<input bind:value={domain} maxlength="500" placeholder={labels.rolePlaceholder} readonly={!!builtin || locked} class:agent-locked-field={!!builtin || locked} data-testid="agent-domain" /></label>{/if}
    {#if embedded && profile}<AgentDomains {view} agentId={profile.id} onlist={list => { domainCount = list.domains.length; }} {onnotebook} />{/if}
    {#if mergeText}
      <label class="agent-field"><span>{labels.commonRules}<small class="hint">{labels.commonRulesHint}</small></span><textarea bind:value={() => ownRules, value => { ownRules = value; instructions = joinMergedInstructions(mergeText, value); }} rows="4" maxlength={32000 - mergeText.boite.length - 2} data-testid="agent-instructions"></textarea></label>
      <details class="agent-merge-text" data-testid="agent-merge-text">
        <summary class="hint">{labels.mergeText}</summary>
        <pre>{mergeText.boite}</pre>
      </details>
    {:else}
      <label class="agent-field"><span>{merged && !creating ? labels.commonRules : labels.whatItDoes}{#if creating}<span class="hint">{labels.whatItDoesHint}</span>{:else if merged}<small class="hint">{labels.commonRulesHint}</small>{/if}</span><textarea bind:value={instructions} rows="4" maxlength="32000" placeholder={labels.instructionsPlaceholder} readonly={!!builtin || locked} class:agent-locked-field={!!builtin || locked} data-testid="agent-instructions"></textarea></label>
    {/if}
    {#if locked}<p class="hint agent-locked" data-testid="agent-guest-locked"><Lock size={12} strokeWidth={2} aria-hidden="true" />{labels.onComputer}</p>
    {:else if builtin}<p class="hint agent-locked" data-testid="agent-locked"><Lock size={12} strokeWidth={2} aria-hidden="true" />{labels.builtin.locked}</p>{/if}
    <!-- The projects it looks after: it follows their threads, starts new ones and answers for them. -->
    <AgentProjectPicker machines={projectMachines} bind:projectIds onchange={() => edited()} />
    {#if !builtin}<AgentRights {view} agent={creating ? null : stored() ?? profile ?? null} bind:draft={rights} />{/if}
    {#if embedded}
      <div class="agent-field"><span>{labels.status}</span>
        <Menu placement="bottom" label={labels.status} items={(builtin ? ['active', 'paused'] as const : ['active', 'paused', 'archived'] as const).map(id => ({ id, label: labels[id], checked: status === id, radio: true }))} onpick={id => void pickStatus(id as AgentProfile['status'])} testid="agent-status"><span class="ui-label">{labels[status]}</span></Menu>
      </div>
      {#if profile}<AgentMachine {view} agent={stored() ?? profile} />{/if}
      {#if profile}<AgentWhenItWrites {view} agent={stored() ?? profile} />{/if}
      {#if profile}<AgentHostAccess {view} agent={stored() ?? profile} />{/if}
      {#if builtin && view.store.owner}
        <div class="agent-field agent-reset">
          <span>{labels.builtin.reset}<small class="hint">{labels.builtin.resetHint}</small></span>
          <button type="button" class="danger" disabled={busy} onclick={() => void reset()} data-testid="agent-reset"><RotateCcw size={14} strokeWidth={1.75} /><span class="ui-label">{labels.builtin.reset}</span></button>
        </div>
      {/if}
    {/if}
  </section>
  {#if embedded && profile}<AgentConnectors {view} agent={stored() ?? profile} />{/if}

  {#if creating}
    <section class="card" data-testid="agent-runtime">
      <h2>{labels.runsHeading}</h2>
      <p class="hint">{labels.runsHint}</p>
      <div class="agent-rows">
        <div class="agent-row-field">
          <span class="agent-row-label">{labels.machine}</span>
          <div class="agent-row-value">
            {#if workspace.machines.length > 1}
              <Menu placement="bottom" label={labels.machine} items={hostItems} onpick={pickHost} testid="agent-machine">
                <span class="ui-label">{hostMachine ? listedName(hostMachine) : strings.machines.local}</span>
              </Menu>
            {:else}
              <span class="agent-machine" data-testid="agent-machine">{hostMachine ? listedName(hostMachine) : strings.machines.local}</span>
            {/if}
          </div>
        </div>
        {#if selection.accountId}
          <div class="agent-row-field">
            <span class="agent-row-label">{labels.modelLabel}</span>
            <div class="agent-row-value">
              <div class="agent-inline">
                {#key host}<ModelPicker store={host} choice={selection} onpick={patch => { selection = { ...selection, effort: null, ...patch }; }} />{/key}
                {#if effort?.levels.length}<EffortSlider levels={effort.levels} active={selection.effort ?? effort.default ?? null} onpick={id => { selection.effort = id; }} />{/if}
              </div>
              <span class="hint">{labels.identityHint}</span>
            </div>
          </div>
          <div class="agent-row-field">
            <span class="agent-row-label">{labels.permissions}</span>
            <div class="agent-row-value">
              <Menu placement="bottom" label={labels.permissions} items={PERMISSIONS.map(id => ({ id, label: modeWord(id, provider), hint: modeLabel(id, provider), checked: selection.permissionMode === id, radio: true }))} onpick={id => { selection.permissionMode = id as ExecutionSelection['permissionMode']; }}><span class="ui-label">{modeWord(selection.permissionMode, provider)}</span></Menu>
              {#if provider?.capabilities.approvals === false}<span class="hint">{labels.noApprovals}</span>
              {:else}<span class="hint" data-testid="agent-permission-hint">{modeHint(selection.permissionMode, provider)}</span>{/if}
            </div>
          </div>
        {:else}<p class="hint">{labels.noAccount}</p>{/if}
      </div>
    </section>

    <details class="card agent-more">
      <summary>{labels.advanced}</summary>
      <label class="agent-field">{labels.domain}<input bind:value={domain} maxlength="500" placeholder={labels.rolePlaceholder} /></label>
    </details>

    {@render actions()}
  {/if}
</form>
