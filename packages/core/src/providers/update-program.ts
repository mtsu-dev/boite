// Where the program an update replaces sits, who may write there, and what its updater runs under.
import { realpathSync } from 'node:fs';
import { userInfo } from 'node:os';
import { delimiter, dirname, isAbsolute, sep } from 'node:path';
import { currentOs } from '../paths.ts';
import { npmInstallOf, unwritableDir } from './npm.ts';
import type { OsProfile } from '@boite/contracts';
import { realpathOr } from './node-managers.ts';
import { programBehindWrappers, resolveCommand, type ResolvedCommand } from './resolve.ts';
import { recheckVersions } from './versions.ts';
import { forgetWhich } from './which.ts';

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

/**
 * {@link programIdentity} of `found`, beside `found` itself, the `shown` PATH
 * resolves, and the real path of the npm prefix the link PATH reaches names,
 * read now: a link repointed later to another prefix sharing one
 * `lib/node_modules` keeps `found` and `program`, not `prefix`, nor does a
 * prefix named through a link of its own (`npm_config_prefix=~/active`) that
 * now leads to another prefix.
 */
export function programAt(found: string, shown: string): { program: string; found: string; shown: string; prefix: string | null } {
  const prefix = npmInstallOf(found)?.prefix;
  return { program: programIdentity(found), found, shown, prefix: prefix === undefined ? null : realpathOr(prefix) };
}

/** The arguments that make a program of `profile` print its version. */
export const versionArgs = (profile: OsProfile): string[] => profile.update?.versionArgs ?? ['--version'];

/** Why an update stops at a reading: the agent no longer runs here (turned off, its descriptor or program gone), so nothing starts it. */
export function goneDuring(name: string, enabled: boolean | undefined): string {
  return `${name} ${enabled === false ? 'was turned off' : 'went away'} during its update, so its version was not read: check again`;
}

/**
 * `read` of the copy `targetOf` names now, both in one call with no reload
 * under way, so a reload cannot put another copy between naming it and
 * starting it (`read` starts the program before it awaits anything). Null
 * when the agent has no copy that runs.
 */
export function readingHere<T, R>(
  providers: { betweenReloads: <W>(write: () => W) => Promise<Awaited<W>> }, targetOf: () => T | null, read: (target: T) => Promise<R>,
): Promise<[R, T] | null> {
  return providers.betweenReloads(() => {
    const target = targetOf();
    return target === null ? null : read(target).then((value): [R, T] => [value, target]);
  });
}

/**
 * `read` of the copy `targetOf` names now, both with no reload under way, so
 * the reading and the copy it is recorded under are one (a reload replacing
 * the descriptor or PATH meanwhile cannot split them). What PATH and the
 * version cache knew is read again first; a candidate that names a major
 * resolves once its program has answered, so the versions settle once when
 * none does. Null when the agent has no copy that runs.
 */
export async function readingNow<T, R>(
  providers: { betweenReloads: <W>(write: () => W) => Promise<Awaited<W>>; settle: (waitMs: number) => Promise<void> },
  waitMs: number, targetOf: () => T | null, read: (target: T) => Promise<R>,
): Promise<[R, T] | null> {
  const reading = (fresh: boolean): Promise<[R, T] | null> => readingHere(providers, () => {
    if (fresh) {
      forgetWhich();
      recheckVersions();
    }
    return targetOf();
  }, read);
  return (await reading(true)) ?? (await providers.settle(waitMs).then(() => reading(false)));
}

/**
 * What starts `program` as a session would: the command PATH resolves, its
 * launcher included, when it leads to `program`; else `program` by its own
 * path, since another copy answering on PATH (one a reload found meanwhile)
 * says nothing of the file an update replaced.
 */
export function startOf(program: string, profile: OsProfile): ResolvedCommand | string {
  const command = resolveCommand(profile, true, true);
  return command !== null && programIdentity(programBehindWrappers(command.shown)) === program ? command : program;
}

/**
 * Whether `now` is still the copy an update was asked for: the same route and
 * program, and the same npm prefix as read when it was asked, since two
 * prefixes can share one `lib/node_modules` and so one program.
 */
export function sameCopy(asked: { route: string; program: string; prefix: string | null }, now: { route: string; program: string; prefix: string | null } | null): boolean {
  return now !== null && now.route === asked.route && now.program === asked.program && now.prefix === asked.prefix;
}

/**
 * Throws when the copy behind a launcher depends on the folder it starts in:
 * a launcher runs the first copy after its own folder on PATH, and a relative
 * or empty entry there is read from each child's own directory, so a session
 * in a project and the update could reach two copies. Only the entries
 * between the launcher's folder and the copy's decide what it runs.
 */
export function assertOneCopy(name: string, target: { shown: string; found: string }, PATH = process.env['PATH'] ?? ''): void {
  const entries = PATH.split(delimiter);
  const holds = (entry: string, dir: string): boolean => isAbsolute(entry) && (entry === dir || realpathOr(entry) === realpathOr(dir));
  const from = entries.findIndex((entry) => holds(entry, dirname(target.shown)));
  const to = entries.findIndex((entry, at) => at > from && holds(entry, dirname(target.found)));
  if (target.shown === target.found || entries.slice(from + 1, to === -1 ? undefined : to).every((entry) => isAbsolute(entry))) return;
  throw new Error(
    `${name} starts through ${target.shown}, and the core's PATH holds a relative or empty entry, so the copy it runs depends on the folder it starts in. ` +
      'Boite does not update it: take that entry out of the core\'s PATH.',
  );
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
 * configuration names, so the updater replaces the copy Boite runs.
 */
export function updaterEnv(program: string, updateEnv: Record<string, string>, npmPrefix?: string): Record<string, string | undefined> {
  const env: Record<string, string | undefined> = {};
  // npm's own install keeps the prefix read before it ran: a release that broke the program also breaks reading it.
  const prefix = npmPrefix ?? npmInstallOf(program)?.prefix ?? null;
  for (const [key, value] of Object.entries(process.env)) {
    if (prefix !== null && key.toLowerCase() === 'npm_config_prefix') continue;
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
