import { realpathSync } from 'node:fs';
import { delimiter, isAbsolute, resolve } from 'node:path';
import { launchOf as gitLaunchOf } from './git/command.ts';
import { nodeManagerLaunchPath, nodeManagersApplied } from './providers/node-managers.ts';
import { programBehindWrappers } from './providers/resolve.ts';
import { whichAny } from './providers/which.ts';
import { resolveSpawnCommand } from './spawn-command.ts';

type Env = Record<string, string | undefined>;

/**
 * `program` and `env` it starts with: when `program` lives in a Node a version
 * manager holds, or is a launcher (the BoiteOS one, a tracer, several stacked)
 * whose copy behind it on that PATH does, `env` with that Node first, so the
 * `#!/usr/bin/env node` of the agent and the `npm` or `node` its commands call
 * are its own (`providers/node-managers.ts`). A bare name is the copy the PATH
 * it gets resolves, and comes back as that path when the PATH changed: looked
 * up again with the Node first, it could skip the launcher that answered.
 * Anything else is returned as is: an absent env stays absent (inherited), one
 * without PATH keeps none. A relative or empty PATH entry is read from `cwd`,
 * the child's directory, where its own lookups start.
 */
export function ownNodeLaunch<E extends Env | undefined>(program: string, env: E, cwd = process.cwd()): [string, E] {
  const PATH = (env ?? process.env)['PATH'];
  if (!nodeManagersApplied() || PATH === undefined || program.length === 0) return [program, env];
  const seen = PATH.split(delimiter).map((entry) => (isAbsolute(entry) ? entry : resolve(cwd, entry))).join(delimiter);
  // A path named outright (`./.nvm/.../bin/agent`) is read from the child's directory; a bare name is looked up.
  // The system follows a link before a `..` after it: the path is resolved as it does, not by its text.
  const found = isAbsolute(program) ? program : program.includes('/') ? realpathOr(`${cwd}/${program}`) : resolveSpawnCommand(program, { PATH: seen });
  if (!isAbsolute(found)) return [program, env];
  const own = nodeManagerLaunchPath(found, PATH) ?? nodeManagerLaunchPath(programBehindWrappers(found, seen, cwd), PATH);
  // A bare name a lookup of its own would answer otherwise (a manager's shim Boite passes over) goes by its path too.
  if (own === null) return [isAbsolute(program) || whichAny(program, seen) === found ? program : found, env];
  return [found, { ...(env ?? process.env), PATH: own } as E];
}

/** The env of {@link ownNodeLaunch} for a program named by its path. */
export function withOwnNode<E extends Env | undefined>(program: string, env: E, cwd?: string): E {
  return isAbsolute(program) ? ownNodeLaunch(program, env, cwd)[1] : env;
}

/** The executable and environment a process starts with, for `procs.ts`: git's Windows launch (`git/command.ts`), then `withOwnNode` on the program PATH resolves. */
export function launchOf<E extends Env | undefined>(cmd: string, env: E, cwd?: string): [string, E] {
  const [command, launchEnv] = gitLaunchOf(cmd, env);
  return ownNodeLaunch(command, launchEnv, cwd);
}

function realpathOr(path: string): string {
  try {
    return realpathSync.native(path);
  } catch {
    return path;
  }
}
