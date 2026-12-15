import { lstatSync, realpathSync, statSync } from 'node:fs';
import { homedir } from 'node:os';
import { basename, dirname, isAbsolute, join, sep } from 'node:path';
import { pathInside } from '@boite/contracts';

const WINDOWS = process.platform === 'win32';

/**
 * The absolute path a file tool reaches, a relative one read from the conversation's folder; null for an empty one.
 * Its `..` stay: only the disk can say where one leads once a link stands before it.
 */
export function reachedPath(cwd: string, named: string): string | null {
  if (named.trim().length === 0) return null;
  return isAbsolute(named) ? named : `${cwd}${sep}${named}`;
}

/** Is there an entry at `path`, even a link that leads nowhere? */
function present(path: string): boolean {
  try {
    lstatSync(path);
    return true;
  } catch {
    return false;
  }
}

/**
 * Where a path really lands: its deepest existing part through the system's
 * realpath, which follows each link before a `..`, then the names still to be
 * made. Null when that is ambiguous: a `..` among those names, or an entry that
 * exists yet does not resolve (a dangling or looping link, an unreadable folder).
 */
export function realReach(path: string): string | null {
  const missing: string[] = [];
  let existing = path;
  for (;;) {
    try {
      const real = realpathSync.native(existing);
      return missing.includes('..') ? null : join(real, ...missing.reverse());
    } catch {
      if (present(existing)) return null;
      const parent = dirname(existing);
      if (parent === existing) return null;
      missing.push(basename(existing));
      existing = parent;
    }
  }
}

/**
 * The folder "Always in <folder>" grants for that path, links followed: an
 * existing directory itself, else the parent. Never a filesystem root or the
 * home folder, also when either is reached through a link, which would allow
 * the tool nearly everywhere. The grant keeps this real folder.
 */
export function offeredFolder(path: string, home = homedir()): string | null {
  const real = realReach(path);
  if (real === null) return null;
  let folder = dirname(real);
  try {
    if (statSync(real).isDirectory()) folder = real;
  } catch {
    // A file still to be written: its parent.
  }
  if (dirname(folder) === folder) return null;
  const realHome = realReach(home) ?? home;
  if (pathInside(folder, realHome, WINDOWS) && pathInside(realHome, folder, WINDOWS)) return null;
  return folder;
}

/**
 * Does the call's path, followed through its links, fall inside the granted
 * folder? The folder is the real one kept at grant time and is not followed
 * again: a link put in its place later does not move the grant. An ambiguous path never does.
 */
export function folderCovers(folder: string, path: string): boolean {
  const real = realReach(path);
  return real !== null && pathInside(real, folder, WINDOWS);
}
