/* The shapes the Store hands its components: drafts, picker choices, logins and file answers. */

import type { PermissionMode, ProjectId, ProviderId } from '@boite/contracts';

/** A login process the core runs for one account, as `account.login` reports it. */
export interface LoginState {
  state: 'running' | 'failed';
  /** The last line the provider CLI printed. */
  output: string;
  /** The first https link it printed, once there is one. */
  url: string | null;
  exitCode: number | null;
}

/** A thread that exists only in the UI until its first message is sent. */
export interface Draft {
  /** Which draft this is: a project can hold several. Absent only on drafts made before ids existed, keyed by their project. */
  id?: string;
  /** When the draft was opened, which orders the list of drafts, newest first. */
  createdAt?: number;
  /**
   * Null is the drafts project before the core made it: the first send asks
   * for it with `projects.drafts`, so opening the app writes nothing to disk.
   */
  projectId: ProjectId | null;
  /** The first send starts the thread in a git worktree of the project, on a branch of its own. */
  worktree: boolean;
  /** The composer switch was chosen explicitly; project changes preserve it. */
  worktreeExplicit?: true;
  /**
   * The first send starts an incognito conversation. Only in the drafts: the
   * draft drops it on its way to a project, and it is never saved on the device.
   */
  incognito?: true;
}

/** What the composer sends a message with. */
export interface Choice {
  providerId: ProviderId;
  accountId: string;
  permissionMode: PermissionMode;
  model: string | null;
  /** A level id of that model, or null for the model's own default. */
  effort: string | null;
  speed?: string | null;
}

/** What the picker hands back: the instance and model together, or an effort alone. */
export interface PickPatch {
  providerId?: ProviderId;
  accountId?: string;
  model?: string | null;
  effort?: string | null;
  speed?: string | null;
}

/**
 * What one `files.*` call answers with: the value, or the sentence the surface
 * that asked prints instead. A refused path belongs to that surface, not to the
 * app's toast, so these calls hand the message back rather than raising it.
 */
export type FileAnswer<T> = { ok: true; value: T } | { ok: false; error: string; inaccessible?: true; outside?: true };
