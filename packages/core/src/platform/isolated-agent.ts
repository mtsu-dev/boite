import { existsSync, lstatSync, realpathSync, statSync, writeFileSync } from 'node:fs';
import { dirname, join, relative, sep } from 'node:path';
import { homedir } from 'node:os';
import { linuxToolSeccomp } from './linux-tool-seccomp.ts';

export interface IsolatedAgent {
  executable: string;
  args: string[];
  program: string;
  cwd: string;
  project?: string | null;
  cliDir?: string | null;
  home: string;
  scratch: string;
}

function contains(root: string, file: string): boolean {
  const part = relative(root, file);
  return part !== '..' && !part.startsWith('..' + sep);
}

/** File contents granted to the agent, its shell commands and hooks. Directory
 * names and metadata need separate consideration on each OS. */
function paths(input: IsolatedAgent) {
  const cwd = realpathSync(input.cwd);
  const account = realpathSync(input.home);
  const data = realpathSync(dirname(dirname(input.home)));
  if (lstatSync(input.home).isSymbolicLink() || !contains(data, account) ||
      contains(cwd, data) || contains(data, cwd) || contains(cwd, homedir())) {
    throw Error('dsh requires an isolated account and a project outside the Boite data directory');
  }
  const program = realpathSync(input.program);
  const modules = program.lastIndexOf('/node_modules/');
  const runtime = modules === -1 ? program : program.slice(0, modules) + '/node_modules';
  if (contains(runtime, data)) throw Error('Install dsh outside the Boite data directory');
  const read = new Set([realpathSync(input.executable), runtime]);
  const write = [cwd, account, realpathSync(input.scratch), '/dev/null'];
  // Grant only the registered project's metadata, never a path taken from a
  // writable worktree's .git pointer or a symlink.
  if (input.project) {
    const git = join(realpathSync(input.project), '.git');
    if (existsSync(git) && lstatSync(git).isDirectory() && !contains(data, git) && !contains(git, data)) write.push(git);
  }
  const cli = input.cliDir;
  const binaries = ['node', 'bun', 'cargo', 'rustc', 'rustup'].map(name => Bun.which(name));
  if (cli) {
    binaries.push(join(cli, 'boite'), join(cli, 'boite-core'));
    if (existsSync(join(cli, 'core.ts'))) {
      // The development CLI runs the TypeScript entry with Bun.
      binaries.push(join(cli, '../package.json'), join(cli, '../tsconfig.json'), join(cli, '../../../package.json'),
        join(cli, '../dist'), cli, join(cli, '../src'), join(cli, '../node_modules'), join(cli, '../../contracts'), join(cli, '../../../node_modules'));
    }
  }
  for (const file of binaries) {
    if (!file || !existsSync(file)) continue;
    const target = realpathSync(file);
    if (!contains(target, data) && !contains(data, target)) read.add(target);
  }
  for (const path of ['/usr', '/bin', '/lib', '/lib64', '/sbin', '/etc/ld.so.cache', '/etc/localtime', '/etc/ssl/certs',
    '/etc/hosts', '/etc/nsswitch.conf', '/etc/resolv.conf', '/etc/passwd', '/dev/urandom', '/dev/random', '/dev/zero']) {
    if (existsSync(path) && !contains(realpathSync(path), data) && !contains(data, realpathSync(path))) read.add(realpathSync(path));
  }
  return { read: [...read], write, account };
}

/** util-linux applies Landlock before exec. Missing support must fail closed. */
export function linuxIsolatedAgent(input: IsolatedAgent, cli = false) {
  const { read, write } = paths(input);
  const command = '/usr/bin/setpriv';
  if (!existsSync(command)) throw Error('dsh requires setpriv with Landlock support');
  // The SDK opens and fsyncs every ancestor of DSH_HOME through /. Landlock
  // read-dir on / would grant listings recursively. Leave listings unmediated
  // without granting read-file on those ancestors or their other descendants.
  const ro = 'read-file';
  const rw = ro + ',write-file,remove-file,remove-dir,make-reg,make-dir,make-sym,make-fifo,make-sock,refer,truncate';
  // File permissions alone do not mediate connections to local daemon sockets.
  const filter = join(input.scratch, 'tools.bpf');
  writeFileSync(filter, linuxToolSeccomp(), { flag: 'wx', mode: 0o600 });
  const args = ['--no-new-privs', '--seccomp-filter', filter, '--landlock-access', 'fs:' + rw];
  // Resolved by setpriv before exec, never by the core. Only this CLI's maps.
  if (cli) args.push('--landlock-rule', 'path-beneath:read-file:/proc/self/maps');
  for (const path of [...read, ...write]) {
    const access = statSync(path).isDirectory() ? write.includes(path) ? rw : ro : write.includes(path) ? 'read-file,write-file' : 'read-file';
    args.push('--landlock-rule', 'path-beneath:' + access + ':' + path);
  }
  return { command, args: [...args, '--', input.executable, ...input.args] };
}

export function macosIsolatedAgent(input: IsolatedAgent) {
  const { read, write, account } = paths(input);
  const grant = (paths: string[]) => paths.map(path => '(subpath ' + JSON.stringify(path) + ')').join(' ');
  // The attachment store fsyncs these exact directories. No subtrees here.
  const parents = [];
  for (let dir = dirname(account); ; dir = dirname(dir)) {
    parents.push('(literal ' + JSON.stringify(dir) + ')');
    if (dir === '/') break;
  }
  const policy = ['(version 1)', '(allow default)', '(deny file-read-data file-write* process-info* mach-lookup)',
    '(deny network-outbound)', '(allow network-outbound (remote ip "localhost:*"))',
    '(allow file-read-data ' + parents.join(' ') + ')',
    // Homebrew links Node against other packages. dyld may see the opt link
    // or the resolved Cellar path. Keep configuration and service data private.
    '(allow file-read-data (regex #"^/opt/homebrew/(Cellar/[^/]+/[^/]+/|opt/[^/]+/)?lib/[^/]+[.]dylib$"))',
    '(allow file-read-data (subpath "/System") (subpath "/Library/Apple") ' + grant(read) + ')',
    '(allow file-read-data file-write* ' + grant(write) + ')'].join('\n');
  // Homebrew Node loads openssl.cnf before running any JS. Give it and its
  // children an empty config without granting access to the host's settings.
  return { command: '/usr/bin/sandbox-exec', args: ['-p', policy, input.executable, ...input.args], env: { OPENSSL_CONF: '/dev/null' } };
}
