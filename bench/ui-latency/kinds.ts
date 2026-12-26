import type { MessagePart, Thread } from '../../packages/contracts/src/index.ts';

/** A conversation with one message of each kind, every one of them drawn. */
export const KINDS = 'latency-kinds';

type Tool = Extract<MessagePart, { type: 'tool' }>;
const text = (value: string): MessagePart => ({ type: 'text', text: value });
const call = (at: number): Tool => ({
  type: 'tool', toolId: `kinds-tool-${at}`, name: 'Bash', input: { command: `rg row packages/ui/src/lib --glob "*.ts" # ${at}` },
  output: 'packages/ui/src/lib/rows.ts\n', status: 'done', exitCode: 0, startedAt: Date.now() - 90_000, finishedAt: Date.now() - 87_000,
});
const PROSE = 'The list keeps **every row** in its place, as `lib/rows.ts` says.\n\n- One row a message\n- One gap between two rows\n\nNothing else moves while the reader scrolls back.';

/** The parts of each kind. Of a turn the last message alone carries the summary. */
const ANSWERS: Array<[kind: string, parts: MessagePart[]]> = [
  ['prose', [text(PROSE)]],
  ['call', [call(0)]],
  ['calls', [1, 2, 3, 4, 5].map(call)],
  ['prose and summary', [text(PROSE)]],
];

export function seedKinds(threads: Map<string, Thread>, sample: Thread): void {
  const turnId = `turn-${KINDS}`, at = Date.now() - 100_000;
  const message = { threadId: KINDS, turnId, state: 'complete' as const };
  threads.set(KINDS, {
    ...sample, id: KINDS, title: 'Latency kinds', pinned: true, sessionId: 'latency-kinds-session', updatedAt: at,
    turns: [{ id: turnId, threadId: KINDS, status: 'done', queuedAt: at, startedAt: at, finishedAt: at + 42_000, error: null,
      usage: { inputTokens: 1840, outputTokens: 520, cacheReadTokens: 12_400, cacheWriteTokens: 900, costUsdEquivalent: 0.041 } }],
    messages: [
      { ...message, id: 'prompt', role: 'user', parts: [text('Which rows move when a message is measured?')], createdAt: at },
      ...ANSWERS.map(([id, parts], index) => ({ ...message, id, role: 'assistant' as const, parts, createdAt: at + 1000 * (index + 1) })),
    ],
  });
}
