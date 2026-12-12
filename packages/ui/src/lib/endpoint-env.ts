// Owns remembered environments and updates to the keys a device holds for them.
import { withoutTrailingSlashes } from '@boite/contracts';
import { dropDeviceKey, heldDeviceKey } from './device-key';
import { droppedAddresses, memberKey, setDropped, setMark } from './endpoint-dropped';
import { deviceScope, threadSnapshots, tokenScope } from './thread-snapshots';
import { brought, signsOf, readStoredEndpoint, storeEndpoint, clearStoredEndpoint, rawStoredUrl, type Endpoint } from './endpoint-storage';

/**
 * A remembered core: one pairing or manual connection this device keeps, so
 * switching back needs no new link. The token is the session key the link
 * became, useless anywhere but on its own core, and dead once revoked there.
 * The key is the normalised URL: one entry per core, never two.
 */
export interface StoredEnvironment {
  url: string;
  label: string;
  token: string;
  paired: boolean;
  /** Set when the group connected this core: its id in the roster, so it is found again offline and dropped when it leaves. */
  coreId?: string;
  /** The group that connected it. */
  groupId?: string;
  /** Which admission of that machine the group listed then. */
  epoch?: number;
  /** This device's key opens it, signed for this machine id; `token` is empty. */
  signs?: string;
  /**
   * The owner typed `label`. Without it the label is only what the machine
   * was called when last seen, and the name it reports now replaces it.
   */
  named?: true;
}

/** Carries the owner's naming mark onto a rewritten entry. */
function namedOf(from: { named?: unknown }): { named?: true } {
  return from.named === true ? { named: true } : {};
}

export const ENVIRONMENTS_STORAGE_KEY = 'boite.envs';

/** The host part of the URL, port included; the raw URL when it parses as nothing. */
export function defaultEnvironmentLabel(url: string): string {
  try {
    return new URL(url).host;
  } catch {
    return url;
  }
}

function isEnvironment(value: unknown): value is StoredEnvironment {
  if (typeof value !== 'object' || value === null) return false;
  const shape = value as Record<string, unknown>;
  return (
    typeof shape['url'] === 'string' &&
    typeof shape['label'] === 'string' &&
    typeof shape['token'] === 'string' &&
    typeof shape['paired'] === 'boolean'
  );
}

/**
 * Every remembered core, oldest first. A device that paired before this list
 * existed seeds one entry from its stored endpoint, so nothing is lost.
 */
export function readEnvironments(): StoredEnvironment[] {
  let list: StoredEnvironment[] = [];
  let raw: string | null = null;
  try {
    raw = window.localStorage.getItem(ENVIRONMENTS_STORAGE_KEY);
    if (raw) {
      const parsed: unknown = JSON.parse(raw);
      const dropped = droppedAddresses();
      if (Array.isArray(parsed)) list = parsed.filter(isEnvironment).filter((env) => dropped[env.url] === undefined);
    }
  } catch {
    list = [];
  }
  if (list.length > 0) return list;
  // A list that was written, even emptied, is the list: an entry taken out of it must not come
  // back from the stored endpoint, without what the list knew of where it came from.
  if (raw !== null) return [];
  const stored = readStoredEndpoint();
  if (!stored?.paired) return [];
  const seeded: StoredEnvironment = {
    url: stored.url,
    label: defaultEnvironmentLabel(stored.url),
    token: stored.token,
    paired: true,
    ...brought(stored),
    ...signsOf(stored)
  };
  storeEnvironments([seeded]);
  return [seeded];
}

export function storeEnvironments(envs: StoredEnvironment[]): void {
  try {
    window.localStorage.setItem(ENVIRONMENTS_STORAGE_KEY, JSON.stringify(envs));
  } catch {
    /* a browser that refuses storage still runs for this session */
  }
}

/** The shell discovers its local endpoint on every start; its random port is not a machine identity. */
export function refreshLocalEnvironment(local: Endpoint): StoredEnvironment[] {
  const list = readEnvironments().filter(entry => {
    if (entry.url === withoutTrailingSlashes(local.url)) return false;
    let host: string;
    try { host = new URL(entry.url).hostname; } catch { return true; }
    const generated = !entry.paired && entry.label === 'This computer';
    return !(generated && ['localhost', '127.0.0.1', '[::1]'].includes(host));
  });
  storeEnvironments(list);
  return list;
}

