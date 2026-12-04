import { expect, test } from 'bun:test';
import type { TurnContext } from '../src/drivers/types.ts';
import { AcpTurn } from '../src/drivers/acp/turn.ts';
import { drawUpdate } from '../src/drivers/acp/updates.ts';

function turnFor(operation: 'compact' | undefined): AcpTurn {
  return new AcpTurn({
    provider: { id: 'acp-fixture' }, sessionId: 'session', thread: { model: 'default', context: null },
    turn: operation ? { execution: { operation } } : {},
    context: () => {}, reportProgress: () => {},
    emit: { startMessage: () => 'message', part: () => {}, complete: () => {} },
  } as unknown as TurnContext);
}

// A message queued behind a compaction waits for that turn's status, so an
// agent that reports the failure and then ends its prompt normally must not
// read as a compaction that worked.
test.each([
  ['a compaction the user asked for ends in error', 'compact' as const, 'error' as const],
  ['an ordinary turn whose own compaction failed still ends done', undefined, 'done' as const],
])('%s', async (_name, operation, status) => {
  const turn = turnFor(operation);
  drawUpdate(turn, { sessionUpdate: 'compaction_update', compactionId: 'c1', status: 'in_progress' } as never);
  drawUpdate(turn, { sessionUpdate: 'compaction_update', compactionId: 'c1', status: 'failed', error: 'context too large' } as never);
  turn.finish({ stopReason: 'end_turn' });
  turn.settle();
  const result = await turn.done;
  expect(result.status).toBe(status);
  if (status === 'error') expect(result.error).toBe('context too large');
});
