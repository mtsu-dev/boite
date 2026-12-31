import { expect, test } from 'vitest';
import type { Message, MessagePart, Turn } from '@boite/contracts';
import { AgentTimeline, FOLD_PREFIX, SERIES_PREFIX, TurnFolds, foldText, foldsAsNow, memoryTurn, revealPart, toggleTurn } from './agent-turns';
import { visibleAnswer } from './answer-text';
import { lastLined } from './message-display';
import { drawnPart, endsWhole, wholePart } from './drawn-parts';

const turn = (id: string, extra: Partial<Turn> = {}): Turn => ({ id, threadId: 't', status: 'done', queuedAt: 0, startedAt: 0, finishedAt: 180_000, usage: null, error: null, ...extra });
const message = (id: string, turnId: string, role: Message['role'], parts: MessagePart[], createdAt = 0): Message => ({ id, threadId: 't', turnId, role, state: 'complete', createdAt, parts });
const text = (value: string): MessagePart => ({ type: 'text', text: value });
const call = (id: string): MessagePart => ({ type: 'tool', toolId: id, name: 'Bash', input: { command: 'ls' }, output: '', status: 'done' });
const exec = (operation: NonNullable<Turn['execution']>['operation'], automatic = false) => ({ operation, ...(automatic ? { automatic: true } : {}) }) as Turn['execution'];
const routine = (id: string, extra: Partial<Turn> = {}) => turn(id, { execution: { operation: 'routine' } as Turn['execution'], ...extra });

const live = (id: string, extra: Partial<Turn> = {}) => turn(id, { status: 'running', finishedAt: null, ...extra });
/** What each message still shows once `turns` are folded, its texts and the ids of its calls. */
const shown = (messages: readonly Message[], turns: readonly Turn[], mochi = false, opened: string[] = []) =>
  new TurnFolds().build(messages, turns, new Set(opened), mochi).map(m => m.parts.map(part => part.type === 'text' ? part.text : part.type === 'tool' ? part.toolId : part.type));

