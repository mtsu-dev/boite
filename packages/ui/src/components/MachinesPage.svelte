<script module lang="ts">
  import type { Store } from '../lib/store.svelte';
  /** The tab picked on a machine's page and the last link followed there, kept while Machines stays open through a remount. */
  const kept: { owner: Store | null; view: 'machines' | 'updates'; section: object | null } = { owner: null, view: 'machines', section: null };
</script>

<script lang="ts">
  import { desktopShell } from '../lib/shell-platform';
  import { lockedBy } from '../lib/policy';
  import { onDestroy, tick, untrack } from 'svelte';
  import { ConnectionGroup } from '../lib/connection-group.svelte';
  import { GroupLinks } from '../lib/group-links.svelte';
  import SettingsPageHeader from './SettingsPageHeader.svelte';
  import InfoTip from './InfoTip.svelte';
  import PolicyLock from './PolicyLock.svelte';
  import { ArrowUpRight, Check, Ellipsis, Trash2, ScanLine } from '@lucide/svelte';
  import Menu from './Menu.svelte';
  import { separator, type MenuItem } from '../lib/menu';
  import { listedName, machineHealth, machineName, workspace, machineIcons, type Machine } from '../lib/workspace.svelte';
  import { store as primary } from '../lib/store.svelte';
  import { confirm } from '../lib/confirm.svelte';
  import { fill, strings } from '../lib/strings';
  import { relativeTime } from '../lib/format';
  import MachineIcon from './MachineIcon.svelte';
  import GroupCard from './GroupCard.svelte';
  import MainMachine from './MainMachine.svelte';
  import UpdatesCard from './UpdatesCard.svelte';
  import ChannelChoice from './ChannelChoice.svelte';
  import { appUpdater, showAppUpdateUi } from '../lib/app-update.svelte';
  import { updateEverything } from '../lib/update-everything.svelte';
  import { machineUpdateFailures, machineUpdateState, type MachineUpdates, type MachineUpdateState } from '../lib/machine-updates';
  import PairMachine from './PairMachine.svelte';
  import MachineReconnect from './MachineReconnect.svelte';
  import WindowAllowlistCard from './WindowAllowlistCard.svelte';
  import WindowExclusionsCard from './WindowExclusionsCard.svelte';
  import type { ServerUpdateStatus } from '@boite/contracts';
  /** `store`: the machine whose windows the page's last cards change, this window's own. */
  let { mobile = false, showTitle = true, onopenthread, store: here }: { mobile?: boolean; showTitle?: boolean; onopenthread?: () => void; store?: Store } = $props();
  /**
   * The switches a machine of a group holds for itself: whether the agents of
   * the other machines may start threads there (`groupThreads`), and whether
   * their bots may look after the projects their owner entrusted to them
   * there (`groupBots`), and whether their agents may run builds there
   * (`groupBuilds`, for a machine with a fleet). Drawn for a member this client owns and reaches, once the group has another machine.
   */
  function groupThreadsShown(machine: Machine, owner: Store, coreId: string | undefined): boolean {
    const store = machine.store;
    return coreId !== undefined && (owner.group?.cores.length ?? 0) > 1 && owner.group?.cores.some(core => core.coreId === coreId) === true
      && store.owner && store.connection === 'ready' && store.settings !== null;
  }
  /** The thread a failure on that machine was about: opening it shows the cause in its chat, and clears the line. */
  function openFailedThread(machine: Machine) {
    const owner = machine.store;
    const threadId = owner.errorThreadId;
    if (!threadId) return;
    owner.error = null;
    onopenthread?.();
    void workspace.select(owner, threadId);
  }
  /**
   * Two tabs: the machines, their group and the ways to connect one first,
   * where a link to this page lands; the updates beside them. A link to the
   * updates card opens its tab, a link to any other card the machines'.
   */
  type View = 'machines' | 'updates';
  const VIEWS: View[] = ['machines', 'updates'];
  const uid = $props.id();
  /** The tab this page shows first: the one picked on this machine's page before it was drawn again, else the machines. */
  function firstView(): View { return kept.owner === (here ?? primary) ? kept.view : 'machines'; }
  let view = $state<View>(firstView());
  const asked = $derived((here ?? primary).settingsSection);
  $effect(() => {
    const section = asked;
    // A link is followed once: the page drawn again (the window crossing the phone width) keeps the tab picked since.
    if (section && section !== kept.section) untrack(() => { kept.section = section; view = section.id === 'updates' ? 'updates' : 'machines'; });
  });
  $effect(() => { kept.owner = here ?? primary; kept.view = view; });
  onDestroy(() => {
    const owner = here ?? primary;
    // Svelte still exposes the outgoing tab during teardown. Once navigation
    // commits, only a desktop/phone remount should keep the selected tab.
    queueMicrotask(() => {
      if (kept.owner === owner && (owner.page !== 'settings' || owner.settingsTab !== 'machines')) kept.owner = null;
    });
  });
  /** What the updates tab would install, counted on its label so the tab beside says it without being open. */
  const pending = $derived(updateEverything.plan.reduce((count, machine) => count + machine.parts.filter((part) => part.startable).length, 0));
  function tabKey(event: KeyboardEvent) {
    const at = VIEWS.indexOf(view);
    const next = event.key === 'ArrowRight' ? VIEWS[(at + 1) % VIEWS.length]
      : event.key === 'ArrowLeft' ? VIEWS[(at + VIEWS.length - 1) % VIEWS.length]
      : event.key === 'Home' ? VIEWS[0] : event.key === 'End' ? VIEWS[VIEWS.length - 1] : null;
    if (!next) return;
    event.preventDefault();
    view = next;
    void tick().then(() => document.getElementById(`${uid}-tab-${next}`)?.focus());
  }
  const migration = new ConnectionGroup(workspace);
  onDestroy(() => migration.stop());
  const groupStore = $derived((migration.source && workspace.machines.includes(migration.source) ? migration.source.store : null) ?? workspace.machines.find(machine => machine.store.group)?.store ?? workspace.active);
  const groupStores = $derived.by(() => {
    const groups = new Map<string, Store>();
    for (const store of [groupStore, ...workspace.machines.map(machine => machine.store)]) {
      if (!store.group) continue;
      const previous = groups.get(store.group.id);
      // The card draws the device link of the store it is given: one that just minted a link (Tailscale on Advanced) shows it.
      if (!previous || !previous.owner && store.owner || store.owner && store.deviceInvite !== null && previous.deviceInvite === null) groups.set(store.group.id, store);
    }
    return groups.size ? [...groups.values()] : [groupStore];
  });
  function machinesOf(owner: Store): Machine[] {
    return workspace.machines.filter(machine => {
      const groupId = machine.store.group?.id ?? machine.groupId;
      return groupId ? groupId === owner.group?.id : owner === groupStores[0];
    });
  }
  $effect(() => {
    for (const machine of workspace.machines) {
      void machine.store.connection;
      void machine.store.groupKnown;
    }
    untrack(() => void migration.merge());
  });
  let memberRepair = $state(false);
  let customizing = $state<string | null>(null);
  /** The machine whose name was emptied: the row says it keeps its name instead of reverting in silence. */
  let nameRefused = $state<string | null>(null);
  /** The machine whose name field holds as much as a name may: the row says so rather than drop what is typed past it. */
  let nameFull = $state<string | null>(null);
  const NAME_MAX = 80;
  let pairingForm = $state<{ startAdding: () => void }>();
  /**
   * A machine that tried and did not answer is out of reach, a laptop shut or
   * a server switched off: its row goes grey and keeps only what works without
   * it, its name, its icon and its removal. The client still retries behind it
   * and the row comes back by itself. A machine that refused this device's key
   * keeps its own repair flow instead. One the user depended on (`lost`: this
   * PC, the window's own machine, a turn still running there) stays a warning,
   * in red with its error, as the footer's machine menu shows it.
   */
  const away = (machine: Machine): 'offline' | 'lost' | null => {
    if (machine.store.pairingRequired) return null;
    const health = machineHealth(machine, workspace.active);
    const coreId = GroupLinks.coreOf(machine);
    const route = coreId === undefined ? undefined : workspace.groups.states[coreId];
    if (health === 'connecting' && (route === 'unreachable' || route === 'insecure')) return 'offline';
    return health === 'offline' || health === 'lost' ? health : null;
  };

  const thisName = $derived.by(() => { const machine = workspace.machines.find((m) => m.store === here); return machine ? machineName(machine) : strings.connection.current; });

  function updates(machine: Machine): MachineUpdates | null {
    const store = machine.store;
    if (store.connection !== 'ready') return null;
    return {
      server: store.localCore ? null : store.serverUpdater.busy ? { phase: 'checking' }
        : store.serverUpdater.error ? { phase: 'error', error: store.serverUpdater.error } : store.serverUpdater.snapshot,
      // Another machine's desktop app counts once its window reports it, where it can be updated from here.
      app: store.localCore ? (showAppUpdateUi() && appUpdater.snapshot.phase !== 'error' ? appUpdater.snapshot : null)
        : store.core?.os === 'windows' ? (store.serverUpdater.desktopFailure ? { phase: 'error', error: store.serverUpdater.desktopFailure.message } : store.serverUpdater.desktop) : null,
      agents: store.owner ? store.harnessUpdates : []
    };
  }
  /** The version the updates card heads with: a row repeats it only where it differs. */
  const headVersion = $derived(showAppUpdateUi() && appUpdater.snapshot.supported ? appUpdater.snapshot.currentVersion : workspace.active.core?.version ?? '');
  const updateLabels: Record<MachineUpdateState, string> = {
    failed: strings.machines.updateFailed,
    updating: strings.providerSettings.updating,
    available: strings.harnessUpdates.availableShort,
    checking: strings.harnessUpdates.checking,
    current: strings.serverUpdate.current
  };
  /** Docker and hand-made installs update by their own command, and a server too old for the button once by hand: the row says how. */
  function byHand(machine: Machine): string | null {
    if (machine.store.localCore || !machine.store.owner) return null;
    if (machine.store.serverUpdater.legacy) return strings.serverUpdate.legacy;
    const state = machine.store.serverUpdater.snapshot;
    if (!state || ['systemd', 'android'].includes(state.mode) || state.phase !== 'available') return null;
    return state.mode === 'docker' ? `${strings.serverUpdate.docker} docker compose pull && docker compose up -d` : strings.serverUpdate.manual;
  }

  /**
   * A managed server's channel, chosen on its row as the card chooses the
   * app's: the server reports whether it keeps one (`choosesChannel`). Docker,
   * hand-made and Android servers keep their own, and an older core says nothing.
   */
  function serverChannel(machine: Machine) {
    const store = machine.store;
    const state = store.serverUpdater.snapshot;
    return !store.localCore && store.owner && store.connection === 'ready' && state?.choosesChannel === true ? state : null;
  }
  /**
   * The row says the server moved by itself while that move is under way, and
   * how it ends; the marker of a past move is history and says nothing here.
   */
  function moveNote(state: ServerUpdateStatus): string | null {
    const move = state.pendingMove;
    if (!move) return null;
    const end = state.phase === 'blocked' ? strings.appUpdate.movedBlocked
      : move.install === 'auto' ? strings.serverUpdate.movedInstalls : move.install === 'waits' ? strings.serverUpdate.movedWaits : null;
    return [fill(strings.serverUpdate.moved, { version: move.from }), end].filter(Boolean).join(' ');
  }

  /** The machines with something of their own on the Updates tab: a channel to choose, a failure to read and retry. */
  const machineUpdates = $derived(workspace.machines.flatMap((machine) => {
    const readings = updates(machine);
    const failures = readings ? machineUpdateFailures(readings) : [];
    const channel = away(machine) !== null ? null : serverChannel(machine);
    return channel || failures.length > 0 ? [{ machine, channel, moved: channel && moveNote(channel), failures }] : [];
  }));

  /** The form already on the page takes it; a second one is drawn only when none is. */
  const topForm = $derived(!desktopShell() && groupStore.principal !== 'owner' && !workspace.machines.some(machine => machine.store.connection === 'ready'));
  async function repair() {
    if (!topForm) {
      memberRepair = true;
      await tick();
    }
    pairingForm?.startAdding();
  }

  /**
   * A machine's row menu: the two switches it holds for the group, each named
   * in full with its explanation under the name (a finger has no hover), then
   * its removal. One menu per row rather than a column of unnamed switches per
   * machine.
   */
  function optionsOf(machine: Machine, shared: boolean): MenuItem[] {
    const settings = machine.store.settings;
    const locked = lockedBy(machine.store.policy, 'network.groups') !== null;
    const items: MenuItem[] = shared ? [
      { id: 'threads', label: strings.machines.groupThreads, hint: strings.machines.groupThreadsBrief, checked: settings?.groupThreads === true, disabled: locked, testid: 'machine-group-threads-switch' },
      { id: 'bots', label: strings.machines.groupBots, hint: strings.machines.groupBotsBrief, checked: settings?.groupBots === true, disabled: locked, testid: 'machine-group-bots-switch' },
      ...(machine.store.core?.features?.fleet ? [{ id: 'builds', label: strings.machines.groupBuilds, hint: strings.machines.groupBuildsBrief, checked: settings?.groupBuilds === true, disabled: locked, testid: 'machine-group-builds-switch' }] : [])
    ] : [];
    if (machine.store !== primary) items.push(...(items.length ? [separator()] : []), { id: 'remove', label: strings.machines.remove, glyph: Trash2, danger: true, testid: 'machine-remove' });
    return items;
  }

  function pickOption(machine: Machine, owner: Store, id: string) {
    const settings = machine.store.settings;
    if (id === 'threads') void machine.store.saveSettings({ groupThreads: settings?.groupThreads !== true });
    else if (id === 'bots') void machine.store.saveSettings({ groupBots: settings?.groupBots !== true });
    else if (id === 'builds') void machine.store.saveSettings({ groupBuilds: settings?.groupBuilds !== true });
    else if (id === 'remove') void removeMachine(machine, owner);
  }

  /** Removing a member ends its group membership and forgets its connection on this client. */
  async function removeMachine(machine: Machine, owner: Store) {
    const groupId = owner.group?.id;
    const member = workspace.machines.find(candidate => candidate.id === machine.id);
    const coreId = member && GroupLinks.coreOf(member);
    const grouped = coreId !== undefined && owner.group?.cores.some(core => core.coreId === coreId);
    const ok = await confirm.ask({
      title: fill(grouped ? strings.group.removeTitle : strings.machines.removeTitle, { machine: machine.label }),
      body: grouped ? strings.group.removeBody : strings.machines.removeBody,
      confirmLabel: strings.machines.remove,
      cancelLabel: strings.common.cancel,
      danger: true
    });
    if (!ok) return;
    if (grouped && (!owner.owner || owner.group?.id !== groupId)) return;
    if (coreId && owner.owner && owner.group?.cores.some(core => core.coreId === coreId)) {
      const removed = coreId === owner.group.self ? await owner.leaveGroup() : await owner.removeFromGroup(coreId);
      if (!removed) return;
    }
    await workspace.remove(machine.id);
  }
