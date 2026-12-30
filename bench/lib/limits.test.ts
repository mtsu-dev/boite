import { expect, test } from 'bun:test';
import { ANSWER, HOLD, KNOWN, tooLong, tooSlow, unanswered } from './limits.ts';

test('an answer counts by the best of its repeats, and only with the journal in memory', () => {
  const [slow, busy] = [[ANSWER + 9, ANSWER + 1, ANSWER + 40], [ANSWER + 90, ANSWER - 1, ANSWER + 40]];
  expect(tooSlow([{ what: 'warm threads.list', ms: slow }], {})).toEqual([`warm threads.list took ${ANSWER + 1}.0 ms at best in 3 times, and may take ${ANSWER}`]);
  expect(tooSlow([{ what: 'write turns.start', ms: slow }], {})).toHaveLength(1);
  expect(tooSlow([{ what: 'warm threads.list', ms: busy }, { what: 'warm never.asked', ms: [] }], {})).toEqual([]);
  for (const when of ['cold', 'crowd', 'start']) expect(tooSlow([{ what: `${when} threads.list`, ms: slow }], {}), when).toEqual([]);
});

test('one that is known to be slow has a ceiling of its own, by its whole name', () => {
  const known = { 'threads.search (one letter)': 60 };
  expect(tooSlow([{ what: 'warm threads.search (one letter)', ms: [59, 80] }], known)).toEqual([]);
  expect(tooSlow([{ what: 'warm threads.search (one letter)', ms: [61, 80] }], known)).toHaveLength(1);
  expect(tooSlow([{ what: 'warm threads.search (two words)', ms: [59, 80] }], known)).toHaveLength(1);
  for (const [what, most] of Object.entries(KNOWN)) expect(most, what).toBeGreaterThan(ANSWER);
});

test('a change fails when it holds the journal in every repeat of a phase, by the longest of each', () => {
  const repeats = [0, 100, 200].map((from) => ({ phase: 'starts', from, until: from + 99 }));
  const at = (...moments: [at: number, ms: number][]) => moments.map(([moment, ms]) => ({ place: 'a.rs:1:2', ms, at: moment }));
  expect(tooLong(at([10, 40], [20, 15], [110, 30], [210, 25]), repeats)).toEqual([`the change at a.rs:1:2 held the journal for 25.0 ms at best in 3 times (starts), and may for ${HOLD}`]);
  // The disk or another program, once or twice.
  expect(tooLong(at([10, 400], [110, 300]), repeats)).toEqual([]);
  // Every time in one phase is enough, whatever the others say.
  expect(tooLong(at([310, 12]), [...repeats, { phase: 'writes', from: 300, until: 399 }])).toHaveLength(1);
  const other = at([10, 40], [110, 30]).concat({ place: 'b.rs:1:2', ms: 50, at: 210 });
  expect(tooLong(other, repeats)).toEqual([]);
});

test('a question that the made-up journal has nothing for is no fault, and any other that is refused is one', () => {
  const off = 'core panelApps.list: Panel apps are off in Settings > Experiments';
  const lost = ['core threads.get (5,000 messages): no such method', 'core panelApps.list: no such method'];
  expect(unanswered([off, ...lost])).toEqual(lost.map((problem) => problem.slice(5)));
});