/** Adds the core or refreshes its key, keeping an existing label unless a new one is given. */
export function upsertEnvironment(entry: {
  url: string;
  token: string;
  paired: boolean;
  label?: string;
  coreId?: string;
  groupId?: string;
  epoch?: number;
  signs?: string;
  named?: true;
}): StoredEnvironment[] {
  const url = withoutTrailingSlashes(entry.url);
  const list = readEnvironments();
  const at = list.findIndex((env) => env.url === url);
  const label = entry.label ?? list[at]?.label ?? defaultEnvironmentLabel(url);
  const next: StoredEnvironment = {
    url, label, token: entry.token, paired: entry.paired,
    ...brought({ coreId: entry.coreId ?? list[at]?.coreId, groupId: entry.groupId ?? list[at]?.groupId, epoch: entry.epoch ?? list[at]?.epoch }),
    // A key written for that address replaces the device key's word; an empty one keeps it.
    ...signsOf({ signs: entry.signs ?? (entry.token === '' ? list[at]?.signs : undefined) }),
    // A name the owner typed stays theirs until they type another.
    ...namedOf({ named: entry.named ?? list[at]?.named })
  };
  if (at === -1) {
    list.push(next);
  } else {
    list[at] = next;
  }
  storeEnvironments(list);
  return list;
}

/**
 * The shell's own core at `url` is this computer, never a machine a group brought, though an earlier Machines page
 * saved it as one. The marks go from its entry and from the stored core; its keys, its device key and its name stay.
 */
export function unmarkShellCore(url: string): void {
  const at = withoutTrailingSlashes(url);
  const list = readEnvironments();
  if (list.some((env) => env.url === at && env.coreId !== undefined)) {
    storeEnvironments(list.map((env) => (env.url === at ? { url: env.url, label: env.label, token: env.token, paired: env.paired, ...signsOf(env), ...namedOf(env) } : env)));
  }
  const stored = readStoredEndpoint();
  if (stored?.url === at && stored.coreId !== undefined) storeEndpoint({ url: stored.url, token: stored.token, ...(stored.paired ? { paired: true } : {}), ...signsOf(stored) });
}

/** The machine was paired by hand since: it is no longer the group's to drop. */
export function forgetGroupOf(url: string): StoredEnvironment[] {
  setDropped(url, null);
  const list = readEnvironments().map((env) => (env.url === withoutTrailingSlashes(url) ? { url: env.url, label: env.label, token: env.token, paired: env.paired, ...namedOf(env) } : env));
  storeEnvironments(list);
  return list;
}

/**
 * Keeps the key a core handed back for a grant or a ticket. A grant is a
 * pairing made by hand: whatever group brought this machine before has no say
 * over it any more, so the mark that lets a group drop it goes.
 */
export function rememberSession(endpoint: Endpoint, token: string): StoredEnvironment[] {
  // A new key for that address, and for that machine when the group brings it: whatever was dropped before is past.
  setDropped(endpoint.url, null);
  if (endpoint.grant === undefined && endpoint.coreId !== undefined && endpoint.groupId !== undefined) setMark(memberKey(endpoint.groupId, endpoint.coreId), null);
  if (endpoint.grant !== undefined) forgetGroupOf(endpoint.url);
  return upsertEnvironment({ url: endpoint.url, token, paired: true, ...brought(endpoint) });
}

/**
 * This device's key now opens the machine at `url`, signed for `coreId`: an
 * admission by a grant, or a key handed over by a device paired the older
 * way. Whatever the group's marks said of that address is past.
 */
export function rememberDevice(url: string, coreId: string): StoredEnvironment[] {
  setDropped(url, null);
  const list = readEnvironments().map((env) => (env.url === withoutTrailingSlashes(url) ? { url: env.url, label: env.label, token: '', paired: true, signs: coreId, ...namedOf(env) } : env));
  storeEnvironments(list);
  const updated = upsertEnvironment({ url, token: '', paired: true, signs: coreId });
  const stored = readStoredEndpoint();
  if (stored?.url === withoutTrailingSlashes(url)) storeEndpoint({ url: stored.url, token: '', paired: true, signs: coreId });
  return updated;
}

/**
 * A revoked device key can no longer open any of the cores it signed for: what
 * was cached under it goes, at every address. A token or another device key of
 * the same machine is another credential and keeps its own.
 */
export function revokeDeviceKey(id: string): ReturnType<typeof heldDeviceKey> {
  dropDeviceKey(id);
  const stored = readStoredEndpoint();
  const signed = new Set([...readEnvironments(), ...(stored ? [stored] : [])].flatMap(endpoint => endpoint.signs ? [deviceScope(withoutTrailingSlashes(endpoint.url), endpoint.signs, id)] : []));
  for (const scope of signed) void threadSnapshots()?.purgeScope(scope);
  return heldDeviceKey();
}

/**
 * Forgets the core. Its key stays valid there until revoked; it just opens
 * nothing from here. With `token`, only the entry that still holds that key
 * goes: another window may have paired the machine anew since.
 * The shell supplies its own purge because its address can change.
 */
