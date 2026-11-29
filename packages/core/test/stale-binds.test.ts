import { expect, test } from 'bun:test';
import { mkdirSync, mkdtempSync, realpathSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { linuxStaleDataBinds } from '../src/platform/linux-mounts.ts';
import { staleBindMessage, watchStaleDataBinds } from '../src/stale-binds.ts';
import { runCli } from '../src/cli.ts';
import { startTestCore } from './harness.ts';

const id = '027e79ff-8b1c-4a7f-906d-e2a0f805d5d7';

/**
 * A `/proc` as BoiteOS shows it after a rollback renamed the data aside: the
 * host mounts the btrfs subvolume `/home` at /home, so another namespace's
 * binds name their source from the top of the filesystem.
 */
function fakeProc(dataDir: string) {
  const proc = mkdtempSync(join(tmpdir(), 'boite-proc-'));
  const fs = (path: string) => path.replace(/ /g, '\\040');
  const line = (n: number, root: string, at: string) => `${n} 1 0:46 ${fs(root)} ${fs(at)} rw,relatime,idmapped master:1 - btrfs /dev/nvme0n1p6 rw,subvol=/home`;
  const write = (pid: string, mountinfo: string[], cgroup = '0::/user.slice\n') => {
    mkdirSync(join(proc, pid));
    writeFileSync(join(proc, pid, 'mountinfo'), `${mountinfo.join('\n')}\n`);
    writeFileSync(join(proc, pid, 'cgroup'), cgroup);
  };
  // The host: `/` from another device, the data directory under /home.
  const parent = dataDir.slice(0, dataDir.lastIndexOf('/'));
  write('self', ['20 1 254:1 / / rw - ext4 /dev/sda1 rw', '21 20 0:46 /home /home rw - btrfs /dev/nvme0n1p6 rw,subvol=/home', `22 20 0:46 ${fs(`/home${parent}`)} ${fs(parent)} rw - btrfs /dev/nvme0n1p6 rw,subvol=/home`]);
  const fsPath = (path: string) => `/home${path}`;
  // The bots' sandbox: its checkout and the ro git files under it were bound before the rollback.
  const workspaces = `${dataDir}.failed-${id}/agent-workspaces`;
  write('400', [
    '30 1 0:46 / / rw - btrfs /dev/nvme0n1p6 rw,subvol=/',
    line(31, fsPath(workspaces), `${dataDir}/agent-workspaces`),
    line(32, fsPath(`${workspaces}/agt_a/.git/hooks`), `${dataDir}/agent-workspaces/agt_a/.git/hooks`),
    // Bound after the rollback, so on the live data: not stale.
    line(33, fsPath(`${dataDir}/accounts`), '/home/agent/.boite-accounts'),
    // A sibling whose name only starts like the data directory's is someone else's.
    line(34, fsPath(`${dataDir}x/other`), '/srv/other'),
  ], '0::/system.slice/boiteos-thread-agent_workspaces.service/anchor\n');
  // Another process of the same sandbox: one record per unit and mount, not per process.
  write('401', [line(31, fsPath(workspaces), `${dataDir}/agent-workspaces`)], '0::/system.slice/boiteos-thread-agent_workspaces.service/anchor\n');
  // A deleted source, outside BoiteOS.
  write('500', [line(40, `${fsPath(`${dataDir}/skills`)}//deleted`, '/opt/skills')], '0::/user.slice/user-1000.slice/app.scope\n');
  // Nothing of the data directory.
  write('600', ['50 1 0:46 / / rw - btrfs /dev/nvme0n1p6 rw']);
  // Moved aside, then the rejected copy deleted: still on it, and on nothing the core reads.
  write('700', [line(60, `${fsPath(`${dataDir}.failed-${id}/agent-workspaces`)}//deleted`, '/work')], '0::/system.slice/boiteos-thread-other.service\n');
  // Folders whose names only look like a rollback's.
  write('800', [line(70, fsPath(`${dataDir}.failed-archive/x`), '/archive'), line(71, fsPath(`${dataDir}.unused-archive`), '/archive2')]);
  // A restore set aside, its name taken once already.
  write('900', [line(80, fsPath(`${dataDir}.unused-restore-${id}-1/agent-workspaces`), '/old')]);
  return proc;
}

// The scanner reads Linux's /proc with POSIX paths; only Linux wires it.
test.skipIf(process.platform === 'win32')('a sandbox bound before a rollback is found on the data moved aside, named by its thread, with the live path it stood for', async () => {
  const root = realpathSync(mkdtempSync(join(tmpdir(), 'boite stale-')));
  const dataDir = join(root, 'boite2');
  mkdirSync(dataDir);
  const proc = fakeProc(dataDir);
  try {
    const binds = (await linuxStaleDataBinds(dataDir, proc)).sort((a, b) => a.pid - b.pid || a.mountPoint.localeCompare(b.mountPoint));
    expect(binds).toEqual([
      { pid: 400, unit: 'boiteos-thread-agent_workspaces.service', thread: 'agent_workspaces', mountPoint: `${dataDir}/agent-workspaces`,
        source: `${dataDir}.failed-${id}/agent-workspaces`, live: `${dataDir}/agent-workspaces` },
      { pid: 400, unit: 'boiteos-thread-agent_workspaces.service', thread: 'agent_workspaces', mountPoint: `${dataDir}/agent-workspaces/agt_a/.git/hooks`,
        source: `${dataDir}.failed-${id}/agent-workspaces/agt_a/.git/hooks`, live: `${dataDir}/agent-workspaces/agt_a/.git/hooks` },
      { pid: 500, unit: 'app.scope', thread: null, mountPoint: '/opt/skills', source: `${dataDir}/skills (deleted)`, live: `${dataDir}/skills` },
      { pid: 700, unit: 'boiteos-thread-other.service', thread: 'other', mountPoint: '/work', source: `${dataDir}.failed-${id}/agent-workspaces (deleted)`, live: `${dataDir}/agent-workspaces` },
      { pid: 900, unit: null, thread: null, mountPoint: '/old', source: `${dataDir}.unused-restore-${id}-1/agent-workspaces`, live: `${dataDir}/agent-workspaces` },
    ]);
  } finally { rmSync(proc, { recursive: true, force: true }); rmSync(root, { recursive: true, force: true }); }
});

test('stale sandbox binds are a problem `boite logs problems` shows, with each sandbox and the restart that waits for its jobs', async () => {
  const harness = await startTestCore();
  try {
    const bind = { pid: 400, unit: 'boiteos-thread-agent_workspaces.service', thread: 'agent_workspaces', mountPoint: `${harness.dataDir}/agent-workspaces`,
      source: `${harness.dataDir}.failed-${id}/agent-workspaces`, live: `${harness.dataDir}/agent-workspaces` };
    const hooks = { ...bind, mountPoint: `${bind.mountPoint}/agt_a/.git/hooks`, source: `${bind.source}/agt_a/.git/hooks`, live: `${bind.live}/agt_a/.git/hooks` };
    const other = { ...bind, pid: 700, unit: 'boiteos-thread-other.service', thread: 'other' };
    let passes = 0;
    const stop = watchStaleDataBinds(async () => { passes++; return [bind, hooks, other]; }, harness.dataDir, (level, message, context) => harness.core.logs[level](message, context), { firstMs: 0, everyMs: 5 });
    while (passes < 2) await Bun.sleep(5);
    stop();
    const after = passes;
    await Bun.sleep(20);
    // Stopped, it looks no more.
    expect(passes).toBe(after);
    writeFileSync(join(harness.dataDir, 'core.json'), JSON.stringify({ port: harness.server.port, host: '127.0.0.1', token: harness.token }), { mode: 0o600 });
    let output = '', errors = '';
    const code = await runCli(['logs', 'problems', '--data-dir', harness.dataDir, '--since', '10m'], { env: {}, cwd: harness.dataDir, out: value => { output += value; }, err: value => { errors += value; } });
    expect({ code, errors }).toEqual({ code: 0, errors: '' });
    const line = output.split('\n').find(text => text.includes('sandbox/sandbox.stale-data-bind'));
    expect(line).toContain('warn');
    // The summary keeps one message per event, cut at 500 characters, and rewrites a name equal to a project's:
    // the message names no sandbox, so it stays whole and leads to the record.
    expect(line).toContain('2 sandboxes still mount data a rollback moved aside');
    expect(line).toContain('`boite logs --search sandbox.stale-data-bind` names each');
    expect(line).toContain('`os thread reclaim <thread> --yes`');
    expect(staleBindMessage(Array.from({ length: 50 }, (_, n) => { const thread = `t${n}`.padEnd(59, 'x'); return { ...bind, unit: `boiteos-thread-${thread}.service`, thread }; })).length).toBeLessThan(500);
    // One detail per sandbox names each thread exactly, however long and however many, and no path.
    output = '';
    expect(await runCli(['logs', '--data-dir', harness.dataDir, '--since', '10m', '--search', 'sandbox.stale-data-bind'], { env: {}, cwd: harness.dataDir, out: value => { output += value; }, err: value => { errors += value; } })).toBe(0);
    expect(output).toContain('BoiteOS thread agent_workspaces mounts data a rollback moved aside');
    expect(output).toContain('BoiteOS thread other mounts data a rollback moved aside');
    expect(output).not.toContain('agent-workspaces');
    const long = Array.from({ length: 6 }, (_, n) => { const thread = `t${n}`.padEnd(59, 'x'); return { ...bind, unit: `boiteos-thread-${thread}.service`, thread }; });
    const details: string[] = [];
    const stopLong = watchStaleDataBinds(async () => long, harness.dataDir, (level, message, context) => { if (level === 'info') details.push(String(context.data.thread)); }, { firstMs: 0, everyMs: 60_000 });
    while (details.length < 6) await Bun.sleep(5);
    stopLong();
    expect(details).toEqual(long.map(item => item.thread));
  } finally { await harness.stop(); }
});
