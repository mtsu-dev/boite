import { isAbsolute } from 'node:path';
import { launchOf as gitLaunchOf } from './git/command.ts';
import { nodeManagerLaunchPath, nodeManagersApplied } from './providers/node-managers.ts';
import { wrapperChain } from './providers/resolve.ts';

type Env = Record<string, string | undefined>;

/**
 * `env` with the PATH `program` starts with when it lives in a Node a version
 * manager holds, or is a launcher (the BoiteOS one, a tracer) whose next copy
 * on PATH, the one it runs, does: that Node first, so the `#!/usr/bin/env node` of the agent and
 * the `npm` or `node` its commands call are its own
 * (`providers/node-managers.ts`). Anything else keeps `env` as it is, and an
 * absent one stays absent (inherited).
 */
export function withOwnNode<E extends Env | undefined>(program: string, env: E): E {
  if (!nodeManagersApplied() || !isAbsolute(program)) return env;
  const PATH = (env ?? process.env)['PATH'];
  // Only the copy the launcher runs itself: a script behind it that is no manager's may run anything.
  const next = wrapperChain(program)[0];
  const own = nodeManagerLaunchPath(program, PATH) ?? (next === undefined ? null : nodeManagerLaunchPath(next, PATH));
  return (own === null ? env : { ...(env ?? process.env), PATH: own }) as E;
}

/** The executable and environment a process starts with, for `procs.ts`: git's Windows launch (`git/command.ts`), then `withOwnNode`. */
export function launchOf<E extends Env | undefined>(cmd: string, env: E): [string, E] {
  const [command, launchEnv] = gitLaunchOf(cmd, env);
  return [command, withOwnNode(command, launchEnv)];
}
