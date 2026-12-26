import { expect, test } from 'bun:test';
import { readFileSync } from 'node:fs';
import { join } from 'node:path';
import { hostProtocol, rustJournal } from './core-kind.ts';

test('the journal of the Rust core counts its steps and stays apart from the TypeScript one', () => {
  expect(rustJournal('const STEPS: &[&str] = &[\n    include_str!("schema.sql"),\n    include_str!("two.sql"),\n];\ninclude_str!("other")')).toBe(1002);
  expect(rustJournal()).toBeGreaterThan(1000);
  expect(() => rustJournal('const STEPS: Vec<&str> = vec![];')).toThrow('STEPS');
});

test('the build of the desktop app counts the steps of the journal where they are', () => {
  const root = join(import.meta.dir, '..', '..');
  const [, from = ''] = /rust_journal\(&read\("([^"]+)"\)\)/.exec(readFileSync(join(root, 'apps/shell/src-tauri/build.rs'), 'utf8')) ?? [];
  expect(rustJournal(readFileSync(join(root, from), 'utf8'))).toBe(rustJournal());
});

test('the version of the host protocol is read from its source', () => {
  expect(hostProtocol('/// How.\npub const VERSION: u32 = 7;\n')).toBe(7);
  expect(hostProtocol()).toBeGreaterThan(0);
  expect(() => hostProtocol('const VERSION: u32 = 7;')).toThrow('frame.rs');
});
