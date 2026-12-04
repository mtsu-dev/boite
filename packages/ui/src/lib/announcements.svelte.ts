/**
 * The Boite team's messages as the megaphone button shows them
 * (docs/internals/announcements.md): the list one core fetched for this
 * build, with its read marks, and on the desktop app the move to Release
 * (`appUpdater.movedNotice`) as a local first item. Every button reads this
 * one feed, so the sidebar foot, the drawer and the phone header show the
 * same dot.
 */
import { announcementText, announcementUrl, type AnnouncementsState } from '@boite/contracts';
import { appUpdater } from './app-update.svelte';
import type { Client } from './client';
import { activeLocale } from './i18n.svelte';
import { strings } from './strings';

/** The move to Release's id in the list: never one of the file's, which are lowercase with dashes. */
export const MOVED_ID = 'local:moved-to-release';

export interface ShownAnnouncement {
  id: string;
  at: number;
  title: string;
  /** Plain text; its line breaks are kept. */
  body: string;
  /** An https link only, opened in the system browser. */
  url: string | null;
  read: boolean;
}

export class AnnouncementsFeed {
  state = $state.raw<AnnouncementsState | null>(null);
  #client: Client | null = null;
  #off: (() => void) | null = null;
  /** Invalidates pending replies after changing connection or receiving newer state. */
  #generation = 0;

  /**
   * Reads the list of `client` and follows its changes; called again after a
   * reconnect, it reads it again. A core that does not know the method shows
   * no list, only the local item.
   */
  follow(client: Client | null, ready: boolean): void {
    const generation = ++this.#generation;
    if (client !== this.#client) {
      this.#off?.();
      this.#off = null;
      this.#client = client;
      this.state = null;
      if (client) this.#off = client.on('announcements.changed', next => {
        if (this.#client !== client) return;
        this.#generation += 1;
        this.state = next;
      });
    }
    if (!client || !ready) return;
    client.call('announcements.list', {}).then(
      next => { if (generation === this.#generation) this.state = next; },
      () => { /* An older core: no list. */ },
    );
  }

  /** Newest first, the move to Release ahead of them while the update snapshot holds it. */
  get items(): ShownAnnouncement[] {
    const locale = activeLocale();
    const listed = (this.state?.items ?? []).map(item => {
      const text = announcementText(item, locale);
      return { id: item.id, at: Date.parse(item.at), title: text.title, body: text.body, url: announcementUrl(item.url) ? item.url! : null, read: item.read };
    });
    const moved = appUpdater.snapshot.movedToRelease ?? null;
    if (!moved) return listed;
    const local: ShownAnnouncement = { id: MOVED_ID, at: Date.parse(moved.at), title: strings.appUpdate.movedTitle, body: strings.appUpdate.movedBody, url: null, read: appUpdater.movedNotice === null };
    return [local, ...listed];
  }

  get unread(): number {
    return this.items.filter(item => !item.read).length;
  }

  /** Whether the button has anything to open: a core that answered, or the local item. */
  get available(): boolean {
    return this.state !== null || (appUpdater.snapshot.movedToRelease ?? null) !== null;
  }

  /** Marks what the list shows read: the file's items on the core, the move to Release through the app's updater. */
  async markRead(shown: readonly ShownAnnouncement[]): Promise<void> {
    const unread = shown.filter(item => !item.read);
    if (unread.some(item => item.id === MOVED_ID)) void appUpdater.markMovedSeen();
    const ids = unread.filter(item => item.id !== MOVED_ID).map(item => item.id);
    if (ids.length === 0 || !this.#client) return;
    const client = this.#client;
    const generation = this.#generation;
    try {
      const next = await client.call('announcements.markRead', { ids });
      if (generation === this.#generation) this.state = next;
    } catch { /* The dot stays; the next open tries again. */ }
  }
}

export const announcements = new AnnouncementsFeed();
