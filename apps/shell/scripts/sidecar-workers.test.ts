import { expect, test } from 'bun:test';
import shared from '../src-tauri/tauri.bundle.conf.json';
import linux from '../src-tauri/tauri.bundle.linux.conf.json';
import rust from '../src-tauri/tauri.bundle.rust.conf.json';
import windows from '../src-tauri/tauri.bundle.windows.conf.json';
import { sidecarWorkers } from './sidecar-workers.ts';

test.each([
  ['darwin', {}, ['artifact-retention-worker.js']],
  ['linux', linux.bundle, ['artifact-retention-worker.js', 'linux-tcp-worker.js']],
  ['win32', windows.bundle, ['artifact-retention-worker.js', 'guard-worker.js', 'jobs-worker.js']],
] as const)('%s stages and bundles only its sidecar workers', (platform, overlay, workers) => {
  const overrides = 'resources' in overlay ? overlay.resources : {};
  const resources = { ...shared.bundle.resources, ...overrides };
  expect([...sidecarWorkers(platform, false)].sort()).toEqual([...workers]);
  expect(Object.entries(resources).filter(([source]) => source.endsWith('-worker.js')).sort()).toEqual(
    workers.map(worker => [`binaries/${worker}`, worker]),
  );
});

test('the Rust core is packed alone: its overlay takes out all that lay beside the TypeScript one', () => {
  expect(sidecarWorkers('win32', true)).toEqual([]);
  const kept = Object.entries({ ...shared.bundle.resources, ...linux.bundle.resources, ...windows.bundle.resources, ...rust.bundle.resources })
    .filter(([, target]) => target !== null).map(([source]) => source);
  expect(kept.filter(source => /worker|core/.test(source))).toEqual([]);
  expect(rust.bundle.externalBin).toEqual(['binaries/boite-core']);
});
