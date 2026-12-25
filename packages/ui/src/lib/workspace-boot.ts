// Owns workspace startup, remembered-machine admission and primary-machine entries.
import { withoutTrailingSlashes } from '@boite/contracts';
import type { Machine, Workspace } from './workspace.svelte';
import { Store } from './store.svelte';
import { typedName } from './machine-names';
import {
  clearStoredEndpoint, linkedCore, openOnMainMachine, readEnvironments,
  readStoredEndpoint, readMainMachine, servesThisPage, storeEndpoint,
  upsertEnvironment, unmarkShellCore, fromTauri, recordedShellEndpoint, opens, type Endpoint, type StoredEnvironment
} from './endpoint';
import { strings } from './strings';
import { holdsBack } from './group-links.svelte';
import { desktopShell } from './shell-platform';

/** Keeps lifecycle and navigation guards private to the workspace facade. */
interface BootLifecycle {
  current(): boolean;
  navigationCurrent(): boolean;
  silent(booting: Promise<void>): Promise<boolean>;
  standIn(): void;
  primaryAnswered(): void;
  /** The fake second machine stays in the facade: a dynamic import of the fake client here moved shared chunks into the entry. */
  addFakeMachine(): Promise<void>;
}

/** A connection's URL is also its identity in the workspace and saved list. */
export function endpointIdentity(endpoint: Endpoint): { id: string; host: string } | null {
  try {
    const url = new URL(endpoint.url);
    if (!['http:', 'https:'].includes(url.protocol) || url.username || url.password || url.search || url.hash) return null;
    return { id: withoutTrailingSlashes(url.toString()), host: url.host };
  } catch {
    return null;
  }
}

/**
 * Draws the remembered machines that have a copy on this device, in their saved order, before any of them is
 * connected. Nothing is sent: `add` connects each one when the boot reaches it. One with no copy waits for that.
 */
async function drawRemembered(workspace: Workspace, saved: readonly StoredEnvironment[], drawing: () => boolean): Promise<void> {
  const order = new Map<string, number>();
  const listed = (id: string) => workspace.machines.some((m) => m.id === id) || workspace.previews.some((m) => m.id === id);
  await Promise.all(saved.map(async (endpoint, index) => {
    const identity = endpointIdentity(endpoint);
    if (!identity || order.has(identity.id)) return;
    order.set(identity.id, index);
    const target = new Store();
    target.machineId = identity.id;
    target.visible = false;
    const painted = await target.previewEndpoint({ ...endpoint, url: identity.id });
    // The boot went on to connecting, or `add` reached it first: its own store draws it.
    if (!painted || !drawing() || listed(identity.id)) {
      target.detach();
      return;
    }
    const machine: Machine = {
      id: identity.id, label: endpoint.label.trim() || identity.host, store: target,
      ...(endpoint.coreId === undefined ? {} : { coreId: endpoint.coreId }),
      ...(endpoint.groupId === undefined ? {} : { groupId: endpoint.groupId }),
      ...(endpoint.coreId === undefined || endpoint.epoch === undefined ? {} : { epoch: endpoint.epoch })
    };
    workspace.previews = [...workspace.previews, machine].sort((x, y) => (order.get(x.id) ?? 0) - (order.get(y.id) ?? 0));
  }));
}

/** The machine `add` connects at `id`, taken as it was drawn: no client yet, and maybe the thread the owner picked in it meanwhile. */
export function takePreview(workspace: Workspace, id: string): Machine | undefined {
  const drawn = workspace.previews.find((m) => m.id === id);
  if (drawn) workspace.previews = workspace.previews.filter((m) => m !== drawn);
  return drawn;
}

/** The core an entry reaches, with the names its projects are drawn under (`projectKey`): as it said, or as the copy kept here does before any hello. */
function reaches({ store }: Machine): string | null {
  const said = store.core ?? store.startupProjectIdentity, coreId = store.core?.coreId ?? store.startupCoreId;
  return said?.hostname && coreId ? JSON.stringify([coreId, said.hostname, said.dataDir, said.channel]) : null;
}

/**
 * One core can be held at two addresses: paired by hand at one of them, brought by its group at the other, until one entry
 * gives way. The lists draw it once, as it is on screen, else where it answers, else as it came first.
 */
