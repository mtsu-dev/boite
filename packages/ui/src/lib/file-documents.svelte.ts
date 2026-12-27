// The files the panel's editors show, one document per thread and path,
// shared by every editor mounted on it and outliving their tabs while a read
// or write of it is out. Every rule about the order of reads, writes and the
// edit over them lives here, so no editor or tab can bend one.
import { SvelteMap } from 'svelte/reactivity';

/** What a write of a file answers: the core's `FileAnswer` for `files.write`. `changed`: nothing left, somebody else wrote the file. */
export type FileWrite = { ok: true; value: { bytes: number; modifiedAt: number } } | { ok: false; error: string; changed?: boolean };

/** What a save resolves to: the text the write that carried it sent, and its answer. */
export interface FileSaved {
  text: string;
  answer: FileWrite;
}

/** A text as a text box holds it: its lines end with LF, and `returns` says those of the file end with CRLF. */
interface Lines {
  text: string;
  returns: boolean;
}

function linesOf(text: string): Lines {
  const returns = text.includes('\r\n') && text.split('\r\n').length === text.split('\n').length;
  return { text: returns ? text.replaceAll('\r\n', '\n') : text, returns };
}

/** A file that is no text any more. The core never answers a text that begins so. */
const NO_TEXT: Lines = { text: '\0', returns: false };

type Send = (text: string) => Promise<FileWrite>;
/** What the file holds now, `text` null when that is no text. Null alone: nobody could read it, or it is gone. */
type Look = () => Promise<{ text: string | null } | null>;

interface Outgoing {
  text: string;
  send: Send;
  look: Look | undefined;
  done: Promise<FileSaved>;
}

/**
 * Every read and write of any file draws its moment from this one count, so
 * the order two of them began in is known whatever order they answer in.
 * Module-wide: a document dropped and made again never reuses a moment an
 * answer still out holds.
 */
let lastMoment = 0;

/**
 * One file in one thread: the text its disk last confirmed, the edit over it,
 * and its reads and writes.
 *
 * - One write is out at a time, since a core may finish two in either order.
 *   A save asked meanwhile waits as the next write, and a later one only
 *   replaces the text it will carry.
 * - A read's answer becomes the disk only when nothing that began after it
 *   already set the disk, and no write was out at any moment of the read: its
 *   snapshot may predate that write.
 * - The edit goes once no write is out or waiting and the disk confirmed its
 *   very text: until then the disk can still change under it.
 * - What somebody else wrote under an edit is `theirs`, and never the disk the
 *   edit is saved over: a write looks at the file first and leaves only over
 *   the text the edit began from, until the person chose one of the two.
 */
export class FileDocument {
  #disk = $state.raw<Lines | null>(null);
  #theirs = $state.raw<Lines | null>(null);
  #draft = $state<string | null>(null);
  #current = $state.raw<Outgoing | null>(null);
  #next = $state.raw<Outgoing | null>(null);
  /** The moment the read began, or the write answered, that last set the disk. */
  #confirmed = 0;
  /** The text of a write that left and was not confirmed: the file may hold it, by this person's hand. */
  #unsure: string | null = null;
  /** The moment a write last began or answered. */
  #written = 0;
  #reads = 0;

  /**
   * `settled` hears every answer and every edit, so the owner can let an idle
   * document go; `kept` hears the edit each time it changes, null once it went.
   */
  constructor(private readonly settled: () => void, private readonly kept: (draft: string | null) => void = () => {}) {}

  get disk(): string | null {
    return this.#disk?.text ?? null;
  }

  /** Somebody else wrote the file under the edit. */
  get changed(): boolean {
    return this.#theirs !== null;
  }

  get draft(): string | null {
    return this.#draft;
  }

