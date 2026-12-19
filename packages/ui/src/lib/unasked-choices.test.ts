import { expect, test } from 'vitest';
import type { Message } from '@boite/contracts';
import { copiedText } from './decisions-fence';
import { MAX_CHOICES, messageChoices, splitChoices } from './unasked-choices';
import { hasTurnAnswer, turnAnswer } from './message-display';
import { shownText } from './timeline-rows';

test('a closed top-level decisions fence leaves the text with its rows, wherever it stands, one gap kept between paragraphs', () => {
  expect(splitChoices('Done.\n\n```decisions\n* Kept A | Drop A\nRead B as C\n```\n')).toEqual({
    text: 'Done.',
    choices: [{ chosen: 'Kept A', other: 'Drop A' }, { chosen: 'Read B as C' }]
  });
  expect(splitChoices('First.\n\n~~~ Decisions\nX \\| Y | Z\n~~~\n\nSecond.').text).toBe('First.\n\nSecond.');
  expect(splitChoices('First.\n\n~~~ Decisions\nX \\| Y | Z\n~~~\n\nSecond.').choices).toEqual([{ chosen: 'X | Y', other: 'Z' }]);
  // Open or quoted in another block: the text stays whole.
  for (const text of ['A\n\n```decisions\nX | Y', '````md\n```decisions\nX | Y\n```\n````', 'No fence here.']) {
    expect(splitChoices(text)).toEqual({ text, choices: [] });
  }
  // Closed but empty or out of the grammar: it leaves the text and draws nothing; a line that fits keeps its row.
  expect(splitChoices('Done.\n\n```decisions\n```')).toEqual({ text: 'Done.', choices: [] });
  expect(splitChoices('Done.\n\n```decisions\nX | Y | Z\n | Y\nKept A | Drop A\n```')).toEqual({ text: 'Done.', choices: [{ chosen: 'Kept A', other: 'Drop A' }] });
});

test('only a settled answer loses its fence to the note: a part being written keeps it, so the stream only ever grows', () => {
  const part = { type: 'text' as const, text: 'Done.\n\n```decisions\nKept A | Drop A\n```' };
  const message: Message = { id: 'm', threadId: 't', turnId: 'u', role: 'assistant', state: 'streaming', createdAt: 0, parts: [part] };
  expect(shownText(message, part)).toBe(part.text);
  expect(messageChoices(message)).toEqual([]);
  message.state = 'complete';
  expect(shownText(message, part)).toBe('Done.');
  expect(messageChoices(message)).toEqual([{ chosen: 'Kept A', other: 'Drop A' }]);
  // A user's own prompt is never read for choices.
  expect(messageChoices({ ...message, role: 'user' })).toEqual([]);
});

test('a note lists three choices at most, however many the fences hold, and a copy of the answer leaves them out', () => {
  const message: Message = { id: 'm', threadId: 't', turnId: 'u', role: 'assistant', state: 'complete', createdAt: 0, parts: [
    { type: 'text', text: 'Done.\n\n```decisions\nA | a\nB | b\n```' },
    { type: 'text', text: '```decisions\nC | c\nD | d\n```' }
  ] };
  expect(messageChoices(message).map(choice => choice.chosen)).toEqual(['A', 'B', 'C']);
  expect(MAX_CHOICES).toBe(3);
  // The copy takes what the page shows: the words, not the fences that became the note.
  expect(turnAnswer([message], 'u', copiedText)).toBe('Done.');
  expect(hasTurnAnswer([{ ...message, parts: [message.parts[1]!] }], 'u', copiedText)).toBe(false);
});