function eachOnce(workspace: Workspace, held: Machine[]): Machine[] {
  if (held.length < 2) return held;
  const drawn = new Map<string, Machine>();
  const rank = ({ store }: Machine) => (store === workspace.active ? 2 : store.connection === 'ready' ? 1 : 0);
  for (const machine of held) {
    const core = reaches(machine), other = core === null ? undefined : drawn.get(core);
    if (core !== null && (other === undefined || rank(machine) > rank(other))) drawn.set(core, machine);
  }
  const once = held.filter((machine) => { const core = reaches(machine); return core === null || drawn.get(core) === machine; });
  return once.length === held.length ? held : once;
}

/** Includes remembered previews while the workspace connects its machines. */
export function visibleMachines(workspace: Workspace, fallback: Store): Machine[] {
  const { machines, previews } = workspace;
  const home = previews.some((m) => m.store === fallback) ? workspace.primary : fallback;
  const listed = machines.length ? machines : [{ id: home.endpointUrl ?? 'local', label: strings.machines.local, store: home }];
  return eachOnce(workspace, previews.length ? [...listed, ...previews.filter((m) => !listed.some((l) => l.id === m.id))] : listed);
}

/** Lets go of the drawn machines `add` will not take. One the owner went to gives the window back to the machine it opened on. */
function dropPreviews(workspace: Workspace, keep: readonly Endpoint[] = []): void {
  const kept = new Set(keep.flatMap((endpoint) => endpointIdentity(endpoint)?.id ?? []));
  const dropped = workspace.previews.filter((m) => !kept.has(m.id));
  if (dropped.length === 0) return;
  workspace.previews = workspace.previews.filter((m) => kept.has(m.id));
  if (dropped.some((m) => m.store === workspace.active)) void workspace.select(workspace.primary);
  for (const m of dropped) m.store.detach();
}

/** What a machine that has not answered yet is called: its address, never "This computer". */
export function hostOf(url: string | null): string | undefined {
  try { return url === null ? undefined : new URL(url).host; } catch { return undefined; }
}

export function primaryMachine(workspace: Workspace, selected: Endpoint | null, remembered: StoredEnvironment[], before: StoredEnvironment[] = []): Machine {
  const store = workspace.primary;
  // A machine the group brought stays one when it is the machine this window opens on. When its saved entry
  // went during the boot, its key refused, what the entry said before still holds: the group may drop it.
  // With no entry at all, the core the window was stored on says it itself.
  // An entry there with another key, another window's for a later admission say, is not this connection's: the key it opened on says.
  const own = selected?.url === store.endpointUrl ? selected : undefined;
  const listed = remembered.find(e => e.url === store.endpointUrl) ?? before.find(e => e.url === store.endpointUrl);
  const brought = own?.coreId !== undefined && listed !== undefined && listed.token !== own.token ? own : listed ?? own;
  const saved = remembered.find(e => e.url === selected?.url);
  const machine: Machine = {
    id: store.endpointUrl ?? 'local',
    label: saved?.label ?? (store.localCore ? strings.machines.local : store.core?.hostname ?? hostOf(store.endpointUrl)) ?? strings.machines.local,
    store,
    ...(brought?.coreId === undefined ? {} : { coreId: brought.coreId }),
    ...(brought?.groupId === undefined ? {} : { groupId: brought.groupId }),
    ...(brought?.coreId === undefined || brought.epoch === undefined ? {} : { epoch: brought.epoch })
  };
  // A saved name the owner did not type gives way to the one the machine reports now.
  machine.label = workspace.ownName(machine, saved) ?? machine.label;
  workspace.restoreProfile(machine);
  return machine;
}

/**
 * The shell's own core is this computer, never a machine the group brought, though an earlier Machines page saved it as
 * one. Kept, the mark would make it vouch for nothing (`GroupLinks`), and a member whose key died would get no ticket
 * again: it goes, here and where it was saved. Its keys stay.
 */
function shedGroupMarks(machine: Machine): void {
  delete machine.coreId;
  delete machine.groupId;
  delete machine.epoch;
  unmarkShellCore(machine.id);
}

async function connectShellLocal(workspace: Workspace, lifecycle: BootLifecycle): Promise<void> {
  const store = workspace.primary;
  if (!desktopShell() || store.localCore) return;
  const local = await fromTauri();
  if (!lifecycle.current()) return;
  if (local) store.localEndpointUrl = local.url;
  if (local && local.url !== store.endpointUrl) await workspace.add(local, strings.machines.local);
  else if (!local) await keepLocalCopy(workspace, lifecycle);
}

