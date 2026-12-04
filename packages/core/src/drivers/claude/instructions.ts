import { readFileSync, readdirSync, realpathSync, statSync } from 'node:fs';
import { basename, dirname, isAbsolute, join, relative, resolve, sep } from 'node:path';

/** The instruction files Claude Code reads in every folder from the working directory up. */
const FILES = ['AGENTS.md', 'CLAUDE.md', 'CLAUDE.local.md', join('.claude', 'CLAUDE.md')];
const RULES = join('.claude', 'rules');
const MAX_RULES = 200;

const isFile = (path: string) => statSync(path, { throwIfNoEntry: false })?.isFile() === true;

/**
 * The main checkout's instruction files that a linked worktree inside it also
 * has, for the session's `claudeMdExcludes`.
 *
 * Claude Code reads instruction files from the working directory up to the
 * filesystem root, so a worktree under `<project>/.boite/worktrees` also gets
 * the project's own `AGENTS.md`: the same file twice, the second as the main
 * checkout has it rather than as the branch does. The CLI skips that copy
 * only when the worktree's git common dir is `<project>/.git`; a sandbox that
 * gives the thread a common dir of its own (BoiteOS) loses the match and
 * every turn carries both. The worktree's `.git` file still names its real
 * git dir, so the main checkout is found from it here.
 *
 * A file the worktree lacks (an untracked `CLAUDE.local.md`) stays: only the
 * project root has it.
 */
export function duplicateInstructions(cwd: string): string[] {
  try {
    const worktree = linkedWorktreeOf(resolve(cwd));
    if (worktree === null) return [];
    const main = mainCheckoutOf(worktree);
    if (main === null) return [];
    const inside = relative(realpathSync(main), realpathSync(worktree));
    if (inside === '' || inside.split(sep)[0] === '..' || isAbsolute(inside)) return [];
    return [...FILES, ...rulesOf(main)]
      .filter(file => isFile(join(main, file)) && isFile(join(worktree, file)))
      .map(file => join(main, file));
  } catch {
    return [];
  }
}

/** The nearest folder from `cwd` up with a `.git` entry, when that entry is a linked worktree's file. */
function linkedWorktreeOf(cwd: string): string | null {
  for (let dir = cwd; ; dir = dirname(dir)) {
    const git = statSync(join(dir, '.git'), { throwIfNoEntry: false });
    if (git !== undefined) return git.isFile() ? dir : null;
    if (dirname(dir) === dir) return null;
  }
}

/** `gitdir: <project>/.git/worktrees/<name>` gives `<project>`. */
function mainCheckoutOf(worktree: string): string | null {
  const line = /^gitdir:\s*(.+?)\s*$/m.exec(readFileSync(join(worktree, '.git'), 'utf8'));
  if (!line) return null;
  const gitdir = resolve(worktree, line[1]!);
  const common = dirname(dirname(gitdir));
  if (basename(dirname(gitdir)) !== 'worktrees' || basename(common) !== '.git') return null;
  return dirname(common);
}

/** Every `.md` under the main checkout's `.claude/rules`, relative to it. */
function rulesOf(main: string): string[] {
  const found: string[] = [];
  // Links are not followed (`isDirectory` of a dirent), so the walk cannot loop.
  const walk = (dir: string) => {
    for (const entry of readdirSync(join(main, dir), { withFileTypes: true }).sort((a, b) => a.name.localeCompare(b.name))) {
      if (found.length >= MAX_RULES) return;
      const path = join(dir, entry.name);
      if (entry.isDirectory()) walk(path);
      else if (entry.isFile() && entry.name.endsWith('.md')) found.push(path);
    }
  };
  if (statSync(join(main, RULES), { throwIfNoEntry: false })?.isDirectory()) walk(RULES);
  return found;
}
