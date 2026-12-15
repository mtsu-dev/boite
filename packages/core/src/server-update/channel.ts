/**
 * The channel a managed server follows, and the move of a server that
 * followed Nightly without its owner's consent. The rule is the desktop
 * app's (apps/shell/src-tauri/src/updater/consent.rs): Nightly is followed
 * only on a confirmation, and a nightly build without one moves to Release
 * at its start, with a marker written once and never replaced. The marker is
 * history; the move under way is a flag stored with the channel.
 * docs/internals/server.md#update-channel
 */
import { linkSync, readFileSync, renameSync, rmSync, writeFileSync } from 'node:fs';
import { join } from 'node:path';

export type ServerChannel = 'stable' | 'nightly';

/** Beside `server-update-result.json` in the data directory. */
export const CHANNEL_FILE = 'server-update-channel.json';
export const MOVED_FILE = 'server-moved-to-release.json';

export interface Consent { at: string; version: string }
export interface Moved { at: string; from: string }
/**
 * `moving` is the move under way, saved in the same write as the channel it
 * changed: it drives the install of the Release and lets a start cut short
 * before the marker publish it. Any choice of channel drops it.
 */
interface Stored { channel: ServerChannel; consent: Consent | null; moving: Moved | null }

export const buildChannel = (version: string): ServerChannel => version.includes('-nightly.') ? 'nightly' : 'stable';

const validConsent = (value: unknown): Consent | null => {
  const consent = value as Partial<Consent> | null;
  return consent && typeof consent.at === 'string' && consent.at && typeof consent.version === 'string' && consent.version
    ? { at: consent.at, version: consent.version } : null;
};

const validMoved = (value: unknown): Moved | null => {
  const moved = value as Partial<Moved> | null;
  return moved && typeof moved.at === 'string' && typeof moved.from === 'string' ? { at: moved.at, from: moved.from } : null;
};

/** The stored choice, null when the file is absent or unreadable: the build's channel is then in force. */
export function readChannel(dataDir: string): Stored | null {
  try {
    const stored = JSON.parse(readFileSync(join(dataDir, CHANNEL_FILE), 'utf8')) as { channel?: unknown; consent?: unknown; moving?: unknown };
    if (stored.channel !== 'stable' && stored.channel !== 'nightly') return null;
    return { channel: stored.channel, consent: validConsent(stored.consent), moving: stored.channel === 'stable' ? validMoved(stored.moving) : null };
  } catch { return null; }
}

export function readMoved(dataDir: string): Moved | null {
  try { return validMoved(JSON.parse(readFileSync(join(dataDir, MOVED_FILE), 'utf8'))); }
  catch { return null; }
}

/** Replaces the file whole: a reader never sees half of it. */
function writeChannel(dataDir: string, stored: Stored): void {
  const file = join(dataDir, CHANNEL_FILE);
  const temporary = `${file}.tmp`;
  const { channel, consent, moving } = stored;
  writeFileSync(temporary, `${JSON.stringify({ channel, ...(consent ? { consent } : {}), ...(moving ? { moving } : {}) })}\n`, { mode: 0o600 });
  renameSync(temporary, file);
}

/**
 * Publishes the marker whole and never over a valid one: written aside, then
 * linked to its name, which fails when the name exists. Only an unreadable
 * marker is replaced. True when this call published it.
 */
function publishMoved(dataDir: string, moved: Moved): boolean {
  if (readMoved(dataDir)) return false;
  const file = join(dataDir, MOVED_FILE);
  const temporary = `${file}.${process.pid}.tmp`;
  writeFileSync(temporary, `${JSON.stringify(moved)}\n`, { mode: 0o600 });
  try {
    try { linkSync(temporary, file); }
    catch (error) {
      if ((error as NodeJS.ErrnoException).code !== 'EEXIST') throw error;
      if (readMoved(dataDir)) return false;
      renameSync(temporary, file);
    }
    return true;
  } finally { rmSync(temporary, { force: true }); }
}

/**
 * Saves the owner's choice: Nightly records the consent the request carried,
 * or keeps the one already there; Release drops it, so a later nightly build
 * without a new confirmation moves again. Either ends a move under way: the
 * owner chose, so nothing installs by itself.
 */
