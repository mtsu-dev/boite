import { afterEach, expect, test } from 'bun:test';
import { mkdirSync, mkdtempSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { cliLines, coreCommand } from './core-command.ts';

const folders: string[] = [];
afterEach(() => { for (const folder of folders.splice(0)) rmSync(folder, { recursive: true, force: true }); });

/** A release whose files each print their own name, then what they were told. */
function release(...files: string[]): string {
  const folder = mkdtempSync(join(tmpdir(), 'boite-core-command-'));
  folders.push(folder);
  mkdirSync(join(folder, 'core'));
  for (const file of files) writeFileSync(join(folder, 'core', file), `#!/bin/sh\necho "${file} $*"\n`, { mode: 0o755 });
  return folder;
}

test.skipIf(process.platform === 'win32')('a release is run by its program, or by Bun when it has none', () => {
  for (const [folder, name] of [[release('main.js', 'boite-core'), 'boite-core'], [release('main.js'), 'main.js']] as const) {
    const [command, args] = coreCommand(folder, '/bin/sh', '--port', '0');
    expect(Bun.spawnSync([command, ...args]).stdout.toString()).toBe(`${name} --port 0\n`);
    expect(Bun.spawnSync(['/bin/sh', '-c', cliLines(folder, '/bin/sh').join('\n'), 'boite', 'where']).stdout.toString()).toBe(`${name} cli where\n`);
  }
});
