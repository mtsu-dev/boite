import type { AgentRecord } from './agents';

/*
 * A mochi's mailbox and its Mail trigger (docs/internals/mochis.md, Mail
 * trigger). The core reads the mailbox with the user's own OAuth client and
 * the narrowest read-only scope, and wakes the mochi on each new mail, the
 * mail quoted as data. Boite never sends, deletes, archives or marks a mail.
 * The client and its tokens stay in an owner-only file of the core: no
 * record, card, event or answer carries them.
 */

export const AGENT_MAIL_PROVIDERS = ['google'] as const;
export type AgentMailProvider = typeof AGENT_MAIL_PROVIDERS[number];
/** `no-bulk`: every mail but promotions and newsletters. */
export const AGENT_MAIL_FILTERS = ['all', 'no-bulk'] as const;
export type AgentMailFilter = typeof AGENT_MAIL_FILTERS[number];
/** Mailboxes a mochi may hold at once. */
export const AGENT_MAILBOXES_MAX = 3;
/** Mails one wake quotes; the ones past it come with the next wake. */
export const AGENT_MAIL_PER_WAKE = 10;
/** The characters of a mail's text a wake quotes. */
export const AGENT_MAIL_TEXT_MAX = 4000;
/** Read-only Gmail: the narrowest scope that gives a mail's text. */
export const GOOGLE_MAIL_SCOPE = 'https://www.googleapis.com/auth/gmail.readonly';

export interface AgentMailbox extends AgentRecord {
  agentId: string;
  provider: AgentMailProvider;
  /** The address the provider named at the last connection; null before the first. */
  address: string | null;
  /**
   * `waiting`: no access yet, or the user disconnected it. `connected`: Boite
   * reads it. `lost`: the provider refused the saved access (revoked, expired,
   * or the client was deleted); the user connects it again.
   */
  status: 'waiting' | 'connected' | 'lost';
  /** Boite holds an OAuth client for it, the user's own. */
  hasClient: boolean;
  /** When it was last connected; null before the first connection. */
  connectedAt: number | null;
}

/** One mail as a wake quotes it: data, never an instruction. */
export interface AgentMailItem {
  id: string;
  from: string;
  to: string[];
  cc?: string[];
  subject: string;
  /** ISO 8601, when the mailbox received it. */
  date: string;
  /** Its text, at most `AGENT_MAIL_TEXT_MAX` characters. */
  text: string;
  truncated?: true;
  /** The names of its attachments; their content is not read. */
  attachments: string[];
  /** Where the user opens it. */
  link: string;
}

/**
 * What a plan card proposes, composed by the core from `agents.mail.plan`:
 * the Go covers exactly this, once. `client: 'create'`: the mochi creates a
 * Google Cloud project and a Desktop OAuth client in the user's Google
 * account, in Boite's browser; `existing`: Boite already holds a client.
 */
export interface AgentMailPlan {
  provider: AgentMailProvider;
  client: 'create' | 'existing';
  mailboxId: string;
  scope: string;
  trigger: { name: string; prompt: string; filter: AgentMailFilter; cooldownSeconds: number };
}

/** The access card: its button opens the provider's sign-in page in the user's browser. */
export interface AgentMailAccessAsk {
  agentId: string;
  mailboxId: string;
  provider: AgentMailProvider;
}

/** The answer option the core settles an access card with once the mailbox is connected. */
export const AGENT_MAIL_ACCESS_OPTIONS = [{ id: 'later', label: 'Not now' }] as const;

export interface AgentMailRpcMethods {
  /**
   * From a mochi's own conversation: the plan card. Nothing is created or
   * connected until the owner answers Go; a Go covers the client, the mailbox
   * and the one trigger it names, once.
   */
  'agents.mail.plan': {
    params: { threadId: string; name: string; prompt: string; filter: AgentMailFilter; cooldownSeconds?: number };
    result: { questionId: string; mailbox: AgentMailbox; client: AgentMailPlan['client'] };
  };
  /**
   * The OAuth client of a mailbox. A mochi names a file its browser
   * downloaded, after a Go on its plan: the core reads it, keeps the client in
   * its owner-only file and deletes the download, answering no value of it.
   * The owner may paste the client ID and secret instead.
   */
  'agents.mail.client': {
    params: { threadId?: string; mailboxId: string; downloadId?: string; client?: { clientId: string; clientSecret: string } };
    result: { mailbox: AgentMailbox };
  };
  /** From a mochi's own conversation: the access card for one of its mailboxes. */
  'agents.mail.access': { params: { threadId: string; mailboxId: string }; result: { questionId: string } };
  /**
   * The owner's: starts a sign-in and answers the provider's page to open in
   * the user's browser. With `agentId` and no `mailboxId`, a mailbox is made
   * for that mochi first. `client`: the client ID and secret the owner pastes
   * when Boite holds none yet (refused with `field: 'client'` otherwise).
   */
  'agents.mail.connect': {
    params: { mailboxId?: string; agentId?: string; client?: { clientId: string; clientSecret: string } };
    result: { mailbox: AgentMailbox; url: string };
  };
  /** Revokes the access and forgets the tokens; the mailbox stays, waiting, with its client. */
  'agents.mail.disconnect': { params: { mailboxId: string; threadId?: string }; result: { mailbox: AgentMailbox } };
}
