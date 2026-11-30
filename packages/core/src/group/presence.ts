import type { Group, GroupDevice, Principal } from '@boite/contracts';
import type { GroupStore } from '../group.ts';
import { homeOf, liveCores, liveDeviceKeys, liveDevices, liveRole, reachOf, type Roster } from './roster.ts';

const SETTING = 'group:member-last-seen';
const MEMBER_SEEN_INTERVAL_MS = 60_000;

/** This core's observations, kept apart from the signed roster it exchanges with peers. */
export class GroupPresence {
  #lastSeen: Record<string, number> = {};

  constructor(private readonly group: GroupStore) {
    const seen = group.core.journal.getSetting(SETTING);
    if (group.roster === null || typeof seen !== 'object' || seen === null || Array.isArray(seen)) return;
    const entries = seen as Record<string, unknown>;
    for (const member of liveCores(group.roster)) {
      const at = entries[member.coreId];
      if (typeof at === 'number' && Number.isFinite(at)) this.#lastSeen[member.coreId] = at;
    }
  }

  memberSeen(coreId: string): void {
    const now = Date.now();
    const previous = this.#lastSeen[coreId];
    if (previous !== undefined && now - previous < MEMBER_SEEN_INTERVAL_MS) return;
    this.#lastSeen[coreId] = now;
    this.group.core.journal.setSetting(SETTING, this.#lastSeen);
    this.group.core.bus.emit('group.presence', {});
  }

  clear(): void {
    this.#lastSeen = {};
    this.group.core.journal.deleteSetting(SETTING);
  }

  /**
   * The hello already touched its session row. Track the end of the last socket too, direct or
   * relayed. Dates are no roster change: `group.presence`, never `group.updated`, which reroutes the contacts.
   */
  deviceChanged(sessionId: string | null, connected: boolean): void {
    const { core, roster, sessions } = this.group;
    if (sessionId === null || roster === null || core.journal.isClosed()) return;
    const member = sessions[sessionId];
    const device = member !== undefined
      ? member.startsWith('key:') || member.startsWith('device:')
      : roster.devices.some(entry => !entry.removed && entry.id === `${this.group.selfId()}:${sessionId}`);
    if (!device) return;
    if (!connected) {
      if (core.subscribers.sessionConnected(sessionId)) return;
      core.journal.touchSession(sessionId, Date.now());
    }
    core.bus.emit('group.presence', {});
  }

  view(principal: Principal, device?: string): Group | null {
    const { roster } = this.group;
    if (roster === null) return null;
    const self = this.group.selfId();
    return {
      id: roster.id,
      name: roster.name,
      self,
      cores: liveCores(roster).map(core => {
        const lastSeenAt = this.#lastSeen[core.coreId];
        return {
          coreId: core.coreId, name: core.name, ...(core.os ? { os: core.os } : {}), addresses: reachOf(roster, core), epoch: core.epoch,
          ...(lastSeenAt === undefined ? {} : { lastSeenAt }),
        };
      }),
      devices: this.#devices(roster, self, principal, device),
      ...(device === undefined ? {} : { device }),
      // A home that left the group is no home: the others keep their own settings.
      ...Object.fromEntries((['settingsHome', 'botsHome'] as const).flatMap(role => (liveRole(roster, role) === null ? [] : [[role, liveRole(roster, role)]]))),
    };
  }

  #devices(roster: Roster, self: string, principal: Principal, device?: string): GroupDevice[] {
    const keyed = liveDeviceKeys(roster);
    const devices: GroupDevice[] = [
      ...keyed.map(entry => ({ id: entry.id, name: entry.name, role: entry.role, by: entry.admit.by, addedAt: entry.at })),
      // A pairing of the older kind whose key has not come over yet.
      ...liveDevices(roster)
        .filter(entry => !keyed.some(key => key.legacy?.includes(entry.id)))
        .map(entry => ({ id: entry.id, name: entry.name, role: entry.role, by: homeOf(entry.id), legacy: true as const })),
    ];
    // Who else is in the group is the owner's to read; a device sees itself.
    const visible = principal === 'owner' ? devices : devices.filter(entry => entry.id === device);
    const sessions = new Map<string, string[]>();
    for (const [id, member] of Object.entries(this.group.sessions)) {
      if (!member.startsWith('key:') && !member.startsWith('device:')) continue;
      const holder = member.slice(member.indexOf(':') + 1);
      sessions.set(holder, [...(sessions.get(holder) ?? []), id]);
    }
    /** A pairing of the older kind made here is its session on this machine. */
    const home = (id: string): string[] => (homeOf(id) === self ? [id.slice(self.length + 1)] : []);
    /** A key that took over older pairings is seen through their sockets too, until the device moves to the key. */
    const legacyOf = new Map(keyed.map(entry => [entry.id, entry.legacy ?? []]));
    const { journal, subscribers } = this.group.core;
    return visible.map(entry => {
      const holders = [entry.id, ...(legacyOf.get(entry.id) ?? [])];
      const ids = new Set(holders.flatMap(id => [...(sessions.get(id) ?? []), ...(id === entry.id && !entry.legacy ? [] : home(id))]));
      const rows = [...ids].flatMap(id => { const row = journal.getSession(id); return row === null ? [] : [row]; });
      if (rows.length === 0) return entry;
      const homeRow = entry.legacy ? rows.find(row => home(entry.id).includes(row.id)) : undefined;
      return {
        ...entry,
        addedAt: entry.addedAt ?? homeRow?.created_at,
        lastSeenAt: Math.max(...rows.map(row => row.last_seen_at)),
        online: rows.some(row => subscribers.sessionConnected(row.id)),
      };
    });
  }
}
