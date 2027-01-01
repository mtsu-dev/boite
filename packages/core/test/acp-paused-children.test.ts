// The ACP queue an interruption leaves paused, in a subagent or a workflow step.
// Apart from acp-paused-queue.test.ts for the same deadline (docs/internals/ci.md).
import { afterEach, test } from 'bun:test';
import { closeAcpCore } from './acp-fixture.ts';
import { leavesQueuePaused, LEAVES_QUEUE_PAUSED_MS } from './acp-paused-queue-fixture.ts';

afterEach(closeAcpCore);

test.each([
  ['core restart of a subagent', 'acknowledged'],
  ['core restart of a subagent followed by Stop', 'acknowledged'],
  ['core restart of a subagent followed by Stop while its team is paused', 'acknowledged'],
  ['core restart of a subagent followed by team Stop while paused', 'acknowledged'],
  ['core restart while delivering the subagent Stop result', 'acknowledged'],
  ['core restart while delivering the subagent Stop result to a paused team', 'acknowledged'],
  ['targeted subagent Stop', 'acknowledged after persistence rollback'],
  ['targeted subagent Stop before restart', 'acknowledged after persistence rollback'],
  ['targeted subagent Stop before restart', 'acknowledged with terminal persistence unavailable'],
  ['core restart of a subagent', 'acknowledged during handoff with terminal persistence unavailable'],
  ['core restart of a workflow step', 'acknowledged'],
  ['core restart of a workflow step followed by a queued goal', 'acknowledged'],
  ['core restart of a workflow step after goal admission', 'acknowledged'],
  ['core restart of a workflow step after prompt admission', 'acknowledged'],
  ['core restart of a workflow step after loop admission', 'acknowledged'],
  ['workflow step completion with a clean checkout', 'completed'],
  ['workflow step completion during checkout removal', 'completed'],
  ['workflow step completion during checkout removal followed by discard', 'completed'],
  ['core restart of a workflow step', 'acknowledged during handoff with terminal persistence unavailable'],
  ['core restart of a workflow step', 'completed with terminal persistence unavailable'],
  ['core restart of a paused workflow step', 'completed with terminal persistence unavailable'],
  ['core restart of a workflow step', 'explicit stop before acknowledgement with terminal persistence unavailable'],
] as const)('ACP leaves the queue paused after cancellation during %s (%s)', leavesQueuePaused, LEAVES_QUEUE_PAUSED_MS);
