/**
 * Muse Code's own launcher, on Linux a shell script and on Windows `muse.cmd`,
 * runs a versioned binary beside it: `.muse-version` names the release and
 * `muse-bin-<version>` (`.exe` on Windows) is what starts. An update writes a
 * new binary and the record, leaving the launcher as it was.
 */
import { readFileSync } from 'node:fs';
import { dirname, join } from 'node:path';

/** The record beside a launcher that names the release it starts. */
export function museVersionRecord(launcher: string): string {
  return join(dirname(launcher), '.muse-version');
}

/** The release the record beside `launcher` names, or null when there is none or it is not a version. */
export function museRecordedVersion(launcher: string): string | null {
  let version: string;
  try { version = readFileSync(museVersionRecord(launcher), 'utf8').trim(); }
  catch { return null; }
  return /^[\w.-]+$/.test(version) ? version : null;
}

/** The binary the launcher starts for `version`. */
export function museBinary(launcher: string, version: string, windows: boolean): string {
  return join(dirname(launcher), `muse-bin-${version}${windows ? '.exe' : ''}`);
}

/** What a launcher's next start depends on besides itself: its record and the binary the record names. */
export function museLaunchFiles(launcher: string, windows = process.platform === 'win32'): string[] {
  const version = museRecordedVersion(launcher);
  return [museVersionRecord(launcher), ...(version === null ? [] : [museBinary(launcher, version, windows)])];
}
