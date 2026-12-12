import { afterEach, expect, test } from 'vitest';
import { flushSync, mount, unmount } from 'svelte';
import type { ProcessRecord, TraceCapability } from '@boite/contracts';
import { setLocaleSetting } from '../lib/i18n.svelte';
import { processRuns } from '../lib/trace-runs';
import TraceTable from './TraceTable.svelte';

let mounted: ReturnType<typeof mount> | undefined;
afterEach(async () => {
  if (mounted) await unmount(mounted);
  mounted = undefined;
  document.body.innerHTML = '';
});

const record = (pid: number, startedAt: number, change: Partial<ProcessRecord> = {}): ProcessRecord => ({
  pid, parentPid: 1, threadId: 't-1', exe: '/usr/bin/git', commandLine: 'git rev-parse --show-toplevel', startedAt,
  exitedAt: startedAt + 120, exitCode: 128, cpuMs: 4, peakMemoryBytes: null, ioBytes: null, ...change,
});
const linux: TraceCapability = { os: 'linux', mode: 'poll', reason: 'children', note: 'direct children only; Job Objects are Windows-only' };

test('the same command ended the same way folds into one row, running ones first and never folded', () => {
  const probes = Array.from({ length: 16 }, (_, i) => record(100 + i, 1_000 + i));
  const agent = record(50, 500, { exe: '/usr/bin/node', commandLine: 'node agent.js --print', exitedAt: null, exitCode: null });
  const other = record(200, 900, { exitCode: 0 });
  const runs = processRuns([...probes, other, agent]);
  expect(runs.map(run => [run.record.pid, run.count])).toEqual([[50, 1], [115, 16], [200, 1]]);
  expect(processRuns([agent, { ...agent, pid: 51 }]).map(run => run.count)).toEqual([1, 1]);
});

test('the tracking line speaks the app language, and a peak the system could not measure is left out', async () => {
  try {
    await setLocaleSetting('fr');
    const records = [record(1, 1_000), record(2, 2_000, { exe: '/usr/bin/python3', commandLine: 'python3 build.py', exitCode: 0, peakMemoryBytes: 64 * 1024 * 1024 })];
    mounted = mount(TraceTable, { target: document.body, props: { records, capability: linux } });
    flushSync();
    const note = document.querySelector('[data-testid="trace-note"] p')!.textContent!;
    expect(note).toContain('seuls les programmes que la conversation lance elle-même sont listés');
    expect(note).not.toContain('Job Objects');
    expect(note).not.toContain('poll');
    const rows = [...document.querySelectorAll('[data-testid="trace-row"]')];
    expect(rows.map(row => row.querySelector('[data-testid="trace-memory"]')?.textContent?.trim() ?? null)).toEqual(['Mémoire maximale 64 Mo', null]);
    expect(rows[1]!.querySelector('.line')?.textContent).toBe('git rev-parse --show-toplevel');
  } finally { await setLocaleSetting('system'); }
});

test('an older core without a reason still gets a sentence from its mode', () => {
  mounted = mount(TraceTable, { target: document.body, props: { records: [], capability: { os: 'windows', mode: 'events', note: 'exact' } } });
  flushSync();
  expect(document.querySelector('[data-testid="trace-note"] p')!.textContent).toBe('Every process this conversation launches is reported as it starts and ends, the ones its own processes launch included.');
});

test('the expanded row gives a path line only when the program was started by a path', () => {
  const records = [record(1, 1_000, { exe: 'git' }), record(2, 2_000, { exe: '/usr/bin/python3', commandLine: 'python3 build.py' })];
  mounted = mount(TraceTable, { target: document.body, props: { records, capability: linux } });
  flushSync();
  const paths = [...document.querySelectorAll('[data-testid="trace-row"]')].map(row => row.querySelector('.path')?.textContent ?? null);
  expect(paths).toEqual(['/usr/bin/python3', null]);
});
