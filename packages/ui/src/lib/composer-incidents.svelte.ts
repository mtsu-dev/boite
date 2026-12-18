import type { Incident } from '@boite/contracts';
import type { PaletteItem } from './palette';
import type { Store } from './store.svelte';
import { mentionChoices } from './incidents';

/**
 * The composer's `!` menu: the open and in-progress incidents of the open
 * thread's project, read through `incidents.list { threadId }` on the Store
 * that owns the thread, once each time the menu opens. The digits typed after
 * `!` narrow that list here, with no call per key. One per composer.
 */
export class ComposerIncidents {
  /** Escape shut the menu on text it keeps, until that text changes again. */
  dismissed = $state(false);
  /** The row the keyboard is on. */
  at = $state(0);
  /** The thread's active incidents, as the core answered. */
  list = $state<Incident[]>([]);
  /** The list was read (an empty answer then means the project has none). */
  read = $state(false);
  /** The number of the last `incidents.list` asked, so an older answer is dropped. */
  #ask = 0;
  /** The thread `list` was read in: another thread's incidents are never shown. */
  #from: string | null = null;

  /** The rows for the digits typed so far, the most urgent first. */
  rows(query: string, projectId: string | null): PaletteItem[] {
    return incidentRows(mentionChoices(this.list, projectId, query));
  }

  /**
   * Reads the list when the menu opens on a thread, and forgets it when it
   * shuts, so the next `!` sees what changed since. Run from an `$effect`.
   */
  follow(open: boolean, threadId: string | null, client: Store['client']): void {
    if (!open || threadId === null || !client) {
      this.#ask++;
      this.#from = null;
      this.list = [];
      this.read = false;
      this.at = 0;
      return;
    }
    if (threadId === this.#from) return;
    const ask = ++this.#ask;
    this.#from = threadId;
    this.list = [];
    this.read = false;
    this.at = 0;
    void client
      .call('incidents.list', { threadId, status: ['open', 'in_progress'] })
      .then((answer) => {
        if (ask !== this.#ask) return;
        this.list = answer.incidents;
        this.read = true;
      })
      .catch(() => {
        // The switch off on that machine or the core away: the menu says nothing matches, the text stands.
        if (ask !== this.#ask) return;
        this.list = [];
        this.read = true;
      });
  }
}

/** A row: `!12` in mono, the priority beside it, the title under it. Its id is the number the pick writes. */
export function incidentRows(incidents: readonly Incident[]): PaletteItem[] {
  return incidents.map((incident) => ({
    id: String(incident.id),
    kind: 'command' as const,
    label: `!${incident.id}`,
    hint: incident.priority,
    description: incident.title
  }));
}
