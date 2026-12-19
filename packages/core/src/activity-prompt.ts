import type { ActivityTurn } from '@boite/contracts';

const COMPLETE = 'end your answer with [BOITE_GOAL_COMPLETE] alone on its own line, outside code blocks';
const BLOCKED = 'If blocked or waiting for user input, explain what is missing and end with [BOITE_GOAL_BLOCKED] alone on its own line, outside code blocks.';
const WAIT = 'If you wait on subagents or a workflow you started, end your turn: Boite holds the goal until their results come back.';
const TASKS = 'Task tracking is optional. Use it only when steps help you and the user. If useful, use your native planning tool (Codex: update_plan; Claude: TodoWrite or TaskCreate/TaskUpdate) and update its statuses as you verify results. Boite displays those task updates in this thread. The Boite goal already exists; do not create a second goal or use legacy Boite todo tools.';

/**
 * A loop's turn as the user types the command, its cadence `5m` or `3x` kept, so it reads and comes back from
 * `/undo` as a command that runs. Only one, as the command takes one: an interval, else a count.
 */
export function loopCommand(loop: { prompt: string; intervalMs: number; maxIterations?: number | null }): string {
  const ms = loop.intervalMs;
  const cadence = ms > 0 ? ms % 3_600_000 === 0 ? `${ms / 3_600_000}h` : ms % 60_000 === 0 ? `${ms / 60_000}m` : `${ms / 1000}s`
    : loop.maxIterations ? `${loop.maxIterations}x` : null;
  return cadence ? `/loop ${cadence} ${loop.prompt}` : `/loop ${loop.prompt}`;
}

/**
 * Instructions for automated turns stay out of the journal's user message. A
 * turn an older version stored as `/goal2` or `/goal-reviewed` reads as its objective.
 */
export function activityPrompt(kind: ActivityTurn['kind'], text: string, iteration: number): string {
  const objective = text.replace(kind === 'loop' ? /^\/loop\s+(?:(?:\d+(?:\.\d+)?[smh]|\d+x)\s+)?/ : /^\/(?:goal-reviewed|goal2?|loop)\s*/, '');
  if (kind === 'loop') return `Iteration ${iteration}. Execute the following task once for this iteration. Boite owns the repetition and stopping count; do not start another loop or repeat the task yourself. Report the result of this iteration.\n${objective}`;
  return `Work toward this goal: ${objective}\nContinue until the objective is achieved. When you have verified completion, ${COMPLETE}. ${BLOCKED} ${WAIT}\n${TASKS}`;
}

export function activityResult(text: string): string {
  return text.replace(/^\s*\[BOITE_GOAL_(?:COMPLETE|BLOCKED)\]\s*$/gm, '').trim();
}
