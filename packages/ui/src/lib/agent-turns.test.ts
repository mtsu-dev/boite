import { expect, test } from 'vitest';
import type { Message, MessagePart, Turn } from '@boite/contracts';
import { AgentTimeline, FOLD_PREFIX, SERIES_PREFIX, TurnFolds, foldText, memoryTurn, toggleTurn, wakeFolds } from './agent-turns';

const turn = (id: string, extra: Partial<Turn> = {}): Turn => ({ id, threadId: 't', status: 'done', queuedAt: 0, startedAt: 0, finishedAt: 180_000, usage: null, error: null, ...extra });
const message = (id: string, turnId: string, role: Message['role'], parts: MessagePart[], createdAt = 0): Message => ({ id, threadId: 't', turnId, role, state: 'complete', createdAt, parts });
const text = (value: string): MessagePart => ({ type: 'text', text: value });
const call = (id: string): MessagePart => ({ type: 'tool', toolId: id, name: 'Bash', input: { command: 'ls' }, output: '', status: 'done' });
const routine = (id: string, extra: Partial<Turn> = {}) => turn(id, { execution: { operation: 'routine' } as Turn['execution'], ...extra });

test('a quiet wake needs the core mark and one strict [quiet] line as its final text block; only a settled routine or event turn can be quiet', () => {
  function quietReason(turn: Turn, messages: Message[]) {
    const folds = new TurnFolds();
    folds.build(messages, [turn], new Set());
    const fold = folds.folds.get(FOLD_PREFIX + turn.id);
    return fold?.kind === 'quiet' ? fold.reason : null;
  }
  const answer = (value: string) => [message('a', 'r', 'assistant', [call('x'), text(value)])];
  const quiet = routine('r', { quiet: true });
  expect(quietReason(quiet, answer('[quiet] 4 issues, nothing new'))).toBe('4 issues, nothing new');
  const padded = '[quiet]' + '\t'.repeat(100_000);
  expect(quietReason(quiet, answer(padded + 'CI green'))).toBe('CI green');
  expect(quietReason(quiet, answer(padded + '\nRelease blocked.'))).toBeNull();
  const failedRoutine = { ...quiet, execution: { ...quiet.execution!, checkFailed: true as const } };
  expect(quietReason(failedRoutine, answer('[quiet] no changes'))).toBeNull();
  const image = message('i', 'r', 'assistant', [{ type: 'artifact', id: 'a', name: 'shot.png', bytes: 42, mimeType: 'image/png' }]);
  expect(quietReason(quiet, [...answer('[quiet] no changes'), image])).toBeNull();
  const failedCheck = message('f', 'r', 'assistant', [{ ...call('f'), status: 'error' } as MessagePart, text('[quiet] nothing new')]);
  for (const wake of [quiet, routine('r')]) {
    const alert = [message('a', 'r', 'assistant', [text('Release blocked.'), call('x'), text('[quiet] nothing new')])];
    expect(new TurnFolds().build(alert, [wake], new Set())).toBe(alert);
    const failed = [failedCheck];
    expect(new TurnFolds().build(failed, [wake], new Set())).toBe(failed);
  }
  // The text alone never folds: the core refused the silence, the answer stays in view.
  expect(quietReason(routine('r'), answer('[quiet] no changes'))).toBeNull();
  // An older turn the core marked quiet whose answer says more than the line keeps it.
  expect(quietReason(quiet, answer('All good.\n\n[quiet] 4 issues, nothing new'))).toBeNull();
  expect(quietReason(quiet, answer('[quiet] inbox empty\nNothing to do.'))).toBeNull();
  expect(quietReason(quiet, answer('Done.'))).toBeNull();
  // The marker counts only in the final text block of the final answer.
  expect(quietReason(quiet, [message('a', 'r', 'assistant', [text('[quiet] early'), call('x'), text('Here is what needs you.')])])).toBeNull();
  expect(quietReason(turn('u', { quiet: true }), answer('[quiet] a user turn is never quiet'))).toBeNull();
  expect(quietReason(routine('r', { quiet: true, status: 'running', finishedAt: null }), answer('[quiet] not yet'))).toBeNull();
  // A wake that failed or was stopped after writing its marker is not folded as checked: its error stays in view.
  const failed = [message('a', 'r', 'assistant', [text('[quiet] checked'), { type: 'error', message: 'provider failed' }])];
  expect(quietReason(routine('r', { quiet: true, status: 'error' }), failed)).toBeNull();
  expect(quietReason(routine('r', { quiet: true, status: 'stopped' }), failed)).toBeNull();
  expect(new TurnFolds().build(failed, [routine('r', { status: 'error' })], new Set())).toBe(failed);
  // Refused silence: nothing of the answer is lost.
  const refused = [message('w', 'r', 'user', [text('Check.')]), message('a', 'r', 'assistant', [text('[quiet] no changes')])];
  expect(new TurnFolds().build(refused, [routine('r')], new Set())).toBe(refused);
});

