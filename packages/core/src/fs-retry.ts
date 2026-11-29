import { chmod, lstat, readdir, rm } from 'node:fs/promises';
import { join } from 'node:path';

/** The codes a directory still held by an exiting process answers on Windows. */
const BUSY = new Set(['EBUSY', 'EPERM', 'ENOTEMPTY']);

/**
 * Gives the owner back the right to list and empty every folder under `path`. A tool
 * killed before its cleanup can leave a folder of mode 000 behind (a test of unreadable
 * folders did, in an agent's TMPDIR), and nothing removes it until it is readable again.
 */
async function unlock(path: string): Promise<void> {
  const info = await lstat(path).catch(() => null);
  if (!info?.isDirectory()) return;
  await chmod(path, (info.mode & 0o7777) | 0o700).catch(() => undefined);
  for (const name of await readdir(path).catch(() => [])) await unlock(join(path, name));
}

/**
 * Removes a scratch directory, waiting out a process that still holds it.
 * Bun's `rm` ignores `maxRetries` and `retryDelay`, so this loops itself. It
 * never throws: a directory left behind is logged, and must not replace the
 * result of the work that used it.
 */
export async function removeDir(path: string, log?: (message: string) => void, attempts = 20, delayMs = 100): Promise<boolean> {
  let unlocked = false;
  for (let attempt = 1; ; attempt += 1) {
    try {
      await rm(path, { recursive: true, force: true });
      return true;
    } catch (error) {
      const code = (error as NodeJS.ErrnoException).code ?? '';
      // Linux answers EACCES on a folder of mode 000; macOS answers EPERM or ENOTEMPTY,
      // the same codes a busy folder gives on Windows, so any first failure unlocks.
      if (process.platform !== 'win32' && !unlocked) {
        unlocked = true;
        await unlock(path);
        continue;
      }
      if (!BUSY.has(code) || attempt >= attempts) {
        log?.(`could not remove ${path} (${code || (error instanceof Error ? error.message : String(error))}); it stays behind`);
        return false;
      }
      await Bun.sleep(delayMs);
    }
  }
}
