import { expect, test } from 'vitest';
import type { Message } from '@boite/contracts';
import { findExcerpt, findHits, findRanges } from './find';
import { shownText } from './timeline-rows';

const message = (id: string, role: Message['role'], parts: Message['parts']) =>
  ({ id, threadId: 't-1', turnId: 'u-1', role, parts, createdAt: 0 }) as Message;

test('every occurrence counts, without case, oldest message first, and tool cards are not searched', () => {
  const messages = [
    message('m-1', 'user', [{ type: 'text', text: 'Fix the Parser' }]),
    message('m-2', 'assistant', [
      { type: 'text', text: 'The parser now reads parser files.' },
      { type: 'tool', toolId: 'k-1', name: 'Read', input: { path: 'parser.ts' }, status: 'done' } as never
    ])
  ];
  expect(findHits(messages, 'parser')).toEqual([
    { messageId: 'm-1', nth: 0, part: 0, at: 8 },
    { messageId: 'm-2', nth: 0, part: 0, at: 4 },
    { messageId: 'm-2', nth: 1, part: 0, at: 21 }
  ]);
  expect(findHits(messages, '  ')).toEqual([]);
  expect(findHits(messages, 'lexer')).toEqual([]);
});

test('excerpts and highlights use original offsets even when lowercasing expands a character', () => {
  const text = 'İstanbul a+b A+B';
  const entry = message('m-1', 'user', [{ type: 'text', text }]);
  const hits = findHits([entry], 'a+b');
  expect.soft(hits.map(hit => findExcerpt(entry, hit, 'a+b').match)).toEqual(['a+b', 'A+B']);
  const root = document.createElement('p');
  root.textContent = text;
  expect(findRanges(root, 'a+b').map(range => range.toString())).toEqual(['a+b', 'A+B']);
});

test('a plan card is searched, since the page draws it whole', () => {
  const messages = [
    message('m-1', 'assistant', [
      { type: 'text', text: 'A parser plan:' },
      { type: 'tool', toolId: 'k-1', name: 'ExitPlanMode', input: { plan: '# Parser\n1. Split the parser' }, status: 'done' } as never
    ])
  ];
  expect(findHits(messages, 'parser').map((hit) => hit.nth)).toEqual([0, 1, 2]);
  // Each hit names the part that holds it: what opens the right row of a message cut in several.
  expect(findHits(messages, 'parser').map((hit) => hit.part)).toEqual([0, 1, 1]);
});

test('a hidden goal marker is not a match', () => {
  const messages = [message('m-1', 'assistant', [{ type: 'text', text: 'Done.\n[BOITE_GOAL_COMPLETE]\n' }])];
  expect(findHits(messages, 'goal')).toEqual([]);
});

test('a folded command does not add an invisible hit before its result', () => {
  const messages = [message('proof', 'assistant', [{ type: 'text', proof: true, text: '```\necho ok\nok\n```\n\nWindows pending.' }])];
  expect(findHits(messages, 'ok')).toEqual([{ messageId: 'proof', nth: 0, part: 0, at: 0 }]);
  expect(findHits(messages, 'Windows')).toHaveLength(1);
});

test('the drawn ranges follow reading order across elements, one per occurrence', () => {
  const root = document.createElement('div');
  root.innerHTML = '<p>aa <b>AA</b></p><p>xaax</p>';
  const ranges = findRanges(root, 'aa');
  expect(ranges.map((range) => range.toString())).toEqual(['aa', 'AA', 'aa']);
  expect(ranges[1]!.startContainer.parentElement?.tagName).toBe('B');
  expect(findRanges(root, '')).toEqual([]);
});

test('a council card is searched by its title, as the page draws it', () => {
  const messages = [message('m-1', 'assistant', [{ type: 'text', text: 'Asked.' }, { type: 'council', councilId: 'cnl_1', topic: 'Review the idempotency plan' }])];
  expect(findHits(messages, 'idempotency')).toEqual([{ messageId: 'm-1', nth: 0, part: 1, at: 'Council · Review the '.length }]);
});

test('a settled answer is searched as drawn: its choices fence leaves the text and its note reads after it', () => {
  const text = '```decisions\nKept the CSV export | Drop CSV\n```\n\nExport streams rows.';
  const answer = message('m-1', 'assistant', [{ type: 'text', text }]);
  const hits = (query: string) => findHits([answer], query);
  // Offsets are those of the text the rows cut, so a hit opens the row that draws it.
  const shown = shownText(answer, answer.parts[0] as Extract<Message['parts'][number], { type: 'text' }>);
  expect(hits('streams')).toEqual([{ messageId: 'm-1', nth: 0, part: 0, at: shown.indexOf('streams') }]);
  // The fence's own syntax is nowhere on the page, and the note's words are, after the answer.
  expect(hits('```')).toEqual([]);
  expect(hits('drop csv').map(hit => [hit.part, hit.at])).toEqual([[1, "1 choice you didn't ask for\nKept the CSV export\n".length]]);
  // Its excerpt is its own, even when the message ends on a command's proof.
  const proved = message('m-2', 'assistant', [{ type: 'text', text }, { type: 'text', proof: true, text: '```\nbun test\n3 passed\n```' }]);
  const [hit] = findHits([proved], 'drop csv');
  expect(findExcerpt(proved, hit!, 'drop csv').match).toBe('Drop CSV');
});

test('the header a cut table draws again is not a match of its own', () => {
  const root = document.createElement('div');
  root.innerHTML = '<div class="headed"><div class="paragraph"><table><thead><tr><th>total</th></tr></thead><tbody><tr><td>total 1</td></tr></tbody></table></div><div class="paragraph"><table><thead><tr><th>total</th></tr></thead></table></div></div>';
  expect(findRanges(root, 'total').map(range => range.startContainer.parentElement!.tagName)).toEqual(['TD', 'TH']);
});
