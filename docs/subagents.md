# Subagents

Ask your agent to hand part of a task to a subagent. Each subagent works in a
child conversation and returns its answer to the parent. Delegation starts
enabled. For steps that depend on each other, use a [workflow](workflows.md).

## Hand out work

1. Ask the agent to split the work, for example "have a second agent review
   the parser changes while you write the tests".
2. The agent starts each child itself. For each one it picks a model and a
   reasoning level, from any installed agent with a signed-in account: a Claude
   conversation can start a Codex reviewer.
3. Your chat shows one "Started N subagents" row per launch, with the
   completed, failed and stopped counts and the elapsed time. Click it to
   unfold one row per child with its model, reasoning level, status and time.
   The right panel shows each child's result too.
4. When a child finishes, its final answer reaches the parent on its own.
   While the parent is idle and other children still work, the answers wait
   and reach it together when the last one finishes, 5 minutes at most after
   the first.

Without a model choice, a child runs on the conversation's own agent, account,
model and reasoning level. It never inherits a fast speed tier unless the agent
asks for one. A child on another agent uses your account there: the default
signed-in one.

Every child is an ordinary Boite conversation, with its own permissions and
usage. It inherits the parent's permission mode. A personal mochi's children
start in its own folder unless it names an active project. On another machine,
the mochi must name the project and that machine must allow both mochis and
new conversations from the group.

## Follow the children

![Two completed reviews in the Subagents tab beside their parent conversation](images/subagents.png)

- The Subagents tab lists the conversation's workflow runs, then its
  subagents, then the agents the provider started itself. Its header counts
  them as at work, done, failed and stopped: a stopped or failed child is
  never counted as done. Open it with
  "View subagents" beside Stop, from the side panel, the title's menu or
  the palette's "Show the subagents". Before anything was handed out, it says
  that the agent can start subagents or run a [workflow](workflows.md) when
  asked to split the work. A [council](council.md)'s members are
  not listed there: with no subagent, the tab says they answer in the salon
  and its Open the salon button opens the newest council's salon.
- From six entries on, Filter by title at the top of the tab keeps the
  subagents and runs whose title holds the words you type.
- Click the count above the message box, or the name of the only one at work,
  to unfold the active subagents and running workflows over it; click it again
  to fold them. A workflow's steps count, one by one. Each row shows its
  elapsed time, with the known model and reasoning level when they fit, and an
  orange dot on a child that waits on you. Narrow rows hide the reasoning level
  first, then the model. A long list scrolls.
- A child watching a pull request stays in the count while checks run or
  the pull request waits in the merge queue. Once both finish, the child
  leaves the count even if it still listens for new reviews. For a child on
  another machine, update both machines so the parent can follow these waits.
- Click a child to open its conversation. Its header reads "parent title /
  child title"; the parent's title takes you back. On a phone the parent's
  title is the line under the child's, and the back arrow returns to it.
- In the sidebar, the parent's row carries a chip such as "2 sub-agents at
  work".

## When a child needs you

When a child asks a question or waits on a permission, the parent reads Needs
you. The parent shows the question, "Asked by" the child's title, with its
options and an Open button. A permission shows the same way above the
parent's message box: press Deny or Allow once right there, or Open to read
the child's conversation first. Text you type in the parent's message box is
a message to the parent, never an answer to the child.

A question closes when its child ends. A suggested setting stays until you
change the setting or press Refuse, and the child stays in the list until then.
If the child has ended, your answer starts no new work: the setting changes or
stays, and neither the child nor the parent gets a message.

## Steer a child

- Ask the main agent to send the child an instruction. Claude reads it at its
  next tool call; Codex, Muse Code, pi and Grok can take it while they work.
  Other agents get it on their next turn.
- Or open the child's conversation and write to it like any other.
- A child whose background work ended without waking it reads Interrupted.
  Press Resume on its row to ask it to check how that work ended and finish.

## Model profiles

The gear in the Subagents tab opens its settings above the list, which stays
in view:

