/**
 * A live thread whose folder is gone, and its ways out: what stops it, and the
 * three actions of its card (`FolderRecoveryCard.svelte`), each on the
 * thread's own machine Store.
 */
import type { Project, ProjectId, ThreadFolderAction, ThreadId, ThreadSummary, ThreadWorktreeRemoval } from '@boite/contracts';
import { relativeTime } from './format';
import { fill, strings } from './strings';
import type { Store } from './store.svelte';
import { recoverFolder } from './store/folder-recovery';
import { openMovePicker } from './thread-move.svelte';

/** When and why Boite removed the worktree, and what became of its branch: the text behind the "i". */
export function removalInfo(removal: ThreadWorktreeRemoval): string {
  const t = strings.sidebar.worktreeGone;
  const when = relativeTime(removal.removedAt);
  const why = removal.reason === 'pr-merged' && removal.pullRequest
    ? fill(t.merged, { when, number: String(removal.pullRequest.number) })
    : fill(removal.reason === 'applied' ? t.applied : t.clean, { when });
  const branch = removal.branch === null ? '' : fill(removal.branchDeleted ? t.branchDeleted : t.branchKept, { branch: removal.branch });
  return `${why} ${branch}`.trim();
}

/** Why a live thread runs nothing: the folder missing, how it went, and which ways out stand. */
export interface FolderTrouble {
  path: string;
  /** Boite removed its worktree once the work was settled. */
  removal: ThreadWorktreeRemoval | null;
  /** The project's own folder is gone too. */
  projectMissing: boolean;
  /** A fresh worktree of its project can be made. */
  worktree: boolean;
}

type Stoppable = Pick<ThreadSummary, 'archived' | 'folderGone' | 'worktreeRemoved' | 'agentSessionId'>;

/**
 * What stops a live thread for want of a folder: the core marked it
 * (`folderGone`), cleaned its worktree up, or its project's folder is gone.
 * Null when it can run, and for a thread put away, whose done notice says it.
 */
export function folderTrouble(thread: Stoppable | null | undefined, project: Project | null | undefined): FolderTrouble | null {
  if (!thread || thread.archived) return null;
  const projectMissing = project?.missing === true;
  const gone = thread.folderGone ?? null;
  const removal = thread.worktreeRemoved ?? null;
  if (!gone && !removal && !(projectMissing && !thread.agentSessionId)) return null;
  return {
    path: gone?.path ?? removal?.path ?? project!.path,
    removal,
    projectMissing,
    worktree: !projectMissing && (gone ? gone.worktree : project?.repository !== false && project?.kind !== 'drafts'),
  };
}

/** The card's actions: one at a time, and whether Check again found the folder still missing. */
export class FolderRecovery {
  busy = $state<ThreadFolderAction | null>(null);
  #stillMissing = $state<ThreadId | null>(null);

  /** Check again found nothing for this thread, until the next action. */
  stillMissing(threadId: ThreadId): boolean {
    return this.#stillMissing === threadId;
  }

  /** Looks again, the project's folder too when that is what is missing; a failure is the store's usual one. */
  async check(store: Store, threadId: ThreadId): Promise<void> {
    if (this.busy) return;
    this.busy = 'check';
    this.#stillMissing = null;
    try {
      const projectMissing = store.openProject?.missing === true;
      const [row] = await Promise.all([recoverFolder(store, threadId, 'check'), projectMissing ? store.refreshProjects() : undefined]);
      const open = store.openThread;
      if (row !== null && open?.id === threadId && folderTrouble(open, store.openProject) !== null) this.#stillMissing = threadId;
    } finally {
      this.busy = null;
    }
  }

  /** `folder` into a project, unfolded in the sidebar so the row stays in sight, or `worktree`. */
  async run(store: Store, threadId: ThreadId, action: 'folder' | 'worktree', projectId?: ProjectId): Promise<void> {
    if (this.busy) return;
    this.busy = action;
    this.#stillMissing = null;
    try {
      const row = await recoverFolder(store, threadId, action, projectId);
      if (row?.projectId && store.isCollapsed(row.projectId)) store.toggleProject(row.projectId);
    } finally {
      this.busy = null;
    }
  }

  /**
   * The machine's projects in the move picker, the thread's own included; on
   * a computer whose shell opens folders here, a folder of its own too, added
   * as a project first.
   */
  choose(store: Store, thread: Pick<ThreadSummary, 'id' | 'projectId'>, anchor: HTMLElement | null): void {
    openMovePicker(store, thread, anchor, {
      pick: (projectId) => void this.run(store, thread.id, 'folder', projectId),
      ...(store.pickerAvailable ? { openFolder: () => void this.#openFolder(store, thread.id) } : {}),
    });
  }

  async #openFolder(store: Store, threadId: ThreadId): Promise<void> {
    if (this.busy) return;
    this.busy = 'folder';
    let project: Project | null = null;
    try {
      project = await store.pickProject({ navigate: false });
    } finally {
      this.busy = null;
    }
    if (project) await this.run(store, threadId, 'folder', project.id);
  }
}
