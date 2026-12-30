import type { ThreadId } from '@boite/contracts';
import type { Store } from './store.svelte';
import { liveIn } from './regions';

export type SidebarRow = { store: Store; threadId: ThreadId };

const same = (a: SidebarRow, b: SidebarRow) => a.store === b.store && a.threadId === b.threadId;

/**
 * The thread rows the sidebar draws, top to bottom, folded projects left out:
 * what Alt+1 to Alt+9 count. Ask for the order on a key press, even when
 * the sidebar is collapsed or only a window of rows is mounted.
 *
 * While Alt is held the nine destinations are frozen (`hold`): the rows show
 * their number, and a fold or a new thread moving the list under the hand
 * changes nothing until Alt is let go. A frozen row that leaves the list
 * meanwhile (archived, deleted, its machine gone) loses its number: its key
 * does nothing rather than open whatever took its place.
 */
class SidebarRows {
  #resolve = $state.raw<((limit: number) => SidebarRow[]) | null>(null);
  #last: SidebarRow[] = [];
  frozen = $state.raw<SidebarRow[] | null>(null);
  // Only holding Alt needs live membership for every numbered row.
  #drawn = $derived(this.frozen ? this.all() : []);

  get list(): SidebarRow[] { return this.#resolve?.(9).slice(0, 9) ?? this.#last; }
  get held(): boolean { return this.frozen !== null; }
  all(): SidebarRow[] { return this.#resolve?.(Infinity) ?? []; }

  /** Full-page Settings and phone Agents replace the sidebar. Keep only the digit targets. */
  attach(resolve: (limit: number) => SidebarRow[]): () => void {
    this.#last = [];
    this.#resolve = resolve;
    return () => {
      if (this.#resolve !== resolve) return;
      this.#last = this.list;
      this.#resolve = null;
      this.release();
    };
  }

  hold(): void { this.frozen ??= this.list; }
  release(): void { this.frozen = null; }

  #present(row: SidebarRow): boolean {
    return this.#drawn.some(other => same(other, row));
  }

  /** The row Alt+`n` opens: the frozen one while Alt is held, null once it left the list. */
  target(n: number): SidebarRow | null {
    if (!this.frozen) return this.list[n - 1] ?? null;
    const row = this.frozen[n - 1];
    return row && this.#present(row) ? row : null;
  }

  /** The number a row shows while Alt is held, null otherwise or once its row left the list. */
  numberOf(store: Store, threadId: ThreadId): number | null {
    if (!this.frozen) return null;
    const at = this.frozen.findIndex(row => same(row, { store, threadId }));
    return at >= 0 && this.#present(this.frozen[at]!) ? at + 1 : null;
  }
}

export const sidebarRows = new SidebarRows();

/** A key that only means Alt held: AltGr (Ctrl+Alt on Windows) types characters and says nothing of the rows. */
export function altAlone(event: KeyboardEvent): boolean {
  return event.key === 'Alt' && !event.ctrlKey && !event.metaKey;
}

/** A conversation row of the sidebar as drawn: its machine, its thread, its project when the row names one. */
export type DrawnRow = { element: HTMLElement; machineId: string; threadId: ThreadId; projectId: string | null };
/** A project of the sidebar as drawn: its card when it has one, and its conversation rows on screen, in order. */
export type DrawnProject = { key: string; machineId: string; projectId: string; header: HTMLElement | null; rows: DrawnRow[] };

/**
 * What of the list to bring into view for a thread: a row of it that is in view already, which the user may have just
 * clicked, else its first row, else the stack of the mochi that keeps it folded (MochiStack.svelte), else its row folded
 * away with its project.
 */
export function rowToShow(root: Element, threadId: ThreadId, machineId?: string): HTMLElement | null {
  const on = machineId === undefined ? '' : `[data-machine-id="${CSS.escape(machineId)}"]`;
  const rows = [...root.querySelectorAll<HTMLElement>(`[data-testid=thread-row]${on}[data-thread-id="${CSS.escape(threadId)}"]`)];
  const stacks = rows.flatMap(row => row.closest('[data-testid=sidebar-mochi-card]')?.querySelector<HTMLElement>('[data-testid=sidebar-mochi-stack]') ?? []);
  const live = rows.filter(row => liveIn(root, row));
  return live.find(inView) ?? live[0] ?? stacks.find(stack => liveIn(root, stack)) ?? rows[0] ?? null;
}

/** Whether the list shows any of it where it is scrolled to now. */
function inView(row: HTMLElement): boolean {
  const list = row.closest('.scroll')?.getBoundingClientRect(), own = row.getBoundingClientRect();
  return list !== undefined && own.bottom > list.top && own.top < list.bottom;
}

function sidebarRoot(): HTMLElement | null {
  return document.querySelector<HTMLElement>('[data-region=sidebar]');
}

function readRow(element: HTMLElement): DrawnRow | null {
  const { machineId, threadId, projectId } = element.dataset;
  return machineId && threadId ? { element, machineId, threadId: threadId as ThreadId, projectId: projectId ?? null } : null;
}

/**
 * Every conversation row the sidebar draws, top to bottom, read from the page:
 * what the previous and next keys walk, so they skip nothing on screen and
 * unfold nothing. Done rows count, as for Alt+1 to Alt+9.
 */
export function drawnRows(): DrawnRow[] {
  const root = sidebarRoot();
  if (!root) return [];
  return [...root.querySelectorAll<HTMLElement>('[data-testid=thread-row], [data-testid=done-thread]')].flatMap(element => (liveIn(root, element) && readRow(element)) || []);
}

/**
 * The projects the sidebar draws, top to bottom: each project card, folded or
 * not, and in Recent, where no card is drawn, each project in the order its
 * first row comes.
 */
export function drawnProjects(): DrawnProject[] {
  const root = sidebarRoot();
  if (!root) return [];
  const projects = new Map<string, DrawnProject>();
  for (const element of root.querySelectorAll<HTMLElement>('[data-testid=project], [data-testid=thread-row]')) {
    if (!liveIn(root, element)) continue;
    const card = element.dataset.testid === 'project' ? element : element.closest<HTMLElement>('[data-testid=project]');
    const machineId = card?.dataset.machineId ?? element.dataset.machineId;
    const projectId = card?.dataset.projectId ?? element.dataset.projectId;
    if (!machineId || !projectId) continue;
    const key = `${machineId}\n${projectId}`;
    let project = projects.get(key);
    if (!project) {
      project = { key, machineId, projectId, header: card?.querySelector<HTMLElement>('[data-testid=project-row]') ?? null, rows: [] };
      projects.set(key, project);
    }
    const row = element === card ? null : readRow(element);
    if (row) project.rows.push(row);
  }
  return [...projects.values()];
}

/** The index `step` away from `at` round a list of `length`; from nowhere (-1), the first going down, the last going up. */
export function stepAround(length: number, at: number, step: 1 | -1): number {
  if (length === 0) return -1;
  if (at < 0) return step === 1 ? 0 : length - 1;
  return (at + step + length) % length;
}
