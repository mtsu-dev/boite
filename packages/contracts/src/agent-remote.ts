import type { AgentRecord } from './agents';

/*
 * Remote access: an outside agent's way into one mochi over MCP, and the
 * webhook notices Boite sends it back (docs/internals/mochis.md, Remote
 * access). Tokens and notify headers stay in the core's owner-only file.
 */

/** At most this many remote accesses per mochi. */
export const AGENT_REMOTE_ACCESSES_MAX = 4;
/** Where an outside agent reaches a mochi over MCP: this, then the access id. */
export const AGENT_REMOTE_ROUTE = '/mcp/mochi/';
export const AGENT_REMOTE_ID = /^agt_remote_[0-9a-z]{20}$/;
export const AGENT_REMOTE_NAME_MAX = 40;
/** The text of a `boite mochi notice`, in characters. */
export const AGENT_REMOTE_NOTICE_MAX = 2000;
/**
 * How the last call or notice of a remote access went. `refused`: Boite
 * turned it away (a bad token, a rate limit, an address it may not post to);
 * `failed`: it went out and did not land. `status` is the HTTP status when
 * there was one.
 */
export interface AgentRemoteOutcome {
  at: number;
  outcome: 'ok' | 'refused' | 'failed';
  status?: number;
}
export interface AgentRemoteNotify {
  /** The outside agent's webhook URL, or null for no notice. */
  url: string | null;
  /** A header line is stored for the notices (owner-only file). */
  hasHeader: boolean;
  /** A notice goes out when a turn started by `send_to_mochi` ends. */
  onReply: boolean;
}
/**
 * An outside agent's way into one mochi over MCP (`/mcp/mochi/<id>`), with
 * the webhook Boite wakes it back with. Its token and notify header live in
 * an owner-only file, never in a record or an event.
 */
export interface AgentRemoteAccess extends AgentRecord {
  agentId: string;
  /** What the mochi calls it, 1 to `AGENT_REMOTE_NAME_MAX` characters. */
  name: string;
  enabled: boolean;
  /** The revision its last save wrote; a later call or notice stamp moves `revision` alone. */
  configRevision?: number;
  /** `/mcp/mochi/<id>`, below the core's public address. */
  endpointPath: string;
  notify: AgentRemoteNotify;
  lastCall: AgentRemoteOutcome | null;
  lastNotice: AgentRemoteOutcome | null;
  hasToken: boolean;
}
/**
 * A save of a remote access. `notifyHeader`: one header line as the outside
 * service shows it (`Authorization: Bearer abc`), null to remove it, left out
 * to keep the stored one.
 */
export interface AgentRemoteAccessConfig {
  agentId: string;
  name: string;
  enabled: boolean;
  notifyUrl: string | null;
  notifyHeader?: string | null;
  onReply: boolean;
}

/**
 * A remote access name free among `taken` (lower case) once a merge gathers
 * them: its own, else followed by its old mochi's name, else by a number.
 */
export function distinctRemoteName(name: string, owner: string, taken: ReadonlySet<string>): string {
  const free = (candidate: string) => !taken.has(candidate.toLowerCase());
  if (free(name)) return name;
  const suffixed = (suffix: string) => `${name.slice(0, Math.max(1, AGENT_REMOTE_NAME_MAX - suffix.length))}${suffix}`.slice(0, AGENT_REMOTE_NAME_MAX);
  if (owner && free(suffixed(` (${owner})`))) return suffixed(` (${owner})`);
  for (let n = 2; ; n++) if (free(suffixed(` ${n}`))) return suffixed(` ${n}`);
}

export interface AgentRemoteRpcMethods {
  /**
   * Creates or edits a mochi's remote access (owner only). A creation answers
   * its token once and needs a connection that carries a key (`ClientLink`, the hello's
   * `link`), as does a new notify header. Refused while the `remote-access` experiment is off or the admin
   * policy's `mochiRemoteAccess` is false.
   */
  'agents.remote.save': { params: { id?: string; expectedRevision?: number; value: AgentRemoteAccessConfig }; result: { access: AgentRemoteAccess; token?: string } };
  /** A new token, answered once; the old one stops at once. Owner only, over a connection that carries a key. */
  'agents.remote.rotateToken': { params: { accessId: string }; result: { access: AgentRemoteAccess; token: string } };
  /** Removes the access, its token, header, requests and replies. Owner only. */
  'agents.remote.remove': { params: { accessId: string }; result: { removed: true } };
  /** Posts a `test` notice to the access's notify URL and answers how it went. Owner only. */
  'agents.remote.testNotice': { params: { accessId: string }; result: { access: AgentRemoteAccess; outcome: AgentRemoteOutcome } };
  /**
   * `boite mochi notice`: from the mochi's own conversation, a notice its
   * remote accesses read with `read_mochi_replies`, then posted to each notify
   * URL. `access` names one by name or id; without, every enabled access with
   * a notify URL. Answers at once; the posts go on in the background.
   */
  'agents.remote.notice': { params: { threadId: string; text: string; access?: string }; result: { notices: { accessId: string; name: string; cursor: string }[] } };
}
