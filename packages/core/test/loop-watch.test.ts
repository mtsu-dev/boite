import { expect, test } from 'bun:test';
import { describeStall, LoopWatch, type LoopStall } from '../src/loop-watch.ts';

function hold(ms: number): void {
  const until = performance.now() + ms;
  while (performance.now() < until) { /* the loop is held on purpose */ }
}

test('a held event loop is reported with the labelled work that held it, and a short pause is not', async () => {
  const stalls: LoopStall[] = [];
  const watch = new LoopWatch(stall => stalls.push(stall), 20, 150);
  watch.start();
  try {
    await Bun.sleep(30);
    // Work under the threshold for a stall: no report.
    watch.run('short pass', () => hold(60));
    await Bun.sleep(60);
    expect(stalls).toEqual([]);
    const start = performance.now();
    watch.run('rpc delegation.get', () => hold(200));
    const elapsed = performance.now() - start;
    // A handler that holds the loop then throws is named too.
    expect(() => watch.run('rpc threads.get', () => { hold(60); throw new Error('refused'); })).toThrow('refused');
    watch.note('rpc agents.snapshot', 10);
    hold(120);
    await Bun.sleep(60);
    expect(stalls).toHaveLength(1);
    const [stall] = stalls;
    expect(stall!.ms).toBeGreaterThanOrEqual(250);
    // Busy JavaScript spends CPU; how much depends on the machine's load.
    expect(stall!.cpuMs).toBeGreaterThan(0);
    // Named work only: the 120 ms nobody labelled and the 10 ms read below the floor are left out.
    expect(stall!.held.map(entry => entry.label)).toEqual(['rpc delegation.get', 'rpc threads.get']);
    // A busy runner can deschedule the process during hold(). Only count time inside this call.
    expect(stall!.held[0]!.ms).toBeGreaterThanOrEqual(200);
    expect(stall!.held[0]!.ms).toBeLessThanOrEqual(Math.round(elapsed));
    expect(stall!.held[1]!.ms).toBeGreaterThanOrEqual(60);
  } finally { watch.stop(); }
});

test('stall messages name timed work or its absence, and only a long stall is a warning', () => {
  expect(describeStall({ ms: 17_600, cpuMs: 900, held: [] })).toEqual({
    level: 'warn',
    message: "The core's event loop was held 17.6 s, 0.9 s of CPU; no request or labelled pass ran in it",
  });
  expect(describeStall({
    ms: 1_200, cpuMs: 1_100,
    held: [{ label: 'rpc delegation.get', ms: 200 }, { label: 'rpc threads.get', ms: 60 }],
  })).toEqual({
    level: 'info',
    message: "The core's event loop was held 1.2 s, 1.1 s of CPU; it ran rpc delegation.get (0.2 s), rpc threads.get (0.1 s)",
  });
});
