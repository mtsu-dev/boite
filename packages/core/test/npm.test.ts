import { mkdirSync, mkdtempSync, renameSync, rmSync, symlinkSync, unlinkSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { afterEach, beforeEach, describe, expect, test } from 'bun:test';
import { isNpmSpec, npmInstallOf, npmRetirePath, resolveNpm } from '../src/providers/npm.ts';
import { forgetWhich } from '../src/providers/which.ts';

const windows = process.platform === 'win32';
let prefix: string;
let saved: string | undefined;

/** Lays a package out where `npm install -g --prefix <prefix>` would. */
function install(name: string, manifest: Record<string, unknown>, files: string[]): string {
  const dir = join(prefix, ...(windows ? ['node_modules'] : ['lib', 'node_modules']), ...name.split('/'));
  mkdirSync(dir, { recursive: true });
  writeFileSync(join(dir, 'package.json'), JSON.stringify({ name, ...manifest }), 'utf8');
  for (const file of files) {
    mkdirSync(join(dir, file, '..'), { recursive: true });
    writeFileSync(join(dir, file), '', 'utf8');
  }
  return dir;
}

beforeEach(() => {
  prefix = mkdtempSync(join(tmpdir(), 'boite-npm-'));
  saved = process.env['npm_config_prefix'];
  process.env['npm_config_prefix'] = prefix;
});

afterEach(() => {
  if (saved === undefined) delete process.env['npm_config_prefix'];
  else process.env['npm_config_prefix'] = saved;
  rmSync(prefix, { recursive: true, force: true });
});

describe('npm candidates', () => {
  test.skipIf(windows)('a prefix whose lib/node_modules is a link to another prefix\'s is the prefix whose bin npm wrote the command in', () => {
    install('@lab/agent', { version: '1.0.0', bin: { lab: 'cli.js' } }, ['cli.js']);
    const other = join(prefix, 'other');
    mkdirSync(join(other, 'lib'), { recursive: true });
    mkdirSync(join(other, 'bin'), { recursive: true });
    symlinkSync(join(prefix, 'lib', 'node_modules'), join(other, 'lib', 'node_modules'));
    symlinkSync('../lib/node_modules/@lab/agent/cli.js', join(other, 'bin', 'lab'));
    expect(npmInstallOf(join(other, 'bin', 'lab'))?.prefix).toBe(other);
  });

  test.skipIf(windows)('a prefix whose lib/node_modules is a link is read from the link npm wrote, followed as the system does', () => {
    // `<prefix>/lib/node_modules` on another disk, and `active` a link to `<prefix>/bin` elsewhere in the home.
    install('@lab/agent', { version: '1.0.0', bin: { lab: 'cli.js' } }, ['cli.js']);
    const modules = join(prefix, 'lib', 'node_modules');
    const disk = join(prefix, '..', `${prefix.split('/').at(-1)}-disk`);
    rmSync(disk, { recursive: true, force: true });
    renameSync(modules, disk);
    symlinkSync(disk, modules);
    mkdirSync(join(prefix, 'bin'), { recursive: true });
    symlinkSync('../lib/node_modules/@lab/agent/cli.js', join(prefix, 'bin', 'lab'));
    const home = join(prefix, 'home');
    mkdirSync(home, { recursive: true });
    symlinkSync(join(prefix, 'bin'), join(home, 'active'));
    try {
      expect(npmInstallOf(join(prefix, 'bin', 'lab'))?.prefix).toBe(prefix);
      // `../lib` from `active` would be `<prefix>/home/lib`; the system reads it from `<prefix>/bin`.
      expect(npmInstallOf(join(home, 'active', 'lab'))?.prefix).toBe(prefix);
    } finally {
      rmSync(disk, { recursive: true, force: true });
    }
  });

  test.skipIf(windows)('a path npm replaces is parked under the name arborist gives it', () => {
    // Names arborist's `retire-path.js` (npm 11.20) gives these paths.
    expect(npmRetirePath('/home/u/.npm-global/lib/node_modules/@opencode/cli')).toBe('/home/u/.npm-global/lib/node_modules/@opencode/.cli-dadbR8H9');
    expect(npmRetirePath('/home/u/.npm-global/bin/opencode2')).toBe('/home/u/.npm-global/bin/.opencode2-3miIdyjT');
  });

  test('a package name is accepted with an optional bin, anything path-like is not', () => {
    expect(isNpmSpec('@earendil-works/pi-coding-agent#pi')).toBe(true);
    expect(isNpmSpec('opencode-ai')).toBe(true);
    expect(isNpmSpec('../escape')).toBe(false);
    expect(isNpmSpec('C:\\tools\\pi.cmd')).toBe(false);
    expect(isNpmSpec('@scope/')).toBe(false);
  });

  test('the named bin of a scoped package is found under the prefix and run by the Node beside it', () => {
    const dir = install('@boite-test/agent', { bin: { other: 'dist/other.js', agent: 'dist/cli.js' } }, ['dist/cli.js', 'dist/other.js']);
    const node = windows ? join(prefix, 'node.exe') : join(prefix, 'bin', 'node');
    mkdirSync(join(node, '..'), { recursive: true });
    writeFileSync(node, '', 'utf8');

    const found = resolveNpm('@boite-test/agent#agent');
    expect(found?.script).toBe(join(dir, 'dist', 'cli.js'));
    expect(found?.executable).toBe(node);
  });

  test('a string bin and a bin-less spec both resolve to the only script', () => {
    const dir = install('@boite-test/single', { bin: 'cli.js' }, ['cli.js']);
    expect(resolveNpm('@boite-test/single')?.script).toBe(join(dir, 'cli.js'));
    expect(resolveNpm('@boite-test/single#anything')?.script).toBe(join(dir, 'cli.js'));
  });

  test('a manifest naming another package, a bin outside the package or a missing script is not a match', () => {
    install('@boite-test/renamed', { name: '@boite-test/other', bin: 'cli.js' }, ['cli.js']);
    // The bin resolves beside the scope directory, so the file exists and only the containment check refuses it.
    const escape = install('@boite-test/escape', { bin: '../../outside.js' }, []);
    writeFileSync(join(escape, '..', '..', 'outside.js'), '', 'utf8');
    install('@boite-test/unbuilt', { bin: 'dist/cli.js' }, []);

    expect(resolveNpm('@boite-test/renamed')).toBeNull();
    expect(resolveNpm('@boite-test/escape')).toBeNull();
    expect(resolveNpm('@boite-test/unbuilt')).toBeNull();
    expect(resolveNpm('@boite-test/absent')).toBeNull();
  });

  test('a kept answer whose script is gone resolves again, and a miss lasts until the lookups are forgotten', () => {
    const dir = install('@boite-test/kept', { bin: 'cli.js' }, ['cli.js']);
    expect(resolveNpm('@boite-test/kept')?.script).toBe(join(dir, 'cli.js'));
    unlinkSync(join(dir, 'cli.js'));
    expect(resolveNpm('@boite-test/kept')).toBeNull();

    // Installed in a terminal after a miss: found once a reload forgets the lookups.
    const later = install('@boite-test/later', { bin: 'cli.js' }, []);
    expect(resolveNpm('@boite-test/later')).toBeNull();
    writeFileSync(join(later, 'cli.js'), '', 'utf8');
    expect(resolveNpm('@boite-test/later')).toBeNull();
    forgetWhich();
    expect(resolveNpm('@boite-test/later')?.script).toBe(join(later, 'cli.js'));
  });
});
