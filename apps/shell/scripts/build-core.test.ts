import { mkdtempSync, readFileSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { expect, test } from 'bun:test';
import { keptOr, visualCpp } from './build-core.ts';

test('names the library of Visual C++ that a program asks for', () => {
  const program = (...names: string[]) => Buffer.from(`MZ\0\u00ff\0${names.join('\0')}\0`, 'latin1');
  expect(visualCpp(program('KERNEL32.dll', 'VCRUNTIME140.dll'))).toBe('VCRUNTIME140.dll');
  expect(visualCpp(program('vcruntime140_1.dll'))).toBe('vcruntime140_1.dll');
  expect(visualCpp(program('MSVCP140.dll'))).toBe('MSVCP140.dll');
  // Windows has these.
  expect(visualCpp(program('KERNEL32.dll', 'bcryptprimitives.dll', 'api-ms-win-core-synch-l1-2-0.dll'))).toBeNull();
});

test('a core is built once for a target, and then taken from the folder that keeps it', async () => {
  const folder = mkdtempSync(join(tmpdir(), 'boite-kept-core-'));
  let built = 0;
  const build = async () => {
    const made = join(folder, 'made');
    writeFileSync(made, `core ${++built}`);
    return made;
  };
  const kept = join(folder, 'kept');
  const said = async (target: string, where?: string) => readFileSync(await keptOr(where, target, build), 'utf8');
  try {
    expect([await said('here', kept), await said('here', kept), await said('there', kept)]).toEqual(['core 1', 'core 1', 'core 2']);
    expect([await said('here'), await said('here', '')]).toEqual(['core 3', 'core 4']);
  } finally { rmSync(folder, { recursive: true, force: true }); }
});
