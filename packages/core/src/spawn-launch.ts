import { launchOf as gitLaunchOf } from './git/command.ts';
import { nodeManagerLaunchPath } from './providers/node-managers.ts';

type Env = Record<string, string | undefined>;

/**
 * The executable and environment a process starts with, for `procs.ts`. Git
 * gets its Windows launch (`git/command.ts`). A program that lives in a Node a
 * version manager holds starts with that Node first on its PATH, so its
 * `node`, and the `npm` or `node` it calls, are its own
 * (`providers/node-managers.ts`). Anything else keeps its environment, and an
 * absent one stays absent (inherited).
 */
export function launchOf<E extends Env | undefined>(cmd: string, env: E): [string, E] {
  const [command, launchEnv] = gitLaunchOf(cmd, env);
  const PATH = nodeManagerLaunchPath(command, (launchEnv ?? process.env)['PATH']);
  return [command, (PATH === null ? launchEnv : { ...(launchEnv ?? process.env), PATH }) as E];
}
