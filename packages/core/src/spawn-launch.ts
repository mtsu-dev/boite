import { delimiter, dirname, isAbsolute } from 'node:path';
import { launchOf as gitLaunchOf } from './git/command.ts';
import { nodeManagerLaunchPath, nodeManagersApplied } from './providers/node-managers.ts';
import { programBehindWrappers } from './providers/resolve.ts';
import { resolveSpawnCommand } from './spawn-command.ts';

type Env = Record<string, string | undefined>;

/**
 * `env` with the PATH `program` starts with when it lives in a Node a version
 * manager holds, or is a launcher (the BoiteOS one, a tracer, several stacked)
 * whose copy behind it on that PATH does: that Node first, so the
 * `#!/usr/bin/env node` of the agent and the `npm` or `node` its commands call
 * are its own (`providers/node-managers.ts`). A bare name counts as the copy
 * the PATH it gets resolves, when that copy lives in the Node itself: a shell
 * then finds the same one. Anything else keeps `env` as it is: an absent one
 * stays absent (inherited), one without PATH keeps none.
 */
export function withOwnNode<E extends Env | undefined>(program: string, env: E): E {
  return launchWithOwnNode(program, env, false)[1];
}

/**
 * `program` and `env` as {@link withOwnNode} gives them, `program` resolved to
 * its path when that changed the PATH (`resolved`): a bare name looked up
 * again with the Node first could skip the launcher that answered for it.
 */
function launchWithOwnNode<E extends Env | undefined>(program: string, env: E, resolved: boolean): [string, E] {
  const PATH = (env ?? process.env)['PATH'];
  if (!nodeManagersApplied() || PATH === undefined || program.length === 0) return [program, env];
  const bare = !isAbsolute(program);
  const found = bare ? resolveSpawnCommand(program, { PATH }) : program;
  if (!isAbsolute(found)) return [program, env];
  let own = nodeManagerLaunchPath(found, PATH);
  // A shell resolves the bare name again: only the copy in the Node's own `bin` is the one it finds.
  if (bare && !resolved && own !== null && !own.startsWith(`${dirname(found)}${delimiter}`)) own = null;
  if (own === null && (resolved || !bare)) own = nodeManagerLaunchPath(programBehindWrappers(found, PATH), PATH);
  if (own === null) return [program, env];
  return [resolved ? found : program, { ...(env ?? process.env), PATH: own } as E];
}

/** The executable and environment a process starts with, for `procs.ts`: git's Windows launch (`git/command.ts`), then `withOwnNode` on the program PATH resolves. */
export function launchOf<E extends Env | undefined>(cmd: string, env: E): [string, E] {
  const [command, launchEnv] = gitLaunchOf(cmd, env);
  return launchWithOwnNode(command, launchEnv, true);
}
