/**
 * The Boite team's messages as Activity's last section shows them
 * (docs/internals/announcements.md): the list one core fetched for this
 * build, with its read marks, and on the desktop app the move to Release
 * (`appUpdater.movedNotice`) as a local first item. An item stays in
 * Activity until it is dismissed, which marks it read. Activity's rows
 * (ActivityNews.svelte) and the dot on every Activity entry
 * (ActivityNewsDot.svelte) read this one feed, so the sidebar foot and the
 * phone's tab show the same dot.
 *
 * The core also lists the notes of the versions installed (`versions`): the
 * one running, unread, is a card at the head of the news, after the move to
 * Release; hidden by its X, it offers Undo for `UNDO_MS` on the client and
 * connection that hid it. Every note stays in the history, read or not.
 */
import { announcementText, announcementUrl, versionNoteId, type AnnouncementsState, type ListedVersionNote, type VersionSection } from '@boite/contracts';
import { appUpdater } from './app-update.svelte';
import type { Client } from './client';
import { activeLocale, formatLocale } from './i18n.svelte';
import { fill, strings } from './strings';
import { UNDO_MS } from './undo.svelte';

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

/** A version note as Activity shows it, in the app's language. */
export interface ShownVersion {
  /** `versionNoteId(version)`, the id `announcements.markRead` takes. */
  id: string;
  version: string;
  /** The version running on this core; only its note can be unread. */
  current: boolean;
  read: boolean;
  /** A release (`2.0.0`) rather than a Nightly or another prerelease: its icon is a tag. */
  release: boolean;
  /** `December 11 Nightly`, `Release 2.0.0`. */
  title: string;
  /** The exact number of a Nightly, the day of a release. */
  line: string;
  sections: VersionSection[];
}

const NIGHTLY = /-nightly\.(\d{4})(\d{2})(\d{2})\.(\d+)/;
const RELEASE = /^\d+\.\d+\.\d+(?:\+.*)?$/;

const days = new Map<string, Intl.DateTimeFormat>();

/** A day as `December 11` or with its year; a bare date is that day wherever the app runs. */
function day(at: string, year: boolean): string {
  const time = Date.parse(at);
  if (!Number.isFinite(time)) return at;
  const utc = at.length === 10;
  const key = `${formatLocale()} ${year} ${utc}`;
  let format = days.get(key);
  if (!format) {
    format = new Intl.DateTimeFormat(formatLocale(), { day: 'numeric', month: 'long', ...(year ? { year: 'numeric' } : {}), ...(utc ? { timeZone: 'UTC' } : {}) });
    days.set(key, format);
  }
  return format.format(time);
}

/** The title and line of `note`; a second Nightly of one day among `notes` carries its build number. */
export function shownVersion(note: ListedVersionNote, notes: readonly ListedVersionNote[]): ShownVersion {
  const text = strings.announcements.versions;
  const nightly = NIGHTLY.exec(note.version);
  const release = RELEASE.test(note.version);
  let title: string;
  if (nightly) {
    const date = `${nightly[1]}-${nightly[2]}-${nightly[3]}`;
    title = fill(text.nightly, { date: day(date, false) });
    if (notes.some(other => other !== note && NIGHTLY.exec(other.version)?.slice(1, 4).join('-') === date)) title = fill(text.sameDay, { title, n: nightly[4]! });
  } else {
    title = fill(release ? text.release : text.other, { version: note.version });
  }
  return {
    id: versionNoteId(note.version),
    version: note.version,
    current: note.current,
    read: note.read,
    release,
    title,
    line: release ? fill(text.released, { date: day(note.at, true) }) : fill(text.build, { version: note.version }),
    sections: activeLocale() === 'fr' ? note.text.fr : note.text.en,
  };
}

/** The current note hidden on this client a moment ago, so its place offers Undo. */
interface HiddenNote { client: Client; round: number; version: string }

