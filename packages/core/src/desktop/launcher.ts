/*
 * How a program reaches a hidden Windows desktop: `boite-core --desktop-exec
 * <WinSta0\name> <program> [args...]` starts it there and waits for it
 * (platform/windows/hidden-desktop.ts). The core runs apps through it, the CLI
 * runs agent-desktop through it, both as ordinary child processes, so the
 * program keeps their job, trace, pipes and exit code.
 */
import { existsSync } from 'node:fs';
import { fileURLToPath } from 'node:url';
import { messageOf } from '../errors.ts';
import { processPlatform } from '../platform/index.ts';

export const DESKTOP_EXEC = '--desktop-exec';
export const CODEX_COMPUTER_USE_HOST = '--codex-computer-use-host';

/** A compiled boite-core embeds its sources; a checkout runs main.ts with bun. */
function compiled(url = import.meta.url): boolean {
  return url.startsWith('file:///$bunfs/') || url.startsWith('file:///B:/~BUN/');
}

/**
 * The command that runs `argv` on the hidden desktop `path`. Under bun the
 * entry is `src/main.ts` from the sources, or `main.js` beside this chunk in
 * the bundle an installed Boite runs.
 */
export function desktopExecCommand(path: string, argv: string[], execPath = process.execPath, isCompiled = compiled()): string[] {
  return [...coreCommand(execPath, isCompiled), DESKTOP_EXEC, path, ...argv];
}

/** This core again, as a child: the executable, and under bun the entry it runs. */
function coreCommand(execPath = process.execPath, isCompiled = compiled()): string[] {
  const entry = isCompiled ? null : ['../main.ts', './main.js'].map(file => fileURLToPath(new URL(file, import.meta.url))).find(existsSync) ?? null;
  return [execPath, ...(entry ? [entry] : [])];
}

/**
 * Windows Codex Computer Use: `boite-core --codex-computer-use-host <package>
 * <helper> <codex>`, the child that loads the official `@oai/sky` client
 * (codex-computer-use/sky-host.ts) so its code never runs inside the core.
 */
export function codexHostCommand(argv: string[], execPath = process.execPath, isCompiled = compiled()): string[] {
  return [...coreCommand(execPath, isCompiled), CODEX_COMPUTER_USE_HOST, ...argv];
}

/** `boite-core --desktop-exec <path> <program> [args...]`: runs it there and exits with its code. */
export async function runDesktopExec([path = '', ...argv]: string[]): Promise<void> {
  try {
    const desktops = await processPlatform.hiddenDesktops?.();
    if (!desktops) throw new Error('this platform has no hidden desktops');
    process.exitCode = desktops.run(path, argv);
  } catch (error) {
    process.stderr.write(`boite-core desktop: ${messageOf(error)}
`);
    process.exitCode = 1;
  }
}
