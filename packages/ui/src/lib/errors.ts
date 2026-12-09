import { RpcErrorCode } from '@boite/contracts';
import { RpcFailure } from './client';
import { wasClosed } from './rpc-error';
import { fill, strings } from './strings';

/** The core answered that it has no such method: it is older than this client. */
export function olderCore(error: unknown): boolean {
  return error instanceof RpcFailure && error.code === RpcErrorCode.MethodNotFound;
}

/**
 * What a thrown value says: an `Error`'s message, anything else as text. A
 * core older than this client answers `unknown method group.addDevice`, which
 * tells the reader nothing they can act on: it reads as "update Boite on that
 * machine" instead, naming the machine when the caller knows it. A call
 * made while the machine was away says which machine is not connected.
 */
export function errorText(error: unknown, machine?: string): string {
  if (olderCore(error)) return machine ? fill(strings.errors.olderCore, { machine }) : strings.errors.olderCoreHere;
  // The transport's own "not connected" names the machine instead of reading as a bug.
  if (wasClosed(error)) return machine ? fill(strings.errors.notConnected, { machine }) : strings.errors.notConnectedHere;
  const message = error instanceof Error ? error.message : String(error);
  return knownRefusal(error, message) ?? message;
}

/**
 * Refusals whose English names a key or a menu: the core and the desktop shell
 * word them for logs and agents, the screen says them in its own language.
 * The admin policy's (`<what>: blocked by your organization's policy, key
 * <key> in <file>`) names who holds the setting; a provider the user turned off
 * says where to turn it back on.
 */
function knownRefusal(error: unknown, message: string): string | null {
  const policy = /blocked by your organization's policy, key ([\w.]+) in (.+)$/.exec(message);
  if (policy) return fill(strings.policy.lockedHint, { key: policy[1]!, file: policy[2]! });
  const data = error instanceof RpcFailure ? error.data as { disabled?: unknown; policy?: unknown } | undefined : undefined;
  const off = data?.disabled === true && data.policy === undefined ? /^(.+?) is turned off on this machine\b/.exec(message) : null;
  if (off) return fill(strings.errors.providerOff, { name: off[1]! });
  return null;
}