/** That core did not start: the copy its last address drew stays as this computer, read-only, and Reconnect asks the shell again. */
async function keepLocalCopy(workspace: Workspace, lifecycle: BootLifecycle): Promise<void> {
  const recorded = await recordedShellEndpoint();
  const identity = recorded && endpointIdentity(recorded);
  const listed = () => !lifecycle.current() || workspace.machines.some((m) => m.id === identity?.id);
  if (!recorded || !identity || listed()) return;
  const target = new Store();
  target.machineId = identity.id;
  target.visible = false;
  if (!await target.keepShellCopy({ ...recorded, url: identity.id }) || listed()) {
    target.client?.close();
    target.detach();
    return;
  }
  workspace.machines = [...workspace.machines, { id: identity.id, label: strings.machines.local, store: target }];
}

async function adoptPopulatedJournal(workspace: Workspace, lifecycle: BootLifecycle): Promise<void> {
  const store = workspace.primary;
  // A fresh Dev core may have no threads while an older core on this PC has a journal.
  // The name a core reports is its own word: a machine the group brought never becomes the page's own by claiming this PC's.
  const populated = store.localCore && store.threads.length === 0 && store.core?.hostname
    ? workspace.machines.find(m => m.store !== store && m.coreId === undefined && m.store.connection === 'ready' && m.store.threads.length > 0 && m.store.core?.hostname === store.core?.hostname)
    : undefined;
  if (!populated) return;
  await store.switchEnvironment(populated.id);
  if (!lifecycle.current() || store.connection !== 'ready') return;
  populated.store.client?.close();
  populated.store.detach();
  workspace.machines = [{ id: populated.id, label: populated.label, icon: populated.icon, store }, ...workspace.machines.filter(m => m.store !== store && m !== populated)];
}

/** Which keys the group brought over plain HTTP may be sent where they were saved: asked before any of them is. */
async function vet(workspace: Workspace, saved: StoredEnvironment[]): Promise<StoredEnvironment[]> {
  const held = saved.filter(holdsBack);
  if (held.length === 0) return [];
  const anchors: Endpoint[] = saved.filter((e) => e.coreId === undefined && opens(e))
    .map((e) => ({ url: e.url, token: e.token, paired: e.paired, ...(e.signs === undefined ? {} : { signs: e.signs }) }));
  const local = desktopShell() ? await fromTauri().catch(() => null) : null;
  if (local && !anchors.some((e) => e.url === local.url)) anchors.push(local);
  return workspace.groups.vet(held, anchors);
}

/** The machine paired by hand a window falls back on: the one serving this page first. None in the shell, which has its own core. */
export function byHand(): StoredEnvironment | undefined {
  const byHand = readEnvironments().filter((e) => e.coreId === undefined && opens(e));
  return desktopShell() ? undefined : byHand.find((e) => servesThisPage(e.url)) ?? byHand[0];
}

/**
 * The stored core was refused its key: the key goes first, so nothing reads
 * it back, and the window opens on a machine paired by hand or on the
 * shell's own core.
 */
/** A core stored with a key the group brought, as an entry of the list: its marks travel with that key. */
function entryOf(endpoint: Endpoint & { coreId: string }, label = ''): StoredEnvironment {
  return {
    url: endpoint.url, label, token: endpoint.token, paired: true, coreId: endpoint.coreId,
    ...(endpoint.groupId === undefined ? {} : { groupId: endpoint.groupId }),
    ...(endpoint.epoch === undefined ? {} : { epoch: endpoint.epoch })
  };
}

/**
 * Another window may store another core, or save another key at the address a link names, while this one waits on
 * the vetting: the key the window opens on is one vetted, or none. A held-back key found there meanwhile is vetted in
 * turn (refused, the vetting lets it go), and a stored core refused opens the window elsewhere. The keys that stood, or
 * null when the boot was superseded meanwhile.
 */
async function vetSwapped(workspace: Workspace, vetted: StoredEnvironment[], lifecycle: BootLifecycle): Promise<StoredEnvironment[] | null> {
  const stood: StoredEnvironment[] = [];
  const same = (a: StoredEnvironment, b: { url: string; token: string } | null | undefined): boolean => a.url === b?.url && a.token === b.token;
  for (;;) {
    const stored = readStoredEndpoint(), linked = linkedCore();
    const found = [
      ...(stored?.coreId === undefined ? [] : [entryOf({ ...stored, coreId: stored.coreId })]),
      ...readEnvironments().filter((e) => e.url === linked)
    ];
    const fresh = found.filter((e, at) => holdsBack(e) && !vetted.some((v) => same(v, e)) && found.findIndex((f) => same(f, e)) === at);
    if (fresh.length === 0) return stood;
    const cleared = await vet(workspace, [...readEnvironments().filter((e) => e.coreId === undefined), ...fresh]).catch(() => [] as StoredEnvironment[]);
    if (!lifecycle.current()) return null;
    stood.push(...cleared.filter((e) => fresh.some((f) => same(f, e))));
    // Refused, the stored core goes, unless another window selected another meanwhile: that one is looked at next.
    const opened = fresh.find((e) => same(e, stored)), now = readStoredEndpoint();
    if (opened !== undefined && !cleared.some((e) => same(e, opened)) && (now === null || same(opened, now))) openElsewhere();
    vetted = [...vetted, ...fresh];
  }
}

