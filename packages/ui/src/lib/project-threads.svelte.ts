import type { Project, ThreadSummary } from '@boite/contracts';
import { projectKey, projectView, type ProjectEntry } from './project-view.svelte';
import { projectName } from './format';
import type { Store } from './store.svelte';
import { groupWorkingThread, recentPreferences, workingThread } from './recent.svelte';
import { threadOrder } from './thread-order';
import { rowAsks } from './status-order';
import { threadState } from './thread-state';
import { hasUnsentDraft } from './composer-queue';
import type { ProjectHold } from './project-hold.svelte';
import { categorize, categorizedOrder, categoriesShown } from './project-categories.svelte';

import { projectThreadView, type ProjectSection, type ProjectThreadKind } from './project-thread-view.svelte';
export { projectThreadView, type ProjectSection } from './project-thread-view.svelte';

/** The two kinds of row in the fold under the project list: projects with no open conversation, and projects put out of the list. */
export type ProjectShelfKind = 'idle' | 'archived';
/** Archived conversations split in two: done ones (marked done, PR merged) leave after a delay, the others wait to be picked up again. */
export type ArchiveKind = 'done' | 'archived';

/** How many archived threads of a project are done and how many were put aside by hand. */
export function archiveCount(project: Project, kind: ArchiveKind): number {
  const done = project.doneThreads ?? 0;
  return kind === 'done' ? done : Math.max(0, (project.archivedThreads ?? 0) - done);
}

/** Whether an archived thread belongs to the done list or the archived one. */
export function archiveKindOf(thread: ThreadSummary): ArchiveKind {
  return thread.doneAt != null ? 'done' : 'archived';
}

export function projectGroupOpen(entry: ProjectEntry, kind: ProjectThreadKind): boolean {
  if (kind === 'working' && !recentPreferences.groupWorking) return false;
  return projectThreadView[kind].includes(projectKey(entry));
}

export function toggleProjectGroup(entry: ProjectEntry, kind: ProjectThreadKind, collapsed = false): void {
  const key = projectKey(entry);
  if (collapsed) entry.machine.store.toggleProject(entry.project.id);
  if (!collapsed || !projectThreadView[kind].includes(key)) projectThreadView.toggle(key, kind);
}

/** Unfolding a project whose only rows are folded working ones opens them too, so the fold never comes up empty. */
export function toggleProject(entry: ProjectEntry, lists: ThreadLists, drafts: number): void {
  const store = entry.machine.store;
  const unfolding = store.isCollapsed(entry.project.id);
  store.toggleProject(entry.project.id);
  if (unfolding && lists.attention.length === 0 && drafts === 0 && lists.working.length > 0 && recentPreferences.groupWorking && !projectGroupOpen(entry, 'working')) {
    projectThreadView.toggle(projectKey(entry), 'working');
  }
}

/** A conversation or draft keeps its project visible, including folded working rows. The open draft counts before it has text, though it lists no row yet. */
export function activeProject(entry: ProjectEntry): boolean {
  const store = entry.machine.store;
  return store.threadsOf(entry.project.id).length > 0
    || store.draft?.projectId === entry.project.id
    || store.draftEntries.some(draft => draft.projectId === entry.project.id);
}

/** Nothing runs in it and nothing there is for the user: no news, question or failure, no pin, no unsent text. */
function restingThread(store: Store, thread: ThreadSummary): boolean {
  if (thread.pinned || hasUnsentDraft(store.composerStates[thread.id])) return false;
  return threadState(thread, rowAsks(store, thread.id)) === null;
}

/**
 * Working: every conversation it holds is at work and nothing there holds the user's input (a pin, unsent text in a
 * conversation, a new draft open or holding text), so a folded section never hides what waits on the user.
 * Paused: conversations, every one at rest (restingThread), no new draft and none of them on screen, so folding it
 * hides nothing either, and a card never leaves the reader for Inactive when the turn they watch ends.
 * Open: any other conversation or draft. Idle: no conversation at all; archived and done ones live in its row's history.
 */
function projectSection(entry: ProjectEntry): ProjectSection {
  const store = entry.machine.store;
  const threads = store.threadsOf(entry.project.id);
  const drafting = store.draft?.projectId === entry.project.id || store.draftEntries.some(draft => draft.projectId === entry.project.id);
  if (threads.length > 0 && !drafting && threads.every(thread => groupWorkingThread(store, thread))) return 'working';
  if (threads.length > 0 && !drafting && store.openThread?.projectId !== entry.project.id && threads.every(thread => restingThread(store, thread))) return 'paused';
  return activeProject(entry) ? 'open' : 'idle';
}

