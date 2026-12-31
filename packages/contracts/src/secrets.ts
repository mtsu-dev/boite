import { composerInputThreadId, type ComposerRecord } from './composer';
import type { ProjectId, RequestId, ThreadId, Timestamp, TurnId } from './ids';

// ---------------------------------------------------------------------------
// Secrets: an API key the user types on a card, which the agent then uses by
// reference (`boite secret write|run|pipe`) without ever reading it. The value
// never travels in an event, a part, a log or a result: only names and refs do.
// See docs/internals/secrets.md for the guarantees and their limits.
// ---------------------------------------------------------------------------

/** An environment-variable name: what the card shows as its title and `write` puts before `=`. */
export const SECRET_NAME_PATTERN = /^[A-Z][A-Z0-9_]{0,63}$/;

/** Values shorter than this are not masked in outputs: too many innocent strings would match. */
export const SECRET_MASK_MIN_BYTES = 8;

/** The longest value a card accepts, in UTF-8 bytes. */
export const SECRET_MAX_BYTES = 16 * 1024;

/** A single-use transit copy lives in memory for at most ten minutes. */
export const SECRET_TRANSIT_TTL_MS = 10 * 60 * 1000;

export const SECRET_PASTE_BATCH_LIMIT = 64;
export const SECRET_PASTE_PENDING_LIMIT = 256;
export const PASTE_UNAVAILABLE = 'This protected key expired or belongs to another conversation. Paste it again here.';

export function secretScopeError(params: unknown) {
  if (params && typeof params === 'object') {
    if ('threadId' in params && typeof params.threadId !== 'string') return { field: 'threadId', expected: 'a thread id' };
    if ('projectId' in params && typeof params.projectId !== 'string') return { field: 'projectId', expected: 'a project id' };
    if ('threadId' in params || 'projectId' in params) return null;
  }
  return { field: 'projectId', expected: 'a thread id or a project id' };
}

/** Before Send a paste has no turn and a new conversation has no thread yet. */
export interface StagedPaste {
  threadId: ThreadId | null;
  projectId: ProjectId | null;
  stagedAt: Timestamp;
  expiresAt: Timestamp;
  queuedIn?: string;
  lifetime: SecretLifetime;
}

export function pasteBelongsTo(paste: StagedPaste, thread: { id: ThreadId; projectId: ProjectId | null; createdAt: Timestamp; archived: boolean }, now: number): boolean {
  return !thread.archived && thread.projectId === paste.projectId && (paste.queuedIn !== undefined || now < paste.expiresAt) &&
    (paste.threadId === null ? thread.createdAt >= paste.stagedAt : thread.id === paste.threadId);
}

/** Match only whole references, never a prefix of another key. */
export function pastedRefs(text: string): string[] {
  return text.match(/secret:sec_paste_[0-9a-z]{20}(?![A-Za-z0-9_-])/g) ?? [];
}

/** A queued Send keeps its keys until admission. Removing it restores the original draft deadline. */
export function trackQueuedPastes(pastes: ReadonlyMap<string, StagedPaste>, record: Pick<ComposerRecord, 'section' | 'id' | 'value'>, now: number): void {
  if (!pastes.size) return;
  const { section, id, value } = record;
  const queue = section + ':' + id;
  const kept = new Set<string>();
  for (const item of value?.input.queued ?? []) {
    if (item.request?.failed) continue;
    for (const ref of pastedRefs(item.text)) {
      const paste = pastes.get(ref);
      if (!paste || (!paste.queuedIn && paste.expiresAt <= now)) continue;
      if (section === 'inputs') {
        if (paste.threadId !== null && paste.threadId !== composerInputThreadId(id)) continue;
      } else if (paste.threadId !== null || paste.projectId !== (item.request?.start?.projectId ?? value?.draft?.projectId)) continue;
      paste.queuedIn = queue;
      kept.add(ref);
    }
  }
  for (const [ref, paste] of pastes) if (paste.queuedIn === queue && !kept.has(ref)) delete paste.queuedIn;
}

