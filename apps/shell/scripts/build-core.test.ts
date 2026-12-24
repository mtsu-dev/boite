import { expect, test } from 'bun:test';
import { visualCpp } from './build-core.ts';

test('names the library of Visual C++ that a program asks for', () => {
  const program = (...names: string[]) => Buffer.from(`MZ\0\u00ff\0${names.join('\0')}\0`, 'latin1');
  expect(visualCpp(program('KERNEL32.dll', 'VCRUNTIME140.dll'))).toBe('VCRUNTIME140.dll');
  expect(visualCpp(program('vcruntime140_1.dll'))).toBe('vcruntime140_1.dll');
  expect(visualCpp(program('MSVCP140.dll'))).toBe('MSVCP140.dll');
  // Windows has these.
  expect(visualCpp(program('KERNEL32.dll', 'bcryptprimitives.dll', 'api-ms-win-core-synch-l1-2-0.dll'))).toBeNull();
});
