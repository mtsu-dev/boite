import { readSync } from 'node:fs';

/** The BoiteOS host's service puts its agent shims on the core's PATH. */
const SHIMS = '/usr/lib/boiteos/agents/bin';
const LEGACY_USAGE = /^error: os agent exec: usage: os agent exec (?:\[--secret-pipe <checkout>\] )?-- <program> <args\.\.\.>; next: os agent exec (?:\[--secret-pipe <checkout>\] )?-- <program> <args\.\.\.>(?:\n|$)/;

/**
 * Set once `os` refused the report flag: every BoiteOS `os` runs the plain
 * `os agent exec -- <program> <args...>`, which needs no flag, so the core
 * keeps to it until it restarts.
 */
let plainExec = false;

/** Tests start from a launcher not yet asked. */
export function forgetSecretPipeLauncher(): void {
  plainExec = false;
}

function versionRefusal(fd: number, exitCode: number, stderr: string): 'os' | 'osd' | null {
  if (exitCode !== 125) return null;
  const bytes = Buffer.alloc(3);
  const report = bytes.toString('ascii', 0, readSync(fd, bytes));
  if (report === 'OD') return 'osd';
  // Only CLI builds that reject the new flag can produce this usage without
  // first writing the report header. A recipient may exit 125 with any stderr.
  if (report === '' && LEGACY_USAGE.test(stderr)) {
    plainExec = true;
    return 'os';
  }
  return null;
}

/**
 * Runs in front of the recipient, wherever the launcher put it: it refuses a
 * program that is not there, names the BoiteOS thread it landed in (empty on
 * the host) and waits for the core's go on stdin before it becomes the
 * recipient. The core writes the go, then the value, only into a thread: a
 * launch osd sends to the host, or one that never starts, gets neither.
 * `read` takes stdin a byte at a time, so the value stays whole for the recipient.
 */
const SECRET_PIPE_GATE = 'boite-secret-pipe';
const GATE = `command -v "$1" >/dev/null 2>&1 || { printf 'secret-pipe: %s: no such program\\n' "$1" >&2; exit 127; }
printf '${SECRET_PIPE_GATE} %s\\n' "\${BOITEOS_THREAD:-}"
IFS= read -r go || exit 126
[ "$go" = go ] || exit 126
exec "$@"`;

export function linuxSecretPipeRecipient(command: string, args: string[], callerEnv: Record<string, string | undefined>, threadCwd: string) {
  const coreEnv = process.env;
  if (coreEnv.BOITEOS_THREAD || !(coreEnv.BOITEOS_AGENTS_SOCKET || coreEnv.PATH?.split(':').includes(SHIMS))) {
    return { command, args, env: callerEnv };
  }
  // osd verifies the thread checkout and requested cwd against the same
  // project configuration. Only the core may select the launcher and socket.
  const env = { BOITEOS_AGENTS_SOCKET: coreEnv.BOITEOS_AGENTS_SOCKET, PATH: callerEnv.PATH,
    XDG_CONFIG_HOME: callerEnv.XDG_CONFIG_HOME, XDG_DATA_HOME: callerEnv.XDG_DATA_HOME };
  const recipient = ['/bin/sh', '-c', GATE, 'secret-pipe', command, ...args];
  // The plain route: osd maps the launcher's cwd, which the core sets to the
  // recipient's folder inside the thread checkout, to that thread's sandbox.
  // osd may instead send a folder in no project to the host (`agents.outside_projects host`):
  // the gate tells, and the core then sends nothing.
  if (plainExec) return { command: '/usr/bin/os', args: ['agent', 'exec', '--', ...recipient], env, gate: SECRET_PIPE_GATE };
  return {
    command: '/usr/bin/os',
    args: ['agent', 'exec', '--secret-pipe-report', threadCwd, '--', ...recipient],
    env,
    gate: SECRET_PIPE_GATE,
    versionRefusal,
    // An `os` without the flag exits on its usage before it reads stdin: the same use goes again by the plain route.
    retryOn: 'os' as const,
  };
}
