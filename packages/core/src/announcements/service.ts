/**
 * The Boite team's announcements (docs/internals/announcements.md): one public
 * JSON file this core fetches when a client first asks, then at most every 6
 * hours while a client that asked is still connected. The file, the read ids
 * and when it was last fetched stay in `announcements.json` in the data
 * directory, so a restart or an offline start shows the last list.
 *
 * Loaded on the first `announcements.*` call only (`../announcements.ts`).
 */
import { readFileSync, renameSync, rmSync, writeFileSync } from 'node:fs';
import { join } from 'node:path';
import {
  ANNOUNCEMENT_LIMITS, ANNOUNCEMENTS_URL, ANNOUNCEMENTS_VERSION, announcementApplies, buildKindOf, checkAnnouncements, newestAnnouncementsFirst,
  noteSections, versionNote, versionNoteId, type VersionSection, type Announcement, type AnnouncementsState, type BuildKind, type PolicyKey, type VersionNote,
} from '@boite/contracts';
import bundledNote from './version-note.json';
import type { Core } from '../core.ts';
import { invalidParams, messageOf, refused } from '../errors.ts';
import type { Connection } from '../router.ts';

/** At most one fetch in this long, counted from the last attempt, failed or not. */
export const ANNOUNCEMENTS_EVERY_MS = 6 * 60 * 60_000;
export const ANNOUNCEMENTS_TIMEOUT_MS = 30_000;
const CACHE_FILE = 'announcements.json';
const HISTORY_LIMIT = 12;

interface Cache {
  versions: (VersionNote & { read: boolean; fr?: VersionSection[] })[];
  items: Announcement[];
  read: string[];
  fetchedAt: number | null;
  attemptedAt: number | null;
  error: string | null;
}

export interface AnnouncementsOptions {
  note?: VersionNote;
  /** The file's address; `BOITE_ANNOUNCEMENTS_URL`, else the repository's branch. */
  url?: string;
  fetch?: typeof fetch;
  now?: () => number;
  everyMs?: number;
  timeoutMs?: number;
  /** The build the list is filtered for; the core's version by default. */
  build?: { kind: BuildKind; version: string };
}

/** Reads a response's body up to `limit` bytes, failing as soon as it passes it, whatever the headers claimed. */
export async function readCapped(response: Response, limit: number): Promise<string> {
  const declared = Number(response.headers.get('content-length'));
  if (Number.isFinite(declared) && declared > limit) {
    void response.body?.cancel().catch(() => {});
    throw new Error(`the file is ${declared} bytes; expected at most ${limit}`);
  }
  if (!response.body) return '';
  const reader = response.body.getReader();
  const chunks: Uint8Array[] = [];
  let size = 0;
  for (;;) {
    const { done, value } = await reader.read();
    if (done) break;
    size += value.byteLength;
    if (size > limit) {
      void reader.cancel().catch(() => {});
      throw new Error(`the file is over ${limit} bytes; expected at most ${limit}`);
    }
    chunks.push(value);
  }
  const all = new Uint8Array(size);
  let offset = 0;
  for (const chunk of chunks) { all.set(chunk, offset); offset += chunk.byteLength; }
  return new TextDecoder('utf-8', { fatal: true }).decode(all);
}

export class AnnouncementsService {
  readonly #core: Core;
  readonly #url: string;
  readonly #fetch: typeof fetch;
  readonly #now: () => number;
  readonly #everyMs: number;
  readonly #timeoutMs: number;
  readonly #build: { kind: BuildKind; version: string };
  readonly #file: string;
  #cache: Cache;
  /** The connections that asked for the list: the fetch runs while one is left. */
  readonly #clients = new Map<string, () => void>();
  #timer: ReturnType<typeof setTimeout> | null = null;
  #fetching: Promise<void> | null = null;
  #request: AbortController | null = null;
  #closed = false;
  readonly #translations = new Map<string, Promise<VersionSection[]>>();
  readonly #stop = new AbortController();
  readonly #offPolicy: () => void;

