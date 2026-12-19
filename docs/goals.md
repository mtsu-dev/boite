# Goals

Use a goal when a single reply may not finish the task. For example, send
`/goal Fix the failing tests and run the suite again`. The agent keeps
working across turns until it reports the objective complete or needs you.

## Start a goal

1. Type the command and your objective in the message box, or pick it in the
   slash menu.
2. Send it. A bar above the box shows the goal, its state and its progress.
3. Use Pause, Resume, Remove or Mark complete on that bar when you need to.
   Remove pauses the goal and shows Undo for a few seconds (Ctrl+Z works too);
   Undo brings it back as it was, running again if it ran.

When the agent stops on a blocker, the bar reads Waiting for your answer, and
your next message resumes the goal. Goals work with every agent.

When the agent ends a turn while subagents or a workflow it started still run,
the goal waits for them: the next turn comes after their results, not one
turn after another that only says they still run.

After 20 turns in a row that end without the agent claiming it is done or
stopping on a blocker, the goal pauses itself and its bar says so. Resume gives
it 20 more turns.

## Going further

- [Context](context.md): queued messages and loops.
- [Subagents](subagents.md): delegation profiles.
- [Goal and loop behavior](internals/context.md#pending-prompts-goals-and-loops).