  /** The text that leaves last, the one the disk holds once every write answered. */
  get outgoing(): string | null {
    return (this.#next ?? this.#current)?.text ?? null;
  }

  get writing(): boolean {
    return this.#current !== null || this.#next !== null;
  }

  /** Nothing is out and nothing was typed: only a tab keeps it. */
  get idle(): boolean {
    return !this.writing && this.#reads === 0 && this.#draft === null;
  }

  /** An editor's text, or null when the edit is discarded. */
  edit(text: string | null): void {
    // As a text box holds it, wherever it comes from: `written` gives the file's line ends back.
    const draft = text?.replaceAll('\r\n', '\n') ?? null;
    this.#draft = draft;
    this.kept(draft);
    this.#settle();
  }

  /** The person keeps their edit: the next save leaves over what somebody else wrote. */
  keepMine(): void {
    if (this.#theirs === null) return;
    this.#disk = this.#theirs;
    this.#theirs = null;
    this.#settle();
  }

  /** The text with the line ends of the file. */
  written(text: string): string {
    return this.#disk?.returns ? text.replaceAll('\n', '\r\n') : text;
  }

  /** A read of the file through `fetch`; `textOf` is the text its answer carries, if any. */
  async read<T>(fetch: () => Promise<T>, textOf: (answer: T) => string | null): Promise<T> {
    const began = ++lastMoment;
    this.#reads++;
    try {
      const answer = await fetch();
      const text = textOf(answer);
      if (text !== null && !this.writing && this.#written < began && this.#confirmed < began) {
        this.#meet(linesOf(text), this.#draft);
        this.#confirmed = began;
      }
      return answer;
    } finally {
      this.#reads--;
      this.#settle();
    }
  }

  /**
   * A save through `send`, which leaves once the write out answered. It
   * resolves with the write that carried this text, or a later text saved
   * before that write left. With `look`, it leaves only over the text the edit
   * began from.
   */
  save(text: string, send: Send, look?: Look): Promise<FileSaved> {
    if (this.#next) {
      this.#next = { ...this.#next, text, send, look };
      return this.#next.done;
    }
    if (this.#current?.text === text) return this.#current.done;
    const run = async (): Promise<FileSaved> => {
      // The waiting write, with the last text saved before it left.
      const job = this.#next!;
      this.#next = null;
      this.#current = job;
      this.#written = ++lastMoment;
      let answer: FileWrite | undefined;
      try {
        const now = await job.look?.();
        if (now && !this.#meet(now.text === null ? NO_TEXT : linesOf(now.text), job.text)) {
          answer = { ok: false, error: '', changed: true };
        } else {
          this.#unsure = job.text;
          answer = await job.send(this.written(job.text));
        }
        return { text: job.text, answer };
      } finally {
        // A write that failed or threw may still have touched the disk: a read out across it stays unsure.
        this.#written = ++lastMoment;
        if (answer?.ok) {
          this.#disk = { text: job.text, returns: this.#disk?.returns ?? false };
          this.#theirs = null;
          this.#unsure = null;
          this.#confirmed = this.#written;
        }
        this.#current = null;
        this.#settle();
      }
    };
    // It leaves once the write out answered, or on the next tick when none is.
    const after = this.#current?.done ?? Promise.resolve();
    this.#next = { text, send, look, done: after.then(run, run) };
    return this.#next.done;
  }

  /** Takes what the file says now. False when it is neither what the edit `mine` began from nor what this person wrote. */
  #meet(now: Lines, mine: string | null): boolean {
    const known = mine === null || this.#disk === null || [this.#disk.text, this.#unsure, mine].includes(now.text);
    if (known) this.#disk = now;
    this.#theirs = known ? null : now;
    return known;
  }

  #settle(): void {
    if (!this.writing && this.#draft !== null && this.#draft === this.disk) {
      this.#draft = null;
      this.kept(null);
    }
    // With no edit left, the file is what somebody else made of it.
    if (!this.writing && this.#draft === null && this.#theirs !== null) {
      this.#disk = this.#theirs;
      this.#theirs = null;
    }
    this.settled();
  }
}

/** Where an unsaved edit waits for the next start, one line per thread and file, as the composer's drafts do. */
const DRAFT_PREFIX = 'boite:file-draft:v1:';
const draftLine = (key: string, path: string) => DRAFT_PREFIX + JSON.stringify([key, path]);

/** Every thread's documents, by thread key and path. */
export class FileDocuments {
  readonly #threads = new SvelteMap<string, SvelteMap<string, FileDocument>>();

  /**
   * `shown` says whether a tab of the thread shows the path: an idle document
   * stays only for one. With `stored`, each edit is written to the device's
   * storage as it is typed, so a restart or a reload finds it again (`restore`).
   */
  constructor(private readonly shown: (key: string, path: string) => boolean, private readonly stored = false) {}

  /** The edits a last session left, each back over its file while a tab still shows it; the others are dropped. */
  restore(): void {
    if (!this.stored) return;
    let lines: string[];
    try { lines = Object.keys(localStorage).filter((line) => line.startsWith(DRAFT_PREFIX)); } catch { return; }
    for (const line of lines) {
      try {
        const [key, path] = JSON.parse(line.slice(DRAFT_PREFIX.length)) as [unknown, unknown];
        const text = localStorage.getItem(line);
        if (typeof key === 'string' && typeof path === 'string' && text !== null && this.shown(key, path)) {
          if (this.get(key, path)?.draft == null) this.hold(key, path).edit(text);
          continue;
        }
        localStorage.removeItem(line);
      } catch { /* A line unreadable or storage refused: the next start tries again. */ }
    }
  }

  get(key: string, path: string): FileDocument | undefined {
    return this.#threads.get(key)?.get(path);
  }

  hold(key: string, path: string): FileDocument {
    const known = this.get(key, path);
    if (known) return known;
    const made = new FileDocument(() => this.#release(key, path, false), (draft) => this.#keep(key, path, draft));
    const held = this.#threads.get(key);
    if (held) held.set(path, made);
    else this.#threads.set(key, new SvelteMap([[path, made]]));
    return made;
  }

  /** Whether any file of the thread holds an edit never saved. */
  drafted(key: string): boolean {
    for (const document of this.#threads.get(key)?.values() ?? []) if (document.draft !== null) return true;
    return false;
  }

  /** The threads that hold one. */
  get drafts(): string[] { return [...this.#threads.keys()].filter(key => this.drafted(key)); }

  /** Its tab closed: the edit goes, and the document with it once nothing of it is out. */
  close(key: string, path: string): void {
    const document = this.get(key, path);
    if (!document) return;
    document.edit(null);
    this.#release(key, path, true);
  }

  /**
   * The thread's layout went, archived or pruned: every edit goes, and every
   * document with nothing out. One with a read or write out stays until it
   * answers, so the thread restored meanwhile takes that same document back,
   * its queue included, rather than a second one the answer never reaches.
   */
  forget(key: string): void {
    const held = this.#threads.get(key);
    if (!held) return;
    for (const [path, document] of [...held]) {
      document.edit(null);
      if (document.idle) held.delete(path);
    }
    if (held.size === 0) this.#threads.delete(key);
  }

  #keep(key: string, path: string, draft: string | null): void {
    if (!this.stored) return;
    try {
      if (draft === null) localStorage.removeItem(draftLine(key, path));
      else localStorage.setItem(draftLine(key, path), draft);
    } catch { /* Full or refused storage: the edit stays for this session. */ }
  }

  #release(key: string, path: string, closing: boolean): void {
    const held = this.#threads.get(key);
    const document = held?.get(path);
    if (!held || !document?.idle || (!closing && this.shown(key, path))) return;
    held.delete(path);
    if (held.size === 0) this.#threads.delete(key);
  }
}