test('the last words of a turn a mochi began by itself say whether it is quiet; what it wrote before and a step that failed do not', () => {
  function quietReason(turn: Turn, messages: Message[]) {
    const folds = new TurnFolds();
    folds.build(messages, [turn], new Set());
    const fold = folds.folds.get(FOLD_PREFIX + turn.id);
    return fold?.kind === 'quiet' ? fold.reason : null;
  }
  const answer = (value: string) => [message('a', 'r', 'assistant', [call('x'), text(value)])];
  // The core's word, or the text alone on a turn that ended before the core said it for its kind.
  for (const wake of [routine('r', { quiet: true }), routine('r')]) {
    expect(quietReason(wake, answer('[quiet] 4 issues, nothing new'))).toBe('4 issues, nothing new');
    expect(quietReason(wake, answer('[quiet]' + '\t'.repeat(300) + 'CI green'))).toBe('CI green');
    expect(quietReason(wake, answer('[quiet]'))).toBe('');
    expect(quietReason(wake, answer('**[quiet]** inbox empty'))).toBe('inbox empty');
    expect(quietReason(wake, [message('a', 'r', 'assistant', [text('Reading the issues.'), { ...call('x'), status: 'error' } as MessagePart, text('[quiet] nothing new')])])).toBe('nothing new');
    expect(quietReason(wake, answer('Done.'))).toBeNull();
    // Sentences under the mark are news, whatever it says.
    expect(quietReason(wake, answer('[quiet] inbox empty\nRelease blocked.'))).toBeNull();
    expect(quietReason(wake, answer('[quiet] 2 inboxes:\n- mail, empty\n- chat, one offer'))).toBeNull();
    expect(quietReason(wake, answer('[quiet] ' + 'The release is out. '.repeat(20)))).toBeNull();
    // A report signed off with the mark is a report, and so is a message sent on the way: real ones were folded away.
    expect(quietReason(wake, answer('The release is out, its notes need your eye.\n\n[quiet] release done'))).toBeNull();
    for (const sent of ['The three clips are ready:\n\n![First](first.mp4)', 'x'.repeat(400)]) {
      expect(quietReason(wake, [message('a', 'r', 'assistant', [text(sent), call('x'), text('[quiet] clips sent')])])).toBeNull();
    }
    expect(quietReason(wake, answer('[quiet] [spotted] a cheaper disk'))).toBeNull();
    expect(quietReason(wake, [message('a', 'r', 'assistant', [text('[quiet] early'), call('x'), text('Here is what needs you.')])])).toBeNull();
  }
  // Whoever woke it, but never a turn the user asked for, nor one that goes on with it after a restart.
  for (const operation of ['event', 'coordination', 'delegation', 'pull-request', 'background'] as const) expect(quietReason(turn('r', { execution: exec(operation) }), answer('[quiet] seen'))).toBe('seen');
  for (const asked of [turn('r'), turn('r', { execution: exec('resume') })]) expect(quietReason(asked, answer('[quiet] seen'))).toBeNull();
  // What waits for the user shows whatever the words say: the core said so, a card, a failure, a message they wrote meanwhile.
  expect(quietReason(routine('r', { quiet: false }), answer('[quiet] no changes'))).toBeNull();
  expect(quietReason(routine('r', { execution: { operation: 'routine', checkFailed: true } as Turn['execution'] }), answer('[quiet] no changes'))).toBeNull();
  expect(quietReason(routine('r'), [...answer('[quiet] no changes'), message('i', 'r', 'assistant', [{ type: 'artifact', id: 'a', name: 'shot.png', bytes: 42, mimeType: 'image/png' }])])).toBeNull();
  expect(quietReason(routine('r'), [message('w', 'r', 'user', [text('Check.')]), message('u', 'r', 'user', [text('And the mail?')]), ...answer('[quiet] no changes')])).toBeNull();
  expect(quietReason(routine('r', { status: 'error' }), [message('a', 'r', 'assistant', [text('[quiet] checked'), { type: 'error', message: 'provider failed' }])])).toBeNull();
  expect(quietReason(routine('r', { status: 'stopped' }), answer('[quiet] checked'))).toBeNull();
});

test('a finished turn keeps its answer: its steps and what it wrote between them wait behind the line under it', () => {
  const folds = new TurnFolds();
  const prompt = message('u1', 'w', 'user', [text('Fix it')], 1);
  const work = message('a1', 'w', 'assistant', [{ type: 'thinking', text: 'plan' }, text('Reading first.'), call('c1'), call('c2'), text('Fixed: the redirect now lands home.'), { type: 'error', message: 'one warning' }], 2);
  const timeline = [prompt, work];

  const folded = folds.build(timeline, [turn('w')], new Set());
  expect(folded.map(m => m.id)).toEqual(['u1', 'a1']);
  // The answer and what is not a step (an error) stay.
  expect(folded[1]!.parts).toEqual([text('Fixed: the redirect now lands home.'), { type: 'error', message: 'one warning' }]);
  expect(folds.folds.get(`${FOLD_PREFIX}w`)).toMatchObject({ kind: 'worked', words: 'Ran 2 commands', open: false });
  // A part keeps the place the core knows it by, for what is read of it later.
  expect([0, 1].map(index => wholePart(folded[1]!, index))).toEqual([4, 5]);
  expect([1, 4].map(index => drawnPart(folded[1]!, index))).toEqual([-1, 0]);
  // Built again on the same data, every row is the same object: nothing is measured again.
  expect(folds.build(timeline, [turn('w')], new Set())[1]).toBe(folded[1]);

  const opened = folds.build(timeline, [turn('w')], new Set(['w']));
  expect(opened[1]).toBe(work);
  expect(folds.folds.get(`${FOLD_PREFIX}w`)?.open).toBe(true);

  // A turn that only spoke has nothing to fold, nor has reasoning that took no time and says nothing.
  const chat = [message('u2', 'c', 'user', [text('hi')]), message('a2', 'c', 'assistant', [{ type: 'thinking', text: '' }, text('Hello.')])];
  expect(folds.build(chat, [turn('c')], new Set())).toBe(chat);
  // Reasoning alone still opens from the line.
  expect(shown([message('a3', 'c', 'assistant', [{ type: 'thinking', text: 'Hm.' }, text('Hello.')])], [turn('c')])).toEqual([['Hello.']]);
});