export function saveChannel(dataDir: string, channel: ServerChannel, version: string, now = Date.now()): void {
  const consent = channel === 'nightly' ? readChannel(dataDir)?.consent ?? { at: new Date(now).toISOString(), version } : null;
  writeChannel(dataDir, { channel, consent, moving: null });
}

/**
 * `moved` is the marker, history; `moving` the move under way, null once a
 * release build runs. `message` says what the start did, `failed` when it
 * could not save part of it.
 */
export interface Settled { channel: ServerChannel; moved: Moved | null; moving: Moved | null; consent: boolean; message: string | null; failed: boolean }

/**
 * The rule, at every start of a managed server: a Nightly build with no
 * channel file becomes Release, with the move under way saved in the same
 * write. It names no version, so whichever nightly first starts with
 * this code moves its owner. The marker follows, published once and never
 * replaced; a consent keeps Nightly, so a server whose owner confirmed later
 * never moves again. A stored Nightly without consent was written by hand and
 * counts as one; when that consent cannot be saved, Nightly stays in force for
 * the run and the next start saves it.
 */
export function settleChannel(dataDir: string, version: string, now = Date.now()): Settled {
  const stored = readChannel(dataDir);
  const inForce = stored?.channel ?? buildChannel(version);
  const reason = (error: unknown) => error instanceof Error ? error.message : String(error);
  const settled = (moving: Moved | null, message: string | null, failed: boolean): Settled =>
    ({ channel: inForce === 'nightly' && stored?.consent ? 'nightly' : 'stable', moved: readMoved(dataDir), moving, consent: stored?.consent != null, message, failed });
  if (stored?.channel === 'nightly' && !stored.consent) {
    // Boite writes Nightly only with a consent, so this file was written by hand, by whoever may write the data
    // directory: the owner's choice, as a confirmed Switch to Nightly is. A 2.0.0 CLI has no `server channel`.
    const consent = { at: new Date(now).toISOString(), version };
    const chose = `${join(dataDir, CHANNEL_FILE)} names Nightly without a consent, as only a hand edit writes it: that choice is the owner's consent`;
    const kept = (message: string, failed: boolean): Settled => ({ channel: 'nightly', moved: readMoved(dataDir), moving: null, consent: true, message, failed });
    try { writeChannel(dataDir, { channel: 'nightly', consent, moving: null }); }
    catch (error) { return kept(`${chose}, which could not be saved: ${reason(error)}`, true); }
    return kept(chose, false);
  }
  if (inForce === 'nightly' && !stored?.consent) {
    // The channel and the move go in one write, so a start cut short before the marker still knows it moved.
    const moving = { at: new Date(now).toISOString(), from: version };
    // Release for this run even when the file cannot be saved: the next start tries again.
    try { writeChannel(dataDir, { channel: 'stable', consent: null, moving }); }
    catch (error) { return settled(moving, `${join(dataDir, CHANNEL_FILE)}: the move to Release could not be saved: ${reason(error)}`, true); }
    try {
      return settled(moving, publishMoved(dataDir, moving) ? `${version} followed Nightly without the owner's consent; it now follows Release`
        : `${version} followed Nightly without the owner's consent; it follows Release again`, false);
    } catch (error) { return settled(moving, `${version} now follows Release; ${join(dataDir, MOVED_FILE)} could not be written: ${reason(error)}`, true); }
  }
  if (inForce !== 'stable' || !stored?.moving) return { ...settled(null, null, false), channel: inForce };
  // A release build runs: the move is over, and the marker stays as its history.
  if (buildChannel(version) === 'stable') {
    try { writeChannel(dataDir, { ...stored, moving: null }); } catch { /* Ignored by a release build; the next start drops it. */ }
    return settled(null, null, false);
  }
  // A start cut short after the channel was saved finishes publishing the marker.
  try {
    return settled(stored.moving, publishMoved(dataDir, stored.moving) ? `${version} moved to Release at an earlier start; its marker is now written` : null, false);
  } catch (error) { return settled(stored.moving, `${join(dataDir, MOVED_FILE)} could not be written: ${reason(error)}`, true); }
}
