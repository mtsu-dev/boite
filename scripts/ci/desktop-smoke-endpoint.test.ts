import { afterEach, describe, expect, test } from 'bun:test';
import { mkdtempSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { startupSeconds, waitForCoreEndpoint } from './desktop-smoke-endpoint.ts';
import { thrown } from '../../packages/core/test/settle.ts';

describe('desktop smoke endpoint', () => {
  const directories: string[] = [];
  afterEach(() => {
    for (const directory of directories.splice(0)) rmSync(directory, { recursive: true, force: true });
  });

  test('waits for a partially written or malformed endpoint to become valid', async () => {
    const directory = mkdtempSync(join(tmpdir(), 'boite-endpoint-'));
    directories.push(directory);
    const file = join(directory, 'core.json');
    writeFileSync(file, '{"pid":123,');
    setTimeout(() => writeFileSync(file, '{"pid":0,"port":70000,"token":""}'), 50);
    setTimeout(() => writeFileSync(file, '{"pid":123,"port":456,"token":"secret"}'), 150);

    expect(await waitForCoreEndpoint(file, {
      deadline: Date.now() + 1_000,
      seconds: 1,
      exitCode: () => null,
    })).toEqual({ pid: 123, port: 456, token: 'secret' });
  });

  test('waits for the next core while the file still names the one before', async () => {
    const directory = mkdtempSync(join(tmpdir(), 'boite-endpoint-'));
    directories.push(directory);
    const file = join(directory, 'core.json');
    writeFileSync(file, '{"pid":123,"port":456,"token":"secret"}');
    setTimeout(() => writeFileSync(file, '{"pid":124,"port":456,"token":"secret"}'), 50);

    expect(await waitForCoreEndpoint(file, {
      deadline: Date.now() + 1_000,
      seconds: 1,
      before: 123,
      exitCode: () => null,
    })).toEqual({ pid: 124, port: 456, token: 'secret' });
  });

  test('fails as soon as the shell exits', async () => {
    expect(await thrown(waitForCoreEndpoint('missing-core.json', {
      deadline: Date.now() + 30_000,
      seconds: 30,
      exitCode: () => 17,
    }))).toThrow('Shell exited with 17');
  });

  test('keeps the startup deadline while the endpoint is incomplete', async () => {
    const directory = mkdtempSync(join(tmpdir(), 'boite-endpoint-'));
    directories.push(directory);
    const file = join(directory, 'core.json');
    writeFileSync(file, '{"pid":123,');

    expect(await thrown(waitForCoreEndpoint(file, {
      deadline: Date.now() - 1,
      seconds: 90,
      exitCode: () => null,
    }))).toThrow('within 90 seconds');
  });

  test('the startup budget is 30 s unless the environment names a positive number', () => {
    expect(startupSeconds(undefined)).toBe(30);
    expect(startupSeconds('')).toBe(30);
    expect(startupSeconds('abc')).toBe(30);
    expect(startupSeconds('-5')).toBe(30);
    expect(startupSeconds('90')).toBe(90);
  });
});

describe('desktop smoke evidence', () => {
  test('keeps the ps header and only the rows of the shell process group', async () => {
    const { groupRows } = await import('./desktop-smoke-evidence.ts');
    const ps = [
      '  PID  PPID  PGID STAT  %CPU     ELAPSED COMMAND',
      '  400     1   400 S      0.0       00:31 /tmp/Boite.app/Contents/MacOS/boite-shell',
      '  401   400   400 R     98.0       00:30 /tmp/Boite.app/Contents/MacOS/boite-core',
      '  402     1   402 S      0.0       01:00 /usr/sbin/unrelated',
    ].join('\n');
    expect(groupRows(ps, 400).split('\n')).toEqual([
      '  PID  PPID  PGID STAT  %CPU     ELAPSED COMMAND',
      '  400     1   400 S      0.0       00:31 /tmp/Boite.app/Contents/MacOS/boite-shell',
      '  401   400   400 R     98.0       00:30 /tmp/Boite.app/Contents/MacOS/boite-core',
    ]);
  });

  test('keeps the app group, the keeper of the data directory and everything below them, even listed before its parent', async () => {
    const { processTree } = await import('./desktop-smoke-evidence.ts');
    const header = '  PID  PPID  PGID TPGID STAT  %CPU     ELAPSED TTY      COMMAND';
    const ps = [
      header,
      '  400     1   400     0 S      0.0       00:31 ??       /tmp/Boite.app/Contents/MacOS/boite-shell',
      '  401   400   400     0 S      0.5       00:30 ??       /tmp/Boite.app/Contents/MacOS/boite-core',
      '  390   410   390   390 Ss+    0.0       00:02 ttys003  /bin/sh',
      '  410     1   410     0 Ss     0.1       00:20 ??       /tmp/Boite.app/Contents/MacOS/boite-core --keeper --data-dir /tmp/boite-installed-a/data --socket /tmp/k.sock',
      '  420     1   420     0 Ss     0.0       00:20 ??       /tmp/Boite.app/Contents/MacOS/boite-core --keeper --data-dir /tmp/boite-installed-b/data --socket /tmp/other.sock',
      '  421   420   421   421 Ss+    0.0       00:02 ttys004  /bin/sh',
    ].join('\n');
    const tree = processTree(ps, row => row.pgid === 400 || row.command.includes('/tmp/boite-installed-a/data'));
    expect(tree.rows.map(row => [row.pid, row.tty])).toEqual([[400, '??'], [401, '??'], [390, 'ttys003'], [410, '??']]);
    expect(tree.text.split('\n')[0]).toBe(header);
    expect(tree.rows[3]!.command).toEndWith('--socket /tmp/k.sock');
  });

  test('times a launch that ends, and stops one still running at its deadline instead of waiting for it', async () => {
    const { timedLaunch } = await import('./desktop-smoke-evidence.ts');
    expect(await timedLaunch([process.execPath, '-e', 'process.exit(3)'], 30)).toMatch(/^exited with 3 after \d+ ms$/);
    const at = performance.now();
    expect(await timedLaunch([process.execPath, '-e', 'setTimeout(() => {}, 60_000)'], 1)).toBe('still running after 1 s, stopped');
    expect(performance.now() - at).toBeLessThan(10_000);
  });

  test('keeps the header and the busiest rows by CPU, each cut', async () => {
    const { busiest } = await import('./desktop-smoke-evidence.ts');
    const ps = [
      '  PID  PPID STAT  %CPU %MEM     ELAPSED COMMAND',
      '  101     1 Ss     0.0  0.1       10:00 /usr/libexec/idle',
      '  102     1 Rs    97.5  2.0       00:40 /usr/libexec/oahd-helper ' + 'x'.repeat(300),
      '  103     1 S     12.0  0.5       01:00 /usr/sbin/mds',
    ].join('\n');
    const lines = busiest(ps, 2).split('\n');
    expect(lines.map(line => line.trim().split(/\s+/)[0])).toEqual(['PID', '102', '103']);
    expect(lines[1]!.length).toBe(200);
  });
});
