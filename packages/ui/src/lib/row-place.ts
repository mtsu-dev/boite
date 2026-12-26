import type { Project, ThreadSummary } from '@boite/contracts';
import { projectName } from './format';
import { hostName, type Host, type HostMark } from './machine-host';

type Placed = { machine: Host; project: Project | undefined; thread: Pick<ThreadSummary, 'id' | 'title'> };

/** A row's place: its project's name, the machine as a place (`MachinePlace.svelte`), and both in words. */
export type RowPlace = { project?: string; host?: HostMark; text: string };

/** The place line's name, unless it is the bot's pill beside it: a thread outside any project is placed by its bot's name. */
export function placeName(where: RowPlace | undefined, bot: { name: string } | null, inProject: boolean): string | null {
  return where?.project && (inProject || where.project !== bot?.name) ? where.project : null;
}

/**
 * Where a flat list's row lives, for its secondary line, once the tile alone may not tell two rows apart: the list
 * spans several projects or machines, or two rows share a title. The project's name, then the machine's under
 * `hostName`'s rule (lib/machine-host.ts): named once two are connected and it is not `home`, this app's own, and
 * always with its state while it is out of reach; nothing when every row shares one project and one machine and no
 * title repeats.
 */
export function rowPlaces<T extends Placed>(rows: readonly T[], home?: string): (row: Placed) => RowPlace | undefined {
  const machines = [...new Map(rows.map(row => [row.machine.id, row.machine])).values()];
  const projects = new Set(rows.map(row => `${row.machine.id}\n${row.project?.id ?? ''}`));
  const mixed = machines.length > 1 || projects.size > 1;
  const titles = new Map<string, number>();
  if (!mixed) for (const { thread: { title } } of rows) titles.set(title, (titles.get(title) ?? 0) + 1);
  return row => {
    if (!mixed && (titles.get(row.thread.title) ?? 0) < 2) return undefined;
    const project = row.project ? projectName(row.project) : undefined;
    const host = hostName(row.machine, machines, home) ?? undefined;
    const text = [project, host?.text].filter((part): part is string => !!part).join(' · ');
    return text ? { project, host, text } : undefined;
  };
}
