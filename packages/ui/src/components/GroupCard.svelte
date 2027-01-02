<script lang="ts">
  import { lockedBy } from '../lib/policy';
  import { untrack, type Snippet } from 'svelte';
  import type { ConnectionGroup } from '../lib/connection-group.svelte';
  import { RpcErrorCode, type GroupCore, type GroupDevice } from '@boite/contracts';
  import { errorText } from '../lib/errors';
  import { RpcFailure } from '../lib/rpc-error';
  import { ChevronDown, Globe, LogOut, Plus, Smartphone, Trash2 } from '@lucide/svelte';
  import AddDevice from './AddDevice.svelte';
  import Menu from './Menu.svelte';
  import { confirm } from '../lib/confirm.svelte';
  import { GroupLinks } from '../lib/group-links.svelte';
  import { DateFormat } from '../lib/date-format';
  import { formatLocale } from '../lib/i18n.svelte';
  import { relativeTime } from '../lib/format';
  import { fill, strings } from '../lib/strings';
  import type { Store } from '../lib/store.svelte';
  import { listedName, workspace } from '../lib/workspace.svelte';
  import InfoTip from './InfoTip.svelte';
  import PolicyLock from './PolicyLock.svelte';
  import MachineIcon from './MachineIcon.svelte';
  import OwnReach from './OwnReach.svelte';

  /**
   * The group of the machine this page shows: its machines and its devices in
   * one list, how each machine is reached from this window, and the one way
   * in, "Add a device". A phone reads the group and changes nothing.
   */
  let { store, mobile = false, children, migration }: { store: Store; mobile?: boolean; children?: Snippet; migration?: ConnectionGroup } = $props();
  const uid = $props.id();
  /** What the core takes for a group's name, said once the field is full. */
  const NAME_MAX = 80;
  const sync = workspace.settingsSync;

  let name = $state('');
  let invitation = $state('');
  let busy = $state<'join' | 'add' | 'rename' | 'home' | 'bots' | null>(null);
  let editing = $state(false);
  let editingId = $state<string | null>(null);
  let renameInput = $state<HTMLInputElement>();
  $effect(() => { if (editing && group?.id !== editingId) editing = false;
    else if (editing && renameInput) { renameInput.focus(); renameInput.select(); } });
  /** An empty name is refused where it was typed: Enter says so and keeps the field, leaving it keeps the old name. */
  let nameRefused = $state(false);
  async function rename(enter = false) {
    if (!editing || busy || !group || group.id !== editingId) return;
    if (!name.trim()) {
      if (enter) { nameRefused = true; return; }
      name = group.name; editing = false; nameRefused = false; return;
    }
    nameRefused = false;
    const target = store;
    const next = name.trim();
    if (next === target.group?.name) { editing = false; return; }
    // The field closes once the name is sent, as every other rename does: the header shows it while the group takes it,
    // and a refusal (the store's error) puts the old name back.
    pendingName = next;
    editing = false;
    await run('rename', () => target.renameGroup(next));
    pendingName = null;
  }
  /** A name sent and not answered yet: the header shows it rather than the old one. */
  let pendingName = $state<string | null>(null);
  let group = $derived(store.group);
  const deviceDate = $derived(new DateFormat(formatLocale(), { dateStyle: 'medium', timeStyle: 'short' }));
  const presence = $derived.by(() => {
    const devices = new Map<string, { addedAt?: number; lastSeenAt?: number; online: boolean }>();
    for (const source of new Set([store, ...workspace.machines.map(machine => machine.store)])) {
      if (!source.group || source.group.id !== group?.id) continue;
      for (const device of source.group.devices) {
        const known = devices.get(device.id);
        const lastSeenAt = device.lastSeenAt === undefined ? known?.lastSeenAt : Math.max(known?.lastSeenAt ?? 0, device.lastSeenAt);
        devices.set(device.id, {
          addedAt: known?.addedAt ?? device.addedAt,
          lastSeenAt,
          online: known?.online === true || (source.connection === 'ready' && device.online === true),
        });
      }
    }
    return devices;
  });
  /**
   * A core from before "Add a device" (it says `deviceKeys` at hello since the
   * same release) answers `unknown method`: the button says to update it
   * instead of failing once pressed.
   */
  let older = $derived(store.core !== null && store.core.features?.deviceKeys !== true);
  /** The owner as the machine said at hello: before any answer, a page with no key is nobody's yet. */
  let owner = $derived(store.owner && store.principal !== null);
  let members = $derived.by(() => {
    if (!group) return [];
    const self = group.self;
    return [...group.cores.filter((core) => core.coreId === self), ...group.cores.filter((core) => core.coreId !== self)];
  });
  /** A member's status in its row, or the sentence under it when it cannot be reached. */
  function status(core: GroupCore): { label: string; hint: string | null; ready: boolean } {
    if (core.coreId === group?.self) return { label: strings.group.self, hint: null, ready: true };
    const machine = workspace.machines.find((candidate) => GroupLinks.coreOf(candidate) === core.coreId);
    if (machine?.store.connection === 'ready') {
      // Carried by another machine of the group: which one is said, since that one being off cuts this one off too.
      const through = GroupLinks.carrier(machine, workspace.machines);
      return { label: through === undefined ? strings.group.connected : fill(strings.group.relayed, { machine: through.label }), hint: null, ready: true };
    }
    const state = workspace.groups.states[core.coreId];
    if (state === 'connecting') return { label: strings.group.connecting, hint: null, ready: false };
    return { label: strings.connection.offline, hint: state === 'insecure' ? strings.group.insecure : null, ready: false };
  }

  /**
   * The group's two roles, each chosen once for the group so every member and
   * every window shows it: Settings, the member every other one takes its
   * settings from, and Bots, the member that hosts new bots and the Contacts
   * bot, the group's one entry for contacts.
   */
  const NONE = 'none';
  let home = $derived(group?.settingsHome ?? null);
  let botsHome = $derived(group?.botsHome ?? null);
  /** A member by the name this window gives it, "(you)" for this computer, else the one it gives itself. */
  function memberName(core: GroupCore): string {
    const machine = workspace.machines.find((candidate) => GroupLinks.coreOf(candidate) === core.coreId);
    return machine ? listedName(machine) : core.name;
  }
  /** A core before the choice cannot store one: its options stay shut, and the hint below says to update it. */
  let homeReady = $derived(store.core?.features?.settingsHome === true);
  let homeItems = $derived([
    // Shut while another change of the card is on its way: `run` would drop the pick, the menu having closed already.
    { id: NONE, label: strings.machines.homeNone, active: home === null, disabled: !homeReady || busy !== null },
    ...members.map((core) => ({ id: core.coreId, label: memberName(core), active: core.coreId === home, disabled: !homeReady || busy !== null }))
  ]);
  let homeCore = $derived(members.find((core) => core.coreId === home));
  let botsReady = $derived(store.core?.features?.botsHome === true);
  let botsItems = $derived([
    { id: NONE, label: strings.machines.homeNone, active: botsHome === null, disabled: !botsReady || busy !== null },
    ...members.map((core) => ({ id: core.coreId, label: memberName(core), active: core.coreId === botsHome, disabled: !botsReady || busy !== null }))
  ]);
  let botsCore = $derived(members.find((core) => core.coreId === botsHome));
  /** Members connected here whose Boite predates the choice: they keep their own settings until updated. */
  let behind = $derived(workspace.machines.filter((machine) => machine.store.connection === 'ready' && machine.store.core !== null
    && members.some((core) => core.coreId === GroupLinks.coreOf(machine)) && machine.store.core.features?.settingsHome !== true));
  const pickHome = (id: string) => void run('home', () => store.setSettingsHome(id === NONE ? null : id));
  const pickBots = (id: string) => void run('bots', () => store.setBotsHome(id === NONE ? null : id));

  async function run(kind: 'join' | 'add' | 'rename' | 'home' | 'bots', work: () => Promise<unknown>) {
    if (busy) return;
    busy = kind;
    try {
      await work();
    } finally {
      busy = null;
    }
  }
  const joinLocked = $derived(lockedBy(store.policy, 'network.groups') !== null);
  /** A refused join, said under its field rather than in a toast. */
  let joinError = $state('');
  /**
   * A link the core cannot read names its field and the format it expected; the owner reads where to copy one from,
   * and the hidden field, which holds nothing usable, is emptied.
   */
  function joinRefused(error: unknown) {
    const field = error instanceof RpcFailure ? (error.data as { field?: unknown } | undefined)?.field : undefined;
    if (error instanceof RpcFailure && error.code === RpcErrorCode.InvalidParams && typeof field === 'string' && (field === 'invite' || field.startsWith('invite.'))) {
      joinError = strings.group.joinInvalid;
      invitation = '';
    } else if (error instanceof RpcFailure && field === 'invite' && /^this invitation was made on this machine\b/.test(error.message)) {
      // The core words it for its log; the owner reads that the link is this machine's own, in the page's language.
      joinError = strings.group.joinOwn;
    } else joinError = errorText(error, store.core?.hostname);
  }
  const join = () => {
    if (joinLocked) return;
    joinError = '';
    void run('join', async () => { if (await store.joinGroup(invitation.trim(), joinRefused)) invitation = ''; });
  };
  /** The link shown stays: a second press would replace one already copied or scanned. A lapsed one has its own Renew. */
  const add = () => {
    if (store.deviceInvite) return;
    return run('add', () => store.addDevice());
  };
  // A refused join belongs to that attempt: a new link, or closing the one shown, starts another.
  $effect(() => { void store.deviceInvite; untrack(() => { joinError = ''; }); });
  /** A machine alone in its group, or in none, may join another one and bring its devices; one with company leaves first. */
  let alone = $derived(!group || group.cores.every((core) => core.coreId === group!.self));

  /** What a device calls itself (its system and browser, `phone` or `browser` before those, an app's name), in this language. */
  function deviceName(device: GroupDevice): string {
    const name = device.name.toLowerCase();
    if (name === 'phone' || name === 'pwa') return strings.group.phone;
    if (name === 'browser') return strings.group.browser;
    return device.name;
  }
  function deviceIcon(device: GroupDevice): typeof Smartphone {
    // A computer's browser by its system (`device.ts` `systemAndBrowser`); a phone, a tablet or an app keeps the phone.
    return /^(browser|windows|macos|linux|chromeos)\b/i.test(device.name) ? Globe : Smartphone;
  }
  function addedOn(device: GroupDevice, addedAt: number | undefined): string | null {
    // The name this device gave that machine, else the one the machine gives itself.
    const listed = device.by === undefined ? undefined : workspace.machines.find((machine) => GroupLinks.coreOf(machine) === device.by)?.label;
    const by = device.by === undefined ? undefined :
      // "This computer" is a title: inside the sentence it reads in lower case.
      listed === strings.machines.local ? strings.group.thisComputer : listed ?? group?.cores.find((core) => core.coreId === device.by)?.name;
    if (addedAt === undefined) return by === undefined ? null : fill(strings.group.deviceAdded, { machine: by });
    const date = deviceDate.format(addedAt);
    return by === undefined ? fill(strings.group.deviceAddedDate, { date }) : fill(strings.group.deviceAddedOnDate, { date, machine: by });
  }

  async function revoke(device: GroupDevice) {
    const ok = await confirm.ask({
      title: fill(strings.group.revokeDeviceTitle, { device: deviceName(device) }),
      body: strings.group.revokeDeviceBody,
      confirmLabel: strings.group.revokeDevice,
      cancelLabel: strings.common.cancel,
      danger: true
    });
    if (ok) await store.revokeDevice(device.id);
  }

  async function remove(core: GroupCore) {
    const ok = await confirm.ask({
      title: fill(strings.group.removeTitle, { machine: core.name }),
      body: strings.group.removeBody,
      confirmLabel: strings.group.remove,
      cancelLabel: strings.common.cancel,
      danger: true
    });
    if (ok) {
      const machine = workspace.machines.find(candidate => GroupLinks.coreOf(candidate) === core.coreId);
      if (await store.removeFromGroup(core.coreId) && machine && machine.store !== workspace.primary) await workspace.remove(machine.id);
    }
  }

  async function leave() {
    if (!group) return;
    const ok = await confirm.ask({
      title: fill(strings.group.leaveTitle, { group: group.name }),
      body: strings.group.leaveBody,
      confirmLabel: strings.group.leave,
      cancelLabel: strings.common.cancel,
      danger: true
    });
    if (ok) await store.leaveGroup();
  }
