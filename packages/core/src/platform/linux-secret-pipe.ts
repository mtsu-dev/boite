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
 * Runs in front of the recipient, wherever the launcher put it: it moves to the
 * recipient's folder, says it is ready and names the BoiteOS thread it landed
 * in (empty on the host), and waits for the core's `go <nonce>` on
 * stdin before it becomes the recipient. A launch that fails before the ready
 * line gets nothing on stdin. When exec fails after the go (a program that is
 * not there, a script whose interpreter is missing), the EXIT trap names the
 * nonce, which only the core and this shell know: the recipient never ran and
 * the core leaves the ref unspent. A recipient that started cannot print it.
 * `read` takes stdin a byte at a time, so the value stays whole for the recipient.
 */
const SECRET_PIPE_GATE = 'boite-secret-pipe';
const GATE = `cd -- "$1" || exit 127
shift
printf '${SECRET_PIPE_GATE} ready %s\\n' "\${BOITEOS_THREAD:-}"
IFS= read -r go || exit 126
case "$go" in 'go '?*) nonce=\${go#go } ;; *) exit 126 ;; esac
trap 'printf "${SECRET_PIPE_GATE} %s unstarted\\n" "$nonce"' EXIT
exec "$@"`;

export function linuxSecretPipeRecipient(command: string, args: string[], callerEnv: Record<string, string | undefined>, threadCwd: string, cwd: string) {
  const coreEnv = process.env;
  if (coreEnv.BOITEOS_THREAD || !(coreEnv.BOITEOS_AGENTS_SOCKET || coreEnv.PATH?.split(':').includes(SHIMS))) {
    return { command, args, env: callerEnv };
  }
  // osd verifies the thread checkout and requested cwd against the same
  // project configuration. Only the core may select the launcher and socket.
  const env = { BOITEOS_AGENTS_SOCKET: coreEnv.BOITEOS_AGENTS_SOCKET, PATH: callerEnv.PATH,
    XDG_CONFIG_HOME: callerEnv.XDG_CONFIG_HOME, XDG_DATA_HOME: callerEnv.XDG_DATA_HOME };
  const recipient = ['/bin/sh', '-c', GATE, 'secret-pipe', cwd, command, ...args];
  // Both routes launch from the conversation's folder, where the conversation's
  // own agent starts, so osd lands the recipient wherever it landed that agent:
  // the same thread sandbox, or the host for a project the host runs. A launch
  // from a subfolder could land in a nested project or worktree instead.
  // The plain route cannot tell a configured host project from a folder osd
  // sends to the host because it is in no project (`agents.outside_projects host`):
  // there the gate must name a thread.
  if (plainExec) return { command: '/usr/bin/os', args: ['agent', 'exec', '--', ...recipient], env, cwd: threadCwd, gate: SECRET_PIPE_GATE, needsThread: true };
  return {
    command: '/usr/bin/os',
    cwd: threadCwd,
    args: ['agent', 'exec', '--secret-pipe-report', threadCwd, '--', ...recipient],
    env,
    gate: SECRET_PIPE_GATE,
    versionRefusal,
    // An `os` without the flag exits on its usage before it reads stdin: the same use goes again by the plain route.
    retryOn: 'os' as const,
  };
}
