import { describe, expect, setSystemTime, test } from 'bun:test';
import { decideMemory, initialMemoryPolicy, type MemorySample } from '../src/memory-guard-logic.ts';
import { MemoryGuard, memoryNotice } from '../src/memory-guard.ts';
import { Bus } from '../src/bus.ts';
import { createPosixPlatform } from '../src/platform/posix.ts';
import { DEFAULT_SETTINGS } from '../src/settings.ts';
import type { MemoryEvent } from '@boite/contracts';

const sample = (patch: Partial<MemorySample> = {}): MemorySample => ({
  availableBytes: 1000, reserveBytes: 100, budgetBytes: 5000, quotaBytes: 2000,
  agentBytes: 0, processes: [], at: 0, ...patch,
});
const MB = 1024 ** 2;
const child = (pid: number, bytes: number, root = false, threadId = 'thread') => ({ threadId, pid, exe: 'child', bytes, root });

describe('memory policy', () => {
  test('disabling stops kills and notices immediately, keeps usage and resets the cooldown on reenable', () => {
    const bus = new Bus();
    const events: MemoryEvent[] = [];
    const guard = new MemoryGuard(bus, { ...createPosixPlatform('linux'), machineMemory: () => ({ totalBytes: 32 * 1024 ** 3, availableBytes: 0 }) });
    bus.onAny((name, payload) => { if (name === 'resources.memory') events.push(payload as MemoryEvent); });
    const processes = [child(1, 100 * MB, true), child(2, 300 * MB)];
    let kills = 0;
    const kill = () => { kills++; return true; };
    guard.applySettings(DEFAULT_SETTINGS);
    guard.sample(400 * MB, processes, kill);
    expect(kills).toBe(1);
    guard.applySettings({ ...DEFAULT_SETTINGS, memoryProtection: false });
    expect(events.at(-1)).toMatchObject({ kind: 'pressure', state: 'ok' });
    const count = events.length;
    guard.sample(500 * MB, processes, kill);
    guard.memoryLimit('thread', 'thread-cap');
    expect(kills).toBe(1);
    expect(events).toHaveLength(count);
    expect(guard.status()).toMatchObject({ state: 'ok', agentBytes: 500 * MB, limits: { budgetMb: 0, threadMemoryCapMb: 0, memoryReserveMb: 0 } });
    guard.applySettings(DEFAULT_SETTINGS);
    guard.sample(400 * MB, processes, kill);
    expect(kills).toBe(2);
    bus.dispose();
  });
  test('a scope with its own relief is never stopped by pid: it sheds what it can spare, and is protected when it has nothing', () => {
    const bus = new Bus();
    const events: unknown[] = [];
    const guard = new MemoryGuard(bus, { ...createPosixPlatform('linux'), machineMemory: () => ({ totalBytes: 32 * 1024 ** 3, availableBytes: 0 }) });
    bus.onAny((name, payload) => { if (name === 'resources.memory' || name === 'core.log') events.push(payload); });
    let spare = true, sheds = 0, kills = 0;
    guard.reliefs.set('system:browser', { spare: () => spare, shed: () => { sheds++; return { exe: 'default browser tab' }; } });
    guard.applySettings(DEFAULT_SETTINGS);
    // The renderer of the tab in use is the browser's largest process, as on the machine where a watched page was killed three times.
    const browser = () => [child(10, 50 * MB, false, 'system:browser'), child(11, 700 * MB, false, 'system:browser')];
    guard.sample(750 * MB, browser(), () => { kills++; return true; });
    expect({ sheds, kills }).toEqual({ sheds: 1, kills: 0 });
    expect(events).toContainEqual(expect.objectContaining({ kind: 'killed', threadId: 'system:browser', exe: 'default browser tab', reason: 'machine' }));
    expect(events).not.toContainEqual(expect.objectContaining({ kind: 'killed', pid: 11 }));
    // Still short, it goes on unloading one sleeping tab per pause, past the three stops that give up on one process.
    try {
      for (let i = 1; i <= 5; i++) {
        setSystemTime(new Date(Date.now() + 4000));
        guard.sample(750 * MB, browser(), () => { kills++; return true; });
      }
      expect({ sheds, kills }).toEqual({ sheds: 6, kills: 0 });
      // Past the pause again, with nothing left to spare: the guard stops no browser process.
      spare = false;
      setSystemTime(new Date(Date.now() + 4000));
      guard.sample(750 * MB, browser(), () => { kills++; return true; });
    } finally { setSystemTime(); }
    expect({ sheds, kills }).toEqual({ sheds: 6, kills: 0 });
    expect(events).toContainEqual(expect.objectContaining({ event: 'memory.nothing-killable', threadId: 'system:browser' }));
    bus.dispose();
  });
  test('a reserve above the free memory reads as crossed even with no agent running', () => {
    const bus = new Bus();
    let availableBytes = 1024 * MB;
    const guard = new MemoryGuard(bus, { ...createPosixPlatform('linux'), machineMemory: () => ({ totalBytes: 1536 * MB, availableBytes }) });
    guard.applySettings({ ...DEFAULT_SETTINGS, memoryReserveMb: 100000 });
    guard.rest();
    expect(guard.status().state).toBe('critical');
    availableBytes = 200000 * MB;
    expect(guard.status().state).toBe('ok');
    availableBytes = 0;
    guard.applySettings({ ...DEFAULT_SETTINGS, memoryProtection: false, memoryReserveMb: 100000 });
    expect(guard.status().state).toBe('ok');
    bus.dispose();
  });
  test('kills the largest non-root of each thread over quota', () => {
    const processes = [child(1, 2500, true), child(2, 400), child(3, 300), child(4, 900, false, 'other')];
    const result = decideMemory(initialMemoryPolicy(), sample({ processes }));
    expect(result.kills).toEqual([{ process: processes[1]!, reason: 'thread-quota', limitBytes: 2000 }]);
    expect(result.policy.state).toBe('critical');
  });
  test('a plugin desktop app is no conversation: the quota spares it, the budget still applies', () => {
    const processes = [child(1, 100, true, 'plugin:bots:app'), child(2, 2400, false, 'plugin:bots:app')];
    expect(decideMemory(initialMemoryPolicy(), sample({ processes, agentBytes: 2500 })).kills).toEqual([]);
    const over = decideMemory(initialMemoryPolicy(), sample({ processes, agentBytes: 5100 }));
    expect(over.kills).toEqual([{ process: processes[1]!, reason: 'budget', limitBytes: 5000 }]);
    expect(decideMemory(initialMemoryPolicy(), sample({ processes: [child(2, 2400, false, 'plugin:bots:other')] })).kills).toHaveLength(1);
  });
  test.each(['budget', 'machine'] as const)('%s chooses the heaviest thread, not the largest process elsewhere', reason => {
    const processes = [child(1, 900, true), child(2, 400), child(3, 800, false, 'other')];
    const result = decideMemory(initialMemoryPolicy(), sample({ processes,
      ...(reason === 'budget' ? { agentBytes: 2100, budgetBytes: 2000 } : { availableBytes: 99 }),
    }));
    expect(result.kills).toEqual([{ process: processes[1]!, reason, limitBytes: reason === 'budget' ? 2000 : 100 }]);
  });
  test('one kill per thread and independent three-second cooldowns across recovery', () => {
    const processes = [child(1, 2100), child(2, 2200, false, 'other')];
    const low = sample({ processes, agentBytes: 4300, budgetBytes: 4000, availableBytes: 50, at: 100 });
    const first = decideMemory(initialMemoryPolicy(), low);
    expect(first.kills.map(kill => kill.process.pid)).toEqual([1, 2]);
    expect(decideMemory(first.policy, { ...low, at: 3099 }).kills).toEqual([]);
    const third = decideMemory(first.policy, { ...low, processes: [...processes, child(3, 2300, false, 'third')], at: 200 });
    expect(third.kills.map(kill => kill.process.pid)).toEqual([3]);
    let policy = decideMemory(first.policy, sample({ at: 1000 })).policy;
    policy = decideMemory(policy, sample({ at: 2000 })).policy;
    expect(decideMemory(policy, { ...low, at: 3100 }).kills).toHaveLength(2);
    expect(first.policy.nextKillAt.get('third')).toBeUndefined();
  });
  test('leaves a program that comes back after three stops in a row running until the thread calms down', () => {
    // A browser the panel reopens: each stop frees it for a moment, then it is back over the quota.
    const over = (at: number, pid: number) => sample({ at, processes: [{ threadId: 'thread', pid, exe: 'chromium', bytes: 2500, root: false }] });
    let policy = initialMemoryPolicy();
    const stopped: number[] = [];
    const left: number[] = [];
    let pid = 10;
    let justStopped = false;
    for (let at = 0; at < 30_000; at += 1000) {
      // The sample just after a stop finds the thread under its quota.
      const result = decideMemory(policy, justStopped ? sample({ at }) : over(at, pid));
      policy = result.policy;
      justStopped = result.kills.length > 0;
      if (justStopped) stopped.push(pid++);
      left.push(...result.leftRunning.map(process => process.pid));
    }
    expect(stopped).toEqual([10, 11, 12]);
    expect(left).toEqual([13]);
    // Another program of the thread is still stopped.
    expect(decideMemory(policy, sample({ at: 30_000, processes: [{ threadId: 'thread', pid: 50, exe: 'cargo', bytes: 2500, root: false }] })).kills).toHaveLength(1);
    // Under the quota for less than a minute, it is still left running; after a minute its stops count afresh.
    const calm = decideMemory(policy, sample({ at: 88_000 })).policy;
    expect(decideMemory(calm, over(88_500, 20)).leftRunning.map(process => process.pid)).toEqual([20]);
    const fresh = decideMemory(calm, sample({ at: 89_000 })).policy;
    expect(decideMemory(fresh, over(89_500, 21)).kills).toHaveLength(1);
  });
  test('spares roots without punishing a lighter thread and reports nothing killable once', () => {
    const low = sample({ availableBytes: 50, processes: [child(1, 1900, true), child(2, 100, false, 'other')] });
    const first = decideMemory(initialMemoryPolicy(), low);
    expect(first.kills).toEqual([]);
    expect(first.nothingKillable).toEqual(['thread']);
    expect(decideMemory(first.policy, low).nothingKillable).toEqual([]);
    let policy = decideMemory(first.policy, sample()).policy;
    policy = decideMemory(policy, sample()).policy;
    expect(decideMemory(policy, low).nothingKillable).toEqual(['thread']);
  });
  test('a machine short of memory because of other programs keeps an agent signing in', () => {
    // An 8 GB laptop with 307 MB available: the sign-in helper an agent starts
    // weighs 24 MB, so stopping it fails the sign-in and frees nothing.
    const low = sample({ availableBytes: 307 * MB, reserveBytes: 1989 * MB, budgetBytes: 4608 * MB, quotaBytes: 2304 * MB, agentBytes: 42 * MB, processes: [
      child(1, 10 * MB, true, 'login'), child(2, 24 * MB, false, 'login'), child(3, 8 * MB, true, 'probe'),
    ] });
    const result = decideMemory(initialMemoryPolicy(), low);
    expect(result).toMatchObject({ kills: [], nothingKillable: [], policy: { state: 'critical' } });
    // A heavy protected root does not make its small helper worth stopping either.
    const beside = decideMemory(initialMemoryPolicy(), { ...low, processes: [child(1, 600 * MB, true), child(2, 24 * MB)] });
    expect(beside).toMatchObject({ kills: [], nothingKillable: ['thread'] });
    // A build the agent started is.
    const build = [child(1, 300 * MB, true), child(2, 1500 * MB)];
    expect(decideMemory(initialMemoryPolicy(), { ...low, processes: build }).kills).toEqual([{ process: build[1]!, reason: 'machine', limitBytes: 1989 * MB }]);
  });
  test('a sign-in the user is answering in its terminal is never stopped, the next heaviest conversation is', () => {
    // A 1.5 GB machine: the agent's sign-in under the login shell weighs 390 MB, beside a 200 MB conversation.
    const low = sample({ availableBytes: 100 * MB, reserveBytes: 400 * MB, budgetBytes: 4608 * MB, quotaBytes: 2304 * MB, agentBytes: 600 * MB, processes: [
      child(1, 4 * MB, true, 'login:a-opencode'), child(2, 390 * MB, false, 'login:a-opencode'), child(3, 20 * MB, true), child(4, 180 * MB),
    ] });
    const result = decideMemory(initialMemoryPolicy(), low);
    expect(result.kills.map(kill => kill.process.pid)).toEqual([4]);
    // Alone on the machine, it is left to finish.
    const alone = decideMemory(initialMemoryPolicy(), { ...low, processes: low.processes.slice(0, 2) });
    expect(alone).toMatchObject({ kills: [], nothingKillable: [], policy: { state: 'critical' } });
  });
  test('recovery takes two good readings, missing readings reset it and recovery never kills', () => {
    let policy = decideMemory(initialMemoryPolicy(), sample({ availableBytes: 50 })).policy;
    policy = decideMemory(policy, sample()).policy;
    policy = decideMemory(policy, sample({ availableBytes: null })).policy;
    const recovering = decideMemory(policy, sample({ processes: [child(1, 200)] }));
    expect(recovering.policy.state).toBe('critical');
    expect(recovering.kills).toEqual([]);
    expect(decideMemory(recovering.policy, sample()).policy.state).toBe('ok');
  });
  test('budget remains enforced with a missing machine reading', () => {
    expect(decideMemory(initialMemoryPolicy(), sample({ availableBytes: null, agentBytes: 5001 })).policy.state).toBe('critical');
    expect(decideMemory(initialMemoryPolicy(), sample({ availableBytes: 100, agentBytes: 5000 })).policy.state).toBe('ok');
  });

  test('state changes emit once, an unsuccessful kill emits no kill event', () => {
    const bus = new Bus();
    const events: string[] = [];
    let availableBytes = 0;
    const guard = new MemoryGuard(bus, {
      ...createPosixPlatform('linux'),
      machineMemory: () => ({ totalBytes: 32 * 1024 ** 3, availableBytes }),
    });
    bus.onAny((name, payload) => {
      if (name === 'resources.memory') events.push((payload as { kind: string }).kind);
    });
    guard.applySettings(DEFAULT_SETTINGS);
    guard.sample(0, [child(1, 200)], () => false);
    guard.sample(0, [], () => false);
    expect(events).toEqual(['pressure']);
    availableBytes = 16 * 1024 ** 3;
    guard.sample(0, [], () => false);
    expect(guard.state).toBe('critical');
    guard.sample(0, [], () => false);
    expect(guard.state).toBe('ok');
    expect(events).toEqual(['pressure', 'pressure']);
    bus.dispose();
  });
});


test.each([
  ['thread-quota', 'this conversation exceeded its memory quota'],
  ['budget', 'the agents exceeded their shared memory budget'],
  ['machine', 'available machine memory fell below the reserve'],
] as const)('the %s notice gives the process, size, reason, limit and advice', (reason, cause) => {
  const notice = memoryNotice({ threadId: 't', kind: 'killed', pid: 42, exe: 'C:\\bin\\cargo.exe', bytes: 2048 * 1048576, reason, limitBytes: 9728 * 1048576, state: 'critical', at: 0 });
  expect(notice).toStartWith('[Boite memory guard] Stopped cargo.exe (pid 42, 2048 MB) because ' + cause + ' (9728 MB).');
  expect(notice).toContain('Do not rerun it unchanged; lower parallelism');
  expect(notice).toContain('cargo build -j 2');
});
