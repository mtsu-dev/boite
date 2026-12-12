/**
 * The projects a mochi looks after, as its settings pick them (AgentProjectPicker.svelte): the checked ones folded
 * by machine, and on demand the machines of its group, each with its projects, a filter over all of them, and per
 * machine "Select all" and "None", which only touch the boxes the filter shows and leave a box its machine locks alone.
 */

export interface PickerProject {
  /** A local project's id, or `<core-id>/<project-id>` on another member of the bot's group. */
  id: string;
  name: string;
  path?: string;
}

export interface PickerMachine {
  id: string;
  name: string;
  /** Why its projects cannot be added now (offline, outside the group, its bots off); null when they can. */
  reason: string | null;
  projects: PickerProject[];
}

/**
 * What a box reads: the project's name, else the last part of its path, else the path, else its id. A core names a
 * project after its folder, so a project at a drive's or a disk's root (`/`, `D:\`) comes without a name.
 */
export function projectLabel(project: PickerProject): string {
  const name = project.name.trim();
  if (name) return name;
  const path = project.path?.trim() ?? '';
  const last = path.split(/[\\/]+/).filter(Boolean).at(-1);
  return last || path || project.id;
}

/** Case and accents aside, so "proj" finds "Projet" and "Éditions". */
function fold(text: string): string {
  return text.normalize('NFD').replace(/\p{M}/gu, '').toLowerCase();
}

/**
 * The machines the filter leaves, each with the projects it shows. A blank filter shows everything. A machine
 * the filter empties leaves the list, unless it says why it cannot take projects now (an offline machine keeps
 * its line and its reason).
 */
export function filterMachines(machines: readonly PickerMachine[], query: string): (PickerMachine & { shown: PickerProject[] })[] {
  const words = fold(query).split(/\s+/).filter(Boolean);
  const matches = (project: PickerProject) => {
    const text = fold(`${projectLabel(project)} ${project.path ?? ''}`);
    return words.every(word => text.includes(word));
  };
  return machines
    .map(machine => ({ ...machine, shown: words.length ? machine.projects.filter(matches) : machine.projects }))
    .filter(machine => !words.length || machine.shown.length > 0 || machine.reason !== null);
}

/** A box the user may change: any on a machine that takes projects, only a checked one (to clear it) on another. */
export function selectable(machine: Pick<PickerMachine, 'reason'>, checked: readonly string[], id: string): boolean {
  return machine.reason === null || checked.includes(id);
}

/** "Select all" on a machine: every box it shows and lets the user change, checked, the others as they were. */
export function checkShown(checked: readonly string[], machine: Pick<PickerMachine, 'reason'>, shown: readonly PickerProject[]): string[] {
  const added = shown.map(project => project.id).filter(id => !checked.includes(id) && selectable(machine, checked, id));
  return [...checked, ...added];
}

/** "None" on a machine: every box it shows, cleared, the hidden ones and other machines' as they were. */
export function clearShown(checked: readonly string[], shown: readonly PickerProject[]): string[] {
  const ids = new Set(shown.map(project => project.id));
  return checked.filter(id => !ids.has(id));
}

/** The checked projects the folded list shows, machine by machine, each machine's in its own order; a machine without one is left out. */
export function checkedOn(machines: readonly PickerMachine[], checked: readonly string[]): { machine: PickerMachine; projects: PickerProject[] }[] {
  return machines
    .map(machine => ({ machine, projects: machine.projects.filter(project => checked.includes(project.id)) }))
    .filter(entry => entry.projects.length > 0);
}

/** The machines whose rows the list opens on: those holding a checked project, or every one while none does (a new mochi). */
export function openOnStart(machines: readonly PickerMachine[], checked: readonly string[]): string[] {
  const holding = checkedOn(machines, checked).map(entry => entry.machine.id);
  return holding.length ? holding : machines.map(machine => machine.id);
}
