import type { RequestId, ThreadId, Timestamp } from './ids';

/*
 * Host access on approval. A mochi whose profile has `hostAccess` asks, from
 * its own conversation, for administrator access to the machine Boite runs
 * on; the owner allows it on a card for 15, 30 or 60 minutes, or refuses it.
 * BoiteOS holds the grant and runs each command (`os host run`), and Boite
 * follows the grant: every command is on the card before it runs. Only the
 * owner, from the app or a paired device, answers; an agent, a plugin or an
 * indirect answer never does (core host/access.ts, docs/internals/host-access.md).
 */

/** The durations a card offers. The one an agent suggests is only preselected. */
export const HOST_ACCESS_MINUTES = [15, 30, 60] as const;
export type HostAccessMinutes = typeof HOST_ACCESS_MINUTES[number];
/** The reason an agent gives, at most. */
export const HOST_REASON_MAX = 500;
/** A request nobody answered expires after this, as BoiteOS drops it. */
export const HOST_PENDING_MS = 30 * 60_000;
/** The commands a card keeps, newest last, and the bytes of output each keeps. */
export const HOST_COMMANDS_KEPT = 50;
export const HOST_TAIL_MAX = 2000;

/** The profile switch "May ask for access to this machine", part of `AgentProfile`. */
export interface HostAccessFlag {
  /**
   * It may ask, from its own conversation, for administrator access to this
   * machine (`host.request`); each request still waits for the owner's card.
   * Only the owner's own save turns it on or off: a save from anyone else, or
   * one that omits it, keeps it as it was. Missing: false.
   */
  hostAccess?: boolean;
}

/** What BoiteOS measured when the request opened; never supplied by the agent. */
export interface HostFacts {
  /** The BoiteOS thread the agent runs in. */
  thread: string;
  project: string;
  uid: number | null;
  /** The data partition's use, 0 to 100, and its free bytes. */
  diskUsedPercent: number | null;
  diskFreeBytes: number | null;
  /** The alerts BoiteOS held when the request opened, one line each. */
  alerts: string[];
  /** How many more alerts BoiteOS held than it sent in `alerts`. */
  alertsMore?: number;
  /** The agent session BoiteOS launched. */
  session: string | null;
}

/**
 * One command run under the grant: written before it starts, its exit filled in after.
 * `n` is BoiteOS's number for the attempt, never reused on a grant's stream; numbers may skip.
 */
export interface HostCommand {
  n: number;
  /** As the card shows it: at most 200 arguments and 4000 characters. The journal's `host.run` event keeps it whole. */
  argv: string[];
  /** Set when `argv` is shortened here. */
  argvCut?: true;
  cwd: string;
  atUnixMs: number;
  code?: number;
  ms?: number;
  /** The last bytes of its output, at most `HOST_TAIL_MAX`. */
  tail?: string;
  /**
   * Set when no exit line will come for it. `not_started`: a later command or
   * the close report shows it never ran (no follower acknowledged it in time).
   * `unknown`: the grant closed without saying whether it ran.
   */
  noExit?: 'not_started' | 'unknown';
}

/** Why a grant closed: BoiteOS's reasons, and Boite's own when it lost the grant. */
export type HostCloseReason = 'expired' | 'revoked' | 'idle' | 'agent' | 'thread_end' | 'follower_lost' | 'osd_restart' | 'core_restart' | 'stream_ended';

/** What BoiteOS reported at close, as Boite keeps it. */
export interface HostCloseReport {
  /** Watch-list entries that changed during the grant. */
  changed: string[];
  commands: number;
  failed: number;
  freeBytesBefore: number | null;
  freeBytesAfter: number | null;
}

/** The grant as the card draws it while it is open, and after it closed. */
export interface HostGrantState {
  /** BoiteOS's grant id. */
  id: string;
  untilUnix: number;
  minutes: number;
  /** The last `HOST_COMMANDS_KEPT`, newest last. */
  commands: HostCommand[];
  closed?: { reason: HostCloseReason; report: HostCloseReport | null };
  /**
   * Why BoiteOS did not confirm the last close asked for. The grant stays
   * open until BoiteOS's close line comes or its stream ends; gone once closed.
   */
  closeError?: string;
}

/**
 * `pending`: waiting for the owner. `open`: granted, commands may run.
 * `closed`: a grant that ended. `denied`, `expired`: no grant was given;
 * `withdrawn`: the request was taken back before an answer.
 */