/**
 * How long the user lets the agent reuse a key, chosen on the card. `once`:
 * one use within ten minutes and the turn that asked. `turn`: any number of
 * uses until that turn ends. `hour`: an hour from the answer, across turns.
 * `conversation`: until the user revokes it or the conversation is archived.
 * Every lifetime also ends when Boite stops, since the value lives in memory only.
 */
export type SecretLifetime = 'once' | 'turn' | 'hour' | 'conversation';
export const SECRET_LIFETIMES: readonly SecretLifetime[] = ['once', 'turn', 'hour', 'conversation'];
/** What the card selects before the user picks. An answer that names none (an older client) means `once`. */
export const SECRET_DEFAULT_LIFETIME: SecretLifetime = 'hour';
export const SECRET_HOUR_TTL_MS = 60 * 60 * 1000;

/** How long a card waits for the user when `ask` names no timeout, and the most it may name. */
export const SECRET_ASK_TIMEOUT_MINUTES = 10;
export const SECRET_ASK_MAX_TIMEOUT_MINUTES = 60;

/** What a value becomes wherever Boite shows output while the secret is active. */
export function secretMask(name: string): string {
  return `•••• (${name})`;
}

/** Only a temporary ref is accepted. Legacy project refs are no longer usable. */
export function parseSecretRef(ref: string): { kind: 'transit'; id: string } | null {
  const transit = /^secret:(sec_[A-Za-z0-9_-]{8,64})$/.exec(ref);
  return transit ? { kind: 'transit', id: transit[1]! } : null;
}

/** Values never enter a persistent vault. */
export type SecretStorage = 'memory';

/** A card's life: open, then exactly one of the four outcomes. */
export type SecretRequestStatus = 'pending' | 'saved' | 'declined' | 'cancelled' | 'timed_out';

/** The outcome `boite secret ask` prints. */
export type SecretAskOutcome = Exclude<SecretRequestStatus, 'pending'>;

/** A secret card, as events and the timeline carry it: never a value. */
export interface SecretRequest {
  /** The idempotency key: the same id asked again is the same card and the same ref. */
  id: RequestId;
  threadId: ThreadId;
  turnId: TurnId;
  name: string;
  reason: string;
  placeholder: string | null;
  status: SecretRequestStatus;
  ref: string | null;
  /** When the card closes as `timed_out` if nobody answered. */
  expiresAt: Timestamp;
  createdAt: Timestamp;
}

/** A key a conversation holds, as the card's receipt and Settings list it: never the value. */
export interface SecretHeld {
  ref: string;
  requestId: RequestId;
  threadId: ThreadId;
  name: string;
  lifetime: SecretLifetime;
  createdAt: Timestamp;
  /** When it is erased by itself; null for `conversation`, and for `turn` until its turn ends. */
  expiresAt: Timestamp | null;
  uses: number;
  lastUsedAt: Timestamp | null;
}

/** Legacy metadata shape retained for older clients; current lists are always empty. */
export interface SecretKeyInfo {
  projectId: ProjectId;
  name: string;
  createdAt: Timestamp;
  lastUsedAt: Timestamp | null;
}

/** `write`: the core writes or replaces the line `<key>=<value>` in an ignored file of the thread's folder. */
export interface SecretWriteUse {
  action: 'write';
  /** Absolute, or relative to the thread's working directory. */
  path: string;
  key: string;
  /** Write a file git does not ignore; a tracked file is refused all the same. */
  allowUnignored?: boolean;
}

/** `run` passes the value as the environment variable `as`; `pipe` writes it on the child's stdin. */
export interface SecretExecUse {
  action: 'run' | 'pipe';
  /** The variable name for `run`; ignored by `pipe`. */
  as?: string;
  command: string;
  args: string[];
  /** Where the command runs: inside the thread's working directory. */
  cwd: string;
  /** The caller's environment, so the command sees the PATH it would have seen. */
  env?: Record<string, string>;
  /** Stop the command after this long; 10 minutes when omitted, an hour at most. */
  timeoutMs?: number;
  /** For pipe, run the same program with these arguments and empty stdin before claiming the ref. */
  checkArgs?: string[];
}