test('a finished agent turn folds its calls and narration away, counted for the line under its answer; a running turn and an opened one keep every step', () => {
  const folds = new TurnFolds();
  const prompt = message('u1', 'w', 'user', [text('Fix it')], 1);
  const work = message('a1', 'w', 'assistant', [{ type: 'thinking', text: 'plan' }, text('Reading first.'), call('c1'), call('c2'), text('Fixed: the redirect now lands home.'), { type: 'error', message: 'one warning' }], 2);
  const timeline = [prompt, work];

  const folded = folds.build(timeline, [turn('w')], new Set());
  // No row of its own: the summary line under the answer carries the count.
  expect(folded.map(m => m.id)).toEqual(['u1', 'a1']);
  // The answer and what is not a step (an error) stay; the reasoning, the calls and the narration before them leave.
  expect(folded[1]!.parts).toEqual([text('Fixed: the redirect now lands home.'), { type: 'error', message: 'one warning' }]);
  const fold = folds.folds.get(`${FOLD_PREFIX}w`)!;
  expect(fold).toMatchObject({ kind: 'worked', steps: 2, ms: 180_000, open: false });
  expect(foldText(fold)).toBe('Worked 3m 00s · Ran 2 commands');
  // Built again on the same data, every row is the same object: nothing is measured again.
  const again = folds.build(timeline, [turn('w')], new Set());
  expect(again[1]).toBe(folded[1]);

  const opened = folds.build(timeline, [turn('w')], new Set(['w']));
  expect(opened.map(m => m.id)).toEqual(['u1', 'a1']);
  expect(opened[1]).toBe(work);
  expect(folds.folds.get(`${FOLD_PREFIX}w`)?.open).toBe(true);

  // While it runs, the steps stay live and nothing folds: the same array comes back.
  expect(folds.build(timeline, [turn('w', { status: 'running', finishedAt: null })], new Set())).toBe(timeline);
  // A turn that called nothing has nothing to fold.
  const chat = [message('u2', 'c', 'user', [text('hi')]), message('a2', 'c', 'assistant', [text('Hello.')])];
  expect(folds.build(chat, [turn('c')], new Set())).toBe(chat);
});

test('a turn split over several answers folds the earlier ones whole and keeps what follows its last call', () => {
  const folds = new TurnFolds();
  const first = message('a1', 'w', 'assistant', [text('Looking.'), call('c1')], 1);
  const second = message('a2', 'w', 'assistant', [call('c2'), text('All three pass.')], 2);
  const folded = folds.build([message('u', 'w', 'user', [text('Check')]), first, second], [turn('w')], new Set());
  expect(folded.map(m => m.id)).toEqual(['u', 'a2']);
  expect(folded[1]!.parts).toEqual([text('All three pass.')]);
});

test('an answer stamped in the same millisecond as the last call still shows under the fold: the timeline order decides', () => {
  const folds = new TurnFolds();
  const work = message('a1', 'w', 'assistant', [call('c1')], 50);
  const answer = message('a2', 'w', 'assistant', [text('The deployment failed. Please sign in.')], 50);
  const folded = folds.build([work, answer], [turn('w')], new Set());
  expect(folded.map(m => m.id)).toEqual(['a2']);
  expect(folded[0]!.parts).toEqual([text('The deployment failed. Please sign in.')]);
});

test('a quiet wake folds whole, its opening line included, to one "Checked" row that opens the turn again', () => {
  const folds = new TurnFolds();
  const wake = message('w1', 'r', 'user', [{ type: 'text', text: 'Check the issues.', displayText: 'Routine · Evening review' }], 1);
  const answer = message('a1', 'r', 'assistant', [call('c1'), call('c2'), text('[quiet] 4 issues, 2 pull requests')], 2);
  const after = message('u2', 'n', 'user', [text('Thanks')], 3);
  const timeline = [wake, answer, after];

  const folded = folds.build(timeline, [routine('r', { quiet: true })], new Set());
  expect(folded.map(m => m.id)).toEqual([`${FOLD_PREFIX}r`, 'u2']);
  const fold = folds.folds.get(`${FOLD_PREFIX}r`)!;
  expect(fold.kind).toBe('quiet');
  expect(foldText(fold)).toBe('Checked: 4 issues, 2 pull requests · Ran 2 commands');

  const opened = folds.build(timeline, [routine('r', { quiet: true })], new Set(['r']));
  expect(opened.map(m => m.id)).toEqual([`${FOLD_PREFIX}r`, 'w1', 'a1', 'u2']);
  expect(opened[1]).toBe(wake);
  expect(opened[2]).toBe(answer);
});

