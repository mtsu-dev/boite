import { afterEach, beforeEach, expect, test } from 'bun:test';
import { chmodSync, existsSync, mkdtempSync, readFileSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { KeepAwake } from '../src/keep-awake.ts';
import { keepAwakeAvailable, keepAwakeCommands, posixKeepAwake } from '../src/platform/posix-keep-awake.ts';
import { echoThread, startTestCore, waitFor, type TestCore } from './harness.ts';

let h: TestCore;
beforeEach(async () => { h = await startTestCore(); });
afterEach(async () => { await h.stop(); });

const pause = (ms: number) => new Promise(resolve => setTimeout(resolve, ms));
/**
 * Long beside the 100 ms settle, so the switch going off can be told apart from the rest delay on a loaded runner,
 * and two turns that follow each other keep one hold however late the second one starts.
 */
const RELEASE_AFTER_MS = 1_000;

test('the machine is held awake while a turn runs or is queued, not for a thread waiting for the user, and given back when work ends, the setting goes off or the core closes', async () => {
  // The harness core holds nothing (`BOITE_KEEP_AWAKE=0` in the preload): this one counts.
  expect(h.core.keepAwake.held).toBe(false);
  // Nor can it: the switch says so (`resources.keepAwake`).
  expect(h.core.keepAwake.status()).toEqual({ held: false, available: false });
  let holds = 0, releases = 0;
  let lose: ((reason: string) => void) | null = null;
  let refuse = false;
  const keeper = new KeepAwake(h.core, onLost => {
    if (refuse) return null;
    holds += 1;
    lose = onLost;
    return () => { releases += 1; };
  }, RELEASE_AFTER_MS);
  expect(keeper.status()).toEqual({ held: false, available: true });
  const warnings: string[] = [];
  const warn = h.core.logs.warn.bind(h.core.logs);
  h.core.logs.warn = (message, context) => { if (context?.event === 'keepAwake.unavailable') warnings.push(message); warn(message, context); };
  try {
    const owner = await h.connect();
    const { threadId } = await echoThread(h, owner);
    await pause(250);
    expect(holds).toBe(0);
    const status = (next: 'idle' | 'queued' | 'running' | 'waiting') => {
      const thread = { ...h.core.journal.getThread(threadId)!, status: next };
      h.core.journal.putThread(thread);
      h.core.bus.emit('thread.updated', thread);
    };
    // A real turn: held from its start, through a second one that follows, until the rest delay after the last.
    const done = async (prompt: string) => {
      const turn = await owner.call('turns.start', { threadId, prompt });
      await waitFor(() => keeper.held);
      await waitFor(() => h.core.journal.listTurns(threadId).find(t => t.id === turn.id)?.status === 'done');
    };
    await done('first '.repeat(250));
    await done('second');
    expect([holds, releases]).toEqual([1, 0]);
    await waitFor(() => !keeper.held);
    expect([holds, releases]).toEqual([1, 1]);
    // Queued holds like running.
    status('queued');
    await waitFor(() => keeper.held);
    // A question or an approval waiting for the user gives the machine back.
    status('waiting');
    await waitFor(() => !keeper.held);
    expect([holds, releases]).toEqual([2, 2]);
    await pause(250);
    expect(holds).toBe(2);
    // The setting off gives it back once the 100 ms settle ends, without the rest delay after it, and work no longer holds.
    status('running');
    await waitFor(() => keeper.held);
    const before = performance.now();
    h.core.settings.set({ keepAwake: false });
    await waitFor(() => !keeper.held);
    // Under the rest delay alone, which settle and rest delay together exceed: a loaded Windows runner took 156 ms
    // for the settle alone, a loaded Intel Mac 271 ms.
    expect(performance.now() - before).toBeLessThan(RELEASE_AFTER_MS);
    expect([holds, releases]).toEqual([3, 3]);
    status('idle');
    status('running');
    await pause(250);
    expect(holds).toBe(3);
    // Back on while a turn runs: held again.
    h.core.settings.set({ keepAwake: true });
    await waitFor(() => keeper.held);
    expect(holds).toBe(4);
    // The inhibitor ends by itself: said once, and not taken again on every turn.
    lose!('the helper ended');
    expect(keeper.held).toBe(false);
    status('idle');
    status('running');
    await pause(250);
    expect(holds).toBe(4);
    expect(warnings).toEqual(['The machine is not kept awake while agents work: the helper ended']);
    // A machine without one: said once too, after the setting is toggled. The keeper sees it off (a lost
    // inhibitor counts as available again) before it goes back on: a toggle inside one settle is no toggle.
    refuse = true;
    h.core.settings.set({ keepAwake: false });
    await waitFor(() => keeper.status().available);
    h.core.settings.set({ keepAwake: true });
    await waitFor(() => warnings.length === 2);
    expect(warnings[1]).toContain('no sleep inhibitor');
    expect(keeper.status()).toEqual({ held: false, available: false });
    refuse = false;
    h.core.settings.set({ keepAwake: false });
    await waitFor(() => keeper.status().available);
    h.core.settings.set({ keepAwake: true });
    await waitFor(() => keeper.held);
    expect([holds, releases]).toEqual([5, 3]);
    expect(keeper.status()).toEqual({ held: true, available: true });
    // Shutdown gives it back.
    keeper.close();
    expect([keeper.held, releases]).toEqual([false, 4]);
    status('idle');
  } finally { h.core.logs.warn = warn; keeper.close(); }
  // Three rest delays, two turns and a dozen settles: past bun's own 5 s default on a loaded machine.
}, 20_000);

test.skipIf(process.platform === 'win32')('a helper that cannot start is reported once and the turn goes on', async () => {
  const warnings: string[] = [];
  const warn = h.core.logs.warn.bind(h.core.logs);
  h.core.logs.warn = (message, context) => { if (context?.event === 'keepAwake.unavailable') warnings.push(message); warn(message, context); };
  // The report comes inside the hold call itself, before it has returned.
  const keeper = new KeepAwake(h.core, onLost => posixKeepAwake([['/missing-boite-inhibitor']], onLost), 150);
  try {
    const owner = await h.connect();
    const { threadId } = await echoThread(h, owner);
    const turn = await owner.call('turns.start', { threadId, prompt: 'first '.repeat(250) });
    await waitFor(() => warnings.length === 1);
    expect(warnings[0]).toContain('/missing-boite-inhibitor did not start');
    expect(keeper.held).toBe(false);
    await waitFor(() => h.core.journal.listTurns(threadId).find(t => t.id === turn.id)?.status === 'done');
    expect(warnings.length).toBe(1);
  } finally { h.core.logs.warn = warn; keeper.close(); }
});

test.skipIf(process.platform === 'win32')('the helper holds until released, a refused inhibitor falls back to the next, and the last refusal is reported', async () => {
  const dir = mkdtempSync(join(tmpdir(), 'boite-awake-'));
  const helper = join(dir, 'inhibit');
  // Refuses to block sleep as logind does for a user with no active session; holds anything else while its command runs.
  writeFileSync(helper, `#!/bin/sh\nwhat="$1"; shift 4\ncase "$what" in --what=sleep*) echo "Failed to inhibit: Access denied" 1>&2; exit 1;; esac\ntrap 'rm -f "${dir}/held"' EXIT\ntrap 'exit 0' TERM\necho "$$ $what" > "${dir}/held"\n"$@"\n`);
  chmodSync(helper, 0o755);
  const commands = keepAwakeCommands('linux', name => name === 'systemd-inhibit' ? helper : Bun.which(name));
  expect(commands.map(command => command.slice(1, 5))).toEqual([
    // Sleep alone first: an idle inhibitor would keep a desktop session from locking and blanking its screen.
    ['--what=sleep', '--who=Boite', '--why=Agents are working', '--mode=block'],
    ['--what=idle', '--who=Boite', '--why=Agents are working', '--mode=block'],
  ]);
  expect(keepAwakeCommands('linux', () => null)).toEqual([]);
  // A Linux machine without systemd-inhibit has nothing to hold, which the switch says before any turn.
  expect([keepAwakeAvailable('linux', () => null), keepAwakeAvailable('macos', name => `/usr/bin/${name}`)]).toEqual([false, true]);
  expect(keepAwakeCommands('macos', name => `/usr/bin/${name}`)).toEqual([['/usr/bin/caffeinate', '-i', '/usr/bin/cat']]);
  const lost: string[] = [];
  const release = posixKeepAwake(commands, reason => lost.push(reason))!;
  // A shell creates the file before it writes the line.
  const held = () => existsSync(join(dir, 'held')) ? readFileSync(join(dir, 'held'), 'utf8') : '';
  await waitFor(() => held().endsWith('\n'));
  expect(held()).toContain('--what=idle');
  await pause(200);
  expect(existsSync(join(dir, 'held'))).toBe(true);
  release();
  await waitFor(() => !existsSync(join(dir, 'held')));
  expect(lost).toEqual([]);
  // Every command refused: one report, with what the helper said.
  posixKeepAwake([commands[0]!, commands[0]!], reason => lost.push(reason));
  await waitFor(() => lost.length === 1);
  expect(lost[0]).toBe(`${helper} ended with code 1: Failed to inhibit: Access denied`);
  expect(posixKeepAwake([], () => {})).toBeNull();
});

test.skipIf(process.platform !== 'linux')('on a Linux machine with logind, the hold is listed by systemd-inhibit and gone once released', async () => {
  const list = () => { const run = Bun.spawnSync({ cmd: ['systemd-inhibit', '--list', '--no-pager'], stdout: 'pipe', stderr: 'pipe' }); return run.exitCode === 0 ? run.stdout.toString() : null; };
  const commands = keepAwakeCommands('linux');
  if (commands.length === 0 || list() === null) { console.log('keep awake on logind: not checked, this machine has no systemd-inhibit or no system bus'); return; }
  // A synchronous --list can block delivery of the sleep refusal that starts the idle fallback.
  // systemd-inhibit runs its command only after acquiring the lock. Signal that point before exec'ing cat.
  const ready = join(h.dataDir, 'inhibitor-ready');
  const who = `Boite-${process.pid}`;
  for (const command of commands) {
    command[2] = `--who=${who}`;
    command.splice(-1, 0, '/bin/sh', '-c', ': > "$1" && exec "$2"', 'hold', ready);
  }
  const ourRows = () => list()?.split('\n').filter(line => line.trimStart().split(/\s+/)[0] === who);
  let lost: string | null = null;
  const release = posixKeepAwake(commands, reason => { lost = reason; })!;
  try {
    let rows: string[] | undefined;
    await waitFor(() => {
      if (lost !== null) return true;
      if (!existsSync(ready)) return false;
      rows = ourRows();
      return !!rows?.length;
    });
    if (lost !== null) { console.log(`keep awake on logind: refused here, ${lost}`); return; }
    console.log(`keep awake on logind: held\n${rows!.join('\n')}`);
  } finally { release(); }
  await waitFor(() => ourRows()?.length === 0);
});
