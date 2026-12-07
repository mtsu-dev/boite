import { basename, delimiter, dirname, isAbsolute, join } from 'node:path';
import { launchOf as gitLaunchOf } from './git/command.ts';
import { nodeManagerLaunchPath, nodeManagersApplied } from './providers/node-managers.ts';
import { programBehindWrappers, systemPath } from './providers/resolve.ts';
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
  const seen = PATH.split(delimiter).map((entry) => (isAbsolute(entry) ? entry : systemPath(`${cwd}/${entry}`))).join(delimiter);
  // A path named outright (`./.nvm/.../bin/agent`) is read from the child's directory; a bare name is looked up.
  // Its folder is resolved as the system does (a link before a `..` is followed first); its last part stays, since a
  // program can act on the name it was started by (a mise shim, a link to a multi-call binary).
  const named = !isAbsolute(program) && program.includes('/') ? `${cwd}/${program}` : null;
  const folder = named === null ? null : systemPath(dirname(named));
  const found = named !== null ? (folder === dirname(named) ? named : join(folder!, basename(named))) : isAbsolute(program) ? program : resolveSpawnCommand(program, { PATH: seen });
  if (!isAbsolute(found)) return [program, env];
  // The copy a launcher runs decides the Node, wherever the launcher sits (a script in an nvm version's `bin` that hands
  // over to fnm's copy runs fnm's Node); a program that is no launcher is its own copy.
  // A program the core picked by its path is followed from its own folder; a bare name is the copy the child's PATH resolves.
  // The chain reads relative entries itself: from the core's folder for that pick, from the child's after it.
  const own = nodeManagerLaunchPath(programBehindWrappers(found, PATH, cwd, isAbsolute(program)), PATH);
  // A bare name a lookup of its own would answer otherwise (a manager's shim Boite passes over) goes by its path too.
  if (own === null) return [program.includes('/') || whichAny(program, seen) === found ? program : found, env];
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
