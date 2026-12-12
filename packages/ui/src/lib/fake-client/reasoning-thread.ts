import type { Message, Thread } from '@boite/contracts';
import { T0 } from './shared';

/**
 * A finished turn whose first reasoning step is long enough for a page to
 * send it as a preview (`compactThinking`), the second short enough to come
 * whole. `?fake=1&reasoning=1` seeds it for `tests/e2e/reasoning-preview.test.ts`.
 */
export function reasoningThread(): Thread {
  const at = T0 + 1_500_000;
  const turnId = 'turn-reasoning-1';
  const long = [
    '**Reading the exporter**',
    '',
    'The Markdown export joins the messages with a blank line between each, then writes the buffer once. If the last message ends without a newline, the join leaves nothing after it, and the writer trims the trailing run of whitespace before it flushes.',
    '',
    'That trim was added for HTML, where a final newline adds an empty paragraph. Markdown shares the same writer, so a code block at the very end loses its closing fence line when the fence has no newline after it.',
    '',
    '**Checking the fence**',
    '',
    'A test with a code block as the last part should reproduce it: export, then parse the result and count the fences. An odd count means the closing one is gone.'
  ].join('\n');
  const messages: Message[] = [
    { id: 'm-reasoning-1', threadId: 't-reasoning', turnId, role: 'user', parts: [{ type: 'text', text: 'Why does the exported file lose its last line?' }], state: 'complete', createdAt: at },
    {
      id: 'm-reasoning-2', threadId: 't-reasoning', turnId, role: 'assistant', state: 'complete', createdAt: at + 2_000,
      parts: [
        { type: 'thinking', text: long, startedAt: at + 1_000, finishedAt: at + 9_000 },
        { type: 'text', text: 'The writer trims trailing whitespace for HTML, and Markdown goes through the same writer, so a closing code fence with no newline after it is cut.' },
        { type: 'thinking', text: 'Only the HTML path needs the trim.', startedAt: at + 10_000, finishedAt: at + 11_000 },
        { type: 'text', text: 'Trimming only in the HTML writer keeps the fence.' }
      ]
    }
  ];
  return {
    id: 't-reasoning', projectId: 'p-boite', providerId: 'echo', accountId: 'a-echo', model: 'echo-1', effort: null, permissionMode: 'default',
    archived: false, pinned: false, title: 'Export loses its last line', titleSource: 'prompt', cwd: 'C:\\src\\boite', branch: null,
    status: 'idle', unread: false, sessionId: 'sess-reasoning', load: null, context: null,
    createdAt: at, updatedAt: at + 12_000, messagesBefore: null, commands: [],
    turns: [{ id: turnId, threadId: 't-reasoning', status: 'done', queuedAt: at, startedAt: at, finishedAt: at + 12_000, usage: null, error: null }],
    messages
  };
}
