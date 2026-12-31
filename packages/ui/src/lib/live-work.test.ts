import { expect, test } from 'vitest';
import type { MessagePart } from '@boite/contracts';
import { gist, nowOf, stepsSince, thoughtOf } from './live-work';
import { partRuns, type ThinkingStep } from './tool-groups';

const thought = (text: string, extra: Partial<ThinkingStep> = {}): ThinkingStep => ({ type: 'thinking', text, startedAt: 0, finishedAt: 5000, ...extra });
const call = (id: string, status: 'running' | 'done' = 'done'): MessagePart => ({ type: 'tool', toolId: id, name: 'Bash', input: { command: 'ls' }, output: '', status });
const asked = (decision: 'allow' | null): MessagePart => ({ type: 'permission', requestId: 'p', toolName: 'Bash', decision });

test('a thought says the last thing it said whole', () => {
  const long = '**Reading the queue**\n\nIt keeps what was written\nbefore the key.\n\nNow the';
  expect(gist(thought(long), false)).toBe('It keeps what was written before the key.');
  expect(gist(thought(long), true)).toBe('Now the');
  const next = `${long} queue on the disk still holds what the \`key\` was for.`;
  expect(gist(thought(next), false)).toBe('Now the queue on the disk still holds what the key was for.');
  expect(gist(thought('Now'), false)).toBe('Now');
  expect(gist(thought('**Reading the queue**\n\n'), false)).toBe('Reading the queue');
  expect(gist(thought(' \n\n** **'), false)).toBe('');
  // Its words are gone, or only the first of them came: the title was read from the last.
  expect(gist(thought('', { title: 'Its title' }), true)).toBe('Its title');
  expect(gist(thought('How it begins', { title: 'How it ends', textDeferred: true }), true)).toBe('How it ends');
  expect(gist(thought('思'.repeat(10_000)), true).length).toBeLessThanOrEqual(600);
});

test('a new thought takes the place of the one before once it makes a line', () => {
  const first = thought('The first mail left already.');
  const parts = (last: string): MessagePart[] => [first, call('a'), thought(last, { finishedAt: null })];
  expect(thoughtOf(parts(''), [0, 1, 2], 2)).toBe(0);
  expect(thoughtOf(parts('Now the'), [0, 1, 2], 2)).toBe(0);
  expect(thoughtOf(parts('The queue on the disk still holds what was written before the key.'), [0, 1, 2], 2)).toBe(2);
  // It never gives it back, however short what it says after.
  const long = 'The queue on the disk still holds what was written before the key.';
  for (const more of ['\n\n', '\n\n**Checking results**', '\n\n**Checking results**\n\nI']) expect(thoughtOf(parts(long + more), [0, 1, 2], 2)).toBe(2);
  expect(thoughtOf([thought('Now the', { finishedAt: null })], [0], 0)).toBe(0);
  expect(thoughtOf([call('a')], [0], -1)).toBe(-1);
});

test('what a turn is at is the call that runs, else the last step, and what waits for the user stands apart', () => {
  const at = (...parts: MessagePart[]) => { const now = nowOf(parts, { steps: parts.map((_, index) => index), own: -1 }, -1, -1); return { ...now, apart: [...now.apart].sort() }; };
  expect(at(call('a', 'running'), call('b'), call('c', 'running'), call('d', 'running'))).toEqual({ does: 3, answered: -1, besides: 2, asks: [], apart: [0, 2, 3] });
  expect(at(call('a'), call('b'))).toEqual({ does: 1, answered: -1, besides: 0, asks: [], apart: [1] });
  expect(at(call('a'), call('b', 'running'), asked('allow'))).toEqual({ does: 1, answered: 2, besides: 0, asks: [], apart: [1, 2] });
  expect(at(call('a'), call('b', 'running'), asked(null))).toEqual({ does: 0, answered: -1, besides: 0, asks: [1, 2], apart: [0, 1, 2] });
  // What was summarized is a mark on the count, never what the turn is at.
  expect(at(call('a'), { type: 'compaction', trigger: 'auto', preTokens: null, postTokens: null })).toEqual({ does: 0, answered: -1, besides: 0, asks: [], apart: [0] });
});

test('a call on a row of its own is no step, and none before it is what the turn is at', () => {
  const edit: MessagePart = { type: 'tool', toolId: 'e', name: 'Edit', input: { file_path: 'a.ts', old_string: 'one', new_string: 'two' }, output: null, status: 'running' };
  const since = (...parts: MessagePart[]) => {
    const did = stepsSince(partRuns(parts, 0, parts.length, false), parts, false);
    return [did.steps, did.own, nowOf(parts, did, -1, thoughtOf(parts, did.steps, -1)).does];
  };
  const says: MessagePart = { type: 'text', text: 'Looking.' }, one = thought('Only a longer wait.');
  expect(since(says, one, call('a'), edit)).toEqual([[1, 2], 3, -1]);
  expect(since(says, one, call('a'), edit, call('b'))).toEqual([[1, 2, 4], 3, 4]);
  // One that runs beside it goes on.
  expect(since(says, call('a', 'running'), edit)).toEqual([[1], 2, 1]);
  // A request to change a setting waits in the conversation, so it ends what came before it.
  const asks = (more: object) => ({ type: 'question', questionId: 'q', text: 'May I?', options: [], allowText: false, multiple: false, answer: null, ...more }) as unknown as MessagePart;
  expect(since(call('a'), asks({ setting: { kind: 'app' } }))[0]).toEqual([]);
  expect(since(call('a'), asks({}))[0]).toEqual([0]);
});