function openElsewhere(): void {
  clearStoredEndpoint();
  const next = byHand();
  if (next) storeEndpoint({ url: next.url, token: next.token, ...(next.paired ? { paired: true } : {}), ...(next.signs === undefined ? {} : { signs: next.signs }) });
}

export async function bootWorkspace(workspace: Workspace, thread: string | null, lifecycle: BootLifecycle): Promise<void> {
  const store = workspace.primary;
  store.visible = true;
  workspace.active = store;
  // The machine the owner chose becomes the stored core before anything below reads it.
  workspace.main = readMainMachine();
  openOnMainMachine();
  try {
    workspace.view = localStorage.getItem('boite.thread-view') === 'recent' ? 'recent' : 'projects';
  } catch {
    /* session only */
  }
  // The window would open on a machine whose key is held back, the stored one or the one a `?core=`
  // link names: it waits for the answer, and on a refusal that key is sent nowhere.
  // Both count: a link the owner declines falls back on the stored core.
  const kept = readStoredEndpoint();
  // The stored core counts as an entry when the list has none for it, or one with another key, another window's for a later
  // admission say: its marks travel with the key the window opens on, and that is the key vetted for it.
  const listed = readEnvironments(), entry = listed.find((e) => e.url === kept?.url);
  const saved = kept?.coreId !== undefined && entry?.token !== kept.token ? [...listed, entryOf({ ...kept, coreId: kept.coreId }, entry?.label)] : listed;
  const stored = kept?.url;
  const gated = [linkedCore(), stored].filter((url): url is string => typeof url === 'string' && saved.some((e) => e.url === url && holdsBack(e)));
  const vetting = vet(workspace, saved).catch(() => [] as StoredEnvironment[]);
  // Keys another window put there during the wait, vetted after it, that stood.
  let swapped: StoredEnvironment[] = [];
  if (gated.length > 0) {
    const cleared = await vetting;
    if (!lifecycle.current()) return;
    // Refused, the key goes, unless another window selected another meanwhile: that one is vetted in turn below. Only that key itself:
    // a key paired by hand where another window saved the group's is not the group's to vet.
    const now = readStoredEndpoint(), own = (e: StoredEnvironment): boolean => e.url === stored && e.token === kept?.token;
    if (stored !== undefined && gated.includes(stored) && saved.some((e) => own(e) && holdsBack(e)) && !cleared.some(own) && (now === null || (now.url === stored && now.token === kept?.token))) openElsewhere();
    const more = await vetSwapped(workspace, saved.filter(holdsBack), lifecycle);
    if (more === null) return;
    swapped = more;
  }
  const selected = readStoredEndpoint();
  // The other machines it connects next are drawn from this device's copies meanwhile. A key held back is not
  // one of them: it waits to be vetted, as its connection does.
  dropPreviews(workspace);
  let drawing = true;
  const linked = linkedCore();
  void drawRemembered(workspace, saved.filter((e) => !holdsBack(e) && e.url !== selected?.url && e.url !== linked), () => drawing && lifecycle.current());
  const booting = thread === null ? store.boot() : store.boot(false, thread);
  // Awaited below on every path: a failure in between is not left unhandled.
  booting.catch(() => undefined);
  // A machine that stays silent, a laptop switched off, does not keep the others waiting: they are
  // connected without it, and the first that answers is shown in its place. A link is always waited on.
  const ahead = workspace.waiting && await lifecycle.silent(booting);
  if (!ahead) await booting;
  if (!lifecycle.current()) return;
  // A thread the owner picked on another machine's copy meanwhile keeps the window there.
  if (!workspace.previews.some((m) => m.store === workspace.active)) workspace.active = store;
  // Read after the boot: a pairing link it opened on has just made this machine one paired by hand.
  // The key its boot attached, a pairing made by hand there included: not what another window stored meanwhile.
  const opened = store.attached;
  const opening = primaryMachine(workspace, opened?.url === store.endpointUrl ? opened : selected, readEnvironments(), saved);
  if (store.localCore) shedGroupMarks(opening);
  workspace.machines = [opening];
  // Ends the wait at once when the machine answered, or when no other could be shown.
  lifecycle.standIn();
  if (import.meta.env.DEV && new URLSearchParams(window.location.search).get('fake') === '1') {
    if (new URLSearchParams(window.location.search).get('machines') === '1') {
      await lifecycle.addFakeMachine();
    }
    drawing = false;
    dropPreviews(workspace);
    return;
  }
  const primaryEndpoint = readStoredEndpoint();
  await connectShellLocal(workspace, lifecycle);
  if (!lifecycle.current()) return;
  lifecycle.standIn();
  const shown = (connected: boolean): boolean => {
    if (connected) lifecycle.standIn();
    return connected;
  };
  // A key another window saved at that address for a later admission stays: the one the window opened on is the earlier.
  const later = readEnvironments().find((e) => e.url === primaryEndpoint?.url && e.token !== primaryEndpoint.token);
  const superseded = later?.coreId !== undefined && later.epoch !== undefined && later.epoch > (primaryEndpoint?.epoch ?? Number.NEGATIVE_INFINITY);
  if (!store.localCore && primaryEndpoint?.url === store.endpointUrl && opens(primaryEndpoint) && !superseded) {
    // An entry that went during the boot comes back as what it was: a machine the group brought is not made
    // the owner's by being written again. One still there says what it is itself, a pairing by hand included.
    // The start may have read two keys there, the list's and the one the window opened on: the admission is that key's.
    const was = readEnvironments().some((e) => e.url === primaryEndpoint.url) ? undefined
      : saved.find((e) => e.url === primaryEndpoint.url && e.token === primaryEndpoint.token) ?? saved.find((e) => e.url === primaryEndpoint.url);
    upsertEnvironment({
      ...primaryEndpoint, paired: primaryEndpoint.paired ?? false, label: workspace.machines[0]!.label,
      ...(typedName(workspace.machines[0]!, readEnvironments().find((e) => e.url === primaryEndpoint.url) ?? was) ? { named: true as const } : {}),
      ...(was?.coreId === undefined ? {} : { coreId: was.coreId }),
      ...(was?.groupId === undefined ? {} : { groupId: was.groupId }),
      ...(was?.coreId === undefined || was.epoch === undefined ? {} : { epoch: was.epoch })
    });
  }
  const others = readEnvironments().filter((e) => e.url !== store.endpointUrl);
  // A drawn machine the boot will not connect now goes: it became the window's own, or left the list meanwhile.
  drawing = false;
  dropPreviews(workspace, others.filter((e) => !holdsBack(e)));
  await Promise.all([
    ...others.filter((e) => !holdsBack(e)).map((e) => workspace.add(e, e.label).then(shown)),
    // A key held back is sent once the machines paired by hand had their say, and only where it still stands.
    // One another window renewed after the start read the list is vetted in turn: it is sent only where it stands.
    vetting.then(async (cleared) => {
      const same = (a: StoredEnvironment, b: StoredEnvironment): boolean => a.url === b.url && a.token === b.token;
      const held = others.filter(holdsBack), renewed = held.filter((e) => !saved.some((s) => same(s, e)) && !swapped.some((s) => same(s, e)));
      const later = renewed.length === 0 ? [] : await vet(workspace, [...readEnvironments().filter((e) => e.coreId === undefined), ...renewed]).catch(() => [] as StoredEnvironment[]);
      const stood = [...cleared, ...swapped, ...later];
      return Promise.all(held.filter((e) => stood.some((kept) => same(kept, e)) && lifecycle.current()).map((e) => workspace.add(e, e.label).then(shown)));
    }),
    ...(ahead ? [booting.then(() => lifecycle.primaryAnswered())] : [])
  ]);
  if (!lifecycle.current()) return;
  dropPreviews(workspace);
  await adoptPopulatedJournal(workspace, lifecycle);
  if (thread === null || !lifecycle.navigationCurrent() || !lifecycle.current() || store.openThread?.id === thread) return;
  const origin = workspace.machines.find((m) => m.store !== store && m.store.endpointUrl !== null && servesThisPage(m.store.endpointUrl));
  if (origin) await workspace.select(origin.store, thread);
}

