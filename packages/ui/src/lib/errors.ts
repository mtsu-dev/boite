import { RpcErrorCode, type ProjectBrowseRefusedData } from '@boite/contracts';
import { RpcFailure } from './client';
import { wasClosed } from './rpc-error';
import { fill, strings } from './strings';

/** The core answered that it has no such method: it is older than this client. */
export function olderCore(error: unknown): boolean {
  return error instanceof RpcFailure && error.code === RpcErrorCode.MethodNotFound;
}

/** A thread's folder is gone (`ThreadCwdGoneData`): its worktree was removed or the folder moved. */
function folderGone(error: unknown): boolean {
  return error instanceof RpcFailure && typeof error.data === 'object' && error.data !== null && (error.data as { reason?: unknown }).reason === 'cwd-gone';
}

/** Why the Add a project form cannot list a typed path (`ProjectBrowseRefusedData`), or null for any other failure. */
function browseRefusal(error: unknown): ProjectBrowseRefusedData['reason'] | null {
  if (!(error instanceof RpcFailure) || typeof error.data !== 'object' || error.data === null) return null;
  const { field, reason } = error.data as { field?: unknown; reason?: unknown };
  return field === 'path' && (reason === 'missing' || reason === 'not-a-folder' || reason === 'unreadable') ? reason : null;
}

/**
 * A failure the UI raises with a sentence of its own catalogue. Its message
 * reads in the language the app speaks when it is shown, not the one it was
 * raised in: a toast raised in English turns French with the rest of the page.
 */
export class LocalizedError extends Error {
  constructor(text: () => string) {
    super();
    Object.defineProperty(this, 'message', { get: text, configurable: true, enumerable: false });
  }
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
  // The core says why in English for logs and agents; the person reads what the folder recovery card says.
  if (folderGone(error)) return `${strings.folderRecovery.title}. ${strings.folderRecovery.body}`;
  const browse = browseRefusal(error);
  if (browse) return strings.connection.folderRefused[browse];
  return error instanceof Error ? error.message : String(error);
}

/**
 * A mistake in what was typed, such as `/loop` without a count: a hint, not
 * a failure of the app, so its card clears itself instead of staying on screen.
 */
export function usageError(message: () => string): Error {
  return Object.assign(new LocalizedError(message), { minor: true });
}

export function minorFailure(error: unknown): boolean {
  return error instanceof Error && (error as { minor?: unknown }).minor === true;
}