</script>

{#if group}
  <section class="card group" class:mobile data-testid="group-card" id="settings-group">
    <header>
      <h2>
        {#if editing}
          <form class="rename" onsubmit={(event) => { event.preventDefault(); void rename(); }}>
            <input bind:this={renameInput} bind:value={name} data-testid="group-rename" aria-label={strings.group.name} maxlength={NAME_MAX} dir="auto" disabled={busy === 'rename'}
              aria-invalid={nameRefused} aria-describedby={nameRefused ? `${uid}-name-refused` : undefined} oninput={() => { nameRefused = false; }}
              onblur={() => void rename()} onkeydown={(event) => { if (event.key === 'Escape') { event.preventDefault(); editing = false; nameRefused = false; } else if (event.key === 'Enter') { event.preventDefault(); void rename(true); } }} />
            {#if nameRefused}<span class="name-refused" id="{uid}-name-refused" role="alert" data-testid="group-rename-empty">{strings.group.nameEmpty}</span>
            {:else if name.length >= NAME_MAX}<span class="name-full" role="status" data-testid="group-rename-full">{fill(strings.machines.nameMax, { count: String(NAME_MAX) })}</span>{/if}
          </form>
        {:else if owner}
          <button class="ghost group-name" data-testid="group-rename-start" dir="auto" title={strings.group.rename} disabled={busy === 'rename'} onclick={() => { name = group!.name; editingId = group!.id; editing = true; }}>{pendingName ?? group.name}</button>
        {:else}{group.name}{/if}
        <InfoTip topic={strings.group.heading} text={strings.group.intro} />
      </h2>
    </header>
    {@render children?.()}
    {#if children}<OwnReach {store} self={members[0]} {mobile} />{/if}
    {@render progress()}
    {#if members.some(core => !children || !workspace.machines.some(machine => GroupLinks.coreOf(machine) === core.coreId))}
    <ul class="members" aria-label={strings.group.members}>
      {#each members.filter(core => !children || !workspace.machines.some(machine => GroupLinks.coreOf(machine) === core.coreId)) as core (core.coreId)}
        {@const state = status(core)}
        {@const lastSeenAt = workspace.groups.lastSeen(group.id, core)}
        <li data-testid="group-member" data-core-id={core.coreId}>
          <div class="row">
            <span class="logo"><MachineIcon os={core.os} size={18} /></span>
            <span class="identity">
              <span class="name">{core.name}{#if core.coreId === home}<span class="badge">{strings.machines.homeBadge}</span>{/if}{#if core.coreId === botsHome}<span class="badge">{strings.machines.botsBadge}</span>{/if}</span>
              {#if core.addresses[0]}<span class="address">{core.addresses[0]}</span>{/if}
              {#if !state.ready && lastSeenAt !== undefined}<time class="address" datetime={new Date(lastSeenAt).toISOString()}>{fill(strings.group.memberLastSeen, { date: relativeTime(lastSeenAt) })}</time>{/if}
            </span>
            <span class="status" class:ready={state.ready} class:offline={state.label === strings.connection.offline}>{state.label}</span>
            {#if owner && core.coreId !== group.self}
              <button type="button" class="ghost icon-only" data-testid="group-member-remove" aria-label={strings.group.remove} title={strings.group.remove} onclick={() => void remove(core)}><Trash2 size={15} /></button>
            {/if}
          </div>
          {#if state.hint}<p class="hint">{state.hint}</p>{/if}
          {#if core.coreId === group.self}<OwnReach {store} self={core} row {mobile} />{/if}
        </li>
      {/each}
    </ul>
    {/if}
    {#if group.devices.length > 0}
      <ul class="members devices" aria-label={strings.group.devicesList} data-testid="group-devices">
        {#each group.devices as device (device.id)}
          {@const Icon = deviceIcon(device)}
          {@const seen = presence.get(device.id)}
          {@const addedAt = seen?.addedAt}
          {@const note = addedOn(device, addedAt)}
          <li data-testid="group-device" data-device-id={device.id}>
            <div class="row">
              <span class="logo"><Icon size={17} /></span>
              <span class="identity">
                <span class="name">{deviceName(device)}{#if group.device === device.id}<span class="tag">{strings.group.thisDevice}</span>{/if}</span>
                {#if note && addedAt !== undefined}
                  <time class="address device-note" datetime={new Date(addedAt).toISOString()}>{note}</time>
                {:else if note}
                  <span class="address device-note">{note}</span>
                {/if}
                {#if seen?.online}
                  <span class="address device-note online">{strings.group.deviceOnline}</span>
                {:else if seen?.lastSeenAt !== undefined}
                  <time class="address device-note" datetime={new Date(seen.lastSeenAt).toISOString()}>{fill(strings.group.deviceLastOnline, { date: deviceDate.format(seen.lastSeenAt) })}</time>
                {:else}
                  <span class="address device-note">{strings.group.deviceNotSeen}</span>
                {/if}
                {#if device.legacy}<span class="address device-note">{strings.group.deviceLegacy}</span>{/if}
              </span>
              {#if owner}
                <button type="button" class="ghost icon-only" data-testid="group-device-remove" aria-label={strings.group.revokeDevice} title={strings.group.revokeDevice} onclick={() => void revoke(device)}><Trash2 size={15} /></button>
              {/if}
            </div>
          </li>
        {/each}
      </ul>
    {/if}
    {#if owner}
      {@render connect()}
      {#if members.length > 1 || !alone}
        <footer>
          {#if members.length > 1}
            <div class="roles">
              {@render role('group-home', strings.machines.home, strings.machines.homeHint, homeItems, homeCore, pickHome)}
              {@render role('group-bots', strings.machines.bots, strings.machines.botsHint, botsItems, botsCore, pickBots)}
            </div>
          {/if}
          {#if !alone}
            <button type="button" class="ghost leave" data-testid="group-leave" onclick={() => void leave()}>
              <LogOut size={14} /><span class="ui-label">{strings.group.leave}</span>
            </button>
          {/if}
        </footer>
        {#if members.length > 1 && (!homeReady || behind.length > 0)}
          <p class="hint" data-testid="group-home-older">{fill(strings.machines.homeOlder, { machines: (homeReady ? behind.map((machine) => listedName(machine)) : [store.core?.hostname ?? strings.machines.local]).join(', ') })}</p>
        {/if}
        {#if members.length > 1 && !botsReady}
          <p class="hint" data-testid="group-bots-older">{fill(strings.machines.botsOlder, { machine: store.core?.hostname ?? strings.machines.local })}</p>
        {/if}
      {/if}
    {/if}
  </section>
{:else if owner}
  <section class="card group" class:mobile data-testid="group-card" id="settings-group">
    <header>
      <h2>{strings.group.heading}<InfoTip topic={strings.group.heading} text={strings.group.intro} /></h2>
    </header>
    {@render children?.()}
    {@render progress()}
    {@render connect()}
  </section>
{:else if children}
  <section class="card group" class:mobile data-testid="group-card" id="settings-group">
    <h2>{strings.group.heading}</h2>
    {@render children()}
  </section>
{/if}

<!-- A role of the group: its name and what it does, then the member that holds it, or None. -->
{#snippet role(testid: string, label: string, hint: string, items: { id: string; label: string; active: boolean; disabled: boolean }[], chosen: GroupCore | undefined, onpick: (id: string) => void)}
  <div class="home" data-testid={testid}>
    <span class="ui-label-box"><span class="ui-label">{label}</span><InfoTip topic={label} text={hint} /></span>
    <Menu {items} {label} placement="bottom" testid="{testid}-pick" {onpick}>
      <span class="current ui-label" class:chosen={chosen !== undefined}>{chosen ? memberName(chosen) : strings.machines.homeNone}</span><ChevronDown size={13} />
    </Menu>
  </div>
{/snippet}

<!--
  The two ways in, under one title after the list: a device added to this
  group, and for a machine alone, the link of another group to join.
-->
{#snippet connect()}
  <div class="connect" role="group" aria-labelledby="{uid}-connect" data-testid="group-connect">
    <div class="connect-head">
      <span class="connect-text">
        <h3 id="{uid}-connect">{strings.group.connect}</h3>
        <span class="connect-hint">{alone ? strings.group.connectAlone : strings.group.connectGroup}</span>
      </span>
      <button type="button" class="primary small add" data-testid="group-add-device" disabled={busy !== null || older} onclick={() => void add()}>
        <Plus size={14} /><span class="ui-label">{busy === 'add' ? strings.group.adding : strings.group.addDevice}</span>
      </button>
    </div>
    {#if older}<p class="hint" data-testid="group-add-older">{fill(strings.group.addOlder, { machine: store.core?.hostname ?? strings.machines.local })}</p>{/if}
    <AddDevice {store} />
    {#if alone}
      <form class="join" onsubmit={(event) => { event.preventDefault(); join(); }}>
        <span class="labelled"><label for="{uid}-join">{strings.group.joinLabel}</label><InfoTip topic={strings.group.join} text={strings.group.joinHint} /><PolicyLock {store} keys={['network.groups']} /></span>
        <div class="field">
          <input id="{uid}-join" bind:value={invitation} data-testid="group-join-input" type="password" autocomplete="off" spellcheck="false" disabled={joinLocked}
            aria-invalid={joinError !== ''} aria-describedby={joinError ? `${uid}-join-error` : undefined} oninput={() => { joinError = ''; }} />
          <button type="submit" data-testid="group-join" disabled={busy !== null || !invitation.trim() || joinLocked}>
            {busy === 'join' ? strings.group.joining : strings.group.join}
          </button>
        </div>
        {#if joinError}<p class="join-error" id="{uid}-join-error" role="alert" data-testid="group-join-error">{joinError}</p>{/if}
      </form>
    {/if}
  </div>
{/snippet}

{#snippet progress()}
  {#if migration?.busy}<p class="hint" role="status">{strings.group.merging}</p>{/if}
  {#if migration && migration.errors.length > 0}
    <div class="migration-errors" role="alert" data-testid="group-migration-errors">
      {#each migration.errors as error}<p>{error}</p>{/each}
      <button class="ghost small" disabled={migration.busy} onclick={() => migration.retry()}>{strings.common.refresh}</button>
    </div>
  {/if}
{/snippet}

<style>
  .group {
    padding: 16px 20px;
    margin-bottom: 20px;
  }
  header {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    justify-content: space-between;
    gap: 8px 12px;
    padding-bottom: 6px;
    border-bottom: 1px solid var(--color-border);
  }
  /* The settings pages give a card's title a bottom margin, which would lift the name off the button's line. */
  :global(.settings .page .card.group > header > h2) { margin: 0; }
  .group > header > h2,
  .group > h2 {
    font-size: var(--text-base);
    margin: 0;
    min-width: 0;
    /* Room for a word or two before Add a device goes under it, rather than a name one letter a line. */
    flex: 1 1 10em;
    display: flex; align-items: center; gap: 6px;
    color: var(--color-foreground);
  }
  .add { flex: none; }
  /* Connect: its own block under the list, its title and what it does beside the button that starts it. */
  .connect {
    margin-top: 12px;
    padding-top: 12px;
    border-top: 1px solid var(--color-border);
  }
  .connect-head {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 12px;
  }
  .connect-text { display: flex; flex-direction: column; gap: 2px; min-width: 0; }
  .connect h3 {
    margin: 0;
    font-size: var(--text-sm);
    font-weight: 600;
    color: var(--color-foreground);
  }
  .connect-hint { font-size: var(--text-sm); color: var(--color-muted-foreground); }
  /* A long name, spaced or not, wraps inside its row, clear of the "i" and the button; it starts on its own side when it reads right to left. */
  .group-name { font: inherit; font-weight: 600; color: inherit; height: auto; min-height: var(--control); padding: 0 6px; margin-left: -6px; min-width: 0; white-space: normal; overflow-wrap: anywhere; text-align: start; }
  form.rename { margin: 0; flex: 1; min-width: 0; }
  .rename input { width: 100%; font-weight: 600; }
  .migration-errors { color: var(--color-danger); font-size: var(--text-sm); overflow-wrap: anywhere; }
  form {
    display: flex;
    flex-direction: column;
    gap: 6px;
    margin-top: 12px;
  }
  label,
  .labelled {
    font-size: var(--text-sm);
    color: var(--color-muted-foreground);
  }
  .labelled {
    display: flex;
    align-items: center;
  }
  .field {
    display: flex;
    align-items: center;
    gap: 8px;
  }
  .field input {
    flex: 1;
    min-width: 0;
  }
  /* As tall as the field it submits. */
  .field button {
    flex: none;
    height: var(--input);
  }

  /* Machines this window does not reach and devices: rows like the machines' own, on the same grid. */
  .members {
    list-style: none;
    margin: 0;
    padding: 0;
  }
  .members > li {
    padding: 10px 0;
    border-bottom: 1px solid var(--color-border);
  }
  .row {
    display: flex;
    align-items: center;
    gap: 12px;
    min-height: 40px;
  }
  .logo {
    display: grid;
    place-items: center;
    width: 36px;
    height: 36px;
    border-radius: var(--radius-md);
    background: var(--color-surface-3);
    color: var(--color-muted-foreground);
    flex: none;
  }
  .identity {
    flex: 1;
    min-width: 0;
    display: flex;
    flex-direction: column;
    gap: 2px;
  }
  .name {
    font-weight: 600;
  }
  .name,
  .address {
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .address {
    font-size: var(--text-xs);
    color: var(--color-subtle);
  }
  .device-note { white-space: normal; overflow-wrap: anywhere; }
  .online { color: var(--color-success); }
  .status {
    flex: none;
    font-size: var(--text-xs);
    color: var(--color-live-text);
  }
  .status.ready {
    color: var(--color-success);
  }
  .status.offline { color: var(--color-muted-foreground); }
  .icon-only {
    width: var(--control);
    padding: 0;
    flex: none;
    color: var(--color-muted-foreground);
  }
  .icon-only:hover { color: var(--color-danger); }
  .hint {
    margin: 0;
    font-size: var(--text-sm);
    line-height: 1.5;
    color: var(--color-muted-foreground);
  }
  li > .hint {
    margin: 2px 0 0 48px;
  }
  .group > .hint { margin-top: 10px; }
  .tag,
  .badge {
    margin-left: 8px;
    padding: 1px 6px;
    border-radius: var(--radius-sm);
    font-size: var(--text-xs);
    font-weight: 500;
  }
  .tag {
    background: var(--color-surface-3);
    color: var(--color-muted-foreground);
  }
  .badge {
    background: var(--color-active);
    color: var(--color-foreground);
  }
  .join { margin-top: 16px; }
  .join-error, .name-refused { margin: 6px 0 0; color: var(--color-danger); font-size: var(--text-sm); font-weight: normal; overflow-wrap: anywhere; }
  .name-refused { display: block; }
  .name-full { display: block; margin: 6px 0 0; color: var(--color-muted-foreground); font-size: var(--text-sm); font-weight: normal; }
  footer {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    justify-content: space-between;
    gap: 8px 16px;
    padding-top: 12px;
  }
  .roles {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: 8px 20px;
    min-width: 0;
  }
  .home {
    display: flex;
    align-items: center;
    gap: 10px;
    min-width: 0;
    font-size: var(--text-sm);
    color: var(--color-muted-foreground);
  }
  .home .ui-label-box { display: inline-flex; align-items: center; }
  .current {
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
    max-width: 22ch;
  }
  .current.chosen { color: var(--color-foreground); }
  .leave {
    margin-left: auto;
    color: var(--color-danger);
  }

  /* A phone, by the page it is on or by its width: rows wrap as the machine rows do, and a finger reaches every button. */
  .mobile .row { flex-wrap: wrap; }
  .mobile .identity { flex-basis: calc(100% - 48px); }
  .mobile [data-device-id] .row { flex-wrap: nowrap; }
  .mobile [data-device-id] .identity { flex-basis: 0; }
  .mobile .status { margin-left: 48px; flex: 1; }
  .mobile li > .hint { margin-left: 0; }
  .mobile .field { flex-wrap: wrap; }
  .mobile .field input { flex-basis: 100%; }
  .mobile button { min-height: var(--touch-target); }
  .mobile .field button { flex: 1; }
  @media (max-width: 720px), (pointer: coarse) and (max-width: 960px) and (max-height: 500px) {
    .group { padding: 14px 16px; }
    .row { flex-wrap: wrap; }
    .identity { flex-basis: calc(100% - 48px); }
    .status { margin-left: 48px; flex: 1; }
    li > .hint { margin-left: 0; }
    .field { flex-wrap: wrap; }
    .field input { flex-basis: 100%; }
    button { min-height: var(--touch-target); }
    .field button { flex: 1; }
    footer { flex-direction: column; align-items: stretch; }
    .roles { flex-direction: column; align-items: stretch; }
    .home { justify-content: space-between; }
    .leave { margin-left: 0; justify-content: center; }
  }
</style>
