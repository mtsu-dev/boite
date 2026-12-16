import { expect, test } from 'bun:test';
import type { TurnContext } from '../src/drivers/types.ts';
import { AcpTurn } from '../src/drivers/acp/turn.ts';
import { drawUpdate } from '../src/drivers/acp/updates.ts';

function turnFor(operation: 'compact' | undefined, quirks: string[] = []): AcpTurn {
  return new AcpTurn({
    provider: { id: 'acp-fixture', quirks }, sessionId: 'session', thread: { model: 'default', context: null },
    turn: operation ? { execution: { operation } } : {},
    context: () => {}, reportProgress: () => {},
    emit: { startMessage: () => 'message', part: () => {}, complete: () => {} },
  } as unknown as TurnContext);
}

// A message queued behind a compaction waits for that turn's status, so an
// agent that reports the failure and then ends its prompt normally must not
// read as a compaction that worked, nor one that ends it as cancelled when
// nobody asked it to stop.
test.each([
  ['a compaction the user asked for ends in error', 'compact' as const, 'end_turn' as const, 'error' as const],
  ['a failed compaction the agent then cancels on its own stays an error', 'compact' as const, 'cancelled' as const, 'error' as const],
  ['an ordinary turn whose own compaction failed still ends done', undefined, 'end_turn' as const, 'done' as const],
])('%s', async (_name, operation, stopReason, status) => {
  const turn = turnFor(operation);
  drawUpdate(turn, { sessionUpdate: 'compaction_update', compactionId: 'c1', status: 'in_progress' } as never);
  drawUpdate(turn, { sessionUpdate: 'compaction_update', compactionId: 'c1', status: 'failed', error: 'context too large' } as never);
  turn.finish({ stopReason });
  turn.settle();
  const result = await turn.done;
  expect(result.status).toBe(status);
  if (status === 'error') expect(result.error).toBe('context too large');
});

test('a failed compaction the user stopped ends stopped', async () => {
  const turn = turnFor('compact');
  drawUpdate(turn, { sessionUpdate: 'compaction_update', compactionId: 'c1', status: 'failed', error: 'context too large' } as never);
  turn.markStopped();
  turn.finish({ stopReason: 'cancelled' });
  turn.settle();
  expect((await turn.done).status).toBe('stopped');
});

test('stopping Antigravity after a failed compaction keeps the first error without drawing a late diagnostic', async () => {
  const turn = turnFor('compact', ['antigravity']);
  let answer = '';
  turn.ctx.emit.delta = (_message, _index, text) => { answer += text; };
  drawUpdate(turn, { sessionUpdate: 'compaction_update', compactionId: 'c1', status: 'failed', error: 'context too large' } as never);
  turn.markStopped();
  drawUpdate(turn, { sessionUpdate: 'agent_message_chunk', content: { type: 'text', text: 'Agent execution error: Error 503, Message: Backend busy, Status: UNAVAILABLE' } });
  turn.finish({ stopReason: 'end_turn' });
  turn.settle();
  expect(await turn.done).toMatchObject({ status: 'error', error: 'context too large' });
  expect(answer).toBe('');
});
