import { untrack } from 'svelte';

const PROJECT_GROUPS = ['working', 'done', 'archived', 'quiet'] as const;
export type ProjectThreadKind = typeof PROJECT_GROUPS[number];
/**
 * Where the Projects view lists a project: at work at the top, open, paused (threads, none running, none for the
 * user) or idle (no thread at all). Archived projects are not a section: they leave the list for their own fold.
 */
export type ProjectSection = 'working' | 'open' | 'paused' | 'idle';
/** Every fold of the Projects view: each section with a header, the archived projects, and the Mochis category over them (SidebarMochis.svelte). */
export type ProjectFold = Exclude<ProjectSection, 'open'> | 'archived' | 'mochis';
/**
 * Each fold's state at launch, on desktop and phone alike: what holds work starts open, what holds no thread starts
 * closed. The startup snapshot can restore the folds left open on this device.
 */
export const PROJECT_FOLDS_OPEN: Readonly<Record<ProjectFold, boolean>> = { working: true, paused: true, idle: false, archived: false, mochis: true };
export interface ProjectGroupLayout {
  groups: Record<ProjectThreadKind, string[]>;
  folds?: Record<ProjectFold, boolean>;
  /** Recent's folds; `snoozed` is Hidden until later, missing from a layout saved before it. */
  recent?: { working: boolean; archived: boolean; snoozed?: boolean };
}
/** Expansion follows a project across desktop and phone, without mixing machines. */
class ProjectThreadView {
  working = $state<string[]>([]);
  done = $state<string[]>([]);
  archived = $state<string[]>([]);
  quiet = $state<string[]>([]);
  /** The Projects view's folds, shared by desktop and phone. */
  folds = $state<Record<ProjectFold, boolean>>({ ...PROJECT_FOLDS_OPEN });
  recent = $state({ working: false, archived: false, snoozed: false });

  snapshot(keys: ReadonlySet<string>, primary: boolean): ProjectGroupLayout {
    const groups = {} as ProjectGroupLayout['groups'];
    for (const kind of PROJECT_GROUPS) groups[kind] = this[kind].filter(key => keys.has(key));
    return {
      groups,
      ...(primary ? { folds: { ...this.folds }, recent: { ...this.recent } } : {})
    };
  }

  restore(keys: ReadonlySet<string>, layout?: ProjectGroupLayout, foreground = false): void {
    for (const kind of PROJECT_GROUPS) {
      this[kind] = [...this[kind].filter(key => !keys.has(key)), ...(layout?.groups[kind] ?? [])];
    }
    // A layout saved before a fold existed leaves that fold as it starts.
    if (foreground && layout?.folds) this.folds = { ...PROJECT_FOLDS_OPEN, ...layout.folds };
    if (foreground && layout?.recent) this.recent = { snoozed: false, ...layout.recent };
  }

  foldOpen(fold: ProjectFold): boolean {
    return this.folds[fold];
  }

  toggleFold(fold: ProjectFold): void {
    this.folds[fold] = !this.folds[fold];
  }

  resetFolds(): void {
    this.folds = { ...PROJECT_FOLDS_OPEN };
    this.recent = { working: false, archived: false, snoozed: false };
  }

  toggle(key: string, kind: ProjectThreadKind): void {
    this[kind] = this[kind].includes(key) ? this[kind].filter(value => value !== key) : [...this[kind], key];
  }
}

export const projectThreadView = new ProjectThreadView();

/** Save layout changes for the stores represented in the sidebar. */
export function watchProjectThreadView(stores: () => readonly { store: { rememberStartupList(): void } }[]): void {
  $effect(() => {
    const machines = stores();
    for (const kind of PROJECT_GROUPS) void projectThreadView[kind];
    for (const open of Object.values(projectThreadView.folds)) void open;
    void [projectThreadView.recent.working, projectThreadView.recent.archived, projectThreadView.recent.snoozed];
    untrack(() => { for (const machine of machines) machine.store.rememberStartupList(); });
  });
}
