// Where the program an update replaces sits, who may write there, and what its updater runs under.
import { realpathSync } from 'node:fs';
import { userInfo } from 'node:os';
import { sep } from 'node:path';
import { currentOs } from '../paths.ts';
import { PROXY_KEY_ENV, PROXY_URL_ENV } from '../subscription-proxy/config.ts';
import { npmInstallOf, unwritableDir } from './npm.ts';

/** True when the path sits under that directory, a sibling sharing its first letters left out. */
export function inside(dir: string, path: string): boolean {
  const fold = (value: string): string => (currentOs() === 'linux' ? value : value.toLowerCase());
  return fold(path).startsWith(fold(dir.endsWith(sep) ? dir : dir + sep));
}

/**
 * Which copy of an agent a reading belongs to: the program with its links
 * followed, so `~/.local/bin/claude` moved from an npm install to a native one
 * is another program even though its path did not change.
 */
export function programIdentity(program: string): string {
  try {
    return realpathSync(program);
  } catch {
    return program;
  }
}

/** The account the core runs as, for a message about what it may write. */
export function whoRuns(): string {
  try {
    return userInfo().username;
  } catch {
    return 'the core\'s user';
  }
}

/**
 * The environment an agent's own program runs under here. An npm install is
 * updated by `npm install -g`, which writes under npm's configured prefix: it
 * is pointed at the prefix the running copy lives in, whatever the user's npm
 * configuration names, so the updater replaces the copy Boite runs. The
 * gateway's address and key, which the core may have inherited from an agent
 * that started it, never reach an updater or a version read.
 */
export function updaterEnv(program: string, updateEnv: Record<string, string>, npmPrefix?: string): Record<string, string | undefined> {
  const env: Record<string, string | undefined> = {};
  // npm's own install keeps the prefix read before it ran: a release that broke the program also breaks reading it.
  const prefix = npmPrefix ?? npmInstallOf(program)?.prefix ?? null;
  for (const [key, value] of Object.entries(process.env)) {
    if (prefix !== null && key.toLowerCase() === 'npm_config_prefix') continue;
    if (key.toUpperCase() === PROXY_URL_ENV || key.toUpperCase() === PROXY_KEY_ENV) continue;
    env[key] = value;
  }
  if (prefix !== null) env['npm_config_prefix'] = prefix;
  return { ...env, ...updateEnv };
}

/**
 * Refuses, before anything runs, an npm install this user cannot replace: a
 * copy root installed system-wide would otherwise run its updater for nothing
 * and bury the one fact that matters in npm's output.
 */
export function assertNpmWritable(name: string, program: string): void {
  const install = npmInstallOf(program);
  const denied = install === null ? null : unwritableDir(install);
  if (install === null || denied === null) return;
  const user = whoRuns();
  throw new Error(
    `${name} is installed under ${install.prefix}, and ${user} cannot write ${denied}, so its updater cannot replace it. ` +
      `Install it under an npm prefix ${user} owns and put that prefix's bin directory first on the core's PATH.`,
  );
}