test('what an agent lays out or explains on its way is something to read: it stays between the steps', () => {
  const table = text('| Disk | Price |\n| --- | --- |\n| A | 40 |'), long = text('Because '.repeat(60)), find = text('[spotted] a cheaper disk'), plan: MessagePart = { type: 'tool', toolId: 'plan', name: 'ExitPlanMode', input: { plan: '# Plan' }, output: '', status: 'done' };
  expect(shown([message('a', 'w', 'assistant', [text('Looking.'), call('c1'), table, call('c2'), long, plan, call('c3'), find, call('c4'), text('Done.')])], [turn('w')]))
    .toEqual([[table, long, plan, find, text('Done.')].map(part => part.type === 'text' ? part.text : 'plan')]);
});

test('a turn at work leaves out nothing it said or did; a mochi shows the sentence it is on alone', () => {
  const prompt = message('u', 'w', 'user', [text('Fix it')]);
  const steps = (...parts: MessagePart[]) => [prompt, message('a', 'w', 'assistant', parts)];
  const working = steps(text('Reading first.'), call('c1'), text('Running the tests.'), call('c2'), call('c3'));
  const all = [['Fix it'], ['Reading first.', 'c1', 'Running the tests.', 'c2', 'c3']];
  expect(shown(working, [live('w')])).toEqual(all);
  expect(shown(working, [live('w')], false, ['w'])).toEqual(all);
  // Its line stands from its second step on, to lay them out.
  const folds = new TurnFolds();
  const first = steps(text('Reading first.'), call('c1'));
  expect(folds.build(first, [live('w')], new Set(), false)).toBe(first);
  expect(folds.folds.size).toBe(0);
  expect(folds.build(working, [live('w')], new Set(), false)).toBe(working);
  expect(folds.folds.get(`${FOLD_PREFIX}w`)).toMatchObject({ kind: 'worked', open: false });
  expect(shown(working, [live('w')], true)).toEqual([['Fix it'], ['Running the tests.']]);
  // Cut short, it stays where it stood; once done, no step is left in sight.
  expect(shown(working, [turn('w', { status: 'stopped' })])).toEqual([['Fix it'], ['Running the tests.', 'c2', 'c3']]);
  expect(shown(working, [turn('w')])).toEqual([['Fix it'], ['Running the tests.']]);
});

test('nothing of a turn nobody asked a mochi for shows before it ends, unless the user writes in it or it asks something', () => {
  const wake = live('r', { execution: exec('routine') });
  const work = [message('w', 'r', 'user', [text('Check.')]), message('a', 'r', 'assistant', [text('Reading.'), call('c1'), text('[quiet] noth')])];
  expect(shown(work, [wake], true)).toEqual([['Check.']]);
  expect(shown([...work, message('u', 'r', 'user', [text('And the mail?')]), message('b', 'r', 'assistant', [text('Two new ones.')])], [wake], true)).toEqual([['Check.'], ['[quiet] noth'], ['And the mail?'], ['Two new ones.']]);
  const waiting: MessagePart = { type: 'permission', requestId: 'p', toolName: 'Bash', decision: null };
  expect(shown([message('a', 'r', 'assistant', [call('c1'), text('Now the push.'), call('c2'), waiting])], [wake], true)).toEqual([['c2', 'permission']]);
});

test('a message of the user cuts a turn in two: the words that answered what came before it stay', () => {
  const messages = [message('u1', 'w', 'user', [text('Fix it')]), message('a1', 'w', 'assistant', [text('Looking.'), call('c1'), text('Fixed.')]),
    message('u2', 'w', 'user', [text('And the test?')]), message('a2', 'w', 'assistant', [text('Adding it.'), call('c2'), text('Added.')])];
  expect(shown(messages, [turn('w')])).toEqual([['Fix it'], ['Fixed.'], ['And the test?'], ['Added.']]);
  // Cut in the middle of its work, it had not answered yet.
  messages[1]!.parts = [text('Looking.'), call('c1')];
  expect(shown(messages, [turn('w')])).toEqual([['Fix it'], ['And the test?'], ['Added.']]);
});

