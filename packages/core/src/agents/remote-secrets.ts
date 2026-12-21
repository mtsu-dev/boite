import { lstatSync, readFileSync, renameSync, rmSync, writeFileSync } from 'node:fs';
import { join } from 'node:path';
import { AGENT_REMOTE_ID } from '@boite/contracts';
import { newId } from '../ids.ts';

/** What one remote access keeps out of SQLite and out of events. */
export interface RemoteSecret {
  /** The bearer token the outside agent sends: 64 hex characters. */
  token: string;
  /** One full header line Boite adds to its notices, such as `Authorization: Bearer abc`. */
  notifyHeader?: string;
}

const FILE = 'mochi-remote-secrets.json';

/** Header names Boite sets itself or that would change how the request is framed or routed. */
const RESERVED_HEADERS = new Set(['host', 'content-length', 'cookie', 'transfer-encoding', 'content-type', 'user-agent', 'idempotency-key', 'connection']);

/**
 * The name and value of a notify header line, or a message naming the field
 * and what it expects. The value never appears in the message.
 */
export function notifyHeaderLine(line: string): { name: string; value: string } | string {
  const at = line.indexOf(':');
  if (at <= 0) return 'value.notifyHeader: expected one header line, such as Authorization: Bearer <token>';
  const name = line.slice(0, at).trim();
  const value = line.slice(at + 1).trim();
  if (!/^[A-Za-z0-9-]{1,64}$/.test(name)) return 'value.notifyHeader: expected a header name of 1 to 64 letters, digits or hyphens';
  if (RESERVED_HEADERS.has(name.toLowerCase())) return `value.notifyHeader: ${name} is set by Boite; expected another header, such as Authorization`;
  if (!/^[\x20-\x7e]{1,4096}$/.test(value)) return 'value.notifyHeader: expected a value of 1 to 4096 printable ASCII characters';
  return { name, value };
}

/**
 * Tokens and notify headers of remote accesses (`agents/remote.ts`), as
 * `TriggerSecrets` keeps webhook secrets: the core is the only writer, a
 * replacement is written apart then renamed, mode 0600 on Unix. On Windows,
 * access relies on the data directory's ACLs. Errors never quote the file.
 */
export class RemoteSecrets {
  readonly #path: string;
  #entries: ReadonlyMap<string, RemoteSecret> | null = null;

  constructor(dataDir: string) {
    this.#path = join(dataDir, FILE);
  }

  get(id: string): RemoteSecret | undefined { return this.#read().get(id); }

  set(id: string, secret: RemoteSecret | undefined): void {
    const entries = new Map(this.#read());
    const before = entries.get(id);
    if (before?.token === secret?.token && before?.notifyHeader === secret?.notifyHeader) return;
    if (secret === undefined) entries.delete(id);
    else entries.set(id, secret.notifyHeader === undefined ? { token: secret.token } : { token: secret.token, notifyHeader: secret.notifyHeader });
    this.#write(entries);
  }

  prune(keep: ReadonlySet<string>): void {
    const entries = this.#read();
    const live = new Map([...entries].filter(([id]) => keep.has(id)));
    if (live.size !== entries.size) this.#write(live);
  }

  #read(): ReadonlyMap<string, RemoteSecret> {
    if (this.#entries) return this.#entries;
    try {
      const stat = lstatSync(this.#path);
      if (!stat.isFile() || (process.platform !== 'win32' && (stat.mode & 0o077) !== 0)) {
        throw new Error(`${FILE}: expected an owner-only regular file`);
      }
      const data: unknown = JSON.parse(readFileSync(this.#path, 'utf8'));
      if (!data || typeof data !== 'object' || Array.isArray(data)) throw new Error('invalid secrets file');
      const entries = new Map<string, RemoteSecret>();
      for (const [id, entry] of Object.entries(data as Record<string, unknown>)) {
        const { token, notifyHeader } = (entry ?? {}) as Partial<RemoteSecret>;
        if (!AGENT_REMOTE_ID.test(id) || typeof token !== 'string' || !/^[a-f0-9]{64}$/.test(token)
          || (notifyHeader !== undefined && (typeof notifyHeader !== 'string' || typeof notifyHeaderLine(notifyHeader) === 'string'))) {
          throw new Error('invalid secrets file');
        }
        entries.set(id, notifyHeader === undefined ? { token } : { token, notifyHeader });
      }
      return this.#entries = entries;
    } catch (error) {
      if ((error as NodeJS.ErrnoException).code === 'ENOENT') return this.#entries = new Map();
      // A JSON parse error can quote part of the input, which contains secrets.
      throw new Error(`${FILE}: cannot read the owner-only secrets file`);
    }
  }

  #write(entries: ReadonlyMap<string, RemoteSecret>): void {
    const temporary = this.#path + '.' + newId('tmp-');
    try {
      writeFileSync(temporary, JSON.stringify(Object.fromEntries(entries)), { flag: 'wx', mode: 0o600 });
      renameSync(temporary, this.#path);
    } catch (error) {
      try { rmSync(temporary, { force: true }); }
      catch { /* Keep the original file error. */ }
      throw error;
    }
    this.#entries = entries;
  }
}
