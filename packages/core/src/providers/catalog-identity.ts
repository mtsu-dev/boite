/**
 * What an account's model list was read from, outside what Boite changes
 * itself: the program that answers and the configuration files its descriptor
 * names in `modelSources`. An agent updated in place (`npm i -g`, `brew
 * upgrade`, a new binary copied over the same path) or a configuration edited
 * in a terminal leaves the descriptor, the path and the account as they were,
 * so nothing else tells the cached list apart from the one the agent would
 * answer now.
 *
 * Each file stands for its path, real path, size, modification and change
 * times, inode and device. No content is read: a write in place moves the
 * times (the change time even under `cp -p` or `touch -r`, which a user cannot
 * set), and a replacement by rename moves the inode. A missing file is a value
 * too, so creating one counts. On Windows the inode is NTFS's file index and
 * the change time its ChangeTime, as `fs.stat` reports them there.
 */
import { createHash } from 'node:crypto';
import { realpathSync, statSync } from 'node:fs';
import { isAbsolute, join, posix, win32 } from 'node:path';
import type { Core } from '../core.ts';
import { accountProvider } from './antigravity-cli.ts';
import type { Account, OsProfile, ProviderDescriptor, ProviderModelSource } from '@boite/contracts';
import { museLaunchFiles } from '../drivers/muse/launcher.ts';
import { codexBehindLauncher } from './codex-launcher.ts';
import { agentEnv as piLaunchEnv, configuredAgentDir, piPathFollowsCwd } from '../drivers/pi/mapping.ts';
import { sourcePath } from '../hooks.ts';
import { profileFor, resolveCommand, wrapperChain, type ResolvedCommand } from './resolve.ts';

type FileStamp = [path: string, real: string | null, size: string, mtime: string, ctime: string, ino: string, dev: string] | [path: string, missing: null];

function realpathOr(path: string): string | null {
  try { return realpathSync(path); }
  catch { return null; }
}

/** One file as it stands, following links; the target's real path names where a link now leads. */
export function fileStamp(path: string): FileStamp {
  let stats;
  try { stats = statSync(path, { bigint: true, throwIfNoEntry: false }); }
  catch { stats = undefined; }
  if (stats === undefined) return [path, null];
  return [path, realpathOr(path), String(stats.size), String(stats.mtimeNs), String(stats.ctimeNs), String(stats.ino), String(stats.dev)];
}

/**
 * The files that start the agent: what PATH resolved, the program spawned and
 * the script handed to it (an npm candidate's bin script). A Windows launcher
 * script (`.cmd`, `.bat`, `.ps1`) keeps its own text across an update while the
 * program it starts beside it changes, so its folder counts too: adding or
 * renaming an entry moves a folder's modification time on NTFS and on POSIX.
 */
export function launchFiles(command: Pick<ResolvedCommand, 'executable' | 'prefix' | 'shown'>, platform = process.platform): string[] {
  const path = platform === 'win32' ? win32 : posix;
  const files = [...new Set([command.shown, command.executable, ...command.prefix.filter(arg => path.isAbsolute(arg))])];
  const folders = platform === 'win32' ? files.filter(file => /\.(cmd|bat|ps1)$/i.test(file)).map(file => path.dirname(file)) : [];
  return [...files, ...folders];
}

/** Whether `shared` copies `source` into an isolated account's directory before every spawn. */
function sharedSource(provider: ProviderDescriptor, source: ProviderModelSource): boolean {
  if (source.variable === undefined) return false;
  return (provider.shared ?? []).some(share => share.variable === source.variable &&
    share.paths.some(path => source.path === path || source.path.startsWith(`${path}/`)));
}

/**
 * Where the account's agent reads one source. pi names its folder as pi itself
 * normalizes `PI_CODING_AGENT_DIR` in the environment it starts with, the
 * core's own included: `~`, a `file://` URL and its default folder when the
 * variable is unset; a relative one follows the folder pi starts in.
 */
