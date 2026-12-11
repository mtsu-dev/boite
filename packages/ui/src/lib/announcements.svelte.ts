/**
 * The Boite team's messages as Activity's last section shows them
 * (docs/internals/announcements.md): the list one core fetched for this
 * build, with its read marks, and on the desktop app the move to Release
 * (`appUpdater.movedNotice`) as a local first item. An item stays in
 * Activity until it is dismissed, which marks it read. Activity's rows
 * (ActivityNews.svelte) and the dot on every Activity entry
 * (ActivityNewsDot.svelte) read this one feed, so the sidebar foot and the
 * phone's tab show the same dot.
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
   * The connection round whose list was asked for: the client's, and how many times its store saw it come back
   * ready (`Store.returns`). Every reader follows; one call answers them all, and a reconnect while none was
   * mounted (Settings open, say) still asks again on the next follow.
   */
  #listed: { client: Client; round: number } | null = null;

  /**
   * Reads the list of `client` and follows its changes. `round` names its
   * connection (`Store.returns`): the list is asked once per client and round,
   * however many readers follow it, and again after a reconnect. A core that
   * does not know the method shows no list, only the local item.
   */
  follow(client: Client | null, ready: boolean, round = 0): void {
    if (client !== this.#client) {
      this.#generation += 1;
      this.#off?.();
      this.#off = null;
      this.#client = client;
      this.#listed = null;
      this.state = null;
      if (client) this.#off = client.on('announcements.changed', next => {
        if (this.#client !== client) return;
        this.#generation += 1;
        this.state = next;
      });
    }
    if (!client || !ready) { this.#listed = null; return; }
    if (this.#listed?.client === client && this.#listed.round === round) return;
    this.#listed = { client, round };
    const generation = ++this.#generation;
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

  /** What Activity lists: the items not dismissed yet. */
  get shown(): ShownAnnouncement[] {
    return this.items.filter(item => !item.read);
  }

  get unread(): number {
    return this.shown.length;
  }

  /** Dismisses every item Activity lists, as its Mark all as read clears the updates. */
  dismissAll(): Promise<void> {
    return this.markRead(this.shown);
  }

  /**
   * Dismisses these items: read, they leave Activity on every device. The file's items are marked on the core, the move
   * to Release through the app's updater.
   */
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
    } catch { /* The card stays; dismissing it again tries again. */ }
  }
}

export const announcements = new AnnouncementsFeed();
