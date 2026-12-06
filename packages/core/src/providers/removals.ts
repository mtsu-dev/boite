/**
 * A local descriptor's removal (`providers.removeLocal`) in files: the descriptor moves aside to `<id>.json.removing`
 * while its reload runs, since the loader reads only `*.json`. The decision that the removal stands is a journal
 * setting written in the reload's own transaction (`commitRemoval`), so it commits or rolls back with that reload's
 * default accounts; the file goes only once that transaction committed. A file set aside with no such setting is a
 * removal that never finished, and the next start puts it back.
 */
import { existsSync, readdirSync, renameSync, rmSync } from 'node:fs';
import { basename, join } from 'node:path';
import { messageOf } from '../errors.ts';
import type { Journal } from '../journal.ts';

export const REMOVING = '.removing';
const PREFIX = 'provider-removed:';
/** Keyed by the descriptor's file name, which is all a start sees of a file set aside. */
const keyOf = (moved: string) => PREFIX + basename(moved).slice(0, -REMOVING.length);

type Log = (level: 'warn' | 'error', message: string) => void;

/** The sweep runs at each turn of the reload queue: what keeps failing is logged once per path until it works again. */
const warned = new Set<string>();
const warnOnce = (log: Log, path: string, message: string): void => {
  if (warned.has(path)) return;
  warned.add(path);
  log('warn', message);
};

/** Before a removal sets its file aside: what an earlier one of the same file left goes first. Throws when it cannot. */
export function clearRemoval(journal: Journal, moved: string): void {
  rmSync(moved, { force: true });
  journal.deleteSetting(keyOf(moved));
}

/** In the reload's transaction, before any client hears of it: the removal stands, and the next start keeps it so. */
export function commitRemoval(journal: Journal, moved: string): void {
  journal.setSetting(keyOf(moved), true);
}

/** After that transaction committed: the file goes, then its setting; a file the disk keeps (held open) goes at the next start. */
export function finishRemoval(journal: Journal, moved: string, log: Log): void {
  try {
    rmSync(moved, { force: true });
    journal.deleteSetting(keyOf(moved));
  } catch (error) {
    log('warn', `${moved} stays until the next start: ${messageOf(error)}`);
  }
}

/**
 * Before the first load: a file set aside whose removal the journal recorded goes, as does one whose descriptor is
 * back under its own name; one with no record is put back, since no client heard its provider leave. A record whose
 * file is gone goes too. Nothing here stops the start: what fails stays and is logged.
 */
export function settleRemovals(dir: string, journal: Journal, log: Log): void {
  let names: string[];
  try {
    names = readdirSync(dir);
    warned.delete(dir);
  } catch (error) {
    // Only a folder that is not there is empty. Unseen files are not judged: a record whose file only cannot be seen
    // (a folder, or one above it, that cannot be read or crossed) must stay, or that file comes back later.
    if ((error as NodeJS.ErrnoException).code === 'ENOENT') names = [];
    else {
      warnOnce(log, dir, `${dir} could not be read for removals left behind: ${messageOf(error)}`);
      return;
    }
  }
  for (const name of names) {
    if (!name.endsWith(`.json${REMOVING}`)) continue;
    const moved = join(dir, name);
    const file = moved.slice(0, -REMOVING.length);
    try {
      if (journal.getSetting(keyOf(moved)) === true || existsSync(file)) {
        rmSync(moved, { force: true });
        journal.deleteSetting(keyOf(moved));
      } else {
        renameSync(moved, file);
        log('warn', `${file} is back: the removal that set it aside did not finish`);
      }
      warned.delete(moved);
    } catch (error) {
      warnOnce(log, moved, `${moved} stays: ${messageOf(error)}`);
    }
  }
  try {
    const records = journal.db.query(`SELECT key FROM settings WHERE key LIKE '${PREFIX}%'`).all() as { key: string }[];
    for (const { key } of records) {
      // Judged on the names read: a file listed but out of reach (a folder that cannot be crossed) keeps its record.
      if (!names.includes(key.slice(PREFIX.length) + REMOVING)) journal.deleteSetting(key);
    }
  } catch (error) {
    log('warn', `removal records stay: ${messageOf(error)}`);
  }
}
