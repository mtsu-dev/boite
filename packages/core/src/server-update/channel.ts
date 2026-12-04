/**
 * The channel a managed server follows, and the move of a server that
 * followed Nightly without its owner's consent. The rule is the desktop
 * app's (apps/shell/src-tauri/src/updater/consent.rs): Nightly is followed
 * only on a confirmation, and a nightly build without one moves to Release
 * at its start, with a marker written once and never replaced.
 * docs/internals/server.md#update-channel
 */
import { readFileSync, renameSync, writeFileSync } from 'node:fs';
import { join } from 'node:path';

export type ServerChannel = 'stable' | 'nightly';

/** Beside `server-update-result.json` in the data directory. */
export const CHANNEL_FILE = 'server-update-channel.json';
export const MOVED_FILE = 'server-moved-to-release.json';

export interface Consent { at: string; version: string }
interface Stored { channel: ServerChannel; consent: Consent | null }
export interface Moved { at: string; from: string }

export const buildChannel = (version: string): ServerChannel => version.includes('-nightly.') ? 'nightly' : 'stable';

const validConsent = (value: unknown): Consent | null => {
  const consent = value as Partial<Consent> | null;
  return consent && typeof consent.at === 'string' && consent.at && typeof consent.version === 'string' && consent.version
    ? { at: consent.at, version: consent.version } : null;
};

/** The stored choice, null when the file is absent or unreadable: the build's channel is then in force. */
export function readChannel(dataDir: string): Stored | null {
  try {
    const stored = JSON.parse(readFileSync(join(dataDir, CHANNEL_FILE), 'utf8')) as { channel?: unknown; consent?: unknown };
    if (stored.channel !== 'stable' && stored.channel !== 'nightly') return null;
    return { channel: stored.channel, consent: validConsent(stored.consent) };
  } catch { return null; }
}

export function readMoved(dataDir: string): Moved | null {
  try {
    const moved = JSON.parse(readFileSync(join(dataDir, MOVED_FILE), 'utf8')) as Partial<Moved>;
    return typeof moved.at === 'string' && typeof moved.from === 'string' ? { at: moved.at, from: moved.from } : null;
  } catch { return null; }
}

/** Replaces the file whole: a reader never sees half of it. */
function writeChannel(dataDir: string, stored: Stored): void {
  const file = join(dataDir, CHANNEL_FILE);
  const temporary = `${file}.tmp`;
  writeFileSync(temporary, `${JSON.stringify(stored.consent ? stored : { channel: stored.channel })}\n`, { mode: 0o600 });
  renameSync(temporary, file);
}

/**
 * Saves the owner's choice: Nightly records the consent the request carried,
 * or keeps the one already there; Release drops it, so a later nightly build
 * without a new confirmation moves again.
 */
export function saveChannel(dataDir: string, channel: ServerChannel, version: string, now = Date.now()): void {
  const consent = channel === 'nightly' ? readChannel(dataDir)?.consent ?? { at: new Date(now).toISOString(), version } : null;
  writeChannel(dataDir, { channel, consent });
}

/** `message` says what the move did, `failed` when it could not save part of it. */
export interface Settled { channel: ServerChannel; moved: Moved | null; consent: boolean; message: string | null; failed: boolean }

/**
 * The rule, at every start of a managed server: a channel in force that is
 * Nightly without consent becomes Release. It names no version, so whichever
 * nightly first starts with this code moves its owner. The marker is created
 * with `wx`, never replaced; a consent keeps Nightly, so a server whose owner
 * confirmed later never moves again.
 */
export function settleChannel(dataDir: string, version: string, now = Date.now()): Settled {
  const stored = readChannel(dataDir);
  const inForce = stored?.channel ?? buildChannel(version);
  if (inForce !== 'nightly' || stored?.consent) return { channel: inForce, moved: readMoved(dataDir), consent: stored?.consent != null, message: null, failed: false };
  const reason = (error: unknown) => error instanceof Error ? error.message : String(error);
  // Release for this run even when the file cannot be saved: the next start tries again.
  try { writeChannel(dataDir, { channel: 'stable', consent: null }); }
  catch (error) { return { channel: 'stable', moved: readMoved(dataDir), consent: false, message: `${join(dataDir, CHANNEL_FILE)}: the move to Release could not be saved: ${reason(error)}`, failed: true }; }
  let message = `${version} followed Nightly without the owner's consent; it now follows Release`;
  let failed = false;
  try { writeFileSync(join(dataDir, MOVED_FILE), `${JSON.stringify({ at: new Date(now).toISOString(), from: version })}\n`, { flag: 'wx', mode: 0o600 }); }
  catch (error) {
    failed = (error as NodeJS.ErrnoException).code !== 'EEXIST';
    message = failed ? `${version} now follows Release; ${join(dataDir, MOVED_FILE)} could not be written: ${reason(error)}`
      : `${version} followed Nightly without the owner's consent; it follows Release again`;
  }
  return { channel: 'stable', moved: readMoved(dataDir), consent: false, message, failed };
}
