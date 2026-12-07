import { execFileSync } from 'node:child_process';
import { chmodSync, mkdirSync, mkdtempSync, readFileSync, readlinkSync, realpathSync, renameSync, rmSync, symlinkSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { basename, dirname, join, relative } from 'node:path';
import { afterEach, beforeEach, describe, expect, test } from 'bun:test';
import type { OsProfile } from '@boite/contracts';
import { nodeManagerDirs, nodeManagerLaunchPath, nodeManagerOf, nodeManagersApplied, pathWithNodeManagers, refreshNodeManagers, useNodeManagers } from '../src/providers/node-managers.ts';
import { npmInstallOf } from '../src/providers/npm.ts';
import { npmUpdate } from '../src/providers/update-npm.ts';
import { Bus } from '../src/bus.ts';
import { Journal } from '../src/journal.ts';
import { createPosixPlatform } from '../src/platform/posix.ts';
import { ProcRegistry } from '../src/procs.ts';
import { ownNodeLaunch, withOwnNode } from '../src/spawn-launch.ts';
import { ProviderRegistry } from '../src/providers/loader.ts';
import { programBehindWrappers, resolveCommand, setProbeDirectory } from '../src/providers/resolve.ts';
import { forgetWhich, which } from '../src/providers/which.ts';

const posix = process.platform !== 'win32';
/** What a desktop launch inherits on Linux, before the shell appends its own directories. */
const DESKTOP_PATH = '/usr/local/bin:/usr/bin:/bin';
/** The npm-published agents, as `npm install -g` lays them out in a Node prefix. */
const CLIS = [
  { pkg: '@anthropic-ai/claude-code', bin: 'claude' },
  { pkg: '@openai/codex', bin: 'codex' },
  { pkg: 'opencode-ai', bin: 'opencode' },
  { pkg: '@earendil-works/pi-coding-agent', bin: 'pi' },
];

let home: string;
let savedPath: string | undefined;

function file(path: string, text: string, mode = 0o644): void {
  mkdirSync(dirname(path), { recursive: true });
  writeFileSync(path, text);
  chmodSync(path, mode);
}

function link(target: string, path: string): void {
  mkdirSync(dirname(path), { recursive: true });
  symlinkSync(target, path);
}

/** A Node install with the agents installed globally into it; returns its `bin`. */
function prefix(dir: string): string {
  file(join(dir, 'bin', 'node'), '#!/bin/sh\nexit 0\n', 0o755);
  for (const cli of CLIS) {
    const pkgDir = join(dir, 'lib', 'node_modules', ...cli.pkg.split('/'));
    file(join(pkgDir, 'package.json'), JSON.stringify({ name: cli.pkg, version: '1.0.0', bin: { [cli.bin]: 'cli.js' } }));
    file(join(pkgDir, 'cli.js'), '#!/usr/bin/env node\n', 0o755);
    link(join('..', 'lib', 'node_modules', ...cli.pkg.split('/'), 'cli.js'), join(dir, 'bin', cli.bin));
  }
  return join(dir, 'bin');
}

function dirs(env: Record<string, string | undefined> = {}, os: 'linux' | 'macos' = 'linux'): string[] {
  return nodeManagerDirs({ home, env, os });
}

function shippedLinux(id: string): OsProfile {
  const raw = JSON.parse(readFileSync(join(import.meta.dir, `../src/providers/shipped/${id}.json`), 'utf8')) as { profiles: { linux: OsProfile } };
  return raw.profiles.linux;
}

beforeEach(() => {
  home = mkdtempSync(join(tmpdir(), 'boite-node-managers-'));
  savedPath = process.env['PATH'];
});

afterEach(() => {
  process.env['PATH'] = savedPath;
  forgetWhich();
  rmSync(home, { recursive: true, force: true });
});

describe.skipIf(!posix)('Node version managers', () => {
  test('an nvm version whose lib/node_modules is a link to another version\'s runs and updates as the version npm linked the command in', () => {
    const v20 = prefix(join(home, '.nvm/versions/node/v20.1.0'));
    const v22 = prefix(join(home, '.nvm/versions/node/v22.11.0'));
    file(join(home, '.nvm/alias/default'), '22\n');
    rmSync(join(dirname(v20), 'lib/node_modules'), { recursive: true });
    symlinkSync(join(dirname(v22), 'lib/node_modules'), join(dirname(v20), 'lib/node_modules'));
    process.env['PATH'] = `${v20}:${DESKTOP_PATH}`;
    const stop = useNodeManagers(process.env, home, 'linux');
    try {
      expect(npmInstallOf(join(v20, 'codex'))?.prefix).toBe(dirname(v20));
      expect(nodeManagerLaunchPath(join(v20, 'codex'), process.env['PATH'])?.split(':')[0]).toBe(v20);
      expect(npmInstallOf(join(v22, 'codex'))?.prefix).toBe(dirname(v22));
      // A link of the user's to v20's package folder, the command named through it (a plain file there): still v20's,
      // for npm's prefix and for the Node it starts with.
      symlinkSync(join(dirname(v20), 'lib/node_modules/@openai/codex'), join(home, 'cli-pkg'));
      expect(npmInstallOf(join(home, 'cli-pkg', 'cli.js'))?.prefix).toBe(dirname(v20));
      expect(nodeManagerLaunchPath(join(home, 'cli-pkg', 'cli.js'), process.env['PATH'])?.split(':')[0]).toBe(v20);
      // A way up that stays inside v20's package: through a plain folder, then through a link of the package's own.
      const pkg = join(dirname(v20), 'lib/node_modules/@openai/codex');
      mkdirSync(join(pkg, 'bin', 'sub'), { recursive: true });
      file(join(pkg, 'bin', 'run.js'), '#!/usr/bin/env node\n', 0o755);
      symlinkSync('bin/sub', join(pkg, 'deep'));
      symlinkSync(`${pkg}/bin/../cli.js`, join(home, 'cli-up'));
      symlinkSync(`${pkg}/deep/../run.js`, join(home, 'cli-deep'));
      for (const name of ['cli-up', 'cli-deep']) {
        expect(npmInstallOf(join(home, name))?.prefix).toBe(dirname(v20));
        expect(nodeManagerLaunchPath(join(home, name), process.env['PATH'])?.split(':')[0]).toBe(v20);
      }
    } finally {
      stop();
    }
  });

  test('an agent in an asdf `path:` install whose lib/node_modules is a link to an nvm version\'s runs with the `path:` install\'s Node', () => {
    const own = prefix(join(home, 'opt/node'));
    const v22 = prefix(join(home, '.nvm/versions/node/v22.11.0'));
    file(join(home, '.nvm/alias/default'), '22\n');
    file(join(home, '.asdf/shims/node'), '#!/bin/sh\n', 0o755);
    rmSync(join(dirname(own), 'lib/node_modules'), { recursive: true });
    symlinkSync(join(dirname(v22), 'lib/node_modules'), join(dirname(own), 'lib/node_modules'));
    file(join(home, '.tool-versions'), `nodejs path:${dirname(own)}\n`);
    process.env['PATH'] = DESKTOP_PATH;
    const stop = useNodeManagers(process.env, home, 'linux');
    try {
      expect(npmInstallOf(join(own, 'codex'))?.prefix).toBe(dirname(own));
      expect(nodeManagerLaunchPath(join(own, 'codex'), process.env['PATH'])?.split(':')[0]).toBe(own);
      expect(nodeManagerLaunchPath(join(v22, 'codex'), process.env['PATH'])?.split(':')[0]).toBe(v22);
    } finally {
      stop();
    }
  });

  test('a command npm linked in an ordinary prefix keeps its PATH when an asdf `path:` install\'s lib/node_modules is a link to that prefix\'s', () => {
    const local = prefix(join(home, 'usr/local'));
    const own = prefix(join(home, 'opt/node20'));
    file(join(home, '.asdf/shims/node'), '#!/bin/sh\n', 0o755);
    rmSync(join(dirname(own), 'lib/node_modules'), { recursive: true });
    symlinkSync(join(dirname(local), 'lib/node_modules'), join(dirname(own), 'lib/node_modules'));
    file(join(home, '.tool-versions'), `nodejs path:${dirname(own)}\n`);
    process.env['PATH'] = `${local}:${DESKTOP_PATH}`;
    const stop = useNodeManagers(process.env, home, 'linux');
    try {
      expect(nodeManagerLaunchPath(join(local, 'codex'), process.env['PATH'])).toBeNull();
      expect(nodeManagerLaunchPath(join(own, 'codex'), process.env['PATH'])?.split(':')[0]).toBe(own);
    } finally {
      stop();
    }
  });

  test('a user\'s link whose text goes up through a linked folder names the prefix the system reaches, not the one its text names', () => {
    const v20 = prefix(join(home, '.nvm/versions/node/v20.1.0'));
    const v22 = prefix(join(home, '.nvm/versions/node/v22.11.0'));
    file(join(home, '.nvm/alias/default'), '20\n');
    // v22 runs v20's packages, and v20's `alias` is a link to v22's `lib`: `v20/alias/../bin` is v22's `bin`.
    rmSync(join(dirname(v22), 'lib/node_modules'), { recursive: true });
    symlinkSync(join(dirname(v20), 'lib/node_modules'), join(dirname(v22), 'lib/node_modules'));
    symlinkSync(join(dirname(v22), 'lib'), join(dirname(v20), 'alias'));
    const own = join(home, 'bin');
    mkdirSync(own, { recursive: true });
    symlinkSync(`${dirname(v20)}/alias/../bin/codex`, join(own, 'codex'));
    expect(readlinkSync(join(own, 'codex'))).toContain('/alias/../');
    process.env['PATH'] = `${own}:${DESKTOP_PATH}`;
    const stop = useNodeManagers(process.env, home, 'linux');
    forgetWhich();
    try {
      expect(npmInstallOf(join(own, 'codex'))?.prefix).toBe(dirname(v22));
      expect(ownNodeLaunch(join(own, 'codex'), process.env)[1]?.['PATH']?.split(':')[0]).toBe(v22);
      // The same way up, straight to the package's script: still v22's `lib/node_modules`.
      symlinkSync(`${dirname(v20)}/alias/../lib/node_modules/@openai/codex/cli.js`, join(own, 'codex-js'));
      expect(npmInstallOf(join(own, 'codex-js'))?.prefix).toBe(dirname(v22));
      expect(nodeManagerLaunchPath(join(own, 'codex-js'), process.env['PATH'])?.split(':')[0]).toBe(v22);
    } finally {
      stop();
    }
  });

  test('Pi installed with no command link in an asdf `path:` install starts with that install\'s Node first on its PATH', () => {
    const own = prefix(join(home, 'opt/node'));
    rmSync(join(own, 'pi'));
    file(join(home, '.asdf/shims/node'), '#!/bin/sh\n', 0o755);
    file(join(home, '.tool-versions'), `nodejs path:${dirname(own)}\n`);
    process.env['PATH'] = DESKTOP_PATH;
    const stop = useNodeManagers(process.env, home, 'linux');
    forgetWhich();
    try {
      const pi = resolveCommand(shippedLinux('pi'), true, true);
      expect(pi?.executable).toBe(join(own, 'node'));
      // What Pi's own commands run (`node`, `npm`) is that install's.
      expect(ownNodeLaunch(pi!.executable, process.env)[1]?.['PATH']?.split(':')[0]).toBe(own);
    } finally {
      stop();
    }
  });

  test('Pi started by an asdf `path:` install\'s node that is a link to an nvm version\'s Node keeps that install\'s bin first', () => {
    const own = prefix(join(home, 'opt/node'));
    const v22 = prefix(join(home, '.nvm/versions/node/v22.11.0'));
    // An nvm version no default selects: its Node is only the one the `path:` install links to.
    rmSync(join(own, 'pi'));
    rmSync(join(v22, 'pi'));
    rmSync(join(own, 'node'));
    symlinkSync(join(v22, 'node'), join(own, 'node'));
    file(join(home, '.asdf/shims/node'), '#!/bin/sh\n', 0o755);
    file(join(home, '.tool-versions'), `nodejs path:${dirname(own)}\n`);
    process.env['PATH'] = DESKTOP_PATH;
    const stop = useNodeManagers(process.env, home, 'linux');
    forgetWhich();
    try {
      const pi = resolveCommand(shippedLinux('pi'), true, true);
      expect(pi?.executable).toBe(join(own, 'node'));
      expect(ownNodeLaunch(pi!.executable, process.env)[1]?.['PATH']?.split(':')[0]).toBe(own);
    } finally {
      stop();
    }
  });

  test('Pi started by the node of an nvm version that is not the default, npm\'s prefix, a link to another version\'s Node, keeps that version\'s bin first', () => {
    const v20 = prefix(join(home, '.nvm/versions/node/v20.1.0'));
    const v22 = prefix(join(home, '.nvm/versions/node/v22.11.0'));
    file(join(home, '.nvm/alias/default'), '22\n');
    // Pi only in v20, with no command link.
    rmSync(join(v20, 'pi'));
    rmSync(join(v22, 'pi'));
    rmSync(join(dirname(v22), 'lib/node_modules/@earendil-works'), { recursive: true });
    rmSync(join(v20, 'node'));
    symlinkSync(join(v22, 'node'), join(v20, 'node'));
    // v20 is on no PATH: npm's configured prefix names it, so no manager place holds it.
    process.env['PATH'] = DESKTOP_PATH;
    process.env['npm_config_prefix'] = dirname(v20);
    const stop = useNodeManagers(process.env, home, 'linux');
    forgetWhich();
    try {
      const pi = resolveCommand(shippedLinux('pi'), true, true);
      expect(pi?.executable).toBe(join(v20, 'node'));
      expect(ownNodeLaunch(pi!.executable, process.env)[1]?.['PATH']?.split(':')[0]).toBe(v20);
    } finally {
      stop();
      delete process.env['npm_config_prefix'];
    }
  });

  test('Pi in the default nvm version and another one, the default\'s node and npm links to the other\'s, runs the default\'s package', () => {
    const v20 = prefix(join(home, '.nvm/versions/node/v20.1.0'));
    const v22 = prefix(join(home, '.nvm/versions/node/v22.11.0'));
    file(join(home, '.nvm/alias/default'), '20\n');
    // Pi in both versions, with no command link; v20's `node` and `npm` are v22's.
    rmSync(join(v20, 'pi'));
    rmSync(join(v22, 'pi'));
    file(join(v22, 'npm'), '#!/bin/sh\nexit 0\n', 0o755);
    rmSync(join(v20, 'node'));
    symlinkSync(join(v22, 'node'), join(v20, 'node'));
    symlinkSync(join(v22, 'npm'), join(v20, 'npm'));
    // No other Node on PATH (this machine's own aside): the default's `node` and `npm` are the ones found.
    process.env['PATH'] = join(home, 'no-node');
    const stop = useNodeManagers(process.env, home, 'linux');
    forgetWhich();
    try {
      const pi = resolveCommand(shippedLinux('pi'), true, true);
      expect(pi?.executable).toBe(join(v20, 'node'));
      expect(pi?.prefix[0]?.startsWith(join(dirname(v20), 'lib', 'node_modules'))).toBe(true);
      expect(ownNodeLaunch(pi!.executable, process.env)[1]?.['PATH']?.split(':')[0]).toBe(v20);
    } finally {
      stop();
    }
  });

  test('Pi only in another nvm version, the default\'s node and npm links to that version\'s, is not taken from that version\'s packages', () => {
    const v20 = prefix(join(home, '.nvm/versions/node/v20.1.0'));
    const v22 = prefix(join(home, '.nvm/versions/node/v22.11.0'));
    file(join(home, '.nvm/alias/default'), '20\n');
    // Pi only in v22, with no command link; v20's `node` and `npm` are v22's.
    rmSync(join(v20, 'pi'));
    rmSync(join(v22, 'pi'));
    const pkg = CLIS.find((cli) => cli.bin === 'pi')!.pkg;
    rmSync(join(dirname(v20), 'lib', 'node_modules', ...pkg.split('/')), { recursive: true });
    file(join(v22, 'npm'), '#!/bin/sh\nexit 0\n', 0o755);
    rmSync(join(v20, 'node'));
    symlinkSync(join(v22, 'node'), join(v20, 'node'));
    symlinkSync(join(v22, 'npm'), join(v20, 'npm'));
    process.env['PATH'] = join(home, 'no-node');
    const stop = useNodeManagers(process.env, home, 'linux');
    forgetWhich();
    try {
      const pi = resolveCommand(shippedLinux('pi'), true, true);
      expect(pi?.prefix[0]?.startsWith(dirname(v22)) ?? false).toBe(false);
    } finally {
      stop();
    }
  });

  test('Pi started by the node of an nvm version that is not the default, a link to another version\'s Node, keeps that version\'s bin first when ~/.nvm is a link to another disk', () => {
    const disk = join(home, 'disk', 'nvm');
    const v20 = prefix(join(disk, 'versions/node/v20.1.0'));
    const v22 = prefix(join(disk, 'versions/node/v22.11.0'));
    file(join(disk, 'alias/default'), '22\n');
    rmSync(join(v20, 'pi'));
    rmSync(join(v22, 'pi'));
    rmSync(join(dirname(v22), 'lib/node_modules/@earendil-works'), { recursive: true });
    rmSync(join(v20, 'node'));
    symlinkSync(join(v22, 'node'), join(v20, 'node'));
    symlinkSync(disk, join(home, '.nvm'));
    // npm's configured prefix names v20 through ~/.nvm, as written.
    process.env['PATH'] = DESKTOP_PATH;
    process.env['npm_config_prefix'] = join(home, '.nvm/versions/node/v20.1.0');
    const stop = useNodeManagers(process.env, home, 'linux');
    forgetWhich();
    try {
      const pi = resolveCommand(shippedLinux('pi'), true, true);
      expect(pi).not.toBeNull();
      expect(ownNodeLaunch(pi!.executable, process.env)[1]?.['PATH']?.split(':')[0]).toBe(realpathSync(v20));
    } finally {
      stop();
      delete process.env['npm_config_prefix'];
    }
  });

  test('a command npm linked in an nvm version that is not the default runs with that version\'s Node when ~/.nvm is a link to another disk', () => {
    const disk = join(home, 'disk', 'nvm');
    const v20 = prefix(join(disk, 'versions/node/v20.1.0'));
    prefix(join(disk, 'versions/node/v22.11.0'));
    file(join(disk, 'alias/default'), '22\n');
    symlinkSync(disk, join(home, '.nvm'));
    process.env['PATH'] = DESKTOP_PATH;
    const stop = useNodeManagers(process.env, home, 'linux');
    try {
      // `file` candidates that name v20's command, or the script of its package, through ~/.nvm, as written.
      const install = join(home, '.nvm/versions/node/v20.1.0');
      const script = join(install, 'lib/node_modules', ...CLIS[0]!.pkg.split('/'), 'cli.js');
      for (const each of [join(install, 'bin', CLIS[0]!.bin), script]) {
        expect(nodeManagerLaunchPath(each, process.env['PATH'])?.split(':')[0]).toBe(realpathSync(v20));
      }
    } finally {
      stop();
    }
  });

  test.skipIf(!['x64', 'arm64'].includes(process.arch))('Codex\'s native binary keeps the nvm version its command was found in when that version\'s lib/node_modules is a link to the default\'s', () => {
    const nvm = join(home, '.nvm/versions/node');
    const v20 = prefix(join(nvm, 'v20.1.0'));
    const v22 = prefix(join(nvm, 'v22.11.0'));
    file(join(home, '.nvm/alias/default'), '22\n');
    const pkg = join(nvm, 'v22.11.0/lib/node_modules/@openai/codex');
    file(join(pkg, 'bin', 'codex.js'), '#!/usr/bin/env node\n', 0o755);
    const target = process.platform === 'darwin' ? `codex-darwin-${process.arch}` : `codex-linux-${process.arch}`;
    const triple = `${process.arch === 'x64' ? 'x86_64' : 'aarch64'}-${process.platform === 'darwin' ? 'apple-darwin' : 'unknown-linux-musl'}`;
    file(join(pkg, 'node_modules/@openai', target, 'vendor', triple, 'bin/codex'), '#!/bin/sh\n', 0o755);
    rmSync(join(nvm, 'v20.1.0/lib/node_modules'), { recursive: true });
    symlinkSync(join(nvm, 'v22.11.0/lib/node_modules'), join(nvm, 'v20.1.0/lib/node_modules'));
    rmSync(join(v20, 'codex'));
    symlinkSync('../lib/node_modules/@openai/codex/bin/codex.js', join(v20, 'codex'));
    process.env['PATH'] = [v20, DESKTOP_PATH].join(':');
    const stop = useNodeManagers(process.env, home, 'linux');
    try {
      const native = resolveCommand({ detect: {}, isolation: {}, executable: [{ kind: 'path', value: 'codex' }] })!.executable;
      expect(basename(native)).toBe('codex');
      expect(native.startsWith(realpathSync(join(nvm, 'v20.1.0')))).toBe(true);
      expect(nodeManagerLaunchPath(native, process.env['PATH'])?.split(':')[0]).toBe(realpathSync(v20));
      expect(realpathSync(v22)).not.toBe(realpathSync(v20));
    } finally {
      stop();
    }
  });

  test('a link to a prefix whose folder name holds a backslash names that prefix on POSIX', () => {
    const shared = prefix(join(home, 'usr/local'));
    const odd = prefix(join(home, 'odd\\dir/npm'));
    rmSync(join(dirname(odd), 'lib/node_modules'), { recursive: true });
    symlinkSync(join(dirname(shared), 'lib/node_modules'), join(dirname(odd), 'lib/node_modules'));
    const own = join(home, 'bin');
    mkdirSync(own, { recursive: true });
    symlinkSync(join(odd, 'codex'), join(own, 'codex'));
    expect(odd).toContain('\\');
    expect(npmInstallOf(join(own, 'codex'))?.prefix).toBe(dirname(odd));
  });

  test('a launcher script in an nvm version\'s bin that hands over to the next copy runs with that copy\'s Node', () => {
    const v20 = prefix(join(home, '.nvm/versions/node/v20.1.0'));
    const v22 = prefix(join(home, '.nvm/versions/node/v22.11.0'));
    file(join(home, '.nvm/alias/default'), '20\n');
    rmSync(join(v20, 'codex'));
    file(join(v20, 'codex'), '#!/bin/sh\nexec codex "$@"\n', 0o755);
    process.env['PATH'] = `${v20}:${v22}:${DESKTOP_PATH}`;
    const stop = useNodeManagers(process.env, home, 'linux');
    forgetWhich();
    try {
      expect(programBehindWrappers(join(v20, 'codex'))).toBe(join(v22, 'codex'));
      expect(ownNodeLaunch(join(v20, 'codex'), process.env)[1]?.['PATH']?.split(':')[0]).toBe(v22);
      // A program that is no launcher keeps its own install's Node.
      expect(ownNodeLaunch(join(v22, 'codex'), process.env)[1]?.['PATH']?.split(':')[0]).toBe(v22);
    } finally {
      stop();
    }
  });

  test('nothing is added for a home without a manager, and a launch reads nothing more', () => {
    expect(dirs()).toEqual([]);
    const saved = process.env['PATH'];
    const stop = useNodeManagers(process.env, home, 'linux');
    try {
      expect(process.env['PATH']).toBe(saved);
      expect(nodeManagersApplied()).toBe(false);
    } finally {
      stop();
    }
  });

  test('nvm: the default alias picks the newest install of its major', () => {
    prefix(join(home, '.nvm/versions/node/v22.2.0'));
    const bin = prefix(join(home, '.nvm/versions/node/v22.11.0'));
    prefix(join(home, '.nvm/versions/node/v24.1.0'));
    file(join(home, '.nvm/alias/default'), '22\n');
    expect(dirs()).toEqual([bin]);
  });

  test('nvm: an lts alias is followed through its alias files', () => {
    const bin = prefix(join(home, '.nvm/versions/node/v20.18.0'));
    prefix(join(home, '.nvm/versions/node/v23.0.0'));
    file(join(home, '.nvm/alias/default'), 'lts/*\n');
    file(join(home, '.nvm/alias/lts/*'), 'lts/iron\n');
    file(join(home, '.nvm/alias/lts/iron'), 'v20.18.0\n');
    expect(dirs()).toEqual([bin]);
  });

  test('nvm: node means the newest install, system means none, NVM_DIR moves the root', () => {
    const root = join(home, 'tools/nvm');
    prefix(join(root, 'versions/node/v20.1.0'));
    const newest = prefix(join(root, 'versions/node/v24.0.1'));
    file(join(root, 'alias/default'), 'node\n');
    expect(dirs({ NVM_DIR: root })).toEqual([newest]);
    file(join(root, 'alias/default'), 'system\n');
    expect(dirs({ NVM_DIR: root })).toEqual([]);
  });

  test('nvm: XDG_CONFIG_HOME/nvm, where the installer puts it when that variable is set', () => {
    const bin = prefix(join(home, 'config/nvm/versions/node/v22.0.0'));
    file(join(home, 'config/nvm/alias/default'), 'v22.0.0\n');
    expect(dirs({ XDG_CONFIG_HOME: join(home, 'config') })).toEqual([bin]);
    // One root, as nvm.sh exports one NVM_DIR: a leftover ~/.nvm adds nothing beside it.
    prefix(join(home, '.nvm/versions/node/v20.0.0'));
    file(join(home, '.nvm/alias/default'), '20\n');
    expect(dirs({ XDG_CONFIG_HOME: join(home, 'config') })).toEqual([bin]);
  });

  test('nvm: an alias that is no small regular file, or that sits behind a folder leading out of alias, is not read', () => {
    const bin = prefix(join(home, '.nvm/versions/node/v22.11.0'));
    link('/dev/zero', join(home, '.nvm/alias/default'));
    expect(dirs()).toEqual([]);
    rmSync(join(home, '.nvm/alias/default'));
    file(join(home, '.nvm/alias/default'), 'lts/iron\n');
    file(join(home, 'outside/iron'), 'v22.11.0\n');
    link(join(home, 'outside'), join(home, '.nvm/alias/lts'));
    expect(dirs()).toEqual([]);
    rmSync(join(home, '.nvm/alias/lts'));
    file(join(home, '.nvm/alias/lts/iron'), 'v22.11.0\n');
    expect(dirs()).toEqual([bin]);
    // Nor when `alias` itself leads out of nvm's folder.
    rmSync(join(home, '.nvm/alias'), { recursive: true });
    file(join(home, 'outside/default'), 'v22.11.0\n');
    link(join(home, 'outside'), join(home, '.nvm/alias'));
    expect(dirs()).toEqual([]);
  });

  test('fnm: the install its default alias links to, under the XDG data dir on Linux and Application Support on macOS', () => {
    const xdg = prefix(join(home, '.local/share/fnm/node-versions/v22.11.0/installation'));
    link('../node-versions/v22.11.0/installation', join(home, '.local/share/fnm/aliases/default'));
    expect(dirs()).toEqual([xdg]);
    rmSync(join(home, '.local'), { recursive: true });
    const support = join(home, 'Library/Application Support/fnm');
    const mac = prefix(join(support, 'node-versions/v20.0.0/installation'));
    link('../node-versions/v20.0.0/installation', join(support, 'aliases/default'));
    expect(dirs({}, 'macos')).toEqual([mac]);
    // fnm uses one folder: the XDG one when it exists, before the legacy ~/.fnm.
    const legacy = prefix(join(home, '.fnm/node-versions/v18.0.0/installation'));
    link('../node-versions/v18.0.0/installation', join(home, '.fnm/aliases/default'));
    expect(dirs({}, 'macos')).toEqual([legacy]);
    prefix(join(home, '.local/share/fnm/node-versions/v22.11.0/installation'));
    link('../node-versions/v22.11.0/installation', join(home, '.local/share/fnm/aliases/default'));
    expect(dirs({}, 'macos')).toEqual([xdg]);
    expect(dirs({ FNM_DIR: join(home, '.fnm') }, 'macos')).toEqual([legacy]);
    // A default that links out of fnm's folder is none.
    const outside = prefix(join(home, 'elsewhere/node'));
    rmSync(join(home, '.fnm/aliases/default'));
    link(dirname(outside), join(home, '.fnm/aliases/default'));
    expect(dirs({ FNM_DIR: join(home, '.fnm') })).toEqual([]);
  });

  test('volta: its shim directory', () => {
    prefix(join(home, '.volta/tools/image/node/22.11.0'));
    file(join(home, '.volta/bin/claude'), '#!/bin/sh\n', 0o755);
    expect(dirs()).toEqual([join(home, '.volta/bin')]);
    const moved = join(home, 'volta-home');
    file(join(moved, 'bin/codex'), '#!/bin/sh\n', 0o755);
    expect(dirs({ VOLTA_HOME: moved })).toEqual([join(moved, 'bin')]);
  });

  test('a Volta command that is a link to the command npm linked in one of Volta\'s Nodes starts with that Node first, whatever Volta\'s node selects', () => {
    const image20 = prefix(join(home, '.volta/tools/image/node/20.1.0'));
    const image22 = prefix(join(home, '.volta/tools/image/node/22.11.0'));
    const shims = join(home, '.volta/bin');
    mkdirSync(shims, { recursive: true });
    for (const bin of ['opencode', 'codex']) symlinkSync(join(image20, bin), join(shims, bin));
    symlinkSync(join(image22, 'node'), join(shims, 'node'));
    process.env['PATH'] = DESKTOP_PATH;
    const stop = useNodeManagers(process.env, home, 'linux');
    forgetWhich();
    try {
      // Its `#!/usr/bin/env node` then finds the Node npm installed it with, the one its updates run.
      expect(nodeManagerLaunchPath(join(shims, 'opencode'), DESKTOP_PATH)?.split(':')[0]).toBe(image20);
      expect(ownNodeLaunch(join(shims, 'codex'), process.env)[1]?.['PATH']?.split(':')[0]).toBe(image20);
    } finally {
      stop();
    }
  });

  test('mise: the global node of config.toml, each version in order, then its shims', () => {
    const installs = join(home, '.local/share/mise/installs/node');
    const bin = prefix(join(installs, '22.11.0'));
    prefix(join(installs, '20.1.0'));
    file(join(home, '.config/mise/config.toml'), '[env]\nnode = "ignored"\n\n[tools]\nnode = "22"\npython = "3.12"\n');
    // Without the `22` link mise usually keeps, the newest 22.x still answers.
    expect(dirs()).toEqual([bin]);
    // The `22` link is resolved: moved to another version, it is a new path.
    link('./22.11.0', join(installs, '22'));
    expect(dirs()).toEqual([bin]);
    file(join(home, '.config/mise/config.toml'), '[tools]\nnode = ["20", "22"]\n');
    expect(dirs()).toEqual([join(installs, '20.1.0', 'bin'), bin]);
    file(join(home, '.config/mise/config.toml'), '[tools]\nnode = { version = "20", os = ["linux"] }\n');
    expect(dirs()).toEqual([join(installs, '20.1.0', 'bin')]);
    // An entry whose `os` leaves this system out is skipped, as mise skips it; an array may span lines.
    file(join(home, '.config/mise/config.toml'), '[tools]\nnode = [\n  { version = "20", os = ["macos"] },  # mac only\n  { version = "22", os = ["linux", "windows"] },\n  "20.1.0",\n]\npython = "3.12"\n');
    expect(dirs()).toEqual([bin, join(installs, '20.1.0', 'bin')]);
    expect(dirs(undefined, 'macos')).toEqual([join(installs, '20.1.0', 'bin')]);
    file(join(home, '.config/mise/config.toml'), '[tools]\nnode = { version = "20", os = ["macos"] }\n');
    expect(dirs()).toEqual([]);
    // `os` may be one name, and name an architecture.
    file(join(home, '.config/mise/config.toml'), '[tools]\nnode = { version = "20", os = "macos" }\n');
    expect(dirs()).toEqual([]);
    file(join(home, '.config/mise/config.toml'), `[tools]\nnode = [{ version = "22", os = ["linux/riscv9"] }, { version = "20", os = ["linux/${process.arch}"] }]\n`);
    expect(dirs()).toEqual([join(installs, '20.1.0', 'bin')]);
    // `unix` is every system but Windows; a quoted key is the same key; `[tools.node]` is the same table.
    file(join(home, '.config/mise/config.toml'), '[tools]\nnode = [{ version = "22", "os" = "macos" }, { version = "20", os = ["unix"] }]\n');
    expect(dirs()).toEqual([join(installs, '20.1.0', 'bin')]);
    file(join(home, '.config/mise/config.toml'), '[tools.node]\nversion = "22"\nos = ["linux"]\n');
    expect(dirs()).toEqual([bin]);
    // `prefix:20` is the newest 20; a version only mise resolves leaves the ones after it to its shims.
    file(join(home, '.config/mise/config.toml'), '[tools]\nnode = ["prefix:20", "22.11.0"]\n');
    expect(dirs()).toEqual([join(installs, '20.1.0', 'bin'), bin]);
    file(join(home, '.config/mise/config.toml'), '[tools]\nnode = ["prefix:19", "22.11.0"]\n');
    expect(dirs()).toEqual([]);
    // A file mise could not read either gives nothing.
    file(join(home, '.config/mise/config.toml'), '[tools]\nnode = [\n');
    expect(dirs()).toEqual([]);
    file(join(home, '.config/mise/config.toml'), "[tools]\nnode = '20'\n");
    expect(dirs()).toEqual([join(installs, '20.1.0', 'bin')]);
    // A name only mise resolves is left to its shims, never guessed from the newest install.
    prefix(join(installs, '23.0.0'));
    file(join(home, '.config/mise/config.toml'), '[tools]\nnode = { version = "lts" }\n');
    file(join(home, '.local/share/mise/shims/claude'), '#!/bin/sh\n', 0o755);
    expect(dirs()).toEqual([join(home, '.local/share/mise/shims')]);
    link('./22.11.0', join(installs, 'lts'));
    expect(dirs()).toEqual([bin, join(home, '.local/share/mise/shims')]);
    // MISE_GLOBAL_CONFIG_FILE replaces config.toml.
    file(join(home, 'mise-global.toml'), '[tools]\nnode = "20.1.0"\n');
    const shims = join(home, '.local/share/mise/shims');
    expect(dirs({ MISE_GLOBAL_CONFIG_FILE: join(home, 'mise-global.toml') })).toEqual([join(installs, '20.1.0', 'bin'), shims]);
    // MISE_NODE_VERSION wins over every config, as in mise, each version it names in order.
    expect(dirs({ MISE_NODE_VERSION: '20' })).toEqual([join(installs, '20.1.0', 'bin'), shims]);
    expect(dirs({ MISE_NODE_VERSION: '23 20' })).toEqual([join(installs, '23.0.0', 'bin'), join(installs, '20.1.0', 'bin'), shims]);
    expect(dirs({ MISE_NODE_VERSION: '21 20' })).toEqual([join(installs, '20.1.0', 'bin'), shims]);
    // ~/.tool-versions too, every version of its line.
    rmSync(join(home, '.config/mise/config.toml'));
    file(join(home, '.tool-versions'), 'node 21 20.1.0 22\n');
    expect(dirs()).toEqual([join(installs, '20.1.0', 'bin'), bin, shims]);
  });

  test('nvm: an alias that climbs out of its folder or loops gives nothing', () => {
    prefix(join(home, '.nvm/versions/node/v22.11.0'));
    file(join(home, 'secret'), 'v22.11.0\n');
    file(join(home, '.nvm/alias/default'), '../../secret\n');
    expect(dirs()).toEqual([]);
    file(join(home, '.nvm/alias/default'), 'one\n');
    file(join(home, '.nvm/alias/one'), 'two\n');
    file(join(home, '.nvm/alias/two'), 'one\n');
    expect(dirs()).toEqual([]);
  });

  test('asdf: the installs ASDF_NODEJS_VERSION or ~/.tool-versions names, else its shims', () => {
    const bin = prefix(join(home, '.asdf/installs/nodejs/22.11.0'));
    const older = prefix(join(home, '.asdf/installs/nodejs/20.1.0'));
    file(join(home, '.tool-versions'), 'python 3.12.0\nnodejs 22.11.0 20.1.0\n');
    expect(dirs()).toEqual([bin, older]);
    expect(dirs({ ASDF_NODEJS_VERSION: '20.1.0' })).toEqual([older]);
    // asdf 0.16 names the file ASDF_TOOL_VERSIONS_FILENAME; the shell versions, ASDF_DEFAULT_TOOL_VERSIONS_FILENAME.
    file(join(home, 'pins'), 'nodejs 20.1.0\n');
    expect(dirs({ ASDF_TOOL_VERSIONS_FILENAME: 'pins' })).toEqual([older]);
    expect(dirs({ ASDF_DEFAULT_TOOL_VERSIONS_FILENAME: 'pins' })).toEqual([older]);
    // Every version the line names, in order, as an asdf shim tries them: a command only in the second is found.
    expect(dirs({ ASDF_TOOL_VERSIONS_FILENAME: '.tool-versions' })).toEqual([bin, older]);
    // asdf-nodejs takes exact versions only: a `22` names no install here, the shims answer for it.
    expect(dirs({ ASDF_NODEJS_VERSION: '22' })).toEqual([]);
    // asdf keeps a `ref:` install in `ref-<ref>`, tried in its place.
    const ref = prefix(join(home, '.asdf/installs/nodejs/ref-v22.11.0'));
    expect(dirs({ ASDF_NODEJS_VERSION: 'ref:v22.11.0 20.1.0' })).toEqual([ref, older]);
    // A `path:` comes after every other version from asdf 0.16 on, in its place before: from it on, the shims decide.
    const own = prefix(join(home, 'own-node'));
    expect(dirs({ ASDF_NODEJS_VERSION: `path:${dirname(own)} 20.1.0` })).toEqual([]);
    expect(dirs({ ASDF_NODEJS_VERSION: `20.1.0 path:${dirname(own)} 22.11.0` })).toEqual([older]);
    // Last, its turn is the same for every asdf: it goes on PATH in its place. A folder with no Node is no install.
    expect(dirs({ ASDF_NODEJS_VERSION: `path:${dirname(own)}` })).toEqual([own]);
    expect(dirs({ ASDF_NODEJS_VERSION: `20.1.0 path:${dirname(own)}` })).toEqual([older, own]);
    file(join(home, 'no-node/bin/git'), '#!/bin/sh\n', 0o755);
    expect(dirs({ ASDF_NODEJS_VERSION: `path:${join(home, 'no-node')}` })).toEqual([]);
    // Not installed: asdf runs the next version.
    expect(dirs({ ASDF_NODEJS_VERSION: 'ref:main 20.1.0' })).toEqual([older]);
    const shims = join(home, '.asdf/shims');
    file(join(shims, 'codex'), '#!/bin/sh\n', 0o755);
    expect(dirs()).toEqual([bin, older, shims]);
    expect(dirs({ ASDF_NODEJS_VERSION: '22' })).toEqual([shims]);
    rmSync(join(home, '.tool-versions'));
    expect(dirs()).toEqual([shims]);
    expect(dirs({ ASDF_DATA_DIR: join(home, 'nowhere') })).toEqual([]);
  });

  test('the managers go after the inherited PATH, which keeps its order; a manager a shell set up is left alone', () => {
    const nvm = prefix(join(home, '.nvm/versions/node/v22.11.0'));
    file(join(home, '.nvm/alias/default'), '22\n');
    const volta = join(home, '.volta/bin');
    file(join(volta, 'volta-shim'), '#!/bin/sh\n', 0o755);
    const at = { home, env: {}, os: 'linux' as const };
    expect(pathWithNodeManagers('/a:/b', at)).toBe(`/a:/b:${nvm}:${volta}`);
    // An empty PATH is one empty entry, the current directory: kept, first.
    expect(pathWithNodeManagers('', at)).toBe(`:${nvm}:${volta}`);
    // Kept as written: an empty entry is the current directory on POSIX, and stays first.
    expect(pathWithNodeManagers(':/a', at)).toBe(`:/a:${nvm}:${volta}`);
    expect(pathWithNodeManagers(':/a', { home: join(home, 'empty'), env: {}, os: 'linux' })).toBe(':/a');
    // Started from a terminal that set nvm up: its Node stays, Volta only appended.
    const shell = join(home, '.nvm/versions/node/v20.1.0/bin');
    expect(pathWithNodeManagers(`/a:${shell}`, at)).toBe(`/a:${shell}:${volta}`);
    expect(pathWithNodeManagers(`/run/user/1000/fnm_multishells/42_1/bin:/a`, at)).toBe(`/run/user/1000/fnm_multishells/42_1/bin:/a:${nvm}:${volta}`);
    // Already on PATH: not twice.
    expect(pathWithNodeManagers(`/a:${volta}`, at)).toBe(`/a:${volta}:${nvm}`);
    // A manager's root that is a link is named by the folder it leads to: a shell that set nvm up there keeps its Node alone.
    const linked = join(home, 'linked');
    mkdirSync(linked, { recursive: true });
    symlinkSync(join(home, '.nvm'), join(linked, '.nvm'));
    symlinkSync(join(home, '.volta'), join(linked, '.volta'));
    const viaLink = { home: linked, env: {}, os: 'linux' as const };
    expect(pathWithNodeManagers(`/a:${shell}`, viaLink)).toBe(`/a:${shell}:${join(linked, '.volta/bin')}`);
    expect(pathWithNodeManagers(`/a:${volta}:${shell}`, viaLink)).toBe(`/a:${volta}:${shell}`);
  });

  test('an npm candidate installed without bin links in a manager\'s Node is found behind a system Node', () => {
    const system = join(home, 'usr/bin');
    file(join(system, 'node'), '#!/bin/sh\n', 0o755);
    const nvm = prefix(join(home, '.nvm/versions/node/v22.11.0'));
    file(join(home, '.nvm/alias/default'), '22\n');
    // `npm install -g --no-bin-links`: the package and its manifest, no link in the install's bin.
    const pkg = join(dirname(nvm), 'lib/node_modules/@boite-test/nobin');
    file(join(pkg, 'package.json'), JSON.stringify({ name: '@boite-test/nobin', version: '1.0.0', bin: { nobin: 'cli.js' } }));
    file(join(pkg, 'cli.js'), '#!/usr/bin/env node\n', 0o755);
    process.env['PATH'] = `${system}:/usr/bin:/bin`;
    const stop = useNodeManagers(process.env, home, 'linux');
    forgetWhich();
    try {
      const profile: OsProfile = { detect: {}, executable: [{ kind: 'npm', value: '@boite-test/nobin#nobin' }], isolation: {} };
      expect(resolveCommand(profile)).toMatchObject({ executable: join(nvm, 'node'), prefix: [join(pkg, 'cli.js')] });
    } finally {
      stop();
      forgetWhich();
    }
    // Started from a terminal on nvm 20 while 22 is the default: the Node that answers is 20, whose install lacks
    // the agent, not the default the shell did not pick.
    const active = prefix(join(home, '.nvm/versions/node/v20.1.0'));
    process.env['PATH'] = `${active}:${system}:/usr/bin:/bin`;
    const fromShell = useNodeManagers(process.env, home, 'linux');
    forgetWhich();
    const profile: OsProfile = { detect: {}, executable: [{ kind: 'npm', value: '@boite-test/nobin#nobin' }], isolation: {} };
    try {
      expect(resolveCommand(profile)).toBeNull();
      // Installed in the active one, it is found there with that Node.
      const there = join(dirname(active), 'lib/node_modules/@boite-test/nobin');
      file(join(there, 'package.json'), JSON.stringify({ name: '@boite-test/nobin', version: '1.0.0', bin: { nobin: 'cli.js' } }));
      file(join(there, 'cli.js'), '#!/usr/bin/env node\n', 0o755);
      forgetWhich();
      expect(resolveCommand(profile)).toMatchObject({ executable: join(active, 'node'), prefix: [join(there, 'cli.js')] });
    } finally {
      fromShell();
      forgetWhich();
    }
    // In the order of PATH: the active nvm 20 the terminal put after a system Node, here through a link to its `bin`,
    // before the default fnm Boite appended.
    const fnm = prefix(join(home, '.local/share/fnm/node-versions/v22.11.0/installation'));
    link('../node-versions/v22.11.0/installation', join(home, '.local/share/fnm/aliases/default'));
    const fnmPkg = join(dirname(fnm), 'lib/node_modules/@boite-test/nobin');
    file(join(fnmPkg, 'package.json'), JSON.stringify({ name: '@boite-test/nobin', version: '1.0.0', bin: { nobin: 'cli.js' } }));
    file(join(fnmPkg, 'cli.js'), '#!/usr/bin/env node\n', 0o755);
    symlinkSync(active, join(home, 'node20'));
    process.env['PATH'] = `${system}:${join(home, 'node20')}:/usr/bin:/bin`;
    const ordered = useNodeManagers(process.env, home, 'linux');
    forgetWhich();
    try {
      expect(process.env['PATH']).toEndWith(`:${fnm}`);
      expect(resolveCommand(profile)).toMatchObject({ executable: join(active, 'node'), prefix: [join(dirname(active), 'lib/node_modules/@boite-test/nobin/cli.js')] });
    } finally {
      ordered();
      forgetWhich();
    }
    rmSync(join(home, '.local'), { recursive: true });
    // A shim folder on the inherited PATH answers with the installs its manager selects: asdf's 22 is searched.
    const asdf = prefix(join(home, '.asdf/installs/nodejs/22.11.0'));
    file(join(home, '.tool-versions'), 'nodejs 22.11.0\n');
    const asdfPkg = join(dirname(asdf), 'lib/node_modules/@boite-test/nobin');
    file(join(asdfPkg, 'package.json'), JSON.stringify({ name: '@boite-test/nobin', version: '1.0.0', bin: { nobin: 'cli.js' } }));
    file(join(asdfPkg, 'cli.js'), '#!/usr/bin/env node\n', 0o755);
    file(join(home, '.asdf/shims/node'), '#!/bin/sh\n', 0o755);
    rmSync(join(home, '.nvm'), { recursive: true });
    process.env['PATH'] = `${join(home, '.asdf/shims')}:${system}:/usr/bin:/bin`;
    const viaShims = useNodeManagers(process.env, home, 'linux');
    forgetWhich();
    try {
      expect(resolveCommand(profile)).toMatchObject({ executable: join(asdf, 'node'), prefix: [join(asdfPkg, 'cli.js')] });
    } finally {
      viaShims();
      forgetWhich();
    }
  });

  test('an agent in the folder an asdf `path:` selects runs with that folder\'s Node; the folder\'s other programs keep their PATH', () => {
    const own = prefix(join(home, 'opt/node'));
    // A native program beside Node in that `bin` (`path:/usr/local`): not one of its packages.
    file(join(own, 'git'), '#!/bin/sh\n', 0o755);
    prefix(join(home, '.asdf/installs/nodejs/20.1.0'));
    const shims = join(home, '.asdf/shims');
    file(join(shims, 'node'), '#!/bin/sh\n', 0o755);
    // A shim an earlier version left, for a command only Node's plugin provides.
    file(join(shims, 'codex'), '#!/usr/bin/env bash\n# asdf-plugin: nodejs 20.1.0\nexec asdf exec "codex" "$@"\n', 0o755);
    const system = join(home, 'usr/bin');
    file(join(system, 'node'), '#!/bin/sh\n', 0o755);
    // Before another version its turn depends on asdf's version: the shims decide, the folder stays off PATH.
    file(join(home, '.tool-versions'), `nodejs path:${dirname(own)} 20.1.0\n`);
    for (const PATH of [`${system}:${shims}:/usr/bin:/bin`, `${system}:/usr/bin:/bin`]) {
      process.env['PATH'] = PATH;
      const stop = useNodeManagers(process.env, home, 'linux');
      try {
        expect(process.env['PATH']?.split(':')).not.toContain(own);
        expect(nodeManagerLaunchPath(join(own, 'codex'), process.env['PATH'])).toBe(`${own}:${process.env['PATH']}`);
        expect(nodeManagerLaunchPath(join(own, 'git'), process.env['PATH'])).toBeNull();
      } finally {
        stop();
      }
    }
    // Alone, it is the selection: from a desktop PATH, Codex is found there and runs with that Node, the stale shim
    // skipped.
    file(join(home, '.tool-versions'), `nodejs path:${dirname(own)}\n`);
    process.env['PATH'] = DESKTOP_PATH;
    const stop = useNodeManagers(process.env, home, 'linux');
    forgetWhich();
    try {
      expect(process.env['PATH']).toBe(`${DESKTOP_PATH}:${own}:${shims}`);
      expect(which('codex')).toBe(join(own, 'codex'));
      expect(nodeManagerLaunchPath(join(own, 'codex'), process.env['PATH'])).toBe(`${own}:${process.env['PATH']}`);
      expect(nodeManagerLaunchPath(join(own, 'git'), process.env['PATH'])).toBeNull();
    } finally {
      stop();
      forgetWhich();
    }
    // Its `node_modules` a link to another disk: Codex there still starts with that Node, a system Node first on PATH.
    mkdirSync(join(home, 'srv'), { recursive: true });
    renameSync(join(dirname(own), 'lib/node_modules'), join(home, 'srv/npm-packages'));
    symlinkSync(join(home, 'srv/npm-packages'), join(dirname(own), 'lib/node_modules'));
    process.env['PATH'] = `${system}:${DESKTOP_PATH}`;
    const linked = useNodeManagers(process.env, home, 'linux');
    try {
      expect(nodeManagerLaunchPath(join(own, 'codex'), process.env['PATH'])).toBe(`${own}:${process.env['PATH']}`);
    } finally {
      linked();
    }
    // First on the inherited PATH, with fnm appended and holding Codex too: the copy is that package, not a launcher
    // in front of fnm's, and its update goes to its own prefix.
    const fnm = prefix(join(home, '.local/share/fnm/node-versions/v22.11.0/installation'));
    link('../node-versions/v22.11.0/installation', join(home, '.local/share/fnm/aliases/default'));
    process.env['PATH'] = `${own}:${system}:${DESKTOP_PATH}`;
    const both = useNodeManagers(process.env, home, 'linux');
    forgetWhich();
    try {
      expect(process.env['PATH']).toBe(`${own}:${system}:${DESKTOP_PATH}:${fnm}:${join(home, '.asdf/shims')}`);
      expect(which('codex')).toBe(join(own, 'codex'));
      expect(programBehindWrappers(join(own, 'codex'))).toBe(join(own, 'codex'));
      expect(npmInstallOf(join(own, 'codex'))?.prefix).toBe(dirname(own));
    } finally {
      both();
      forgetWhich();
    }
  });

  test('a desktop launch keeps the copy it found before; a copy in a manager\'s Node runs with that Node first', () => {
    const system = join(home, 'usr/bin');
    file(join(system, 'node'), '#!/bin/sh\n', 0o755);
    file(join(system, 'npm'), '#!/bin/sh\n', 0o755);
    // Claude's native installer in ~/.local/bin, which the shell appends to a desktop PATH; an OpenCode 1 beside it.
    const local = join(home, '.local/bin');
    file(join(local, 'claude'), '\x7fELF', 0o755);
    file(join(local, 'opencode'), '\x7fELF', 0o755);
    // An old copy of each left in nvm's default Node.
    const nvm = prefix(join(home, '.nvm/versions/node/v22.11.0'));
    file(join(home, '.nvm/alias/default'), '22\n');
    process.env['PATH'] = `${system}:${local}`;
    const stop = useNodeManagers(process.env, home, 'linux');
    forgetWhich();
    try {
      expect(process.env['PATH']).toBe(`${system}:${local}:${nvm}`);
      expect(resolveCommand(shippedLinux('claude'))?.shown).toBe(join(local, 'claude'));
      expect(which('opencode')).toBe(join(local, 'opencode'));
      // Codex is only in nvm: found after the inherited PATH, and started with nvm's Node first.
      expect(resolveCommand(shippedLinux('codex'))?.shown).toBe(join(nvm, 'codex'));
      // Added in front, its own entry kept where it was.
      expect(nodeManagerLaunchPath(join(nvm, 'codex'), process.env['PATH'])).toBe(`${nvm}:${system}:${local}:${nvm}`);
      // Through the link's target, the package's own script, too.
      expect(nodeManagerLaunchPath(join(nvm, '../lib/node_modules/@openai/codex/cli.js'), `${system}:${nvm}`)).toBe(`${nvm}:${system}:${nvm}`);
      // Anything else keeps the PATH it is given.
      expect(nodeManagerLaunchPath(join(local, 'claude'), process.env['PATH'])).toBeNull();
      expect(nodeManagerLaunchPath('codex', process.env['PATH'])).toBeNull();
    } finally {
      stop();
    }
    expect(nodeManagerLaunchPath(join(nvm, 'codex'), DESKTOP_PATH)).toBeNull();
  });

  test('each copy runs with its own Node: two managers, a version that is not the default, a launcher in front, a login', async () => {
    const system = join(home, 'usr/bin');
    const marker = (dir: string, name: string): void => file(join(dir, 'node'), `#!/bin/sh\necho ${name}\n`, 0o755);
    marker(system, 'system');
    const nvm = prefix(join(home, '.nvm/versions/node/v22.11.0'));
    marker(nvm, 'nvm');
    file(join(home, '.nvm/alias/default'), '22\n');
    // Claude only under nvm, Codex only under fnm.
    rmSync(join(nvm, 'codex'));
    const fnm = prefix(join(home, '.local/share/fnm/node-versions/v24.1.0/installation'));
    marker(fnm, 'fnm');
    rmSync(join(fnm, 'claude'));
    link('../node-versions/v24.1.0/installation', join(home, '.local/share/fnm/aliases/default'));
    // An older nvm version, not the default, holding Pi.
    const old = prefix(join(home, '.nvm/versions/node/v20.1.0'));
    marker(old, 'nvm20');
    // A launcher ahead of everything, under the BoiteOS shim's rule: the first copy after its own
    // folder; one before it counts only when that folder is not on PATH. Here that is fnm's.
    const launcher = (here: string): void => file(join(here, 'codex'), [
      '#!/bin/sh',
      `here=${here}; seen=; real=; after=; IFS=:`,
      'for d in $PATH; do',
      '  if [ "$d" = "$here" ]; then seen=1; continue; fi',
      '  [ -x "$d/codex" ] || continue',
      '  if [ -n "$seen" ]; then real=$d/codex; break; fi',
      '  [ -n "$after" ] || after=$d/codex',
      'done',
      '[ -n "$real" ] || [ -n "$seen" ] || real=$after',
      '[ -n "$real" ] || { echo "no codex after $here" >&2; exit 127; }',
      'exec "$real" "$@"',
      '',
    ].join('\n'), 0o755);
    const launchers = join(home, 'launchers');
    launcher(launchers);
    process.env['PATH'] = `${launchers}:${system}:/usr/bin:/bin`;
    const stop = useNodeManagers(process.env, home, 'linux');
    forgetWhich();
    const dataDir = mkdtempSync(join(tmpdir(), 'boite-node-managers-procs-'));
    const journal = new Journal(join(dataDir, 'journal.db'));
    const procs = new ProcRegistry(journal, new Bus(), createPosixPlatform('linux', null));
    const nodeOf = async (program: string, how: 'spawn' | 'spawnPiped' | 'spawnChild'): Promise<string> => {
      if (how === 'spawnChild') {
        const child = procs.spawnChild('node-managers', program, [], { agentRoot: false });
        let out = '';
        child.stdout?.on('data', (chunk: Buffer) => { out += chunk.toString(); });
        await new Promise((done) => child.once('close', done));
        return out.trim();
      }
      const spawned = procs[how]('node-managers', program, [], { agentRoot: false });
      const out = await new Response(spawned.proc.stdout as ReadableStream).text();
      await spawned.exited;
      return out.trim();
    };
    try {
      expect(which('claude')).toBe(join(nvm, 'claude'));
      expect(which('codex')).toBe(join(launchers, 'codex'));
      const viaAlias = join(home, '.local/share/fnm/aliases/default/bin/codex');
      for (const how of ['spawn', 'spawnPiped', 'spawnChild'] as const) {
        expect(await nodeOf(join(nvm, 'claude'), how)).toBe('nvm');
        expect(await nodeOf(join(fnm, 'codex'), how)).toBe('fnm');
        expect(await nodeOf(viaAlias, how)).toBe('fnm');
        expect(await nodeOf(join(old, 'pi'), how)).toBe('nvm20');
        expect(await nodeOf(join(launchers, 'codex'), how)).toBe('fnm');
        // A bare name is the copy the child's PATH resolves: nvm's Claude, the launcher for Codex.
        expect(await nodeOf('claude', how)).toBe('nvm');
        expect(await nodeOf('codex', how)).toBe('fnm');
      }
      // Two launchers stacked (a tracer before the BoiteOS one): each runs the next copy, so fnm's runs,
      // with fnm's Node, the copy the updater reads too (`programBehindWrappers`).
      const tracer = join(home, 'tracer');
      launcher(tracer);
      process.env['PATH'] = `${tracer}:${launchers}:${system}:/usr/bin:/bin:${fnm}`;
      forgetWhich();
      for (const how of ['spawn', 'spawnPiped', 'spawnChild'] as const) expect(await nodeOf(join(tracer, 'codex'), how)).toBe('fnm');
      // The copy behind a launcher is the one on the PATH the child gets, not on the core's: a login
      // whose PATH skips the core's own copy (a binary, no manager's) runs fnm's.
      const own = join(home, 'own');
      file(join(own, 'codex'), 'ELF', 0o755);
      process.env['PATH'] = `${launchers}:${own}:${system}:/usr/bin:/bin:${fnm}`;
      forgetWhich();
      const login = `${launchers}:${system}:${fnm}`;
      expect(withOwnNode(join(launchers, 'codex'), { PATH: login })).toEqual({ PATH: `${fnm}:${login}` });
      expect(withOwnNode(join(launchers, 'codex'), undefined)).toBeUndefined();
      // A relative entry before the launcher holds another copy in the folder the child starts in: the launcher the core
      // picked still runs the first copy after its own folder, fnm's, and gets fnm's Node.
      file(join(home, 'project/tools/codex'), 'ELF', 0o755);
      forgetWhich();
      const fromTools = `tools:${launchers}:${system}:${fnm}`;
      expect(withOwnNode(join(launchers, 'codex'), { PATH: fromTools }, join(home, 'project'))).toEqual({ PATH: `${fnm}:${fromTools}` });
      // An environment that drops PATH keeps none.
      expect(withOwnNode(join(fnm, 'codex'), { HOME: home })).toEqual({ HOME: home });
      // A login command named bare (`pi`, an ACP login tool): its copy in a Node's own bin gets that Node first,
      // as the shell finds it again; one a launcher answers for keeps its PATH, the shell would skip the launcher.
      expect(ownNodeLaunch('pi', { PATH: `${system}:${old}` })).toEqual([join(old, 'pi'), { PATH: `${old}:${system}:${old}` }]);
      // A PATH with an empty entry (the current directory) keeps it, and a bare name there is not looked up from the core.
      expect(withOwnNode(join(old, 'pi'), { PATH: `:${system}` })).toEqual({ PATH: `${old}::${system}` });
      expect(withOwnNode(join(old, 'pi'), { PATH: '' })).toEqual({ PATH: `${old}:` });
      // An empty or relative entry is read from the child's directory, as its own lookups are: a project
      // holding its own `pi` or `codex` there keeps the PATH; without one, the copy further down gets its Node.
      const project = join(home, 'project');
      expect(ownNodeLaunch('pi', { PATH: `:${system}:${old}` }, project)).toEqual([join(old, 'pi'), { PATH: `${old}::${system}:${old}` }]);
      file(join(project, 'pi'), 'ELF', 0o755);
      forgetWhich();
      expect(ownNodeLaunch('pi', { PATH: `:${system}:${old}` }, project)).toEqual(['pi', { PATH: `:${system}:${old}` }]);
      expect(ownNodeLaunch('pi', { PATH: `.:${system}:${old}` }, project)).toEqual(['pi', { PATH: `.:${system}:${old}` }]);
      expect(ownNodeLaunch('pi', { PATH: `.:${system}:${old}` }, home)).toEqual([join(old, 'pi'), { PATH: `${old}:.:${system}:${old}` }]);
      // A path named outright that is a link keeps its last part, the name the program sees: with no manager's Node to
      // give, it starts as written; in a manager's bin, by its folder's real path and its own name.
      file(join(home, 'real/multi'), 'ELF', 0o755);
      symlinkSync(join(home, 'real/multi'), join(home, 'alias'));
      expect(ownNodeLaunch('./alias', { PATH: system }, home)).toEqual(['./alias', { PATH: system }]);
      symlinkSync(join(old, 'pi'), join(old, 'pi-alias'));
      expect(ownNodeLaunch(`./${relative(home, join(old, 'pi-alias'))}`, { PATH: system }, home)).toEqual([join(realpathSync(old), 'pi-alias'), { PATH: `${old}:${system}` }]);
      // A relative PATH entry through a link and `..` is the folder the system reaches, fnm's bin, not the one its text names.
      mkdirSync(join(fnm, 'sub'), { recursive: true });
      symlinkSync(join(fnm, 'sub'), join(home, 'jump'));
      expect(ownNodeLaunch('pi', { PATH: `jump/..:${old}` }, home)).toEqual([join(realpathSync(fnm), 'pi'), { PATH: `${fnm}:jump/..:${old}` }]);
      // A path named outright through a missing folder stays as written: the system would not find it either.
      expect(ownNodeLaunch(`./absent/../${relative(home, join(old, 'pi'))}`, { PATH: system }, home)[0]).not.toBe(join(old, 'pi'));
      file(join(project, 'codex'), 'ELF', 0o755);
      forgetWhich();
      expect(withOwnNode(join(launchers, 'codex'), { PATH: `${launchers}::${fnm}` }, project)).toEqual({ PATH: `${launchers}::${fnm}` });
      expect(withOwnNode(join(launchers, 'codex'), { PATH: `${launchers}::${fnm}` }, home)).toEqual({ PATH: `${fnm}:${launchers}::${fnm}` });
      // Through procs, the directory is the spawn's own: its `rel/codex` (no script header, a program as
      // far as Boite reads) answers behind the launcher, with the PATH's own Node.
      file(join(home, 'rel/codex'), 'exec node\n', 0o755);
      process.env['PATH'] = `${launchers}:rel:${system}:/usr/bin:/bin:${fnm}`;
      forgetWhich();
      const spawned = procs.spawn('node-managers', join(launchers, 'codex'), [], { agentRoot: false, cwd: home });
      expect((await new Response(spawned.proc.stdout as ReadableStream).text()).trim()).toBe('system');
      await spawned.exited;
      // A launcher named through a linked folder that a relative PATH entry reaches by its real path is the one PATH
      // resolves: the copy behind it, fnm's, gets fnm's Node. This launcher knows its folder by identity.
      const aliasLaunchers = join(home, 'alias-launchers');
      launcher(aliasLaunchers);
      const script = join(aliasLaunchers, 'codex');
      writeFileSync(script, readFileSync(script, 'utf8').replace('[ "$d" = "$here" ]', '[ "$d" -ef "$here" ]'));
      symlinkSync(aliasLaunchers, join(home, 'linked'));
      process.env['PATH'] = `linked:${system}:/usr/bin:/bin:${fnm}`;
      forgetWhich();
      const aliased = procs.spawn('node-managers', join(home, 'linked', 'codex'), [], { agentRoot: false, cwd: home });
      expect((await new Response(aliased.proc.stdout as ReadableStream).text()).trim()).toBe('fnm');
      await aliased.exited;
      process.env['PATH'] = `${launchers}:rel:${system}:/usr/bin:/bin:${fnm}`;
      forgetWhich();
      // The updater and the version reads start in the core's data folder: the copy they read behind the
      // launcher is the one found from there, as their own spawn finds it.
      try {
        setProbeDirectory(home);
        expect(programBehindWrappers(join(launchers, 'codex'))).toBe(join(home, 'rel/codex'));
        setProbeDirectory(project);
        expect(programBehindWrappers(join(launchers, 'codex'))).toBe(join(fnm, 'codex'));
      } finally {
        setProbeDirectory(null);
      }
      process.env['PATH'] = `${launchers}:${own}:${system}:/usr/bin:/bin:${fnm}`;
      forgetWhich();
      // A named pipe on PATH is no script to read: the launch never blocks on it.
      const pipes = join(home, 'pipes');
      mkdirSync(pipes, { recursive: true });
      execFileSync('mkfifo', [join(pipes, 'codex')]);
      expect(withOwnNode(join(pipes, 'codex'), { PATH: `${pipes}:${fnm}` })).toEqual({ PATH: `${pipes}:${fnm}` });
      expect(ownNodeLaunch('codex', { PATH: login })).toEqual([join(launchers, 'codex'), { PATH: `${fnm}:${login}` }]);
      // The login terminal runs an npm candidate as `<install>/bin/node <script>`: that install first too.
      expect(withOwnNode(join(old, 'node'), { PATH: system, HOME: home })).toEqual({ PATH: `${old}:${system}`, HOME: home });
      expect(withOwnNode(join(system, 'node'), { PATH: system })).toEqual({ PATH: system });
    } finally {
      stop();
      await procs.close();
      journal.close();
      rmSync(dataDir, { recursive: true, force: true });
    }
  });

  test('an npm update of a copy in a Node install runs that install\'s npm with its node', () => {
    const nvm = prefix(join(home, '.nvm/versions/node/v22.11.0'));
    const script = join(nvm, '../lib/node_modules/npm/bin/npm-cli.js');
    file(script, '', 0o644);
    const other = { executable: '/usr/bin/node', script: '/usr/lib/node_modules/npm/bin/npm-cli.js' };
    const update = npmUpdate(join(nvm, 'codex'), '@openai/codex', '2.0.0', other);
    expect(update?.command.executable).toBe(join(nvm, 'node'));
    expect(update?.command.prefix).toEqual([script]);
    // A prefix without a Node of its own keeps the npm found on PATH.
    rmSync(join(nvm, 'node'));
    expect(npmUpdate(join(nvm, 'codex'), '@openai/codex', '2.0.0', other)?.command.executable).toBe('/usr/bin/node');
  });

  test('a mise or asdf shim runs the copy its manager picks: the update targets the shim, not the next copy on PATH', () => {
    const shim = join(home, '.asdf/shims/claude');
    file(shim, '#!/usr/bin/env bash\nexec asdf exec "claude" "$@"\n', 0o755);
    const other = join(home, 'elsewhere');
    file(join(other, 'claude'), '#!/bin/sh\n', 0o755);
    const stop = useNodeManagers({ PATH: '' }, home, 'linux');
    process.env['PATH'] = `${join(home, '.asdf/shims')}:${other}`;
    forgetWhich();
    try {
      expect(programBehindWrappers(shim)).toBe(shim);
      // A link to the shim from a folder of the user's own is the shim too.
      const mine = join(home, 'bin/claude');
      link(shim, mine);
      process.env['PATH'] = `${join(home, 'bin')}:${other}`;
      forgetWhich();
      expect(programBehindWrappers(mine)).toBe(mine);
      // The same script anywhere else is a wrapper of the next copy, as before.
      const plain = join(home, 'wrappers/claude');
      file(plain, '#!/bin/sh\nexec claude "$@"\n', 0o755);
      process.env['PATH'] = `${join(home, 'wrappers')}:${other}`;
      forgetWhich();
      expect(programBehindWrappers(plain)).toBe(join(other, 'claude'));
    } finally {
      stop();
    }
  });

  test('a folder of a manager is known by where this home keeps it, whatever its name', () => {
    const data = join(home, 'tools/node-data');
    mkdirSync(join(data, 'installs/node'), { recursive: true });
    const at = { home, env: { MISE_DATA_DIR: data }, os: 'linux' as const };
    expect(nodeManagerOf(join(data, 'installs/opencode/2.0.0/bin/opencode2'), at)).toBe('mise');
    expect(nodeManagerOf(join(home, 'tools/other/opencode2'), at)).toBeNull();
    mkdirSync(join(home, '.volta'));
    expect(nodeManagerOf(join(home, '.volta/tools/image/packages/x/bin/x'), at)).toBe('Volta');
    expect(nodeManagerOf('relative/path', at)).toBeNull();
  });

  test('from a desktop PATH, Claude, Codex, OpenCode and Pi installed only under each manager are found', () => {
    const layouts: Record<string, () => void> = {
      nvm: () => { prefix(join(home, '.nvm/versions/node/v22.11.0')); file(join(home, '.nvm/alias/default'), '22\n'); },
      fnm: () => { prefix(join(home, '.local/share/fnm/node-versions/v22.11.0/installation')); link('../node-versions/v22.11.0/installation', join(home, '.local/share/fnm/aliases/default')); },
      // As Volta lays a global package out: its files under `tools/image/packages`, and every command a link to the one `volta-shim`.
      volta: () => {
        prefix(join(home, '.volta/tools/image/packages/all'));
        file(join(home, '.volta/bin/volta-shim'), '#!/bin/sh\nexit 0\n', 0o755);
        for (const cli of CLIS) link('volta-shim', join(home, '.volta/bin', cli.bin));
      },
      mise: () => { prefix(join(home, '.local/share/mise/installs/node/22.11.0')); file(join(home, '.config/mise/config.toml'), '[tools]\nnode = "22"\n'); },
      // asdf's shims are scripts that run `asdf exec`.
      asdf: () => {
        prefix(join(home, '.asdf/installs/nodejs/22.11.0'));
        file(join(home, '.tool-versions'), 'nodejs 22.11.0\n');
        for (const cli of CLIS) file(join(home, '.asdf/shims', cli.bin), `#!/usr/bin/env bash\nexec asdf exec "${cli.bin}" "$@"\n`, 0o755);
      },
    };
    const found: Record<string, string[]> = {};
    for (const [name, build] of Object.entries(layouts)) {
      rmSync(home, { recursive: true, force: true });
      mkdirSync(home);
      build();
      process.env['PATH'] = DESKTOP_PATH;
      const stop = useNodeManagers(process.env, home, 'linux');
      forgetWhich();
      const inside = (path: string | null | undefined): boolean => path?.startsWith(home) === true;
      found[name] = [
        inside(resolveCommand(shippedLinux('claude'))?.shown) ? 'claude' : '',
        inside(resolveCommand(shippedLinux('codex'))?.shown) ? 'codex' : '',
        // OpenCode's candidates name a major, read from the program once found on PATH.
        inside(which('opencode')) ? 'opencode' : '',
        inside(resolveCommand(shippedLinux('pi'))?.shown) ? 'pi' : '',
      ].filter(Boolean);
      stop();
    }
    const all = ['claude', 'codex', 'opencode', 'pi'];
    expect(found).toEqual({ nvm: all, fnm: all, volta: all, mise: all, asdf: all });
  });

  test('an asdf or mise shim another version left does not make an agent the selected version lacks available', () => {
    const layouts = {
      asdf: { installs: join(home, '.asdf/installs/nodejs'), shims: join(home, '.asdf/shims'), pick: (version: string) => file(join(home, '.tool-versions'), `nodejs ${version}\n`) },
      mise: { installs: join(home, '.local/share/mise/installs/node'), shims: join(home, '.local/share/mise/shims'), pick: (version: string) => file(join(home, '.config/mise/config.toml'), `[tools]\nnode = "${version}"\n`) },
    };
    for (const [name, at] of Object.entries(layouts)) {
      rmSync(home, { recursive: true, force: true });
      mkdirSync(home);
      // Codex was installed under 20, then the default moved to 22, which lacks it: the shim stays.
      const v20 = prefix(join(at.installs, '20.1.0'));
      const v22 = prefix(join(at.installs, '22.11.0'));
      rmSync(join(v22, 'codex'));
      // asdf writes the plugin versions that provide each shim into it; mise links its shims to itself.
      const shim = (bin: string): string => `#!/usr/bin/env bash\n# asdf-plugin: nodejs 20.1.0\n# asdf-plugin: nodejs 22.11.0\nexec ${name} exec "${bin}" "$@"\n`;
      for (const cli of CLIS) file(join(at.shims, cli.bin), shim(cli.bin), 0o755);
      at.pick('22.11.0');
      process.env['PATH'] = DESKTOP_PATH;
      let stop = useNodeManagers(process.env, home, 'linux');
      forgetWhich();
      expect([name, resolveCommand(shippedLinux('codex'))?.shown ?? null]).toEqual([name, null]);
      expect([name, resolveCommand(shippedLinux('claude'))?.shown]).toEqual([name, join(v22, 'claude')]);
      stop();
      // Selected again, 20 answers for it with its own copy.
      at.pick('20.1.0');
      process.env['PATH'] = DESKTOP_PATH;
      stop = useNodeManagers(process.env, home, 'linux');
      forgetWhich();
      expect([name, resolveCommand(shippedLinux('codex'))?.shown]).toEqual([name, join(v20, 'codex')]);
      stop();
      // A selected version that is not installed at all: no shim answers for Codex either.
      rmSync(v22, { recursive: true });
      at.pick('22.11.0');
      process.env['PATH'] = DESKTOP_PATH;
      stop = useNodeManagers(process.env, home, 'linux');
      forgetWhich();
      expect([name, resolveCommand(shippedLinux('codex'))?.shown ?? null]).toEqual([name, null]);
      stop();
      // Uninstalled from the only Node that held it (`npm uninstall -g`), its shim stays and still answers nothing.
      rmSync(join(v20, 'codex'));
      at.pick('20.1.0');
      process.env['PATH'] = DESKTOP_PATH;
      stop = useNodeManagers(process.env, home, 'linux');
      forgetWhich();
      expect([name, resolveCommand(shippedLinux('codex'))?.shown ?? null]).toEqual([name, null]);
      // A launcher first on PATH that runs the next copy reaches that shim: Codex is missing, and what
      // the updater reads behind it is the shim it would run, not a copy further down.
      const launchers = join(home, 'launchers');
      file(join(launchers, 'codex'), '#!/bin/sh\nexec codex "$@"\n', 0o755);
      const later = join(home, 'later');
      file(join(later, 'codex'), 'ELF', 0o755);
      process.env['PATH'] = `${launchers}:${process.env['PATH']}:${later}`;
      forgetWhich();
      expect([name, resolveCommand(shippedLinux('codex'))?.shown ?? null]).toEqual([name, null]);
      expect([name, programBehindWrappers(join(launchers, 'codex'))]).toEqual([name, join(at.shims, 'codex')]);
      stop();
    }
    // An asdf shim another plugin provides too keeps answering; one only Node's plugin provides does not.
    const asdfShim = (bin: string, plugins: string[]): void => file(join(home, '.asdf/shims', bin), `#!/usr/bin/env bash\n${plugins.map((plugin) => `# asdf-plugin: ${plugin}\n`).join('')}exec asdf exec "${bin}" "$@"\n`, 0o755);
    asdfShim('tool', ['python 3.12.0', 'nodejs 20.1.0']);
    asdfShim('nodetool', ['nodejs 20.1.0']);
    const asdfWith = (versions: string): Record<string, string | null> => {
      file(join(home, '.tool-versions'), `nodejs ${versions}\n`);
      process.env['PATH'] = DESKTOP_PATH;
      const stopped = useNodeManagers(process.env, home, 'linux');
      forgetWhich();
      const seen = { tool: which('tool'), nodetool: which('nodetool') };
      stopped();
      return seen;
    };
    expect(asdfWith('22.11.0')).toEqual({ tool: join(home, '.asdf/shims/tool'), nodetool: null });
    // `path:` names a Node only asdf finds: its shims answer.
    expect(asdfWith('path:/opt/node')).toEqual({ tool: join(home, '.asdf/shims/tool'), nodetool: join(home, '.asdf/shims/nodetool') });
    // A command another mise backend installs (`npm:`, `aqua:`) is reached through its shim only: it stays,
    // even when an unselected Node version holds a copy too.
    const installs = layouts.mise.installs;
    file(join(installs, '../npm-anthropic-ai-claude-code/1.0.0/bin/claude'), '#!/bin/sh\n', 0o755);
    layouts.mise.pick('22.11.0');
    process.env['PATH'] = DESKTOP_PATH;
    let stop = useNodeManagers(process.env, home, 'linux');
    forgetWhich();
    expect(resolveCommand(shippedLinux('claude'))?.shown).toBe(join(layouts.mise.shims, 'claude'));
    expect(resolveCommand(shippedLinux('codex'))?.shown ?? null).toBeNull();
    stop();
    // The `npm:` backend's `node_modules/.bin`, where mise also looks, counts too.
    file(join(installs, '../npm-openai-codex/1.0.0/node_modules/.bin/codex'), '#!/bin/sh\n', 0o755);
    process.env['PATH'] = DESKTOP_PATH;
    stop = useNodeManagers(process.env, home, 'linux');
    forgetWhich();
    expect(resolveCommand(shippedLinux('codex'))?.shown).toBe(join(layouts.mise.shims, 'codex'));
    stop();
    // A name only mise resolves (`lts`) leaves every shim to it.
    layouts.mise.pick('lts');
    process.env['PATH'] = DESKTOP_PATH;
    stop = useNodeManagers(process.env, home, 'linux');
    forgetWhich();
    expect(resolveCommand(shippedLinux('codex'))?.shown).toBe(join(layouts.mise.shims, 'codex'));
    stop();
  });

  test('a reload follows a changed default without stacking the old one', () => {
    const v22 = prefix(join(home, '.nvm/versions/node/v22.11.0'));
    const v24 = prefix(join(home, '.nvm/versions/node/v24.1.0'));
    file(join(home, '.nvm/alias/default'), '22\n');
    const env: Record<string, string | undefined> = { PATH: '/a' };
    const stop = useNodeManagers(env, home, 'linux');
    try {
      expect(env['PATH']).toBe(`/a:${v22}`);
      file(join(home, '.nvm/alias/default'), '24\n');
      refreshNodeManagers();
      expect(env['PATH']).toBe(`/a:${v24}`);
      // The old default is still a Node of nvm's: a copy left there runs with it.
      expect(nodeManagerLaunchPath(join(v22, 'claude'), env['PATH'])).toBe(`${v22}:/a:${v24}`);
      expect(nodeManagerLaunchPath(join(v24, 'claude'), env['PATH'])).toBe(`${v24}:/a:${v24}`);
    } finally {
      stop();
    }
    expect(env['PATH']).toBe('/a');
  });

  test('a provider reload (Check again) finds the agent in the new default Node', () => {
    const dataDir = mkdtempSync(join(tmpdir(), 'boite-node-managers-data-'));
    const hostAgents = process.env['BOITE_HOST_AGENTS'];
    process.env['BOITE_HOST_AGENTS'] = '1';
    process.env['PATH'] = DESKTOP_PATH;
    const v22 = prefix(join(home, '.nvm/versions/node/v22.11.0'));
    file(join(home, '.nvm/alias/default'), '22\n');
    const stop = useNodeManagers(process.env, home, 'linux');
    try {
      const registry = new ProviderRegistry(dataDir);
      const claude = (): string | null | undefined => registry.list().loaded.find((provider) => provider.id === 'claude')?.executable;
      expect(claude()).toBe(join(v22, 'claude'));
      const v24 = prefix(join(home, '.nvm/versions/node/v24.1.0'));
      file(join(home, '.nvm/alias/default'), '24\n');
      // A reload whose announcement fails puts back the PATH the old list was found on.
      const before = registry.snapshot();
      const path = process.env['PATH'];
      registry.load();
      expect(claude()).toBe(join(v24, 'claude'));
      expect(process.env['PATH']).toBe(`${DESKTOP_PATH}:${v24}`);
      registry.restore(before);
      expect(process.env['PATH']).toBe(path);
      expect(path).toBe(`${DESKTOP_PATH}:${v22}`);
      expect(nodeManagerLaunchPath(join(v22, 'claude'), path)).toBe(`${v22}:${DESKTOP_PATH}:${v22}`);
      expect(claude()).toBe(join(v22, 'claude'));
      expect(registry.pathsPutBack()).toBe(1);
      // A reload that changed nothing and fails puts back no PATH: the managers' places are read anew, the same.
      file(join(home, '.nvm/alias/default'), '22\n');
      const same = registry.snapshot();
      registry.load();
      registry.restore(same);
      expect(registry.pathsPutBack()).toBe(1);
    } finally {
      stop();
      if (hostAgents === undefined) delete process.env['BOITE_HOST_AGENTS'];
      else process.env['BOITE_HOST_AGENTS'] = hostAgents;
      rmSync(dataDir, { recursive: true, force: true });
    }
  });

  test('Windows keeps its PATH: its managers put their directory on the system PATH', () => {
    prefix(join(home, '.nvm/versions/node/v22.11.0'));
    file(join(home, '.nvm/alias/default'), '22\n');
    const env: Record<string, string | undefined> = { PATH: 'C:\\Windows' };
    const stop = useNodeManagers(env, home, 'win32');
    expect(env['PATH']).toBe('C:\\Windows');
    stop();
  });
});