export type HostAccessStatus = 'pending' | 'open' | 'closed' | 'denied' | 'expired' | 'withdrawn';

/** One request and its grant, as `host.status` and `host.list` answer it and the card part carries it. */
export interface HostAccessCard {
  requestId: RequestId;
  threadId: ThreadId;
  /** BoiteOS's id for the request, which its grant keeps. */
  hostId: string;
  reason: string;
  suggestedMinutes: HostAccessMinutes;
  facts: HostFacts;
  status: HostAccessStatus;
  createdAt: Timestamp;
  /** When a pending request expires. */
  expiresAt: Timestamp;
  grant: HostGrantState | null;
  /**
   * Why BoiteOS did not confirm taking back this pending request. It stays
   * pending until it is answered, withdrawn or expires; gone once it is.
   */
  withdrawError?: string;
}

export interface HostAccessRpcMethods {
  /**
   * The agent of a mochi's own conversation asks. Refused unless the mochi's
   * profile has `hostAccess` and this machine has the BoiteOS agents socket.
   * Returns at once: the answer arrives as a message.
   */
  'host.request': {
    params: { threadId: ThreadId; reason: string; minutes?: HostAccessMinutes };
    result: { requestId: RequestId; hostId: string; expiresAt: Timestamp };
  };
  /** The conversation's pending request or open grant, or null. */
  'host.status': {
    params: { threadId: ThreadId };
    result: { access: HostAccessCard | null };
  };
  /** Every pending request and open grant of this machine. */
  'host.list': {
    params: Record<string, never>;
    result: { access: HostAccessCard[] };
  };
  /** The owner's answer, from the app or a paired device only. `minutes` defaults to the suggestion. */
  'host.answer': {
    params: { threadId: ThreadId; requestId: RequestId; decision: 'grant' | 'deny'; minutes?: HostAccessMinutes };
    result: { access: HostAccessCard };
  };
  /**
   * Ends the conversation's open grant, or takes back its pending request: the owner, or that conversation's own agent.
   * `closed: false` with `reason` when BoiteOS did not confirm the close: the grant is still open, or the request still pending.
   */
  'host.close': {
    params: { threadId: ThreadId; requestId?: RequestId };
    result: { closed: boolean; access: HostAccessCard | null; reason?: string };
  };
}

export interface HostAccessRpcEvents {
  /** A request opened, was answered, ran a command or closed: its status, its grant and a withdrawal error, not the whole card. `host.status` gives the reason and the facts. */
  'host.updated': { threadId: ThreadId; requestId: RequestId; status: HostAccessStatus; grant: HostGrantState | null; withdrawError?: string };
}

const pad = (n: number): string => String(n).padStart(2, '0');

/** What the agent reads once the owner allowed it. `HH:MM` is the machine's local time. */
export function hostGrantedText(id: string, minutes: number, untilUnix: number): string {
  const until = new Date(untilUnix * 1000);
  return `Host access granted (${id}) for ${minutes} min, until ${pad(until.getHours())}:${pad(until.getMinutes())}. Run each command with: os host run -- <cmd>. Every command is shown to the owner. It closes by itself; close it early with: os host close.`;
}

export function hostDeniedText(id: string): string {
  return `Host access refused (${id}). Do not ask again for the same reason.`;
}

export function hostClosedText(id: string, reason: string, commands: number, failed: number): string {
  return `Host access closed (${id}): ${reason}. ${commands} commands, ${failed} failed.`;
}

export function hostExpiredText(id: string): string {
  return `Host access request expired (${id}): nobody answered within 30 minutes. Nothing was granted.`;
}

/** The reason as a request takes it: trimmed, 1 to `HOST_REASON_MAX` printable characters, or why not. */
export function checkHostReason(raw: unknown): { ok: true; value: string } | { ok: false; message: string } {
  const reason = typeof raw === 'string' ? raw.trim() : '';
  const control = [...reason].some(char => char.charCodeAt(0) < 0x20 || (char.charCodeAt(0) >= 0x7f && char.charCodeAt(0) <= 0x9f));
  if (reason.length === 0 || reason.length > HOST_REASON_MAX || control) {
    return { ok: false, message: `reason: expected 1 to ${HOST_REASON_MAX} printable characters on one line saying why the machine needs fixing` };
  }
  return { ok: true, value: reason };
}

export function isHostAccessMinutes(value: unknown): value is HostAccessMinutes {
  return (HOST_ACCESS_MINUTES as readonly unknown[]).includes(value);
}