  constructor(core: Core, options: AnnouncementsOptions = {}) {
    this.#core = core;
    this.#url = options.url ?? (process.env.BOITE_ANNOUNCEMENTS_URL || ANNOUNCEMENTS_URL);
    this.#fetch = options.fetch ?? fetch;
    this.#now = options.now ?? Date.now;
    this.#everyMs = options.everyMs ?? ANNOUNCEMENTS_EVERY_MS;
    this.#timeoutMs = options.timeoutMs ?? ANNOUNCEMENTS_TIMEOUT_MS;
    this.#build = options.build ?? { kind: buildKindOf(core.version), version: core.version };
    this.#file = join(core.dataDir, CACHE_FILE);
    this.#cache = this.#load();
    const note = versionNote(options.note ?? bundledNote);
    if (note?.version === this.#build.version) {
      const previous = this.#cache.versions.find(v => v.version === note.version);
      this.#cache.versions = [
        { ...note, read: previous?.read ?? false,
          fr: JSON.stringify(previous?.text) === JSON.stringify(note.text) ? previous?.fr : undefined },
        ...this.#cache.versions.filter(v => v.version !== note.version),
      ].slice(0, HISTORY_LIMIT);
      if (!previous) this.#save();
    }
    // A policy that forbids the fetch says so at once; one that allows it again fetches for the clients still here.
    this.#offPolicy = core.policy.onChange(() => {
      if (this.#blockedBy() !== null) this.#request?.abort();
      this.#emit();
      this.#schedule();
    });
  }

  /** The key that forbids the fetch: either update check turned off stops this one too, as it reaches the same host. */
  #blockedBy(): PolicyKey | null {
    if (this.#core.policy.update('app') === 'off') return 'updates.app';
    if (this.#core.policy.update('server') === 'off') return 'updates.server';
    return null;
  }

  #load(): Cache {
    const empty: Cache = { items: [], versions: [], read: [], fetchedAt: null, attemptedAt: null, error: null };
    let raw: Partial<Record<keyof Cache, unknown>>;
    try { raw = JSON.parse(readFileSync(this.#file, 'utf8')) as typeof raw; }
    catch { return empty; }
    if (typeof raw !== 'object' || raw === null) return empty;
    // The cache was checked when it was fetched; checked again, so a file edited by hand never reaches a client unchecked.
    const items = checkAnnouncements({ version: ANNOUNCEMENTS_VERSION, items: Array.isArray(raw.items) ? raw.items : [] }, this.#file).items;
    const time = (value: unknown): number | null => typeof value === 'number' && Number.isFinite(value) ? value : null;
    return {
      items,
      versions: Array.isArray(raw.versions) ? raw.versions.slice(0, HISTORY_LIMIT).flatMap(entry => {
        const note = versionNote(entry);
        return note ? [{ ...note, read: entry.read === true, fr: noteSections(entry.fr, note.text.en) ?? undefined }] : [];
      }) : [],
      read: Array.isArray(raw.read) ? raw.read.filter((id): id is string => typeof id === 'string').slice(0, ANNOUNCEMENT_LIMITS.items) : [],
      fetchedAt: time(raw.fetchedAt),
      attemptedAt: time(raw.attemptedAt),
      error: typeof raw.error === 'string' ? raw.error : null,
    };
  }

  #save(): void {
    const partial = `${this.#file}.${process.pid}.partial`;
    try {
      writeFileSync(partial, JSON.stringify(this.#cache), { mode: 0o600 });
      renameSync(partial, this.#file);
    } catch (error) {
      try { rmSync(partial, { force: true }); } catch { /* The original save failure is reported below. */ }
      this.#core.log('warn', `announcements: could not save ${this.#file}: ${messageOf(error)}`);
    }
  }

  state(): AnnouncementsState {
    const now = this.#now();
    const read = new Set(this.#cache.read);
    const key = this.#blockedBy();
    return {
      ...(this.#cache.versions.length ? { versions: this.#cache.versions.map(note => {
        const current = note.version === this.#build.version;
        return { version: note.version, at: note.at, text: note.text, current, read: !current || note.read };
      }) } : {}),
      items: newestAnnouncementsFirst(this.#cache.items.filter(item => announcementApplies(item, { ...this.#build, now })))
        .map(item => ({ ...structuredClone(item), read: read.has(item.id) })),
      fetchedAt: this.#cache.fetchedAt,
      error: this.#cache.error,
      blocked: key === null ? null : { policy: key, message: this.#core.policy.refusal(key, 'the announcements fetch').message },
    };
  }

  #emit(): void {
    if (!this.#closed && !this.#core.draining) this.#core.bus.emit('announcements.changed', this.state());
  }

  /** The list now; the first call of a connection keeps the fetch going while it stays. */
  list(connection: Connection): AnnouncementsState {
    if (!this.#closed && !this.#core.draining && !this.#clients.has(connection.id)) {
      // A socket that closed during the first lazy import invokes onClose immediately.
      this.#clients.set(connection.id, () => {});
      const release = connection.onClose?.(() => {
        this.#clients.delete(connection.id);
        if (this.#clients.size === 0) {
          this.#stopTimer();
          if (this.#core.draining) this.#request?.abort();
        }
      });
      if (release && this.#clients.has(connection.id)) this.#clients.set(connection.id, release);
    }
    this.#schedule();
    return this.state();
  }

  /** Share one request across paired readers. Translations never enter the news broadcast. */
  async translate(version: string, locale: 'fr'): Promise<VersionSection[]> {
    const note = this.#cache.versions.find(v => v.version === version);
    if (!note) throw invalidParams('version must name an installed note', { field: 'version' });
    if (this.#closed || this.#core.draining) throw refused('Boite is shutting down');
    if (note[locale]) return note[locale];
    const key = `${version}:${locale}`;
    const pending = this.#translations.get(key);
    if (pending) return pending;
    const request = import('./translate.ts').then(async ({ translateNote }) => {
      const result = await translateNote(this.#core, note.text.en, locale, this.#stop.signal);
      if (!this.#closed && !this.#core.draining) {
        note[locale] = result;
        this.#save();
      }
      return result;
    }).finally(() => this.#translations.delete(key));
    this.#translations.set(key, request);
    return request;
  }

  markRead(ids: readonly string[], undo = false): AnnouncementsState {
    if (this.#closed || this.#core.draining) return this.state();
    const known = new Set(this.#cache.items.map(item => item.id));
    const read = new Set(this.#cache.read);
    const added = undo ? [] : ids.filter(id => known.has(id) && !read.has(id));
    const note = this.#cache.versions.find(v => v.version === this.#build.version);
    const changed = note && ids.includes(versionNoteId(note.version)) && note.read === undo;
    if (changed) note.read = !undo;
    if (changed || added.length > 0) {
      this.#cache.read = [...this.#cache.read, ...new Set(added)];
      this.#save();
      this.#emit();
    }
    return this.state();
  }

  #stopTimer(): void {
    if (this.#timer !== null) clearTimeout(this.#timer);
    this.#timer = null;
  }

  /** While clients are here, wake for the next allowed fetch or a cached item's expiry. */
  #schedule(): void {
    this.#stopTimer();
    if (this.#closed || this.#core.draining || this.#clients.size === 0) return;
    const now = this.#now();
    const build = { ...this.#build, now };
    let expiry = Infinity;
    for (const item of this.#cache.items) {
      if (item.expires && announcementApplies(item, build)) expiry = Math.min(expiry, Date.parse(item.expires));
    }
    let fetchAt = Infinity;
    if (this.#blockedBy() === null && !this.#fetching) {
      fetchAt = (this.#cache.attemptedAt ?? -Infinity) + this.#everyMs;
      if (fetchAt <= now) {
        void this.refresh();
        fetchAt = Infinity;
      }
    }
    const wakeAt = Math.min(expiry, fetchAt);
    if (!Number.isFinite(wakeAt)) return;
    this.#timer = setTimeout(() => {
      this.#timer = null;
      if (this.#now() >= expiry) this.#emit();
      this.#schedule();
    }, Math.min(wakeAt - now, 2 ** 31 - 1));
    (this.#timer as { unref?: () => void }).unref?.();
  }

  /** One fetch; a failure keeps the cached list and says why. Resolves once the state is saved and sent. */
  refresh(): Promise<void> {
    if (this.#fetching) return this.#fetching;
    if (this.#closed || this.#core.draining || this.#blockedBy() !== null) return Promise.resolve();
    const request = new AbortController();
    this.#request = request;
    this.#fetching = this.#fetchOnce(request.signal).finally(() => {
      this.#request = null;
      this.#fetching = null;
      this.#schedule();
    });
    return this.#fetching;
  }

  async #fetchOnce(cancel: AbortSignal): Promise<void> {
    const attemptedAt = this.#now();
    let outcome: Pick<Cache, 'error'> & Partial<Pick<Cache, 'items' | 'fetchedAt'>>;
    try {
      const signal = AbortSignal.any([cancel, AbortSignal.timeout(this.#timeoutMs)]);
      const response = await this.#fetch(this.#url, { signal, headers: { accept: 'application/json' } });
      if (cancel.aborted) {
        void response.body?.cancel().catch(() => {});
        return;
      }
      if (!response.ok) {
        await response.body?.cancel().catch(() => {});
        throw new Error(`HTTP ${response.status}`);
      }
      const checked = checkAnnouncements(await readCapped(response, ANNOUNCEMENT_LIMITS.fileBytes), this.#url);
      if (cancel.aborted) return;
      if (checked.fatal) throw new Error(checked.problems[0]!);
      for (const problem of checked.problems) this.#core.log('warn', `announcements: ${problem}; the item is left out`);
      outcome = { items: checked.items, fetchedAt: attemptedAt, error: null };
    } catch (error) {
      if (cancel.aborted || this.#core.draining) return;
      const reason = error instanceof DOMException && error.name === 'TimeoutError' ? `no answer in ${Math.round(this.#timeoutMs / 1000)} s` : messageOf(error);
      outcome = { error: `Could not fetch ${this.#url}: ${reason}` };
      this.#core.log('warn', `announcements: ${outcome.error}`);
    }
    // A core shutting down keeps its last saved list: its data directory may already be going.
    if (this.#closed || this.#core.draining) return;
    const items = outcome.items ?? this.#cache.items;
    const ids = new Set(items.map(item => item.id));
    // The read marks of items the file no longer holds go with them.
    this.#cache = { versions: this.#cache.versions, items, read: this.#cache.read.filter(id => ids.has(id)), fetchedAt: outcome.fetchedAt ?? this.#cache.fetchedAt, attemptedAt, error: outcome.error };
    this.#save();
    this.#emit();
  }

  close(): void {
    this.#closed = true;
    this.#stop.abort();
    this.#stopTimer();
    this.#request?.abort();
    this.#offPolicy();
    for (const release of this.#clients.values()) release();
    this.#clients.clear();
  }
}
