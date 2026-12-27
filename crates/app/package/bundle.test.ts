import { expect, test } from 'bun:test';
import { mkdirSync, mkdtempSync, readdirSync, readFileSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import manifest from '../../../package.json';
import { aside, asked, control, NATIVE, refused } from './bundle.ts';
import { own } from './licenses.ts';

test('the packages are those of the web window until somebody says otherwise', () => {
  expect(Object.keys(manifest.boite)).toEqual(['core']);
  expect(NATIVE).toBe(false);
});

test('the kinds of package are read apart from what the bundler takes', () => {
  const configs = ['--config', 'src-tauri/tauri.bundle.conf.json'];
  expect(asked(['build', ...configs])).toEqual({ bundles: null, rest: configs, bundle: true });
  expect(asked(['bundle', ...configs, '--bundles', 'app,dmg', '--verbose'])).toEqual({ bundles: ['app', 'dmg'], rest: [...configs, '--verbose'], bundle: true });
  expect(asked(['build', '--no-bundle'])).toEqual({ bundles: null, rest: [], bundle: false });
});

test('a Debian package asks for the web view of its pages, and for no GTK of its window', () => {
  const before = ['Package: boite', 'Version: 1', 'Depends: xdg-utils, libwebkit2gtk-4.1-0, libgtk-3-0', 'Description: Boite', ' More of it.', ''].join('\n');
  const after = control(before);
  expect(after).not.toMatch(/libgtk/);
  // `dpkg` refuses an update that asks for what the computer lacks, and a light desktop lacks this one.
  expect(after).not.toMatch(/^Depends:.*libxkbcommon-x11/m);
  expect(after).toMatch(/^Package: boite\nVersion: 1\nDepends: libasound2 \| libasound2t64, .*xdg-utils, libwebkit2gtk-4\.1-0\nRecommends: pkexec \| policykit-1, libxkbcommon-x11-0\nDescription: Boite\n More of it\.\n$/);
});

test('an AppImage leaves the Debian package that was signed before it as it was', async () => {
  const room = mkdtempSync(join(tmpdir(), 'boite-aside-'));
  try {
    const debs = join(room, 'deb');
    const make = async (content: string) => {
      mkdirSync(debs, { recursive: true });
      expect(readdirSync(debs)).toEqual([]);
      writeFileSync(join(debs, 'Boite.deb'), content);
    };
    // Nothing was made before it: nothing stays.
    await aside(debs, () => make('alone'));
    expect(readdirSync(room)).toEqual([]);
    await make('signed');
    await aside(debs, () => make('again'));
    expect(readFileSync(join(debs, 'Boite.deb'), 'utf8')).toBe('signed');
    // The workflow tries again after an error of the server.
    await expect(aside(debs, async () => { await make('half'); throw refused('https://example.com/runtime', 502); })).rejects.toThrow('502');
    expect(readFileSync(join(debs, 'Boite.deb'), 'utf8')).toBe('signed');
    expect(readdirSync(room)).toEqual(['deb']);
  } finally {
    rmSync(room, { recursive: true, force: true });
  }
});

test('the workflow tries again after an error of the server, of either bundler, and after no other', () => {
  const workflow = readFileSync(join(import.meta.dir, '../../../.github/workflows/desktop.yml'), 'utf8');
  const again = new RegExp(/! grep -qE '([^']+)' "\$log"/.exec(workflow)![1]!);
  expect('failed to bundle project: `http status: 500`').toMatch(again);
  expect(refused('https://example.com/runtime', 502).message).toMatch(again);
  expect(refused('https://example.com/runtime', 404).message).not.toMatch(again);
});

test('the licences of the window are those that its core does not have', () => {
  const crate = (id: string, source: string | null = 'crates.io') => ({ id, name: id, version: '1.0.0', source, license: 'MIT', authors: [], repository: null, manifest_path: '' });
  const node = (id: string, ...deps: string[]) => ({ id, deps: deps.map((pkg) => ({ pkg, dep_kinds: [{ kind: null }] })) });
  const packages = [crate('boite-cli', null), crate('boite-app', null), crate('serde'), crate('egui'), crate('axum')];
  const nodes = [node('boite-cli', 'serde', 'axum'), node('boite-app', 'serde', 'egui'), node('serde'), node('egui'), node('axum')];
  expect(own({ packages, resolve: { nodes } }).map(({ name }) => name)).toEqual(['egui']);
});
