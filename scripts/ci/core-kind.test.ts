import { expect, test } from 'bun:test';
import { rustJournal } from './core-kind.ts';

test('the journal of the Rust core counts its steps and stays apart from the TypeScript one', () => {
  expect(rustJournal('const STEPS: &[&str] = &[\n    include_str!("schema.sql"),\n    include_str!("two.sql"),\n];\ninclude_str!("other")')).toBe(1002);
  expect(rustJournal()).toBeGreaterThan(1000);
  expect(() => rustJournal('const STEPS: Vec<&str> = vec![];')).toThrow('STEPS');
});