test('a message the user writes while the agent works hides nothing of what it did; of a mochi, the sentence it is on stays until it goes on', () => {
  const work = message('a1', 'w', 'assistant', [text('Reading the config.'), call('x'), text('Running the tests.'), call('y')], 2);
  const steer = message('u2', 'w', 'user', [text('Check the phone too')], 3);
  const all = ['Reading the config.', 'x', 'Running the tests.', 'y'];
  expect(shown([work, steer], [live('w')])).toEqual([all, ['Check the phone too']]);
  // A message of its own that holds nothing yet changes nothing either.
  expect(shown([work, steer, message('a2', 'w', 'assistant', [], 4)], [live('w')])[0]).toEqual(all);
  expect(shown([work, steer], [live('w')], true)).toEqual([['Running the tests.'], ['Check the phone too']]);
});

test('a finished turn is read once, and again when a page brings more of it', () => {
  const folds = new TurnFolds();
  let reads = 0;
  const counted = { get type() { reads += 1; return 'tool' as const; }, toolId: 'c1', name: 'Bash', input: {}, output: '', status: 'done' } as MessagePart;
  const work = message('a1', 'w', 'assistant', [counted, text('Done.')]);
  folds.build([work], [turn('w')], new Set());
  const once = reads;
  folds.build([work], [turn('w')], new Set());
  // Only the parts left out are looked at, for the compactions the line carries.
  expect(reads - once).toBeLessThan(once);
  const earlier = message('a0', 'w', 'assistant', [text('Looking.'), call('c0')]);
  expect(folds.build([earlier, work], [turn('w')], new Set()).map(m => m.id)).toEqual(['a1']);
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
  expect(foldText(fold)).toBe('Checked: 4 issues, 2 pull requests');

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

test('every turn of a thread folds its steps, the user\'s and those that carry it on; a compaction among them goes with them', () => {
  const agentTimeline = new AgentTimeline();
  const compacted = { type: 'compaction', trigger: 'auto', preTokens: 180_000, postTokens: 12_000 } as const;
  const turns = [turn('u', { queuedAt: 1 }), turn('pr', { queuedAt: 2, execution: exec('pull-request') }), live('d', { queuedAt: 3, execution: exec('delegation') })];
  const timeline = [message('mu', 'u', 'user', [text('fix it')]), message('au', 'u', 'assistant', [text('Looking.'), call('c0'), text('Fixed.')]),
    message('wpr', 'pr', 'system', [text('watch')]), message('apr', 'pr', 'assistant', [text('Reading the review.'), call('c1'), compacted, call('c2'), text('Pushed the fix.')]),
    message('wl', 'd', 'system', [text('mail')]), message('al', 'd', 'assistant', [text('Reading.'), call('c3')])];
  const parts = (shaped: ReturnType<AgentTimeline['build']>, id: string) => shaped.timeline.find(m => m.id === id)!.parts;
  const shaped = agentTimeline.build(timeline, turns, undefined);
  expect(parts(shaped, 'au')).toEqual([text('Fixed.')]);
  expect(parts(shaped, 'apr')).toEqual([text('Pushed the fix.')]);
  // The summary line carries the compaction, never a divider of its own.
  expect(shaped.compactions.get('pr')).toEqual([compacted]);
  expect(parts(shaped, 'al')).toHaveLength(2);
  toggleTurn('pr');
  const opened = agentTimeline.build(timeline, turns, undefined);
  expect(parts(opened, 'apr')).toHaveLength(5);
  expect(opened.compactions.has('pr')).toBe(false);
  toggleTurn('pr');
});

test('what a search or a link looks for in a folded step, or in a quiet wake of a series, opens the turn that holds it', () => {
  const agentTimeline = new AgentTimeline();
  const work = message('a', 'w', 'assistant', [text('Looking.'), call('c0'), text('Fixed.')]);
  const wakes = ['1', '2'].map(id => message(`a${id}`, id, 'assistant', [text('[quiet] CI')]));
  const turns = [turn('w'), routine('1'), routine('2')];
  const build = () => agentTimeline.build([work, ...wakes], turns, null);
  expect(revealPart(build(), work, 2)).toBe(false);
  const refold = foldsAsNow();
  expect(revealPart(build(), work, 0)).toBe(true);
  expect(build().timeline.find(m => m.id === 'a')).toBe(work);
  // The search given up, what it opened folds again.
  refold();
  expect(build().timeline[0]!.parts).toEqual([text('Fixed.')]);
  expect(revealPart(build(), wakes[1]!)).toBe(true);
  expect(build().timeline).toContain(wakes[1]);
  toggleTurn('2');
  const series = build().folds.get(FOLD_PREFIX + SERIES_PREFIX + '1')!;
  toggleTurn(series.turnId, series.series);
  expect(build().timeline).toHaveLength(2);
});

test('quiet wakes in a row fold to one line with their count, what the last one said and its time; it opens to each wake', () => {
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
  expect(series.series).toEqual({ turnIds: ['1', '2', '3'], lastAt: 30, same: true });
  expect(foldText(series)).toBe('Checked 3 times: inbox empty');

  // Opened, each wake has its own row again, and each opens to the whole turn.
  const opened = folds.build(timeline, turns, new Set([`${SERIES_PREFIX}1`, '2']));
  expect(opened.map(m => m.id)).toEqual([id, `${FOLD_PREFIX}1`, `${FOLD_PREFIX}2`, 'w2', 'a2', `${FOLD_PREFIX}3`]);

  // Whatever each checked and whatever woke it: the line says what the last one did.
  const changed = [wake('1', 'inbox empty', 10), wake('2', 'CI green', 20, { execution: exec('event') }), wake('3', '1 letter read', 30, { execution: exec('coordination') })];
  expect(folds.build(changed.flatMap(w => w.messages), changed.map(w => w.turn), new Set()).map(m => m.id)).toEqual([id]);
  expect(foldText(folds.folds.get(id)!)).toBe('Checked 3 times, last: 1 letter read');
  // Anything between them ends the run.
  const said = message('u', 'u', 'user', [text('Anything?')], 15);
  expect(folds.build([...wakes[0]!.messages, said, ...wakes[1]!.messages], [...turns.slice(0, 2), turn('u')], new Set()).map(m => m.id)).toEqual([`${FOLD_PREFIX}1`, 'u', `${FOLD_PREFIX}2`]);
  // A wake whose silence the core refused breaks the run and stays in view.
  const refused = wake('2', 'inbox empty', 20, { quiet: false });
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

test('[quiet] is a mark in a mochi\'s own thread, and a word like any other elsewhere', () => {
  const said = [message('m', 'mochi-turn', 'assistant', [text('Hi.')]), message('o', 'other-turn', 'assistant', [text('Hi.')])];
  new TurnFolds().build([said[0]!], [turn('mochi-turn')], new Set(), true);
  new TurnFolds().build([said[1]!], [turn('other-turn')], new Set(), false);
  for (const [whole, marked] of [['[quiet] CI green', 'CI green'], ['The release is out.\n\n[quiet] CI green', 'The release is out.\n\nCI green'], ['`[quiet]` marks a wake with no news', 'marks a wake with no news']] as const) {
    expect(visibleAnswer(whole, 'mochi-turn')).toBe(marked);
    expect(visibleAnswer(whole, 'other-turn')).toBe(whole);
  }
});

test('a drawn message knows that the agent went on to a call its fold leaves out', () => {
  const work = message('a', 'w', 'assistant', [text('Looking.')]);
  const folds = new TurnFolds();
  const drawn = () => folds.build([work], [live('w')], new Set(), true)[0]!;
  expect(endsWhole(drawn())).toBe(true);
  work.parts.push(call('c0'));
  expect(endsWhole(drawn())).toBe(false);
  // The same message is drawn, though the agent went on to another call.
  const before = drawn();
  work.parts.push(call('c1'));
  expect(drawn()).toBe(before);
  expect(endsWhole(before)).toBe(false);
});

test('a line the core files under a quiet wake that is over stays in sight, and parts the wakes around it', () => {
  const quiet = (id: string, at: number) => [message(`w${id}`, id, 'user', [text('Check.')], at), message(`a${id}`, id, 'assistant', [text('[quiet] same')], at + 1)];
  const turns = ['1', '2'].map((id, at) => routine(id, { quiet: true, finishedAt: at * 10 + 12 }));
  const skipped = message('s', '1', 'system', [text('Skipped "Inbox": today\'s turns cost $5.')], 12);
  const timeline = [...quiet('1', 10), skipped, ...quiet('2', 20)];
  const ids = (list: readonly Message[], opened: string[] = []) => new TurnFolds().build(list, turns, new Set(opened)).map(m => m.id);
  expect(ids(timeline)).toEqual([`${FOLD_PREFIX}1`, 's', `${FOLD_PREFIX}2`]);
  expect(ids(timeline, ['1'])).toEqual([`${FOLD_PREFIX}1`, 'w1', 'a1', 's', `${FOLD_PREFIX}2`]);
  // What the core wrote while the wake ran is one of its steps, and a new conversation is no news.
  expect(ids([...quiet('1', 10), { ...skipped, createdAt: 11 }])).toEqual([`${FOLD_PREFIX}1`]);
  expect(ids([...quiet('1', 10), { ...skipped, parts: [{ type: 'text', text: 'New conversation', newConversation: { by: 'mochi' } }] }])).toEqual([`${FOLD_PREFIX}1`]);
  // No turn's line stands under it while the wake is folded.
  const shaped = new AgentTimeline().build([...quiet('1', 10), skipped], turns, null);
  expect(shaped.lineless.has('s')).toBe(true);
  expect(lastLined(shaped.timeline, shaped.lineless, turns)).toBeNull();
});

test('a wake answers the user who wrote to it, though the page starts on what they wrote', () => {
  const wake = live('r', { execution: exec('routine'), startedAt: 10 });
  const answer = message('a', 'r', 'assistant', [text('The toner is in.')], 30);
  expect(shown([message('w', 'r', 'user', [text('Check.')], 10), answer], [wake], true).flat()).toEqual(['Check.']);
  expect(shown([message('u', 'r', 'user', [text('And the toner?')], 20), answer], [wake], true).flat()).toEqual(['And the toner?', 'The toner is in.']);
});

test('closing a search folds the turns it opened, and none the user opened meanwhile', () => {
  const turns = [turn('f1'), turn('f2')];
  const timeline = turns.map(({ id }) => message(id, id, 'assistant', [text('Looking.'), call(id), text('Fixed.')]));
  const shaped = () => new AgentTimeline().build(timeline, turns, undefined);
  const open = () => [...shaped().folds.values()].filter(fold => fold.open).map(fold => fold.turnId);
  const refold = foldsAsNow();
  expect(revealPart(shaped(), timeline[0], 0)).toBe(true);
  toggleTurn('f2');
  try {
    expect(open()).toEqual(['f1', 'f2']);
    refold();
    expect(open()).toEqual(['f2']);
  } finally { toggleTurn('f2'); }
});

test('the note under an answer is drawn with it: a search finds it there and opens nothing', () => {
  const work = message('n', 'n', 'assistant', [text('Looking.'), call('c'), text('Fixed.')]);
  const shaped = new AgentTimeline().build([work], [turn('n')], undefined);
  expect(drawnPart(shaped.timeline[0]!, work.parts.length)).toBe(1);
  expect(revealPart(shaped, work, work.parts.length)).toBe(false);
});

test('an answer that is the mark alone still reads', () => {
  new TurnFolds().build([message('b', 'bare', 'assistant', [text('[quiet]')])], [turn('bare')], new Set(), true);
  expect(visibleAnswer('[quiet]', 'bare')).toBe('[quiet]');
});
