/*
 * `mcp-oauth.json` in the data directory: what each OAuth server's sign-in
 * left, by server id. Owner-only file (0600 on POSIX, the profile's ACL on
 * Windows), replaced whole through a temporary file, as `mcp-secrets.json` is.
 * Nothing here reaches the journal, a log or an RPC answer.
 */
import { randomUUID } from 'node:crypto';
import { chmodSync, lstatSync, readFileSync, renameSync, rmSync, writeFileSync } from 'node:fs';
import type { OAuthClient, OAuthTokens } from './oauth-protocol.ts';

export interface SignInRecord {
  /** The MCP URL the sign-in was for: a server whose URL changed starts again. */
  url: string;
  /** The resource the tokens are for. */
  resource?: string;
  issuer?: string;
  tokenEndpoint?: string;
  revocationEndpoint?: string;
  /** Clients by issuer: one authorization server's client never goes to another. */
  clients: Record<string, OAuthClient>;
  tokens?: OAuthTokens;
  /** The saved token was refused for good: the owner signs in again. */
  lost?: boolean;
  /** A call was refused for want of a scope. */
  insufficientScope?: boolean;
  /** The scopes refusals asked for, added to the next sign-in. */
  wantedScope?: string;
  /** The loopback port of the last sign-in: a client registered for it stays valid. */
  port?: number;
}

type Records = Record<string, SignInRecord>;

function isRecord(value: unknown): value is Record<string, unknown> {
  return typeof value === 'object' && value !== null && !Array.isArray(value);
}

function isSignIn(value: unknown): value is SignInRecord {
  return isRecord(value) && typeof value.url === 'string' && isRecord(value.clients)
    && Object.values(value.clients).every(client => isRecord(client) && typeof client.clientId === 'string' && typeof client.authMethod === 'string')
    && (value.tokens === undefined || (isRecord(value.tokens) && typeof value.tokens.accessToken === 'string'));
}

export class SignInStore {
  #records: Map<string, SignInRecord> | null = null;

  constructor(readonly path: string, readonly warn: (message: string) => void) {}

  /** Every record, read once: the first read is the first use of a token since the core started. */
  all(): ReadonlyMap<string, SignInRecord> { return this.#load(); }

  get(id: string): SignInRecord | undefined { return this.#load().get(id); }

  set(id: string, record: SignInRecord | undefined): void {
    const records = this.#load();
    if (record === undefined) records.delete(id);
    else records.set(id, record);
    this.#write(Object.fromEntries(records));
  }

  #load(): Map<string, SignInRecord> {
    if (this.#records !== null) return this.#records;
    this.#records = new Map();
    try {
      const stat = lstatSync(this.path);
      if (!stat.isFile()) throw new Error('not a regular file');
      if (process.platform !== 'win32' && (stat.mode & 0o777) !== 0o600) chmodSync(this.path, 0o600);
      const parsed: unknown = JSON.parse(readFileSync(this.path, 'utf8'));
      if (!isRecord(parsed)) throw new Error('not a JSON object');
      for (const [id, record] of Object.entries(parsed)) if (isSignIn(record)) this.#records.set(id, record);
    } catch (error) {
      if ((error as NodeJS.ErrnoException).code === 'ENOENT') return this.#records;
      const reason = error instanceof SyntaxError ? 'invalid JSON' : error instanceof Error ? error.message : 'unreadable';
      // A broken file loses the sign-ins, never a turn: the servers ask to be connected again.
      this.warn(`mcp: ignoring the MCP sign-in file ${this.path} (${reason}); connect the servers again`);
    }
    return this.#records;
  }

  #write(records: Records): void {
    const temporary = `${this.path}.${randomUUID()}.tmp`;
    try {
      writeFileSync(temporary, JSON.stringify(records), { flag: 'wx', mode: 0o600, flush: true });
      renameSync(temporary, this.path);
    } finally {
      rmSync(temporary, { force: true });
    }
  }
}
