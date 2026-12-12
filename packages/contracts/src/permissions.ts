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
}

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
   */
  'permissions.answer': {
    params: { requestId: RequestId; decision: 'allow' | 'deny'; always?: boolean };
    result: { ok: true };
  };
}

export interface PermissionsRpcEvents {

  /** A client that missed this one reads the request from `permissions.list`. */
  'permission.requested': PermissionRequest;
  /** `unanswered`: Boite closed or restarted, or the turn was stopped, with the card open, and denied it for the user. */
  'permission.resolved': { requestId: RequestId; threadId: ThreadId; decision: 'allow' | 'deny'; unanswered?: true };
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