</script>

<div class="page machines-page" data-testid="machines-page">
  <!-- The title and its button belong to the section: a link to the machines lands on them, not under them. -->
  <section class="connections-section" id="settings-machines" aria-label={strings.machines.heading}>
  {#if showTitle}<SettingsPageHeader title={strings.settings.tabs.machines} page="machines" />{/if}

  <div class="segmented view-tabs" role="tablist" tabindex="-1" aria-label={strings.machines.tabs.label} data-testid="machines-tabs" onkeydown={tabKey}>
    {#each VIEWS as id (id)}
      <button type="button" role="tab" id="{uid}-tab-{id}" aria-selected={view === id} aria-controls="{uid}-panel-{id}" tabindex={view === id ? 0 : -1}
        class:on={view === id} data-testid="machines-tab-{id}" onclick={() => (view = id)}
      ><span class="ui-label">{strings.machines.tabs[id]}</span>{#if id === 'updates' && pending > 0}<span class="pending" data-testid="machines-tab-pending" title={fill(strings.machines.tabs.pending, { count: String(pending) })}
        ><span aria-hidden="true">{pending}</span><span class="visually-hidden">{fill(strings.machines.tabs.pending, { count: String(pending) })}</span></span>{/if}</button>
    {/each}
  </div>

  {#if view === 'updates'}
  <div class="panel" role="tabpanel" id="{uid}-panel-updates" aria-labelledby="{uid}-tab-updates" data-testid="machines-panel-updates">
    <UpdatesCard />
  </div>
  {:else}
  <div class="panel" role="tabpanel" id="{uid}-panel-machines" aria-labelledby="{uid}-tab-machines" data-testid="machines-panel-machines">
    <!-- A device of a group has nothing to add: its group brings every machine. One that reaches none adds itself here. -->
    {#if topForm}<PairMachine {mobile} bind:this={pairingForm} />{/if}
    {#each groupStores as owner (owner.group?.id ?? 'ungrouped')}
    <GroupCard store={owner} {mobile} migration={owner === groupStores[0] ? migration : undefined}>
    <ul class="machines">
      {#each machinesOf(owner) as machine (machine.id)}
        {@const coreId = GroupLinks.coreOf(machine)}
        {@const group = owner.group}
        {@const member = group?.cores.find(core => core.coreId === coreId)}
        {@const lastSeenAt = member && group ? workspace.groups.lastSeen(group.id, member) : undefined}
        {@const findingRoute = coreId !== undefined && workspace.groups.states[coreId] === 'connecting'}
        {@const readings = updates(machine)}
        {@const state = readings && machineUpdateState(readings)}
        {@const failures = readings ? machineUpdateFailures(readings) : []}
        {@const failure = failures[0]}
        {@const failureLabel = failure?.source === 'agent' && failure.phase ? strings.machines.updatePhaseFailed[failure.phase] : strings.machines.updateFailed}
        {@const gone = away(machine) !== null}
        {@const carrier = GroupLinks.carrier(machine, workspace.machines)}
        {@const home = coreId !== undefined && owner.group?.settingsHome === coreId}
        {@const bots = coreId !== undefined && owner.group?.botsHome === coreId}
        {@const manual = byHand(machine)}
        {@const shared = groupThreadsShown(machine, owner, coreId)}
        {@const options = optionsOf(machine, shared && !gone)}
        <li data-core-id={coreId} class="machine-card" class:away={gone} class:lost={away(machine) === 'lost'} data-testid="machine-card" data-group-member={coreId && owner.group?.cores.some(core => core.coreId === coreId) ? "true" : undefined} data-machine-id={machine.id} data-away={away(machine) ?? undefined}>
          <div class="main">
            <button
              class="ghost logo"
              data-testid="machine-customize"
              aria-label={strings.machines.icon}
              title={strings.machines.icon}
              aria-expanded={customizing === machine.id}
              onclick={() => (customizing = customizing === machine.id ? null : machine.id)}
            ><MachineIcon icon={machine.icon} os={machine.store.core?.os} size={18} /></button>
            <div class="identity">
              <span class="title">
                <input class="machine-name" data-testid="machine-rename" aria-label={strings.machines.label} value={machineName(machine)} maxlength={NAME_MAX} size={Math.max(4, machineName(machine).length)}
                  dir="auto" title={machineName(machine)}
                  aria-invalid={nameRefused === machine.id} aria-describedby={nameRefused === machine.id ? `machine-name-refused-${machine.id}` : undefined}
                  oninput={(event) => { if (nameRefused === machine.id) nameRefused = null; nameFull = event.currentTarget.value.length >= NAME_MAX ? machine.id : null; }}
                  onchange={(event) => { nameRefused = event.currentTarget.value.trim() ? null : machine.id; workspace.customize(machine.id, event.currentTarget.value, machine.icon); event.currentTarget.value = machineName(machine); }}
                  onblur={() => { nameFull = null; if (nameRefused === machine.id) nameRefused = null; }}
                  onkeydown={(event) => { if (event.key === 'Escape' && (nameRefused === machine.id || event.currentTarget.value !== machineName(machine))) { event.preventDefault(); event.currentTarget.value = machineName(machine); nameRefused = null; nameFull = null; } }} />
                {#if listedName(machine) !== machineName(machine)}<span class="you" data-testid="machine-you">{strings.machines.youTag}</span>{/if}
                {#if home}<span class="badge" data-testid="machine-home">{strings.machines.homeBadge}</span>{/if}
                {#if bots}<span class="badge" data-testid="machine-bots">{strings.machines.botsBadge}</span>{/if}
              </span>
              {#if nameRefused === machine.id}<span class="name-refused" id="machine-name-refused-{machine.id}" role="alert" data-testid="machine-rename-empty">{fill(strings.machines.nameEmpty, { machine: machineName(machine) })}</span>
              {:else if nameFull === machine.id}<span class="name-full" role="status" data-testid="machine-rename-full">{fill(strings.machines.nameMax, { count: String(NAME_MAX) })}</span>{/if}
              <span class="meta" title={machine.store.localCore ? undefined : carrier !== undefined ? fill(strings.group.through, { machine: machineName(carrier) }) : machine.id}>
                <span class="dot" class:ready={machine.store.connectionShown === 'ready'} aria-hidden="true"></span>
                <span class="status ui-label" class:ready={machine.store.connectionShown === 'ready'} data-testid="machine-card-status">{machine.store.pairingRequired ? strings.mobile.pairingRequired : findingRoute && machine.store.connectionShown !== 'ready' ? strings.group.connecting : gone ? fill(strings.machines.offlineLine, { machine: machineName(machine) }) : carrier !== undefined && machine.store.connectionShown === 'ready' ? fill(strings.group.relayed, { machine: machineName(carrier) }) : strings.connection[machine.store.connectionShown]}</span>
                {#if gone && !findingRoute && lastSeenAt !== undefined}<time class="last-seen" datetime={new Date(lastSeenAt).toISOString()}>{fill(strings.group.memberLastSeen, { date: relativeTime(lastSeenAt) })}</time>{/if}
                {#if machine.store.connectionShown === 'ready' && machine.store.core?.version && machine.store.core.version !== headVersion}<span class="version" data-testid="machine-version">{machine.store.core.version}</span>{/if}
                <!-- A current machine shows a quiet check, its words for a screen reader: a word on every row
                     repeated the Updates tab's "Up to date". Other states say themselves and open that tab. -->
                {#if state === 'current'}<span class="updates" data-testid="machine-updates-state" data-state={state} title={strings.serverUpdate.current}><Check size={14} aria-hidden="true" /><span class="visually-hidden">{updateLabels[state]}</span></span>
                {:else if state}<button type="button" class="updates ui-label link" data-testid="machine-updates-state" data-state={state} aria-controls="{uid}-panel-updates" onclick={() => (view = 'updates')}>{failure ? failureLabel : updateLabels[state]}</button>{/if}
                {#if manual}<InfoTip topic={strings.serverUpdate.manualTitle} text={manual} />{/if}
              </span>
            </div>
            <div class="actions">
              {#if machine.store.pairingRequired}
                <button class="ghost small" data-testid="machine-repair" onclick={() => void repair()}><ScanLine size={15} /><span class="ui-label">{strings.mobile.pairAgain}</span></button>
              {:else if machine.store.connectionShown === 'closed' || gone}
                <!-- The remedy beside an offline state: a closed client opens again, one waiting out its backoff tries now; the row comes back by itself. -->
                <MachineReconnect store={machine.store} testid="machine-reconnect" inline />
              {/if}
              <!-- The machine already open has nowhere to go, and one out of reach has nothing to open. -->
              {#if machine.store !== workspace.active && !gone}
                <button class="ghost small" data-testid="machine-open" onclick={() => void workspace.select(machine.store)}
                  ><span class="ui-label">{strings.machines.open}</span><ArrowUpRight size={13} /></button
                >
              {/if}
            </div>
            <!-- The row's menu keeps the name's line on a phone too, where the actions wrap under it. -->
            {#if shared || options.length > 0}
              <div class="row-end">
                {#if shared}<PolicyLock store={machine.store} keys={['network.groups']} />{/if}
                {#if options.length > 0}
                  <!-- Its own cap: the default, 45 % of a short window, hid Remove under a scroll with room left above. -->
                  <Menu items={options} onpick={(id) => pickOption(machine, owner, id)} label={fill(strings.machines.options, { machine: machineName(machine) })} heading={machineName(machine)} placement="bottom" align="end" variant="ghost" switches={shared && !gone} cap={320} testid="machine-menu">
                    <Ellipsis size={16} />
                  </Menu>
                {/if}
              </div>
            {/if}
          </div>
          <div class="disclosure-fold" class:open={customizing === machine.id} inert={customizing !== machine.id}>
            <div>
              <div class="icon-choices" role="group" aria-label={strings.machines.icon}>
                {#each machineIcons as icon (icon)}
                  <button class="ghost icon" class:chosen={machine.icon === icon} data-testid="machine-icon-{icon}" aria-label={strings.machines.icons[icon]} title={strings.machines.icons[icon]} aria-pressed={machine.icon === icon} onclick={() => workspace.customize(machine.id, machine.label, icon)}><MachineIcon {icon} size={17} /></button>
                {/each}
              </div>
            </div>
          </div>
          {#if mobile && machine.store.pairingRequired && (machine.store.error === strings.errors.unpaired || machine.store.error === strings.errors.revoked)}
            <p class="pair-hint">{strings.mobile.pairInstalled}</p>
          <!-- A thread's failure carries the thread's title, never its cause: say it is a thread, and open it. -->
          {:else if machine.store.error && machine.store.errorThreadId}
            <div class="error thread-failed" data-testid="machine-thread-failed">
              <p>{fill(strings.machines.threadFailed, { thread: machine.store.error })}</p>
              <button class="ghost small" data-testid="machine-thread-failed-open" onclick={() => openFailedThread(machine)}><span class="ui-label">{strings.notify.openThread}</span><ArrowUpRight size={13} /></button>
            </div>
          <!-- A remote machine switched off has nothing to explain; this PC's own core failing to start does. A call that found it away repeats its status. -->
          <!-- A notice about this device, not this machine, stays in its toast. -->
          {:else if machine.store.error && !machine.store.errorDevice && away(machine) !== 'offline' && !(away(machine) === 'lost' && machine.store.errorOffline)}<p class="error">{machine.store.error}</p>{/if}
        </li>
      {/each}
    </ul>
    </GroupCard>
    {/each}
    {#if memberRepair}<PairMachine {mobile} bind:this={pairingForm} onpaired={() => memberRepair = false} />{/if}

  </div>
  {/if}
  </section>

  <!-- The page's own cards, under the tab they belong to, stay the page's children: settings.css draws a card that way. -->
  {#if view === 'updates'}
  <!-- What only one machine answers, under its name: a managed server's channel, and what failed there with its retry. -->
  {#if machineUpdates.length > 0}
    <section class="card machine-updates" aria-labelledby="{uid}-by-machine" data-testid="machine-updates">
      <h2 id="{uid}-by-machine">{strings.machines.tabs.byMachine}</h2>
      <ul class="machines">
        {#each machineUpdates as { machine, channel, moved, failures } (machine.id)}
          <li class="machine-card" data-testid="machine-updates-row" data-machine-id={machine.id}>
            <div class="main">
              <span class="logo"><MachineIcon icon={machine.icon} os={machine.store.core?.os} size={18} /></span>
              <span class="identity"><span class="title update-name">{listedName(machine)}</span></span>
            </div>
            {#if channel}
              <div class="server-channel" data-testid="machine-server-channel">
                <ChannelChoice channel={channel.channel} testid="machine-server-channel"
                  disabled={machine.store.serverUpdater.busy || ['downloading', 'waiting', 'installing'].includes(channel.phase)}
                  onchoose={(next, consent) => machine.store.serverUpdater.setChannel(next, consent)} />
                {#if moved}<p class="note" data-testid="machine-server-moved">{moved}</p>
                {:else if channel.phase === 'blocked' && channel.version}<p class="note" data-testid="machine-server-blocked">{fill(strings.appUpdate.blocked, { version: channel.version })}</p>{/if}
              </div>
            {/if}
            {#each failures as failure}
              <div class="error update-failure" role="alert" data-testid="machine-update-failure">
                <span>{failure.source === 'agent' ? failure.name : strings.machines.updateSource[failure.source]}{failure.reason ? ` · ${failure.reason}` : ''}</span>
                {#if failure.source === 'server' && (machine.store.serverUpdater.error || !machine.store.serverUpdater.snapshot?.version)}
                  <button type="button" class="ghost small" disabled={machine.store.serverUpdater.busy} onclick={() => void machine.store.serverUpdater.load(true)}><span class="ui-label">{strings.common.retry}</span></button>
                {/if}
              </div>
            {/each}
          </li>
        {/each}
      </ul>
    </section>
  {/if}
  {:else}
  <!-- Chosen on the device itself, a phone included: it says where that device opens. -->
  <MainMachine />

  <!-- What agents may see on this window's machine, the task these cards serve . -->
  {#if here?.owner}
    <p class="scope cards-scope" data-testid="machines-windows-scope">{fill(strings.machines.scopeOn, { machine: thisName })}</p>
    <WindowAllowlistCard store={here} />
    <WindowExclusionsCard store={here} />
  {/if}
  {/if}
</div>

<style>
  .machines-page > :global(*) { max-width: var(--settings-width); }
  /* The windows cards' machine, over their first title's room. */
  .cards-scope { display: flex; margin: var(--space-8) 0 0; }
  /* A phone wraps that title onto a second line, which grows up over the caption: leave it a line of its own. */
  @media (max-width: 720px), (pointer: coarse) and (max-width: 960px) and (max-height: 500px) { .cards-scope { padding-bottom: var(--card-head); } }
  .connections-section { scroll-margin-top: 24px; }
  .panel > :global(.card) { margin-bottom: 20px; }
  .view-tabs { display: flex; width: fit-content; margin-bottom: var(--space-4); }
  .view-tabs button { display: inline-flex; align-items: center; gap: 6px; padding: 0 14px; }
  .pending {
    min-width: 18px;
    height: 18px;
    padding: 0 5px;
    border-radius: var(--radius-full);
    background: var(--color-accent);
    color: var(--color-accent-ink);
    font-size: var(--text-xs);
    font-weight: 600;
    line-height: 18px;
    text-align: center;
  }

  .machines {
    list-style: none;
    margin: 0;
    padding: 0;
    scroll-margin-top: 24px;
  }
  .machine-card {
    display: flex;
    flex-direction: column;
    padding: 10px 0;
    border-bottom: 1px solid var(--color-border);
  }
  /* Rules separate machines; the group card's own edge closes the list. */
  .machine-card:last-child { border-bottom: 0; }
  .main {
    display: flex;
    align-items: center;
    gap: 12px;
    min-height: 40px;
  }
  .row-end { flex: none; display: flex; align-items: center; gap: 4px; }
  .logo {
    display: grid;
    place-items: center;
    width: 36px;
    height: 36px;
    padding: 0;
    border-radius: var(--radius-md);
    background: var(--color-surface-3);
    color: var(--color-muted-foreground);
    flex: none;
  }
  .logo:hover,
  .logo[aria-expanded='true'] {
    color: var(--color-foreground);
    box-shadow: inset 0 0 0 1px var(--color-edge);
  }
  .identity {
    flex: 1;
    min-width: 0;
    display: flex;
    flex-direction: column;
    gap: 2px;
  }
  .title {
    display: flex;
    align-items: center;
    gap: 6px;
    min-width: 0;
  }
  /* A name that reads as a title until it is clicked, as wide as the name. */
  .machine-name {
    width: auto;
    min-width: 0;
    max-width: 100%;
    height: var(--control-sm);
    padding: 0 6px;
    margin-left: -6px;
    font-weight: 600;
    background: transparent;
    border-color: transparent;
    field-sizing: content;
    /* A name wider than the row ends in an ellipsis until it is edited; its title holds it whole. */
    text-overflow: ellipsis;
  }
  .machine-name:focus { text-overflow: clip; }
  .name-refused { font-size: var(--text-xs); color: var(--color-danger); }
  .name-full { font-size: var(--text-xs); color: var(--color-muted-foreground); }
  .machine-name:hover {
    border-color: var(--color-border);
  }
  .machine-name:focus {
    background: var(--color-surface-2);
  }
  .you {
    flex: none;
    color: var(--color-muted-foreground);
    font-size: var(--text-sm);
    margin-left: -4px;
  }
  .badge {
    flex: none;
    padding: 1px 7px;
    border-radius: var(--radius-sm);
    background: var(--color-active);
    color: var(--color-foreground);
    font-size: var(--text-xs);
    font-weight: 400;
  }
  .meta {
    display: flex;
    align-items: center;
    gap: 6px;
    min-width: 0;
    font-size: var(--text-xs);
    color: var(--color-subtle);
  }
  .dot {
    width: 6px;
    height: 6px;
    border-radius: 50%;
    background: var(--color-caution);
    flex: none;
  }
  .dot.ready {
    background: var(--color-success);
  }
  .status {
    color: var(--color-caution);
    flex: none;
  }
  .status.ready {
    color: var(--color-success);
  }
  .version {
    font-variant-numeric: tabular-nums;
    color: var(--color-muted-foreground);
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
    min-width: 0;
  }
  .version::before,
  .last-seen::before,
  .updates::before { content: '·'; margin-right: 6px; color: var(--color-subtle); font-family: var(--font-sans); }
  /* Under the name, where the icon choices open: the channel, then what it says about it. */
  .server-channel { display: flex; flex-wrap: wrap; align-items: center; gap: 6px 12px; margin: 8px 0 0 48px; }
  .server-channel .note { margin: 0; flex: 1 1 260px; min-width: 0; color: var(--color-muted-foreground); font-size: var(--text-sm); overflow-wrap: anywhere; }
  .update-failure { display: flex; flex-wrap: wrap; align-items: center; justify-content: space-between; gap: 4px 12px; }
  /* Out of reach: still named and still removable, its state the words a project card's head says ("Builder is
     offline", MachineOffline.svelte) after the status grammar's grey dot, Reconnect among the row's actions. */
  .away .logo { opacity: 0.5; }
  .away .machine-name { color: var(--color-muted-foreground); }
  .away .dot { background: var(--color-muted-foreground); }
  .away .status { color: var(--color-muted-foreground); }
  .lost .dot { background: var(--color-danger); }
  .lost .status { color: var(--color-danger); }
  /* What the machine has to say about its updates, after its connection. */
  .updates { color: var(--color-muted-foreground); overflow: hidden; text-overflow: ellipsis; white-space: nowrap; flex: none; }
  .updates[data-state='current'] { display: inline-flex; align-items: center; overflow: visible; }
  .updates[data-state='available'] { color: var(--color-foreground); }
  .updates[data-state='failed'] { color: var(--color-danger); }
  /* A state with something to do opens the Updates tab, read as a link inside the line. */
  button.updates {
    height: auto;
    min-height: 0;
    padding: 0;
    border: 0;
    background: none;
    font-size: inherit;
    text-decoration: underline dotted;
    text-underline-offset: 3px;
    cursor: pointer;
  }
  .update-name { font-weight: 500; overflow-wrap: anywhere; }
  .actions {
    display: flex;
    align-items: center;
    gap: 2px;
    flex: none;
  }
  .icon-choices {
    display: flex;
    flex-wrap: wrap;
    gap: 4px;
    padding: 8px 0 2px 48px;
  }
  .icon-choices .chosen {
    color: var(--color-foreground);
    background: var(--color-surface-3);
    box-shadow: inset 0 0 0 1px var(--color-border);
  }
  .error {
    color: var(--color-danger);
    font-size: var(--text-sm);
    overflow-wrap: anywhere;
    margin: 6px 0 0 48px;
  }
  .thread-failed {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 10px;
  }
  .thread-failed p { margin: 0; min-width: 0; }
  .thread-failed button { flex: none; }
  .pair-hint { color: var(--color-muted-foreground); font-size: var(--text-sm); line-height: 1.6; margin: 12px 0 0; }
  @media (max-width: 720px), (pointer: coarse) and (max-width: 960px) and (max-height: 500px) {
    .machines-page {
      padding: 16px;
    }
    /* The name keeps the first line; what else the row offers goes under it. */
    .main {
      flex-wrap: wrap;
    }
    .identity { flex: 1 1 140px; }
    .meta { flex-wrap: wrap; gap: 2px 10px; }
    .version::before,
    .last-seen::before,
    .updates::before { content: none; }
    .actions {
      order: 3;
      width: 100%;
      justify-content: flex-end;
    }
    .actions:empty {
      display: none;
    }
    .actions button {
      min-height: var(--touch-target);
    }
    .row-end :global(.trigger) { min-width: var(--touch-target); min-height: var(--touch-target); }
    .row-end { order: 2; }
    .icon-choices,
    .error,
    .server-channel {
      padding-left: 0;
      margin-left: 0;
    }
  }
</style>
