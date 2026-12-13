# Subagents

A subagent is a child conversation that your agent starts to take one part of
a task. It works on its own and its answer comes back to the conversation that
started it. Delegation is on by default, with nothing to set up.

## Hand out work

1. Ask the agent to split the work, for example "have a second agent review
   the parser changes while you write the tests".
2. The agent starts each child itself. For each one it picks a model and a
   reasoning level, from any installed agent with a signed-in account: a Claude
   conversation can start a Codex reviewer.
3. Your chat shows one "Started N subagents" row per launch, with the
   completed, failed and stopped counts and the elapsed time. Click it to see
   each child's model, task, status and result in the right panel.
4. When a child finishes, its final answer reaches the parent on its own.
   While the parent is idle and other children still work, the answers wait
   and reach it together when the last one finishes, 5 minutes at most after
   the first.

Without a model choice, a child runs on the conversation's own agent, account,
model and reasoning level. It never inherits a fast speed tier unless the agent
asks for one. A child on another agent uses your account there: the default
signed-in one.

Every child is an ordinary Boite conversation, with its own permissions and
usage. It starts in the parent's project, folder and permission mode.

## Build on a BoiteOS machine

An agent in a regular top-level conversation with delegation and remote
communication enabled can check a Cargo build on another machine in its
group. Leave plan mode and turn on "Threads from the other machines" on
the receiving machine. It needs a sandboxed BoiteOS
project with the same name and Git HEAD. Use only trusted projects because
Cargo can run their build scripts.

```sh
boite delegate build "$(git rev-parse HEAD)" --machine Builder --request-id check-1
boite delegate build status --machine Builder --request-id check-1
```

Both commands accept `--json`. Exit 3 means the job awaits admission or
completion, 0 means success and 1 means refusal, failure or unknown outcome.
After a lost reply use `status` with the same machine and ID. Reusing the ID
only reads the result. Check an unknown outcome on the member before using a
new ID. Boite never switches machines or starts a second build automatically.

The job extracts the commit into temporary storage. It uses the root Cargo
project or, if absent, the only one directly below it. The selected tree
needs a lockfile, cached dependencies and no symlinks or submodules.
It runs `cargo build --locked --offline --jobs 2` with a 30-minute timeout,
up to two CPUs, a 4 GiB memory request and at least 16 GiB free. One linked
build runs per host. Local changes, logs and binaries stay off the link.

## Follow the children

- The Subagents tab lists the conversation's workflow runs, then its
  subagents, then the agents the provider started itself. Open it with
  "View subagents" beside Stop, from the side panel, the title's menu or
  the palette's "Show the subagents".
- Click the count above the message box to unfold the active subagents and
  running workflows. Each row shows its elapsed time, with the known model and
  reasoning level when they fit. Narrow rows hide the reasoning level first,
  then the model.
- Click a child to open its conversation. Its header reads "parent title /
  child title"; the parent's title takes you back.
- In the sidebar, the parent's row carries a chip such as "2 sub-agents at
  work".

## When a child needs you

When a child asks a question or waits on a permission, the parent reads Needs
you. The parent shows the question, "Asked by" the child's title, with its
options and an Open button. A permission is approved in the child's
conversation only, so press Open. Text you type in the parent's message box is
a message to the parent, never an answer to the child.

## Steer a child

- Ask the main agent to send the child an instruction. Claude reads it at its
  next tool call; Codex, Muse Code, pi and Grok can take it while they work.
  Other agents get it on their next turn.
- Or open the child's conversation and write to it like any thread.
- A child whose background work ended without waking it reads Interrupted.
  Press Resume on its row to ask it to check how that work ended and finish.

## Model profiles

The gear in the Subagents tab opens its settings:

| Setting | What it does |
| --- | --- |
| Let this conversation start subagents | Turn it off to stop delegation in this conversation |
| Let the agent choose the model | On by default. Off, children use this conversation's model or the suggested models |
| Suggested models | Press Add a model to give a model and reasoning level a name, such as `reviewer`. The agent sees them by that name |
| Pause subagents | Holds the team until you press Resume subagents |

Stop all, in the tab's header, pauses the team and cancels the children that
run or wait to start. Stopping or archiving the parent does the same. The agent
can lift a pause it set itself; after your Stop it can resume only once you
write to it again, and it can never lift your Pause.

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
header and on its row. Tap or focus its icon in the header to see what was
left out and what the agent could only leave out in part.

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
branch. Otherwise both stay, and the result names the branch to merge. Boite
does not merge for you. Uncommitted edits in your folder are not in the
worktree.

## Limits

- One level only: a child cannot start subagents of its own.
- A brief is limited to 12,000 characters. The parent's conversation is not
  copied into the child.
- A child's answer returns capped at 4,000 characters; the rest stays readable
  by the agent. Tool output stays in the child's conversation.
- No limit on the number of children. Each conversation runs one turn at a
  time.
- A finished child is archived as done. It comes back when you or its parent
  write to it.
- Boite replaces the subagents built into Claude Code, Codex, OpenCode and
  Grok. Muse Code keeps its own. Agents a provider starts itself appear under
  "Started by the provider"; ask the main agent to steer or stop them.
- Agents launched from a shell appear under "Started from a command". On Linux
  and macOS, one launched inside another shell can be missing.
- A paired phone can follow the children and stop them.
- A mochi has its own Allow subagents switch, in its settings. Its children
  use only the accounts its [Account access](mochis.md) allows.
- A child can run on another machine of your group only while that machine's
  Threads from the other machines switch is on.

## Going further

- [Workflows](workflows.md): checked plans of many steps over child threads.
- [Council](council.md): several models review one request.
- [Coordination](coordination.md): conversations that message each other.
- [Permissions](permissions.md) and [Models](models.md).
- Technical reference: [delegation](internals/delegation.md),
  [context modes](internals/context-modes.md).
