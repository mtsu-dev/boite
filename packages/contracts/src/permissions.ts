import type { PermissionMode } from './threads';
import type { RequestId, ThreadId, Timestamp, TurnId } from './ids';

// ---------------------------------------------------------------------------
// Permissions: one gate for every tool call, whatever the driver.
// ---------------------------------------------------------------------------

export interface PermissionRequest {
  id: RequestId;
  threadId: ThreadId;
  turnId: TurnId;
  toolName: string;
  input: unknown;
  description: string | null;
  createdAt: Timestamp;
  /**
   * The absolute folder this call reaches, which "Always in <folder>" grants:
   * a named file's parent, or a named directory itself, links followed. Only a
   * tool working on one file offers it: absent for a command, a call naming
   * several targets, a path the disk cannot settle, or a folder that is a
   * filesystem root or the home folder.
   */
  folder?: string;
}

/**
 * The tool name of a BoiteOS `os root` request (core `boiteos/root-requests.ts`):
 * one command as root on this machine, run once only if the owner allows it.
 * "Always" is refused for it and no permission mode answers it.
 */
export const ROOT_COMMAND_TOOL = 'RootCommand';

/** What an "always" answer covers: the call alone, or the tool anywhere in the request's folder. */
export type PermissionScope = 'call' | 'folder';

export interface PermissionsRpcMethods {

  /**
   * The requests still unanswered, in the order they were created; every thread
   * when `threadId` is omitted. A client that connects while a turn waits reads
   * the card here, since `permission.requested` only reached the sockets that
   * were subscribed when it fired.
   */
  'permissions.list': { params: { threadId?: ThreadId }; result: PermissionRequest[] };
  /**
   * `always` with `allow`: the same call (the same command, the same file, or
   * else the same input, for the same tool) runs without a card for the rest
   * of this conversation, until its permission mode changes or the core restarts.
   * `scope: 'folder'` with `always` widens that to any call of the same tool
   * whose path lies in the request's `folder` (`pathInside`); a request without
   * `folder` refuses it. `'call'`, the default, is the call alone.
   */
  'permissions.answer': {
    params: { requestId: RequestId; decision: 'allow' | 'deny'; always?: boolean; scope?: PermissionScope };
    result: { ok: true };
  };
}

export interface PermissionsRpcEvents {

  /** A client that missed this one reads the request from `permissions.list`. */
  'permission.requested': PermissionRequest;
  /** `unanswered`: Boite closed or restarted, or the turn was stopped, with the card open, and denied it for the user. `byScript`: the `boite` command decided it with nobody at a terminal. */
  'permission.resolved': { requestId: RequestId; threadId: ThreadId; decision: 'allow' | 'deny'; unanswered?: true; byScript?: true };
}

/** A live permission selection settles pending requests by the same rule on both transports. */
export function permissionAutoDecision(mode: PermissionMode): 'allow' | 'deny' | null {
  return mode === 'bypassPermissions' || mode === 'yolo' ? 'allow'
    : mode === 'plan' || mode === 'dontAsk' ? 'deny' : null;
}

/**
 * What "Always allow" remembers of a call: the same command, the same file,
 * or else the very same input, for the same tool. A command's description or
 * an edit's text may change between two calls; what the call reaches may not.
 */
export function rememberedCall(toolName: string, input: unknown): string {
  const fields = input !== null && typeof input === 'object' && !Array.isArray(input) ? input as Record<string, unknown> : null;
  const named = (value: unknown) => typeof value === 'string' || Array.isArray(value) && value.every(part => typeof part === 'string');
  // Every target the call names counts, with the folder and arguments it runs in: one of them alone could match another call.
  const targets = fields ? (['command', 'cmd', 'file_path', 'filePath', 'path'] as const).filter(key => named(fields[key])) : [];
  if (fields && targets.length) {
    const reach = [...targets, ...(['args', 'cwd', 'workdir'] as const).filter(key => fields[key] !== undefined)];
    return JSON.stringify([toolName, ...reach.map(key => [key, fields[key]])]);
  }
  return JSON.stringify([toolName, 'input', input ?? null]);
}

/** The path a call names in its input (`file_path`, `filePath` or `path`), or null for a call that names none, such as a command. */
export function callPath(input: unknown): string | null {
  if (input === null || typeof input !== 'object' || Array.isArray(input)) return null;
  const fields = input as Record<string, unknown>;
  for (const key of ['file_path', 'filePath', 'path'] as const) {
    const value = fields[key];
    if (typeof value === 'string' && value.trim().length > 0) return value;
  }
  return null;
}

/**
 * An absolute path as its root and its segments, `.` and `..` resolved and
 * never above the root; null for a relative path. On Windows both separators
 * count and case does not, and the root is a drive (`c:`) or a share (`//host/share`).
 */
export function permissionPathSegments(path: string, windows: boolean): string[] | null {
  const slashed = windows ? path.replace(/\\/g, '/').toLowerCase() : path;
  let root: string;
  let rest: string;
  if (windows && /^[a-z]:\//.test(slashed)) [root, rest] = [slashed.slice(0, 2), slashed.slice(3)];
  else if (windows && slashed.startsWith('//')) {
    const [host, share, ...tail] = slashed.slice(2).split('/');
    if (!host || !share) return null;
    [root, rest] = [`//${host}/${share}`, tail.join('/')];
  } else if (!windows && slashed.startsWith('/')) [root, rest] = ['/', slashed.slice(1)];
  else return null;
  const segments = [root];
  for (const part of rest.split('/')) {
    if (part === '' || part === '.') continue;
    if (part === '..') { if (segments.length > 1) segments.pop(); }
    else segments.push(part);
  }
  return segments;
}

/**
 * Is `path` the folder `folder` or inside it, by whole segments: `/a/b` holds
 * `/a/b/c` but not `/a/bc`. Both must be absolute. The core compares real
 * paths, so a link inside the folder that points out of it does not pass.
 */
export function pathInside(path: string, folder: string, windows = false): boolean {
  const inner = permissionPathSegments(path, windows);
  const outer = permissionPathSegments(folder, windows);
  if (inner === null || outer === null || inner.length < outer.length) return false;
  return outer.every((segment, at) => segment === inner[at]);
}

/** A folder's own name, its last segment, whichever separator the path uses: what the "Always in" button shows. */
export function folderName(folder: string): string {
  return folder.split(/[\\/]+/).filter(Boolean).at(-1) ?? folder;
}
