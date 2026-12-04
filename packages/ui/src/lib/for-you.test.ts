import { expect, test } from 'vitest';
import type { PermissionRequest, QuestionRequest } from '@boite/contracts';
import { forYou, forYouCount } from './for-you';

const question = (id: string, threadId: string, createdAt: number, extra: Partial<QuestionRequest> = {}) =>
  ({ id, threadId, turnId: 'turn', text: `Question ${id}?`, options: [], allowText: true, multiple: false, createdAt, ...extra }) as QuestionRequest;
const permission = (id: string, threadId: string, createdAt: number) =>
  ({ id, threadId, turnId: 'turn', toolName: 'Bash', input: { command: 'bun test' }, description: null, createdAt }) as PermissionRequest;

test('For you counts every question, permission and card of every machine once, newest first', () => {
  const laptop = { id: 'laptop', store: {
    pendingQuestions: [question('q1', 'nova', 10), question('card', 'nova', 30, { setting: { kind: 'setting' } as never }), question('q1', 'nova', 10)],
    pendingPermissions: [permission('p1', 'thread-a', 20)],
  } };
  // The same request id on another machine is another request.
  const server = { id: 'server', store: { pendingQuestions: [question('q1', 'firebat', 40)], pendingPermissions: [] } };

  const items = forYou([laptop, server]);
  expect(items.map(item => [item.machine.id, item.requestId, item.kind])).toEqual([
    ['server', 'q1', 'question'],
    ['laptop', 'card', 'card'],
    ['laptop', 'p1', 'permission'],
    ['laptop', 'q1', 'question'],
  ]);
  expect(new Set(items.map(item => item.key)).size).toBe(4);
  expect(items.find(item => item.requestId === 'p1')?.text).toBe('Bash: bun test');
  expect(items.at(-1)?.threadId).toBe('nova');
  expect(forYouCount([laptop, server])).toBe(4);
});

test('For you is empty when nothing waits, and a mochi setting or team card counts as a card', () => {
  expect(forYouCount([{ id: 'laptop', store: { pendingQuestions: [], pendingPermissions: [] } }])).toBe(0);
  const cards = forYou([{ id: 'laptop', store: {
    pendingQuestions: [question('a', 't', 1, { agentSetting: {} as never }), question('b', 't', 2, { team: {} as never })],
    pendingPermissions: [],
  } }]);
  expect(cards.map(item => item.kind)).toEqual(['card', 'card']);
});