export class AnnouncementsFeed {
  state = $state.raw<AnnouncementsState | null>(null);
  /** The current note hidden by its X, while Undo is offered: never on another client or connection. */
  hidden = $state.raw<HiddenNote | null>(null);
  #timer: ReturnType<typeof setTimeout> | undefined;
  #round = 0;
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
      this.#forget();
      if (client) this.#off = client.on('announcements.changed', next => {
        if (this.#client !== client) return;
        this.#generation += 1;
        this.state = next;
      });
    }
    if (round !== this.#round) { this.#round = round; this.#forget(); }
    if (!client || !ready) { this.#listed = null; this.#forget(); return; }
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

  /** Every note the core keeps, newest first: the history, read or not. */
  get versions(): ShownVersion[] {
    const notes = this.state?.versions ?? [];
    return notes.map(note => shownVersion(note, notes));
  }

  /** The running version's note while unread and not just hidden: the only note Activity's news shows. */
  get #unreadNote(): ListedVersionNote | null {
    const note = this.state?.versions?.find(item => item.current && !item.read);
    return note && !this.hiddenNote ? note : null;
  }

  get versionCard(): ShownVersion | null {
    const note = this.#unreadNote;
    return note ? shownVersion(note, this.state?.versions ?? []) : null;
  }

  /** The current note just hidden on this client, whose place offers Undo. */
  get hiddenNote(): HiddenNote | null {
    const hidden = this.hidden;
    if (!hidden || hidden.client !== this.#client || hidden.round !== this.#round) return null;
    return this.state?.versions?.some(note => note.current && note.version === hidden.version) ? hidden : null;
  }

  get unread(): number {
    return this.shown.length + (this.#unreadNote ? 1 : 0);
  }

  /** Dismisses every item Activity lists and the version's card, as its Mark all as read clears the updates. */
  dismissAll(): Promise<void> {
    const note = this.#unreadNote;
    return this.markRead(this.shown, note ? [versionNoteId(note.version)] : []);
  }

  /** The X on the version's card: read on the core, so it leaves every device, with Undo offered here for `UNDO_MS`. */
  async hideVersion(): Promise<void> {
    const note = this.#unreadNote;
    const client = this.#client;
    if (!note || !client) return;
    clearTimeout(this.#timer);
    const hidden: HiddenNote = { client, round: this.#round, version: note.version };
    this.hidden = hidden;
    this.#timer = setTimeout(() => { if (this.hidden === hidden) this.hidden = null; }, UNDO_MS);
    // Refused, the card comes back rather than an Undo for nothing.
    if (!await this.#mark(client, { ids: [versionNoteId(note.version)] }) && this.hidden === hidden) this.#forget();
  }

  /** Undo: the note hidden here is unread again, on the client that hid it; its card returns with the core's answer. */
  async undoHide(): Promise<void> {
    const hidden = this.hiddenNote;
    if (!hidden) return;
    this.#forget();
    await this.#mark(hidden.client, { ids: [versionNoteId(hidden.version)], undo: true });
  }

  /** Written, never read: `follow` runs in its readers' effects, which must not depend on it. */
  #forget(): void {
    clearTimeout(this.#timer);
    this.hidden = null;
  }

  async #mark(client: Client, params: { ids: string[]; undo?: boolean }): Promise<boolean> {
    const generation = this.#generation;
    try {
      const next = await client.call('announcements.markRead', params);
      if (generation === this.#generation && this.#client === client) this.state = next;
      return true;
    } catch { return false; }
  }

  /**
   * Dismisses these items: read, they leave Activity on every device. The file's items are marked on the core, the move
   * to Release through the app's updater.
   */
  async markRead(shown: readonly ShownAnnouncement[], notes: readonly string[] = []): Promise<void> {
    const unread = shown.filter(item => !item.read);
    if (unread.some(item => item.id === MOVED_ID)) void appUpdater.markMovedSeen();
    const ids = [...unread.filter(item => item.id !== MOVED_ID).map(item => item.id), ...notes];
    if (ids.length === 0 || !this.#client) return;
    // Refused, the card stays; dismissing it again tries again.
    await this.#mark(this.#client, { ids });
  }
}

export const announcements = new AnnouncementsFeed();
