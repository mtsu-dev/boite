import { expect, test } from 'vitest';
import type { Message } from '@boite/contracts';
import { boiteSlashItems, RUN_ITEM, slashCompletion } from './composer-menus';
import { sentPrompts } from './composer-queue';
import { rankItems } from './palette';
import { canRun, runCommandOf, shellCommandOf, userRunOf } from './user-run';

const ran = (command: string, extra: Partial<Message> = {}): Message => ({
  id: 'm-run', threadId: 't', turnId: 'u1', role: 'system', state: 'complete', createdAt: 2,
  parts: [{ type: 'tool', toolId: 'user-m-run', name: 'Bash', input: { command }, output: 'ok\n', status: 'done', exitCode: 0, userRun: {} }],
  ...extra
});

test('only a ! that opens the text is a command, a space before it sends the text to the agent', () => {
  expect(shellCommandOf('!git status')).toBe('git status');
  expect(shellCommandOf('!  ls -la\n')).toBe('ls -la');
  expect(shellCommandOf('!')).toBe('');
  expect(shellCommandOf(' !git status')).toBeNull();
  expect(shellCommandOf('Why did !x fail?')).toBeNull();
});

test('a run is a system message with one tool part marked userRun, and an agent step is not', () => {
  const message = ran('npm test');
  expect(userRunOf(message)?.toolId).toBe('user-m-run');
  expect(runCommandOf(userRunOf(message)!)).toBe('npm test');
  const step = ran('npm test', { role: 'assistant' });
  expect(userRunOf(step)).toBeNull();
  const tool = message.parts[0]!;
  expect(userRunOf({ role: 'system', parts: [{ ...tool, userRun: undefined } as never] })).toBeNull();
});

test('ArrowUp brings a run back as it was typed, among the prompts', () => {
  const prompt: Message = { id: 'm-user', threadId: 't', turnId: 'u1', role: 'user', state: 'complete', createdAt: 1, parts: [{ type: 'text', text: 'hello' }] };
  expect(sentPrompts([prompt, ran('ls')]).map(entry => entry.text)).toEqual(['!ls', 'hello']);
});

test('the ! row shows only where the box can run, and writes the ! it reads', () => {
  expect(boiteSlashItems({}, false).some(item => item.id === RUN_ITEM)).toBe(false);
  const items = boiteSlashItems({}, false, () => null, { runs: true });
  const row = items.find(item => item.id === RUN_ITEM)!;
  expect(slashCompletion(row)).toBe('!');
  expect(rankItems('shell', items)[0]?.id).toBe(RUN_ITEM);
  const thread = { turns: [{}], archived: false } as never;
  expect(canRun({ owner: true, draft: null, openThread: thread })).toBe(true);
  expect(canRun({ owner: false, draft: null, openThread: thread })).toBe(false);
  expect(canRun({ owner: true, draft: null, openThread: { turns: [], archived: false } as never })).toBe(false);
});