test('a memory pass marks the last answer the user saw before it, never a quiet wake', () => {
  const turns = [turn('a', { finishedAt: 100 }), turn('b', { finishedAt: 200 }), routine('q', { finishedAt: 250, quiet: true }), turn('c', { finishedAt: 400 })];
  expect(memoryTurn(turns, { at: 300 })).toBe('b');
  expect(memoryTurn(turns, { at: 50 })).toBeNull();
  const agentTimeline = new AgentTimeline();
  const timeline = [message('ua', 'a', 'user', [text('1')]), message('aa', 'a', 'assistant', [text('one')]), message('ub', 'b', 'user', [text('2')]), message('ab', 'b', 'assistant', [text('two')]), message('uc', 'c', 'user', [text('3')])];
  const pass = { threadId: 'mem', status: 'done' as const, summary: 'Noted the second answer.', at: 300 };
  // The timeline gains no row: the turn's summary line carries the mark.
  const shaped = agentTimeline.build(timeline, turns, pass);
  expect(shaped.timeline).toBe(timeline);
  expect(shaped.memoryTurnId).toBe('b');
  expect(agentTimeline.build(timeline, turns, null).memoryTurnId).toBeNull();
  // Not an agent's thread with only the user's turns: nothing is shaped.
  expect(agentTimeline.build(timeline, turns, undefined)).toMatchObject({ timeline, memoryTurnId: null });
});

const exec = (operation: NonNullable<Turn['execution']>['operation'], automatic = false) => ({ operation, ...(automatic ? { automatic: true } : {}) }) as Turn['execution'];

test('another agent\'s letter folds as a wake, the request it opens on a thread at rest included', () => {
  expect(wakeFolds(turn('carries-on', { execution: exec('coordination') }))).toBe(true);
  expect(wakeFolds(turn('opens', { execution: { operation: 'coordination', opensRequest: true } as Turn['execution'] }))).toBe(true);
  expect(wakeFolds(turn('user'))).toBe(false);
});

test('an automatic compaction that went through leaves the timeline for a mark on the line of the turn before it', () => {
  const agentTimeline = new AgentTimeline();
  const compaction: MessagePart = { type: 'compaction', trigger: 'auto', preTokens: 76_000, postTokens: 9_700 };
  const turns = [turn('a', { queuedAt: 1 }), turn('k', { queuedAt: 2, execution: exec('compact', true) }), turn('f', { queuedAt: 3, execution: exec('compact', true), status: 'error' }), turn('m', { queuedAt: 4, execution: exec('compact') })];
  const timeline = [message('ua', 'a', 'user', [text('1')]), message('aa', 'a', 'assistant', [text('one')]),
    message('uk', 'k', 'system', [text('/compact')]), message('ak', 'k', 'assistant', [compaction]),
    message('uf', 'f', 'system', [text('/compact')]), message('af', 'f', 'assistant', [{ type: 'error', message: 'failed' }]),
    message('um', 'm', 'user', [text('/compact')]), message('am', 'm', 'assistant', [compaction])];
  const shaped = agentTimeline.build(timeline, turns, undefined);
  // The failed one and the one the user asked for stay in view.
  expect(shaped.timeline.map(m => m.id)).toEqual(['ua', 'aa', 'uf', 'af', 'um', 'am']);
  expect(shaped.compactions.get('a')).toEqual([compaction]);
  // In a bot's thread too, whatever folds.
  expect(agentTimeline.build(timeline, turns, null).compactions.get('a')).toEqual([compaction]);
  // With no turn before it in the page, it stays where it is.
  expect(agentTimeline.build(timeline.slice(2), turns, undefined).timeline.map(m => m.id)).toContain('ak');
});