| Setting | What it does |
| --- | --- |
| Let this conversation start subagents | Turn it off to stop delegation in this conversation |
| Let the agent choose the model | On by default. Off, children use this conversation's model or the suggested models |
| Suggested models | Press Add a model to give a model and reasoning level a name, such as `reviewer`. The agent sees them by that name |
| Pause subagents | Stops the children at work and holds the team. Resume subagents lifts the pause and continues the children that stopped or failed |

Stop subagents, in the tab's header as on the line over the message box, pauses
the team and cancels the children that run or wait to start. Stopping or
archiving the parent does the same. The agent can lift a pause it set itself;
after your Stop it can resume only once you write to it again, and it can never
lift your Pause.

While the team is paused, the conversation's header shows Paused; click it to
open the Subagents tab and resume.

## Context modes

A child can start without part of your setup, for a small chore or a review
that must not know your house rules. Ask the agent for the mode you want.

| Mode | What the child gets |
| --- | --- |
| Full (default) | Everything: instruction files such as `AGENTS.md`, Boite and brain guides, MCP servers, hooks, every tool |
| Light | No instruction files, guides or MCP servers. Your hooks still run. Only the file and shell tools |
| Neutral | None of your instruction files, guides, MCP servers or hooks. Every tool |

A child can also get rules of its own, up to 4,000 characters, that come
before anything else it is told. A child with a mode shows a badge in its
header and on its row. Tap, click or focus the badge in the header to see what
was left out and what the agent could only leave out in part.

Claude leaves out everything a mode asks. OpenCode keeps your `AGENTS.md`
files and the instructions its config names. pi keeps your
`SYSTEM.md` and any extension its launch arguments name. Codex keeps your
global `AGENTS.md` and, in Light, keeps its shell and file tools but drops its
optional ones such as web search and image generation. OpenCode 2 keeps every
tool. Antigravity keeps its workspace rules, its hooks and its own MCP servers,
and in Light keeps only its file and shell tools. Asking an agent to leave out
something it cannot is refused, naming what it keeps.

## Their own worktree

Children share the parent's folder by default, so tell the agent which files
each one owns. A child can instead get its own Git worktree on a new branch.
When it ends with no commit and no change, Boite removes the worktree and its
branch. Otherwise the result names the branch to merge; Boite does not merge
for you. Once the child is done and its result is back, Boite deletes the
worktree folder unless it holds uncommitted changes. The branch keeps the
commits, and goes too only when they are on another branch or in a merged
pull request ([conversations](conversations.md#worktrees)). Uncommitted edits in your folder are not in the
worktree.

## Limits

- One level only: a child cannot start subagents of its own.
- A brief is limited to 12,000 characters. The parent's conversation is not
  copied into the child.
- A child is asked to lead with the result and anything unfinished or
  unchecked. The parent receives up to 4,000 characters and can read the
  rest. Tool output stays in the child's conversation.
- No limit on the number of children. Each conversation runs one turn at a
  time.
- A finished child is archived as done. It comes back when you or its parent
  write to it.
- Boite replaces the subagents built into Claude Code, Codex, OpenCode and
  Grok. Muse Code keeps its own. Agents a provider starts itself appear under
  "Started by the provider"; ask the main agent to steer or stop them.
- Agents launched from a shell appear under "Started from a command". On Linux
  and macOS, one launched inside another shell can be missing.
- A paired phone can follow the children and stop them. Resume subagents
  stays on the computer running Boite: once stopped, the phone's Subagents
  panel says so.
- A mochi has its own Allow subagents switch, in its settings. Its children
  use only the accounts its [Account access](mochis.md) allows.
- A child can run on another machine of your group only while that machine's
  Conversations from other machines switch is on. A mochi's child also needs
  Mochis from other machines on there. With a switch off, its parent can stop
  the child but no longer send it instructions.

## Going further

- [Workflows](workflows.md): checked plans of many steps over child conversations.
- [Council](council.md): several models review one request.
- [Coordination](coordination.md): conversations that message each other.
- [Permissions](permissions.md) and [Models](models.md).
- See the technical reference on [delegation](internals/delegation.md),
  [context modes](internals/context-modes.md).
