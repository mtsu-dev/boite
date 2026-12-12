/**
 * A mochi's work folder: where its thread runs (`AgentStore.#createThread`),
 * its tools write and its routines' commands run. It stays on its machine
 * when the mochi moves or merges, so the move window, the merge screen and the
 * notes the mochi reads count it (`WorkFolderCount`), within one bound per
 * look. Measured on Windows (2026-12-09, warm cache): 66 ms for 10,000 files.
 */
import { lstatSync, readdirSync, type Dirent } from 'node:fs';
import { join } from 'node:path';
import { WORK_FOLDER_COUNT_MAX, type WorkFolderCount } from '@boite/contracts';

/** The folder `AgentStore` makes for a mochi's thread. */
export function workFolderOf(dataDir: string, agentId: string): string {
  return join(dataDir, 'agent-workspaces', agentId, `agent-${agentId}`);
}

/** The entries one look may still read: the folders of a merge share one. */
export interface CountBudget { left: number }

export function countBudget(): CountBudget {
  return { left: WORK_FOLDER_COUNT_MAX };
}

/**
 * Its files and their size. A link or junction counts as one file of no
 * size and is never followed, wherever it points; a folder that cannot be
 * read counts as an entry with nothing inside. Null when the folder is
 * missing, is itself a link, or holds no file.
 */
export function countWorkFolder(path: string, budget: CountBudget = countBudget()): WorkFolderCount | null {
  try { if (!lstatSync(path).isDirectory()) return null; } catch { return null; }
  let files = 0, bytes = 0;
  const folders = [path];
  while (folders.length > 0) {
    const folder = folders.pop()!;
    let entries: Dirent[];
    try { entries = readdirSync(folder, { withFileTypes: true }); } catch { continue; }
    for (const entry of entries) {
      if (budget.left <= 0) return { files, bytes, more: true };
      budget.left -= 1;
      const full = join(folder, entry.name);
      if (entry.isSymbolicLink()) { files += 1; continue; }
      if (entry.isDirectory()) { folders.push(full); continue; }
      files += 1;
      if (entry.isFile()) {
        try { bytes += lstatSync(full).size; } catch { /* removed since the folder was listed */ }
      }
    }
  }
  return files === 0 ? null : { files, bytes, more: false };
}