/**
 * The listed projects split by section, each in the order it came in. Without working grouping, projects at work stay
 * open cards; without inactive grouping, paused and idle projects do too. With no project at work or waiting, paused
 * projects stay open cards: Inactive folding all of them would leave the list looking empty.
 */
export function projectSections(entries: readonly ProjectEntry[], groupInactive: boolean, groupWorking: boolean): Record<ProjectSection, ProjectEntry[]> {
  const sections: Record<ProjectSection, ProjectEntry[]> = { working: [], open: [], paused: [], idle: [] };
  for (const entry of entries) {
    const section = projectSection(entry);
    const grouped = section === 'open' || (section === 'working' ? groupWorking : groupInactive);
    sections[grouped ? section : 'open'].push(entry);
  }
  if (sections.working.length + sections.open.length === 0) [sections.open, sections.paused] = [sections.paused, []];
  return sections;
}

/** The fold's rows (ProjectShelfRows): by name, a machine's label settling a tie. */
export function byProjectName(a: ProjectEntry, b: ProjectEntry): number {
  return projectName(a.project).localeCompare(projectName(b.project)) || a.machine.label.localeCompare(b.machine.label);
}

/** The projects in the order the list draws them: its cards section by section, then those with no conversation by name. */
export function listedOrder(entries: readonly ProjectEntry[]): ProjectEntry[] {
  // With project categories the list draws the projects in none, then each category's, every one a card.
  if (categoriesShown()) return categorizedOrder(categorize(projectView.sorted([...entries]), [...new Set(entries.map(entry => entry.machine.store))]));
  const sections = projectSections(projectView.sorted([...entries]), recentPreferences.groupOtherProjects, recentPreferences.groupWorking);
  return [...sections.working, ...sections.open, ...sections.paused, ...sections.idle.sort(byProjectName)];
}

/** Protected working rows stay visible while folded and appear only once when unfolded. */
function projectThreadLists(entry: ProjectEntry, threads: ThreadSummary[], workingOpen: boolean, hold?: ProjectHold): {
  working: ThreadSummary[]; attention: ThreadSummary[];
} {
  const store = entry.machine.store;
  const ranked = threads.slice().sort(threadOrder(thread => rowAsks(store, thread.id)));
  const pins = ranked.filter(thread => thread.pinned).map(thread => thread.id).join();
  const sorted = hold ? hold.order(projectKey(entry), ranked, thread => thread.id, pins) : ranked;
  const lists = {
    working: sorted.filter(thread => workingThread(entry.machine.store, thread)),
    attention: recentPreferences.groupWorking
      ? sorted.filter(thread => workingOpen ? !workingThread(entry.machine.store, thread) : !groupWorkingThread(entry.machine.store, thread))
      : sorted
  };
  return hold ? hold.groups(projectKey(entry), sorted, lists, thread => thread.id, JSON.stringify([pins, recentPreferences.groupWorking, workingOpen])) : lists;
}

type ThreadLists = ReturnType<typeof projectThreadLists>;

/** One project's drawn lists, sorted once for its rows and for Alt+digit; it reads only its own project's threads. */
export class ProjectLists {
  readonly entry: ProjectEntry;
  readonly #hold: ProjectHold | undefined;
  readonly lists: ThreadLists = $derived.by(() => projectThreadLists(this.entry, this.entry.machine.store.threadsOf(this.entry.project.id), projectGroupOpen(this.entry, 'working'), this.#hold));
  constructor(entry: ProjectEntry, hold?: ProjectHold) { this.entry = entry; this.#hold = hold; }
}

/**
 * Maps each listed project to its lists. A project whose entry is the same object
 * keeps its lists, so a change in one project's threads sorts that project alone.
 * With a `hold`, the rows keep their drawn order while it holds.
 */
export function projectListMap(hold?: ProjectHold): (entries: readonly ProjectEntry[]) => Map<string, ProjectLists> {
  let previous = new Map<string, ProjectLists>();
  return entries => {
    const next = new Map<string, ProjectLists>();
    for (const entry of entries) {
      const key = projectKey(entry);
      const known = previous.get(key);
      next.set(key, known?.entry === entry ? known : new ProjectLists(entry, hold));
    }
    previous = next;
    return next;
  };
}
