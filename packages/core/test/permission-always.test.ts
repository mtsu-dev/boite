import { expect, test } from 'bun:test';
import { rememberedCall } from '@boite/contracts';

test('Always allow keeps a command by its command, whatever its description says', () => {
  expect(rememberedCall('Bash', { command: 'bun test', description: 'Run the tests' })).toBe(rememberedCall('Bash', { command: 'bun test', description: 'Run them again' }));
  expect(rememberedCall('Bash', { command: 'bun test' })).not.toBe(rememberedCall('Bash', { command: 'bun test --watch' }));
  expect(rememberedCall('Bash', { command: 'bun test' })).not.toBe(rememberedCall('Shell', { command: 'bun test' }));
  expect(rememberedCall('exec', { cmd: 'rm -rf build', workdir: '/a' })).not.toBe(rememberedCall('exec', { cmd: 'rm -rf build', workdir: '/b' }));
  expect(rememberedCall('Run', { command: 'git', path: 'a' })).not.toBe(rememberedCall('Run', { command: 'git', path: 'b' }));
});

test('Always allow keeps a file tool by its file, and any other call by its whole input', () => {
  expect(rememberedCall('Edit', { file_path: 'src/a.ts', old_string: 'a', new_string: 'b' })).toBe(rememberedCall('Edit', { file_path: 'src/a.ts', old_string: 'c', new_string: 'd' }));
  expect(rememberedCall('Edit', { file_path: 'src/a.ts' })).not.toBe(rememberedCall('Edit', { file_path: 'src/b.ts' }));
  expect(rememberedCall('fetch', { url: 'https://a.example' })).not.toBe(rememberedCall('fetch', { url: 'https://b.example' }));
  expect(rememberedCall('fake_tool', { echo: true })).toBe(rememberedCall('fake_tool', { echo: true }));
});
