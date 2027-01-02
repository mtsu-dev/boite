import { fill, strings } from './strings';

/**
 * The current undo action expires after a few seconds. Ctrl+Z outside
 * a text field runs it, and in the message box until the next edit there
 * (`undoKey` in `composer-editing.ts`); Settings keeps deletions after the toast expires.
 */

/** How long the way back stays offered. */
export const UNDO_MS = 8000;

interface UndoOffer {
  id: number;
  message: string;
  run: () => Promise<unknown>;
  /** The button's word when "Undo" would repeat the message, as after `/undo`. */
  label?: string;
  archive?: boolean;
  session?: { store: object; startedAt: number };
}

class UndoStore {
  current = $state<UndoOffer | null>(null);
  /** When the offer on screen was made: an edit of the message box since is undone before it. */
  offeredAt = 0;
  #timer: ReturnType<typeof setTimeout> | undefined;
  #next = 0;
  #archives: UndoOffer[] = [];

  /** One offer per archive, so a deletion or a restore can withdraw just that one. */
  archive(message: string, run: UndoOffer['run']): number {
    const id = ++this.#next;
    this.#archives.push({ id, message, run, archive: true });
    this.offeredAt = Date.now();
    this.#showArchives();
    return id;
  }

  forgetArchive(id: number): void {
    const index = this.#archives.findIndex(entry => entry.id === id);
    if (index < 0) return;
    this.#archives.splice(index, 1);
    if (this.current?.archive) this.#showArchives();
  }

  #showArchives(): void {
    const last = this.#archives.at(-1);
    if (!last) return this.dismiss();
    const entries = [...this.#archives].reverse();
    this.#show({ ...last, message: entries.length === 1 ? last.message : fill(strings.sidebar.archivedBatch, { count: String(entries.length) }),
      run: async () => {
        let failure: unknown;
        for (const entry of entries) {
          try { await entry.run(); } catch (error) { failure ??= error; }
        }
        if (failure) throw failure;
      } });
  }

  offer(message: string, run: () => Promise<unknown>, options: { session?: UndoOffer['session']; label?: string } = {}): void {
    this.#archives = [];
    this.offeredAt = Date.now();
    this.#show({ id: ++this.#next, message, run, ...options });
  }

  #show(offer: UndoOffer): void {
    clearTimeout(this.#timer);
    this.current = offer;
    this.#timer = setTimeout(() => this.dismiss(), UNDO_MS);
  }

  discardExpired(store: object, startedAt: number | undefined): void {
    const session = this.current?.session;
    if (session?.store === store && session.startedAt !== startedAt) this.dismiss();
  }

  /** Runs the offered action once; a failure lands on `onerror`, the offer is gone either way. */
  async take(onerror?: (error: unknown) => void): Promise<void> {
    const offer = this.current;
    if (!offer) return;
    this.dismiss();
    try {
      await offer.run();
    } catch (error) {
      onerror?.(error);
    }
  }

  dismiss(): void {
    clearTimeout(this.#timer);
    this.#archives = [];
    this.current = null;
  }
}

export const undo = new UndoStore();

/** A key press in a field keeps its own Ctrl+Z: the text's undo, never the app's. */
export function typing(target: EventTarget | null): boolean {
  if (!(target instanceof HTMLElement)) return false;
  return target.isContentEditable || target instanceof HTMLTextAreaElement || (target instanceof HTMLInputElement && !['checkbox', 'radio', 'button', 'range'].includes(target.type));
}
