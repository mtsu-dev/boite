import { lstatSync, readFileSync, renameSync, rmSync, writeFileSync } from 'node:fs';
import { join } from 'node:path';
import { newId } from '../../ids.ts';

const MAILBOX_ID = /^agt_mailbox_[0-9a-z]{8,40}$/;
const VALUE = /^[\x21-\x7e]{1,16384}$/;

/** What Boite holds for one mailbox: the user's OAuth client, then the tokens of its connection. */
export interface MailSecret {
  clientId: string;
  clientSecret: string;
  refreshToken?: string;
  accessToken?: string;
  expiresAt?: number;
}

function valid(value: unknown): value is MailSecret {
  if (!value || typeof value !== 'object' || Array.isArray(value)) return false;
  const entry = value as Record<string, unknown>;
  const text = (field: unknown, optional: boolean) => (optional && field === undefined) || (typeof field === 'string' && VALUE.test(field));
  return text(entry.clientId, false) && text(entry.clientSecret, false) && text(entry.refreshToken, true) && text(entry.accessToken, true)
    && (entry.expiresAt === undefined || (typeof entry.expiresAt === 'number' && Number.isFinite(entry.expiresAt)));
}

/**
 * `mochi-mail.json` in the data directory: the core is its only reader and
 * writer, as for `mochi-trigger-secrets.json` (trigger-secrets.ts). Mode 0600
 * on Unix; on Windows the data directory's ACLs, inherited from the user
 * profile. Nothing of it goes to the journal, a record, an event or a log.
 */
export class MailSecrets {
  readonly #path: string;
  #entries: ReadonlyMap<string, MailSecret> | null = null;

  constructor(dataDir: string) {
    this.#path = join(dataDir, 'mochi-mail.json');
  }

  get(id: string): MailSecret | undefined { return this.#read().get(id); }

  entries(): ReadonlyMap<string, MailSecret> { return this.#read(); }

  set(id: string, secret: MailSecret | undefined): void {
    const entries = new Map(this.#read());
    if (secret === undefined) { if (!entries.delete(id)) return; }
    else entries.set(id, { ...secret });
    this.#write(entries);
  }

  prune(keep: ReadonlySet<string>): void {
    const entries = this.#read();
    const live = new Map([...entries].filter(([id]) => keep.has(id)));
    if (live.size !== entries.size) this.#write(live);
  }

  #read(): ReadonlyMap<string, MailSecret> {
    if (this.#entries) return this.#entries;
    try {
      const stat = lstatSync(this.#path);
      if (!stat.isFile() || (process.platform !== 'win32' && (stat.mode & 0o077) !== 0)) throw new Error('not owner-only');
      const data: unknown = JSON.parse(readFileSync(this.#path, 'utf8'));
      if (!data || typeof data !== 'object' || Array.isArray(data)) throw new Error('invalid');
      const entries = new Map<string, MailSecret>();
      for (const [id, secret] of Object.entries(data)) {
        if (!MAILBOX_ID.test(id) || !valid(secret)) throw new Error('invalid');
        entries.set(id, secret);
      }
      return this.#entries = entries;
    } catch (error) {
      if ((error as NodeJS.ErrnoException).code === 'ENOENT') return this.#entries = new Map();
      // A JSON parse error can quote part of the input, which holds secrets.
      throw new Error('mochi-mail.json: cannot read the owner-only mailbox file');
    }
  }

  #write(entries: ReadonlyMap<string, MailSecret>): void {
    const temporary = this.#path + '.' + newId('tmp-');
    try {
      writeFileSync(temporary, JSON.stringify(Object.fromEntries(entries)), { flag: 'wx', mode: 0o600 });
      renameSync(temporary, this.#path);
    } catch (error) {
      try { rmSync(temporary, { force: true }); }
      catch { /* Keep the original file error. */ }
      throw new Error(`mochi-mail.json: cannot write the owner-only mailbox file (${(error as NodeJS.ErrnoException).code ?? 'error'})`);
    }
    this.#entries = entries;
  }
}
