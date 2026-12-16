import type { ThreadId } from '@boite/contracts';
import type { Store } from './store.svelte';

export type SidebarRow = { store: Store; threadId: ThreadId };

const same = (a: SidebarRow, b: SidebarRow) => a.store === b.store && a.threadId === b.threadId;

/**
 * The thread rows the sidebar draws, top to bottom, folded projects left out:
 * what Alt+1 to Alt+9 count. The sidebar writes it, the key reads it, so the
 * Nth key is always the Nth row the user sees.
 *
 * While Alt is held the nine destinations are frozen (`hold`): the rows show
 * their number, and a fold or a new thread moving the list under the hand
 * changes nothing until Alt is let go. A frozen row that leaves the list
 * meanwhile (archived, deleted, its machine gone) loses its number: its key
 * does nothing rather than open whatever took its place.
 */
class SidebarRows {
  /** The first nine rows as drawn now. */
  #list = $state.raw<SidebarRow[]>([]);
  /** Every row drawn now, read only while Alt is held: a frozen row still listed below the ninth keeps its number. */
  drawn = $state.raw<SidebarRow[]>([]);
  /** The nine rows at the moment Alt went down, until it comes back up. */
  frozen = $state.raw<SidebarRow[] | null>(null);
  /** On-demand row resolver used while the sidebar is collapsed so Alt+1..9 stay current without sorting hidden lists. */
  #deferred = $state.raw<((limit: number) => SidebarRow[]) | null>(null);

  get list(): SidebarRow[] { return this.#deferred ? this.#deferred(9).slice(0, 9) : this.#list; }
  get held(): boolean { return this.frozen !== null; }

  /** The sidebar's rows: `all` is every row while Alt is held, the first nine otherwise. */
  update(all: SidebarRow[]): void {
    this.#deferred = null;
    this.#list = all.slice(0, 9);
    this.drawn = this.frozen ? all : [];
  }

  /** Defers computing the rows until Alt or Alt+1..9 reads them while the sidebar is hidden. */
  defer(compute: ((limit: number) => SidebarRow[]) | null): void {
    this.#deferred = compute;
    this.#list = [];
    this.drawn = [];
  }

  hold(): void {
    if (this.frozen) return;
    const current = this.list;
    this.frozen = current;
    this.drawn = current;
  }

  release(): void {
    this.frozen = null;
    this.drawn = [];
  }

  /** Whether a frozen row is still on the list. */
  #present(row: SidebarRow): boolean {
    const live = this.#deferred ? this.#deferred(Infinity) : this.drawn;
    return live.some(other => same(other, row));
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