export function removeEnvironment(url: string, token?: string, { purgeSnapshots = true } = {}): StoredEnvironment[] {
  const { list, credential, keptActive } = dropEnvironment(url, token);
  if (!purgeSnapshots) return list;
  const address = withoutTrailingSlashes(url);
  const snapshots = threadSnapshots();
  if (token === undefined && !keptActive) void snapshots?.purgeUrl(address);
  else if (snapshots) {
    // A token named here goes even when no entry holds it any more: no entry at this address still does.
    const held = token || credential?.token;
    if (held) void tokenScope(address, held).then(scope => snapshots.purgeScope(scope)).catch(() => undefined);
    else {
      const key = heldDeviceKey();
      if (credential?.signs && key) void snapshots.purgeScope(deviceScope(address, credential.signs, key.id));
    }
  }
  return list;
}

/**
 * The core refused `token`: its entry goes as `removeEnvironment` takes it, but
 * the copies of that machine stay. The caller purges the refused credential's
 * own; another key of the same machine, here or at another address, keeps its.
 */
export function revokeEnvironment(url: string, token: string): StoredEnvironment[] {
  return dropEnvironment(url, token).list;
}

function dropEnvironment(url: string, token?: string): { list: StoredEnvironment[]; credential: Endpoint | undefined; keptActive: boolean } {
  const address = withoutTrailingSlashes(url);
  const all = readEnvironments();
  const list = all.filter((env) => env.url !== address || (token !== undefined && env.token !== token));
  storeEnvironments(list);
  const stored = readStoredEndpoint();
  const removed = all.find((env) => !list.includes(env));
  const dropsActive = stored?.url === address && (token ?? removed?.token ?? stored.token) === stored.token;
  if (dropsActive) clearStoredEndpoint();
  // The active key can be the only entry, before the remembered environments were written.
  return { list, credential: removed ?? (dropsActive ? stored : undefined), keptActive: stored?.url === address && !dropsActive };
}

/**
 * Forgets a machine the group brought, when the saved entry is still the one
 * the group brought: paired by hand since, in this window or another, the
 * entry is the owner's and stays. `dropped` says the group dropped the
 * machine, and which admission of it: its address is then marked for every
 * window. Without it the machine only moved, and nothing is marked. A key
 * another window saved there for a later admission than `machine.epoch`
 * is not the one let go of, and stays; `machine.epoch` unknown, later than
 * `dropped`, or than none when nothing was dropped.
 */
export function removeBrought(url: string, machine: { coreId: string; groupId?: string | undefined; epoch?: number | undefined }, dropped?: number): StoredEnvironment[] {
  const { coreId, groupId, epoch } = machine;
  // The machine is marked whatever is saved for this address: another window may hold it under another one.
  if (dropped !== undefined && groupId !== undefined) setMark(memberKey(groupId, coreId), dropped);
  const saved = readEnvironments().find((env) => env.url === withoutTrailingSlashes(url));
  const stored = readStoredEndpoint();
  // Something saved must say the group brought that machine there. An address a member merely gave, and
  // that was only tried, is not one to touch: a key the owner holds for whoever really sits there stays.
  const mine = saved?.coreId === coreId || (stored?.url === withoutTrailingSlashes(url) && stored.coreId === coreId);
  if (!mine || (saved !== undefined && saved.coreId !== coreId)) return readEnvironments();
  // A key saved for a later admission than the one let go of stays. With that one unknown, the bound is the admission
  // the group dropped, and with none dropped, any admission known is later: a key saved with none may be from before it.
  const kept = saved ?? (stored?.url === withoutTrailingSlashes(url) ? stored : undefined), bound = epoch ?? dropped ?? Number.NEGATIVE_INFINITY;
  if (kept?.epoch !== undefined && kept.epoch > bound) {
    // The core the window opens on with another key there, of that admission or of none known, is the one let go of: it goes, the later key stays.
    if (stored?.url === withoutTrailingSlashes(url) && stored.coreId === coreId && stored.token !== kept.token && !(stored.epoch !== undefined && stored.epoch > bound)) clearStoredEndpoint();
    return readEnvironments();
  }
  if (dropped === undefined) return removeEnvironment(url, (saved ?? stored)?.token);
  // The address is marked first: a key another window left for that machine, in the list or as the core
  // it opens on, is not read again either.
  setDropped(url, dropped, groupId);
  void threadSnapshots()?.purgeUrl(withoutTrailingSlashes(url));
  if (rawStoredUrl() === withoutTrailingSlashes(url)) clearStoredEndpoint();
  return readEnvironments();
}
