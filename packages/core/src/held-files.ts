/**
 * Opening a file or a directory of a thread's folder that a check has just
 * resolved, on that inode only: a link swapped in between is refused, and a
 * new file is created inside the directory held, never through a renamed path.
 */
import { constants } from 'node:fs';
import type { FileHandle } from 'node:fs/promises';
import { open } from 'node:fs/promises';
import { refused } from './errors.ts';
import { currentOs } from './paths.ts';

export const NOFOLLOW = constants.O_NOFOLLOW ?? 0;

/** Open the real directory checked a moment ago. The handle stays on that inode if its path is renamed. */
export function openHeldDirectory(real: string, dev: bigint, ino: bigint, what: string, path: string): Promise<FileHandle> {
  return openChecked(real, constants.O_RDONLY | (constants.O_DIRECTORY ?? 0), dev, ino, what, path, 'dir');
}

/**
 * Create `name` inside a directory the caller holds. On Linux the new file is
 * opened through that inode, so renaming the directory onto an outside link
 * cannot redirect it. Elsewhere the fallback path is opened after the inode
 * check; a swap in that gap can still create the file outside.
 */
export async function createExclusiveFile(dir: FileHandle, name: string, fallbackPath: string): Promise<FileHandle> {
  if (name.length === 0 || name === '.' || name === '..' || name.includes('/') || name.includes('\\')) {
    throw refused(`files.write path is not a file name: ${name}`, { what: 'files.write path', path: name });
  }
  const flags = constants.O_WRONLY | constants.O_CREAT | constants.O_EXCL | NOFOLLOW;
  const target = currentOs() === 'linux' ? `/proc/self/fd/${dir.fd}/${name}` : fallbackPath;
  return open(target, flags, 0o666);
}

/** Open the real file checked a moment ago, and refuse a symlink swapped in since. */
export async function openChecked(
  real: string, flags: number, dev: bigint, ino: bigint, what: string, path: string, expect: 'file' | 'dir' = 'file',
): Promise<FileHandle> {
  let handle: FileHandle;
  try {
    handle = await open(real, flags | NOFOLLOW);
  } catch (error) {
    // A file this user may not open so, a system file to save: nothing moved, it is its permissions.
    const code = (error as NodeJS.ErrnoException).code;
    if (code === 'EACCES' || code === 'EPERM') {
      const writes = (flags & (constants.O_WRONLY | constants.O_RDWR)) !== 0;
      throw refused(`${what} cannot be ${writes ? 'written' : 'read'} by this user: ${path}`, { what, path });
    }
    throw refused(`${what} changed while it was opened: ${path}`, { what, path });
  }
  try {
    const stats = await handle.stat({ bigint: true });
    const matches = expect === 'dir' ? stats.isDirectory() : stats.isFile();
    if (!matches || stats.dev !== dev || stats.ino !== ino) {
      throw refused(`${what} changed while it was opened: ${path}`, { what, path });
    }
    return handle;
  } catch (error) {
    await handle.close();
    throw error;
  }
}
