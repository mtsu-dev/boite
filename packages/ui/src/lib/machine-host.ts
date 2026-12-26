import { projectName } from './format';
import type { ProjectEntry } from './project-view.svelte';
import { strings } from './i18n.svelte';
import type { MachineIconName } from './machine-names';

/** What names a machine wherever it stands: its label, the icon its owner picked or its system's, and its connection. */
type Named = { label: string; icon?: MachineIconName; store?: { connectionShown: string; core?: { os?: string } | null } };
export type Host = Named & { id: string };

/**
 * A machine named as a place: its label, its icon, whether it is reachable, and the whole in words ("Builder",
 * "Builder · Offline") for a tooltip or a plain line. `MachinePlace.svelte` draws it: the machine's own icon and its
 * name, with an unreachable state as its own small mark beside the name, never run into it.
 */
export type HostMark = { label: string; icon: MachineIconName | undefined; os: string | undefined; state: 'ready' | 'connecting' | 'offline'; away: boolean; text: string };

export function hostMark({ label, icon, store }: Named, connection = store?.connectionShown ?? 'ready'): HostMark {
  const state = connection === 'ready' ? 'ready' : connection === 'connecting' ? 'connecting' : 'offline';
  const word = state === 'connecting' ? strings.connection.connecting : state === 'offline' ? strings.connection.offline : null;
  return { label, icon, os: store?.core?.os, state, away: state !== 'ready', text: word ? `${label} · ${word}` : label };
}

/**
 * The machine a project card, a palette heading or a flat row names, so titles keep the room: none while one machine
 * is listed; an unreachable one always, with its state, since its rows read dimmed; a connected one only once two
 * are connected, and never `home`, this app's own, where everything runs by default.
 */
export function hostName(machine: Host, machines: readonly Host[], home?: string): HostMark | null {
  if (machines.length < 2) return null;
  const host = hostMark(machine);
  if (host.away) return host;
  if (machine.id === home) return null;
  return severalConnected(machines) ? host : null;
}

/** Whether a machine mark tells rows apart: only once two of the listed machines are connected. */
export function severalConnected(machines: readonly Host[]): boolean {
  return machines.filter(entry => (entry.store?.connectionShown ?? 'ready') === 'ready').length > 1;
}

/** Only homonyms on different machines need a written host on both cards. */
export function projectHomonyms(entries: readonly ProjectEntry[]): Set<string> {
  const owners = new Map<string, string>();
  const names = new Set<string>();
  for (const { machine, project } of entries) {
    const name = projectName(project);
    if (owners.has(name) && owners.get(name) !== machine.id) names.add(name);
    else owners.set(name, machine.id);
  }
  return names;
}