test('each automatic compaction after the same turn leaves its own mark, with or without counts', () => {
  const counted: MessagePart = { type: 'compaction', trigger: 'auto', preTokens: 76_000, postTokens: 9_700 };
  const bare: MessagePart = { type: 'compaction', trigger: 'auto', preTokens: null, postTokens: null };
  const turns = [turn('a', { queuedAt: 1 }), turn('k', { queuedAt: 2, execution: exec('compact', true) }), turn('n', { queuedAt: 3, execution: exec('compact', true) }), turn('o', { queuedAt: 4, execution: exec('compact', true) })];
  const timeline = [message('ua', 'a', 'user', [text('1')]), message('aa', 'a', 'assistant', [text('one')]),
    message('uk', 'k', 'system', [text('/compact')]), message('ak', 'k', 'assistant', [counted]),
    message('un', 'n', 'system', [text('/compact')]), message('uo', 'o', 'system', [text('/compact')])];
  expect(new AgentTimeline().build(timeline, turns, undefined).compactions.get('a')).toEqual([counted, bare, bare]);
});

test("in an ordinary thread a settled wake folds its steps and narration, the user's turns never do", () => {
  const agentTimeline = new AgentTimeline();
  const compacted = { type: 'compaction', trigger: 'auto', preTokens: 180_000, postTokens: 12_000 } as const;
  const turns = [turn('u', { queuedAt: 1 }), turn('pr', { queuedAt: 2, execution: exec('pull-request') }), turn('live', { queuedAt: 3, execution: exec('delegation'), status: 'running', finishedAt: null })];
  const timeline = [message('mu', 'u', 'user', [text('fix it')]), message('au', 'u', 'assistant', [text('Looking.'), call('c0'), text('Fixed.')]),
    message('wpr', 'pr', 'system', [text('watch')]), message('apr', 'pr', 'assistant', [text('Reading the review.'), call('c1'), compacted, call('c2'), text('Pushed the fix.')]),
    message('wl', 'live', 'system', [text('mail')]), message('al', 'live', 'assistant', [text('Reading.'), call('c3')])];
  const shaped = agentTimeline.build(timeline, turns, undefined);
  expect(shaped.timeline.find(m => m.id === 'au')!.parts).toHaveLength(3);
  expect(shaped.timeline.find(m => m.id === 'apr')!.parts).toEqual([text('Pushed the fix.')]);
  expect(shaped.folds.get(`${FOLD_PREFIX}pr`)).toMatchObject({ kind: 'worked', steps: 2 });
  // A compaction among the folded calls goes with them: the summary line carries it, never a divider of its own.
  expect(shaped.compactions.get('pr')).toEqual([compacted]);
  toggleTurn('pr');
  const opened = agentTimeline.build(timeline, turns, undefined);
  expect(opened.timeline.find(m => m.id === 'apr')!.parts).toHaveLength(5);
  expect(opened.compactions.has('pr')).toBe(false);
  toggleTurn('pr');
  expect(shaped.timeline.find(m => m.id === 'al')!.parts).toHaveLength(2);
});

