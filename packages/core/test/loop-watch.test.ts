import { expect, spyOn, test } from 'bun:test';
import { describeStall, LoopWatch, type LoopStall } from '../src/loop-watch.ts';

function hold(ms: number): void {
  const until = performance.now() + ms;
  while (performance.now() < until) { /* the loop is held on purpose */ }
}

test('a held event loop is reported with the labelled work that held it, and a short pause is not', async () => {
  // Only `pass` moves the watch's clock: a machine that stands still during a short pause makes no stall of it.
  let clock = 0;
  const now = spyOn(performance, 'now').mockImplementation(() => clock);
  const pass = (ms: number): void => { clock += ms; };
  const stalls: LoopStall[] = [];
  const watch = new LoopWatch(stall => stalls.push(stall), 20, 150);
  watch.start();
  try {
    // Work under the threshold for a stall: no report.
    watch.run('short pass', () => pass(60));
    await Bun.sleep(60);
    expect(stalls).toEqual([]);
    watch.run('rpc delegation.get', () => pass(200));
    // A handler that holds the loop then throws is named too.
    expect(() => watch.run('rpc threads.get', () => { pass(60); throw new Error('refused'); })).toThrow('refused');
    watch.note('rpc agents.snapshot', 10);
    pass(120);
    // Busy JavaScript spends CPU.
    const { user } = process.cpuUsage();
    while (process.cpuUsage().user - user < 5_000) { /* until 5 ms of CPU are spent, however long that takes */ }
    await Bun.sleep(60);
    expect(stalls).toHaveLength(1);
    const [stall] = stalls;
    // All that passed, less the tick's own 20 ms.
    expect(stall!.ms).toBe(360);
    expect(stall!.cpuMs).toBeGreaterThanOrEqual(5);
    // Named work only: the 120 ms nobody labelled and the 10 ms read below the floor are left out.
    expect(stall!.held).toEqual([{ label: 'rpc delegation.get', ms: 200 }, { label: 'rpc threads.get', ms: 60 }]);
  } finally {
    watch.stop();
    now.mockRestore();
  }
});

test('a later label with more total time ranks first in a stall', async () => {
  const reported = Promise.withResolvers<LoopStall>();
  const watch = new LoopWatch(reported.resolve, 10, 10);
  watch.start();
  try {
    watch.note('rpc delegation.get', 200);
    watch.note('rpc threads.get', 120);
    watch.note('rpc threads.get', 110);
    hold(30);
    expect((await reported.promise).held).toEqual([
      { label: 'rpc threads.get', ms: 230 },
      { label: 'rpc delegation.get', ms: 200 },
    ]);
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
