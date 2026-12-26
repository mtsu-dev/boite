import { RpcErrorCode, type ProjectBrowseRefusedData, type Said } from '@boite/contracts';
import { RpcFailure } from './client';
import { keptText } from './kept-words';
import { wasClosed, wasDropped } from './rpc-error';
import { fill, strings } from './strings';

/** The core answered that it has no such method: it is older than this client. */
export function olderCore(error: unknown): boolean {
  return error instanceof RpcFailure && error.code === RpcErrorCode.MethodNotFound;
}

/** A thread's folder is gone (`ThreadCwdGoneData`): its worktree was removed or the folder moved. */
function folderGone(error: unknown): boolean {
  return error instanceof RpcFailure && typeof error.data === 'object' && error.data !== null && (error.data as { reason?: unknown }).reason === 'cwd-gone';
}

const FOLDER_REFUSALS: ReadonlySet<unknown> = new Set<ProjectBrowseRefusedData['reason']>(['missing', 'not-a-folder', 'unreadable', 'relative', 'device-kept']);

/** Why the Add a project form cannot list or add a typed path (`ProjectBrowseRefusedData`), or null for any other failure. */
function browseRefusal(error: unknown): ProjectBrowseRefusedData['reason'] | null {
  if (!(error instanceof RpcFailure) || typeof error.data !== 'object' || error.data === null) return null;
  const { field, reason } = error.data as { field?: unknown; reason?: unknown };
  return field === 'path' && FOLDER_REFUSALS.has(reason) ? reason as ProjectBrowseRefusedData['reason'] : null;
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
  // A call with no answer in time reads in the app's language; the log keeps the method it was.
  // A read that ran out of time changed nothing: it says to try again, not to check what was done.
  if (unanswered(error)) {
    if (READS.has(String(((error as RpcFailure).data as { method?: unknown }).method))) return machine ? fill(strings.errors.unansweredRead, { machine }) : strings.errors.unansweredReadHere;
    return machine ? fill(strings.errors.unanswered, { machine }) : strings.errors.unansweredHere;
  }
  // So does a call the connection lost before its answer, whatever surface made it.
  if (wasDropped(error)) return machine ? fill(strings.errors.dropped, { machine }) : strings.errors.droppedHere;
  // The core says why in English for logs and agents; the person reads what the folder recovery card says.
  if (folderGone(error)) return `${strings.folderRecovery.title}. ${strings.folderRecovery.body}`;
  const browse = browseRefusal(error);
  if (browse) return strings.connection.folderRefused[browse];
  const message = error instanceof Error ? error.message : String(error);
  return knownRefusal(error, message) ?? saidText(message, error instanceof RpcFailure ? error.data as Partial<Said> | undefined : undefined);
}

/** A sentence of the core in the app's language, by the code beside it (`Said`) or by its own words (`keptText`); as the core wrote it when this build knows neither. */
export function saidText(sentence: string, said?: Partial<Said> | null): string {
  const words = (strings.said as Record<string, string>)[String(said?.says)];
  return words === undefined ? keptText(sentence) : fill(words, said as Record<string, string>).trim();
}

/**
 * Refusals whose English names a key or a menu: the core and the desktop shell
 * word them for logs and agents, the screen says them in its own language.
 * The admin policy's (`<what>: blocked by your organization's policy, key
 * <key> in <file>`) names who holds the setting; a provider the user turned off
 * says where to turn it back on.
 */
function knownRefusal(error: unknown, message: string): string | null {
  // A paired device's project the core keeps out, and a pairing link spent or expired (`assertDeviceProjectFolder`, `Sessions`).
  if (message.startsWith('a paired device does not add the home folder')) return strings.errors.deviceHomeFolder;
  if (message.startsWith('a paired device does not add a folder that holds keys or tokens')) return strings.errors.deviceSecretFolder;
  if (message.startsWith('a paired device does not add boite\'s data folder')) return strings.errors.deviceDataFolder;
  if (message === 'the pairing link was already used, expired, or never issued') return strings.errors.pairingLinkSpent;
  // A file this user may not save or read (`openChecked`): its permissions, said without the method's name.
  const denied = /^files\.(read|write) path cannot be (?:read|written) by this user: /.exec(message);
  if (denied) return denied[1] === 'write' ? strings.files.writeDenied : strings.files.readDenied;
  if (/^files\.(?:read|write) path leaves the thread's working directory: /.test(message)) return strings.files.outside;
  if (/^files\.(?:read|write) path(?: directory)? changed while it was opened: /.test(message)) return strings.files.changed;
  const policy = /blocked by your organization's policy, key ([\w.]+) in (.+)$/.exec(message);
  if (policy) return fill(strings.policy.lockedHint, { key: policy[1]!, file: policy[2]! });
  const data = error instanceof RpcFailure ? error.data as { disabled?: unknown; policy?: unknown; providerName?: unknown } | undefined : undefined;
  const off = data?.disabled === true && data.policy === undefined ? /^(.+?) is turned off on this machine\b/.exec(message) : null;
  if (off) return fill(strings.errors.providerOff, { name: off[1]! });
  // The core names the account for its logs; the screen names the agent the user knows.
  if (typeof data?.providerName === 'string' && message.endsWith(' is not logged in')) return fill(strings.errors.signedOut, { name: data.providerName });
  // The core names the thread for its logs; the screen says what to do in its own language.
  const refusal = error instanceof RpcFailure ? error.data as { field?: unknown; expected?: unknown } | null | undefined : undefined;
  const field = refusal?.field;
  if (field === 'archived' && refusal?.expected === false) return strings.errors.threadArchived;
  // A gateway's quota read fails in the core's English; its known cases read in the app's language.
  if (message === 'Douane quotas could not reach the configured API URL.') return strings.subscriptionProxy.quotasUnreachable;
  const status = /^Douane quotas returned HTTP (\d+)\.$/.exec(message);
  if (status) return fill(strings.subscriptionProxy.quotasStatus, { status: status[1]! });
  // A local ACP command the machine cannot start (`providers.addLocal`, field `command`).
  if (field === 'command') {
    const missing = /^Boite cannot find ([\s\S]+) on this machine$/.exec(message);
    if (missing) return fill(strings.errors.commandNotFound, { command: missing[1]! });
    const launcher = /^([\s\S]+) on PATH is the launcher script ([\s\S]+): enter the program it starts$/.exec(message);
    if (launcher) return fill(strings.errors.launcherScript, { command: launcher[1]!, launcher: launcher[2]! });
  }
  return null;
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

/** The panel's reads (Changes, Files): one that times out has done nothing to check. */
const READS = new Set(['git.status', 'git.diff', 'files.list', 'files.read', 'files.changes', 'files.changeDiff']);

function unanswered(error: unknown): boolean {
  return error instanceof RpcFailure && (error.data as { transport?: unknown } | undefined)?.transport === 'unanswered';
}