export type SecretUse = SecretWriteUse | SecretExecUse;

export type SecretUseResult =
  | { action: 'write'; path: string; replaced: boolean }
  /** Output with the value and its URL-encoded form masked; `truncated` when it passed the cap. */
  | { action: 'run' | 'pipe'; exitCode: number | null; stdout: string; stderr: string; truncated: boolean; timedOut: boolean };

export interface SecretsRpcMethods {
  /** Stage a paste in memory. Only the refs belong in the draft and the subsequent user message. */
  'secrets.protect': {
    params: ({ threadId: ThreadId } | { projectId: ProjectId }) & { values: string[]; lifetime: SecretLifetime };
    result: { refs: string[] };
  };
  /** Open cards, independent of history paging. Owner and paired devices read metadata only. */
  'secrets.pending': {
    params: { threadId?: ThreadId };
    result: SecretRequest[];
  };
  /**
   * The agent of a thread asks for a key: a masked card in its running turn,
   * the thread `waiting` until the user answers. Resolves with the outcome once
   * the card closes. Every fresh request opens a card. The same `requestId`
   * returns the same card, or its outcome once closed.
   */
  'secrets.ask': {
    params: { threadId: ThreadId; name: string; reason: string; placeholder?: string; timeoutMinutes?: number; replace?: false; requestId?: RequestId };
    result: {
      requestId: RequestId; outcome: SecretAskOutcome; ref: string | null; storage: SecretStorage;
      /** What the user chose when saved: how often and how long the ref works. */
      lifetime?: SecretLifetime; expiresAt?: Timestamp | null;
    };
  };
  /**
   * The user's answer, once, while the turn that opened the card runs. The
   * value is held in memory for `lifetime` (`once` when absent), then the card
   * is marked `saved`. Refused over plain HTTP from outside a private
   * network.
   */
  'secrets.answer': {
    params:
      | { threadId: ThreadId; requestId: RequestId; value: string; keep?: false; lifetime?: SecretLifetime }
      | { threadId: ThreadId; requestId: RequestId; declined: true };
    result: { ok: true };
  };
  /**
   * Use a ref within its lifetime. A `once` ref is spent by the first use that
   * hands the value over; a use refused before that (a bad path, a missing
   * program) leaves the ref as it was.
   */
  'secrets.use': {
    params: { threadId: ThreadId; ref: string; use: SecretUse };
    result: SecretUseResult;
  };
  /**
   * Compatibility with older clients: always an empty list, memory storage.
   * `encrypted` says whether nobody can read this connection on the way. A core
   * that says a `link` in its hello (`ClientLink`) also takes a value in plain
   * inside a private network; an older one only takes it encrypted.
   */
  'secrets.list': {
    params: { threadId: ThreadId } | { projectId: ProjectId };
    result: { secrets: SecretKeyInfo[]; storage: SecretStorage; encrypted: boolean; protectPaste?: boolean };
  };
  /** The keys conversations hold now, one conversation's or every one's. Metadata only. */
  'secrets.held': {
    params: { threadId?: ThreadId };
    result: { held: SecretHeld[] };
  };
  /** Erase a held key now; its ref stops working at once. `revoked` is false when it was already gone. */
  'secrets.revoke': {
    params: { threadId: ThreadId; ref: string };
    result: { revoked: boolean };
  };
}

export interface SecretsRpcEvents {
  /** A card opened. The timeline carries the same card as a `secret_request` part. */
  'secret.requested': SecretRequest;
  'secret.resolved': { requestId: RequestId; threadId: ThreadId; status: SecretAskOutcome; ref: string | null; lifetime?: SecretLifetime };
  /** What a conversation holds changed (saved, used, revoked or expired): its whole list. */
  'secret.held': { threadId: ThreadId; held: SecretHeld[] };
}
