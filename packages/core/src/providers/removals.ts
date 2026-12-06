/**
 * A local descriptor's removal (`providers.removeLocal`) in files: the descriptor moves aside to `<id>.json.removing`
 * while its reload runs, since the loader reads only `*.json`. Once the reload passed, the file goes; when the disk
 * refuses that (a file held open on Windows), a `<id>.json.removed` mark beside it says the removal stands. A file set
 * aside with no mark is a removal that never finished, and the next start puts it back.
 */
import { existsSync, readdirSync, renameSync, rmSync, writeFileSync } from 'node:fs';
import { join } from 'node:path';
import { messageOf } from '../errors.ts';

export const REMOVING = '.removing';
const REMOVED = '.removed';

type Log = (level: 'warn' | 'error', message: string) => void;

/** Before a removal sets its file aside: what an earlier one of the same id left goes first, its mark with it. Throws when it cannot. */
export function clearRemoval(moved: string): void {
  rmSync(moved, { force: true });
  rmSync(moved.slice(0, -REMOVING.length) + REMOVED, { force: true });
}

/**
 * The reload left the provider out and is about to tell the clients: the file set aside goes, or is marked to go.
 * Throws when neither can be done, so that reload fails and the provider stays, as the next start would put it back.
 */
export function commitRemoval(moved: string, log: Log): void {
  try {
    rmSync(moved, { force: true });
    return;
  } catch (error) {
    const mark = moved.slice(0, -REMOVING.length) + REMOVED;
    try {
      writeFileSync(mark, '');
    } catch (marking) {
      throw new Error(`${moved} could not be deleted (${messageOf(error)}) or marked removed (${messageOf(marking)})`);
    }
    log('warn', `${moved} stays until the next start: ${messageOf(error)}`);
  }
}

/**
 * Before the first load: a file set aside and marked removed goes with its mark, as does one whose descriptor is back
 * under its own name; one with no mark is put back, since its removal never told a client the provider left. Nothing
 * here stops the start: what fails stays and is logged.
 */
export function settleRemovals(dir: string, log: Log): void {
  const names = existsSync(dir) ? readdirSync(dir) : [];
  for (const name of names) {
    if (!name.endsWith(`.json${REMOVING}`)) continue;
    const moved = join(dir, name);
    const file = moved.slice(0, -REMOVING.length);
    const mark = file + REMOVED;
    try {
      if (existsSync(mark) || existsSync(file)) {
        rmSync(moved, { force: true });
        rmSync(mark, { force: true });
      } else {
        renameSync(moved, file);
        log('warn', `${file} is back: the removal that set it aside did not finish`);
      }
    } catch (error) {
      log('warn', `${moved} stays: ${messageOf(error)}`);
    }
  }
  // A mark whose file is gone has nothing left to say.
  for (const name of names) {
    if (!name.endsWith(`.json${REMOVED}`) || existsSync(join(dir, name.slice(0, -REMOVED.length) + REMOVING))) continue;
    try { rmSync(join(dir, name), { force: true }); }
    catch (error) { log('warn', `${join(dir, name)} stays: ${messageOf(error)}`); }
  }
}
