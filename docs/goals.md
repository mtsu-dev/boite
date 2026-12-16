# Goals and the project board

Use a goal when a single reply may not finish the task. For example, send
`/goal-reviewed Fix the failing tests and run the suite again`. The agent can
keep working across turns. A separate reviewer checks the result before the
goal counts as complete.

## Start a goal

| Command | What it does |
| --- | --- |
| `/goal <objective>` | Keep working toward an objective, until the agent says it is done |
| `/goal-reviewed <objective>` | Work toward an objective until a fresh reviewer passes it. Its old name, `/goal2`, still works |

1. Type the command and your objective in the message box, or pick it in the
   slash menu.
2. Send it. A bar above the box shows the goal, its state and its progress.
3. Use Pause, Resume, Remove or Mark complete on that bar when you need to.
   Remove pauses the goal and shows Undo for a few seconds (Ctrl+Z works too);
   Undo brings it back as it was, running again if it ran.

When the agent stops on a blocker, the bar reads Waiting for your answer, and
your next message resumes the goal. Goals work with every agent. `/goal-reviewed`
starts only in a top-level conversation, not in a subagent's.

When the agent ends a turn while subagents or a workflow it started still run,
the goal waits for them: the next turn comes after their results, not one
turn after another that only says they still run.

After 20 turns in a row that end without the agent claiming it is done or
stopping on a blocker, the goal pauses itself and its bar says so. Resume gives
it 20 more turns.

## How a reviewed goal is checked

1. When the agent claims it is done, Boite starts a reviewer in a new
   conversation, in the same folder and permission mode, without the agent's
   history.
2. The reviewer inspects the changes, runs the checks, edits nothing and gives
   a verdict: Pass, Partial or Fail. A review that ends without one counts
   as No verdict.
3. Pass completes the goal. Any other verdict sends the findings back to the
   agent, which keeps working.
4. After five reviews without a pass, the goal stops and waits for your reply.
   Each reply allows one more round.

The bar reads Reviewed goal, shows Reviewing during a review and draws one dot
per verdict. A dot opens that reviewer's conversation. The reviewer runs on
your delegation profile named `reviewer` if you have one, else on the
conversation's own model. A profile on another agent gives a cross-agent
review, for example Codex judging a Claude goal.

## The checklist

A reviewed goal also keeps a Checklist of what you asked for, so the agent
works on your requests rather than on its own plan.

- It is written from your objective, one short item per request.
- Each later message you send adds, drops or changes items. A dropped item
  stays, struck through, under a line such as "1 dropped".
- After each turn, the items the turn did are ticked. An item the turn never
  touched stays open, whatever the agent claims.
- A claim with open items goes back to the agent before any review. After two
  tries, the final review decides.

The bar shows the next open item and a count such as 3/5 done. On the desktop
it opens the side panel's Goal and todos tab; on a paired device the list unfolds in
the bar. Press an item to see what you wrote.

Settings, General, Agent replies, Checklist model picks the model, and its
effort when the model offers levels. Automatic picks Opus at medium or Sol at
high, the conversation's own agent first, and falls back to the
conversation's own model; with neither model here, the menu says so under
Automatic. Only the owner sees this setting.

## Automatic goals

A long prompt starts a reviewed goal on itself, with its checklist and a card
on the project board. The agent may also start one when your prompt lists
several requests. Remove the goal from the bar to drop it.

Automatic goals are available in Nightly and Dev builds and are off by
default. The owner can turn them on for a machine in Settings, Experiments.
Prompt length, under the switch, sets the threshold. It defaults to 1500
characters. You can still view and remove an existing automatic goal in a
Release build.

## The project board

Use the board to track several tasks in one project. After a review passes,
move the card from In review to Done to confirm the result.

![Project board below the conversation with a card awaiting confirmation](images/board.png)

The board lists a project's cards in four columns: To do, In progress, In
review and Done. Every conversation of the project shows the same board.

1. Open the panel menu in the conversation header and choose Project board, below
   the divider, on a desktop or a phone. Ctrl+J also opens the drawer under the chat
   on Project board or Terminal, whichever you used last. Left and Right
   switch between those two tabs.
2. Press Add a card and write what needs doing.
3. Move the card to In progress. For local cards, check the models that will
   do the work and review it. Both use your quota. Confirm to start work.
   On a shared board, Boite starts work as soon as it reserves the card for
   you, without asking for confirmation.
   The new conversation uses the card's text as a `/goal-reviewed` objective and the
   agent, model and mode of the conversation you opened the board from.
4. When the review passes, the card moves to In review and waits for you.
5. Move it to Done to confirm it.

- On a desktop, drag cards between columns. Every card also has a menu with
  Move to and Remove the card, and Open its conversation once the card has a
  conversation.
- Remove the card shows Undo for a few seconds (Ctrl+Z works too): Undo puts
  the card back as it was, with its column and conversation.
- On a phone, or when the board is too narrow for four columns, it shows one
  column per screen: swipe between them, or tap a dot under the board.
  Open its conversation closes the board there, so the conversation gets the
  screen.
- Moving a local card back to To do unlinks its conversation. If the agent
  is still working, choose whether to stop it or let it continue separately.
  On a shared board, Boite must stop the work before it releases the card.
- A card that reads Goal not running has lost its goal. Start its goal, in its
  menu, starts it again. If the conversation already has another goal,
  open the conversation to review it. Starting from the card keeps that
  goal intact, even when it is paused.
- A card that reads Goal paused or Goal complete stays in In progress: its
  goal was paused, or marked complete by hand, in its conversation. Resume it
  there, or move the card yourself.
- Only you confirm or remove a card. An agent can only claim one.

## Limits

- The reviewer runs the checks itself and spends tokens doing so.
- There is no token budget: the five-review stop bounds a goal.
- The checklist adds one short pass per message you send and per finished
  turn.

## Going further

- [Context](context.md): queued messages and loops.
- [Subagents](subagents.md): delegation profiles.
- [Terminal](terminal.md): the other tab of the drawer.
- See the technical reference on [goals](internals/goals.md),
  [board](internals/board.md).