function ownSourcePath(provider: ProviderDescriptor, source: ProviderModelSource, accountEnv: Record<string, string>): string | null {
  if (provider.protocol === 'pi' && source.variable === 'PI_CODING_AGENT_DIR') {
    const dir = piFolder(accountEnv);
    return dir === null ? null : join(dir, source.path);
  }
  return sourcePath(source, { env: accountEnv });
}

/** pi's own folder for the account, or null when it follows the folder pi starts in. */
function piFolder(accountEnv: Record<string, string>): string | null {
  const dir = configuredAgentDir(piLaunchEnv(accountEnv));
  return piPathFollowsCwd(dir) ? null : dir;
}

/**
 * The model sources of an account, at the paths its agent reads: the account's
 * own when it is isolated, plus the user's copy of a shared one, which an edit
 * reaches first and the account only at its next spawn. A variable that names a
 * relative folder follows the agent's working directory, which the core cannot
 * know here, so it is left out.
 */
export function modelSourceFiles(provider: ProviderDescriptor, accountEnv: Record<string, string>, isolated: boolean): string[] {
  const profile = profileFor(provider);
  const files: string[] = [];
  // Every pi reads its models.json, whatever its descriptor names.
  const piModels = provider.protocol === 'pi' ? piFolder(accountEnv) : null;
  if (piModels !== null) files.push(join(piModels, 'models.json'));
  for (const source of provider.modelSources ?? []) {
    const own = ownSourcePath(provider, source, accountEnv);
    if (own !== null && isAbsolute(own)) files.push(own);
    if (!isolated || !sharedSource(provider, source)) continue;
    const user = sourcePath(source, profile);
    if (user !== null && isAbsolute(user)) files.push(user);
  }
  return [...new Set(files)];
}

/**
 * Every file the agent's next start depends on: its launch files, every copy a
 * wrapper first on PATH (a launcher that caps or sandboxes agents) may run
 * behind it, installs past the first program included, for Codex the native binary each npm launcher among them starts,
 * and for Muse the release record and binary its own launcher picks.
 */
function programFiles(provider: ProviderDescriptor, command: ResolvedCommand): string[] {
  const copies = wrapperChain(command.shown, true);
  const files = [...launchFiles(command), ...copies];
  if (provider.protocol === 'muse') files.push(...museLaunchFiles(command.executable), ...copies.flatMap(copy => museLaunchFiles(copy)));
  // The wrapper may reach any of npm's Codex launchers, each of which starts its own native binary: an update may replace only that.
  if (provider.protocol === 'codex-appserver') {
    for (const copy of copies) {
      const native = codexBehindLauncher(copy);
      if (native !== null) files.push(native);
    }
  }
  return [...new Set(files)];
}

/**
 * The identity of an account's list as it would be read now: a short hash of
 * every launch file and model source. `accountEnv` is the profile's variables
 * for the account (`Accounts.profileEnv`). Starts no program: a candidate whose
 * version is not read yet resolves to nothing until it is, as for a provider
 * that is turned off.
 */
export function catalogIdentity(provider: ProviderDescriptor, accountEnv: Record<string, string>, isolated: boolean): string {
  const profile: OsProfile | undefined = profileFor(provider);
  const command = profile === undefined || profile.executable.length === 0 ? null : resolveCommand(profile, false);
  const stamps = [
    ...(command === null ? [] : programFiles(provider, command)).map(fileStamp),
    null,
    ...modelSourceFiles(provider, accountEnv, isolated).map(fileStamp),
  ];
  return createHash('sha256').update(JSON.stringify(stamps)).digest('base64url');
}

/** Probes and turns must stamp the program this account actually launches. */
export function accountCatalogIdentity(core: Core, provider: ProviderDescriptor, account: Account): string {
  const runtime = accountProvider(core, provider, account);
  return catalogIdentity(runtime, core.accounts.profileEnv(account, runtime), account.isolationDir !== null);
}