test('identical quiet wakes in a row fold to one line with their count and the time of the last; it opens to each wake', () => {
  const wake = (id: string, reason: string, at: number, extra: Partial<Turn> = {}) => ({
    turn: routine(id, { quiet: true, ...extra }),
    messages: [message(`w${id}`, id, 'user', [text('Check.')], at), message(`a${id}`, id, 'assistant', [call(`c${id}`), text(`[quiet] ${reason}`)], at + 1)],
  });
  const wakes = [wake('1', 'inbox empty', 10), wake('2', 'inbox empty', 20), wake('3', 'inbox empty', 30)];
  const timeline = wakes.flatMap(w => w.messages);
  const turns = wakes.map(w => w.turn);
  const folds = new TurnFolds();

  const folded = folds.build(timeline, turns, new Set());
  const id = `${FOLD_PREFIX}${SERIES_PREFIX}1`;
  expect(folded.map(m => m.id)).toEqual([id]);
  const series = folds.folds.get(id)!;
  expect(series.series).toEqual({ turnIds: ['1', '2', '3'], lastAt: 30 });
  expect(foldText(series)).toBe('Checked 3 times: inbox empty');

  // Opened, each wake has its own row again, and each opens to the whole turn.
  const opened = folds.build(timeline, turns, new Set([`${SERIES_PREFIX}1`, '2']));
  expect(opened.map(m => m.id)).toEqual([id, `${FOLD_PREFIX}1`, `${FOLD_PREFIX}2`, 'w2', 'a2', `${FOLD_PREFIX}3`]);

  // A different reason, another kind of wake, or anything between them ends the run.
  const changed = [wake('1', 'inbox empty', 10), wake('2', 'inbox empty', 20), wake('3', '1 new mail', 30), wake('4', 'inbox empty', 40)];
  expect(folds.build(changed.flatMap(w => w.messages), changed.map(w => w.turn), new Set()).map(m => m.id)).toEqual([`${FOLD_PREFIX}${SERIES_PREFIX}1`, `${FOLD_PREFIX}3`, `${FOLD_PREFIX}4`]);
  const other = wake('2', 'inbox empty', 20);
  other.messages[0]!.parts = [{ type: 'text', text: 'Check.', displayText: 'Routine · Other inbox' }];
  expect(folds.build([...wakes[0]!.messages, ...other.messages], [wakes[0]!.turn, other.turn], new Set()).map(m => m.id)).toEqual([`${FOLD_PREFIX}1`, `${FOLD_PREFIX}2`]);
  const event = wake('2', 'inbox empty', 20, { execution: { operation: 'event' } as Turn['execution'] });
  expect(folds.build([...wakes[0]!.messages, ...event.messages], [wakes[0]!.turn, event.turn], new Set()).map(m => m.id)).toEqual([`${FOLD_PREFIX}1`, `${FOLD_PREFIX}2`]);
  const said = message('u', 'u', 'user', [text('Anything?')], 15);
  expect(folds.build([...wakes[0]!.messages, said, ...wakes[1]!.messages], [...turns.slice(0, 2), turn('u')], new Set()).map(m => m.id)).toEqual([`${FOLD_PREFIX}1`, 'u', `${FOLD_PREFIX}2`]);
  // A wake whose silence the core refused breaks the run and stays in view.
  const refused = wake('2', 'inbox empty', 20, { quiet: undefined });
  expect(folds.build([...wakes[0]!.messages, ...refused.messages, ...wakes[2]!.messages], [wakes[0]!.turn, refused.turn, wakes[2]!.turn], new Set()).map(m => m.id))
    .toEqual([`${FOLD_PREFIX}1`, 'w2', 'a2', `${FOLD_PREFIX}3`]);
});

test('a series spanning midnight belongs to the last check when folded and restores both days when expanded', () => {
  const midnight = new Date(2026, 11, 20).getTime();
  const timeline = [midnight - 1000, midnight + 1000].map((at, i) => message(`a${i}`, String(i), 'assistant', [text('[quiet] CI')], at));
  const turns = timeline.map(m => routine(m.turnId, { quiet: true }));
  const folds = new TurnFolds();
  expect(folds.build(timeline, turns, new Set()).map(m => m.createdAt)).toEqual([midnight + 1000]);
  expect(folds.build(timeline, turns, new Set([SERIES_PREFIX + '0'])).map(m => m.createdAt))
    .toEqual([midnight - 1000, midnight - 1000, midnight + 1000]);
});

test('an expanded series survives loading older checks and dropping its first visible check', () => {
  const timeline = ['a', 'b', 'c', 'd'].map((id, i) => message(id, id, 'assistant', [text('[quiet] CI')], i));
  const turns = timeline.map(m => routine(m.turnId, { quiet: true }));
  const shaped = new AgentTimeline();
  const page = (first: number) => shaped.build(timeline.slice(first), turns.slice(first), null);
  const series = page(1).folds.get(FOLD_PREFIX + SERIES_PREFIX + 'b')!;
  toggleTurn(series.turnId, series.series);
  try {
    expect(page(0).timeline).toHaveLength(5);
    expect(page(2).timeline).toHaveLength(3);
  } finally {
    const remaining = page(2).folds.get(FOLD_PREFIX + SERIES_PREFIX + 'c')!;
    toggleTurn(remaining.turnId, remaining.series);
  }
  expect(page(0).timeline).toHaveLength(1);
});

test('a folded series of quiet wakes carries their compactions on its line', () => {
  const quiet = (id: string, at: number) => [message(`w${id}`, id, 'user', [text('Check.')], at), message(`a${id}`, id, 'assistant', [{ type: 'compaction', trigger: 'auto', preTokens: 9, postTokens: 3 }, text('[quiet] same')], at + 1)];
  const shaped = new AgentTimeline().build([...quiet('1', 10), ...quiet('2', 20)], [routine('1', { quiet: true }), routine('2', { quiet: true })], null);
  expect(shaped.compactions.get(`${SERIES_PREFIX}1`)).toHaveLength(2);
});
