import { expect, test } from 'bun:test';
import { cratesOf, isAllowed } from './crate-licenses.ts';

test('a licence is allowed when one of its choices is', () => {
  const allowed = ['MIT', 'MIT/Apache-2.0', 'GPL-3.0 OR MIT', '(MIT OR Apache-2.0) AND Unicode-3.0', 'Apache-2.0 WITH LLVM-exception OR GPL-2.0', 'Apache-2.0 AND ISC', '((MIT OR GPL-2.0) AND (GPL-3.0 OR ISC))', '(Apache-2.0 WITH LLVM-exception) AND MIT'];
  const refused = ['', 'GPL-3.0', 'MIT AND GPL-3.0', '(GPL-2.0 OR LGPL-3.0) AND MIT', 'AGPL-3.0 OR SSPL-1.0', 'true', '(GPL-3.0 AND (GPL-2.0 OR MIT))', '(GPL-3.0 AND (GPL-2.0 OR MIT) AND MIT)', '(MIT'];
  expect(allowed.filter((license) => !isAllowed(license))).toEqual([]);
  expect(refused.filter(isAllowed)).toEqual([]);
});

test('what only tests need is no part of the program', () => {
  const crate = (name: string, source: string | null) => ({ id: name, name, source, version: '1.0.0', license: 'MIT', authors: [], repository: null, manifest_path: '' });
  const on = (pkg: string, kind: string | null) => ({ pkg, dep_kinds: [{ kind }] });
  const nodes = [
    { id: 'boite-cli', deps: [on('boite-core', null), on('tempfile', 'dev')] },
    { id: 'boite-core', deps: [on('serde', null), on('cc', 'build'), on('tinyasr', null)] },
    { id: 'boite-app', deps: [on('egui', null)] },
  ];
  const packages = [crate('boite-cli', null), crate('boite-core', null), crate('boite-app', null), crate('tinyasr', null), ...['tempfile', 'serde', 'cc', 'egui'].map((name) => crate(name, 'registry'))];
  expect(cratesOf({ packages, resolve: { nodes } }).map(({ name }) => name)).toEqual(['tinyasr', 'serde', 'cc']);
});
