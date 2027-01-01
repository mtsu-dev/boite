# Workflows

Use a workflow for a task with dependencies. For example, let two agents
check the layout and keyboard controls at the same time, then have a third
write a report after both checks finish. Each step runs in a child
conversation.

Boite starts a step when all the steps it depends on succeed or are skipped.
Add a [checkpoint](#checkpoints) to pause dependent steps for a decision.

## Run one

1. Ask the agent for a workflow, for example "run a workflow that reviews each
   changed file of the parser, fixes what the reviews confirm, then writes a
   report".
2. The agent writes the plan and starts it. Boite checks the whole plan before
   anything starts, and refuses a bad one with the field named: a field a
   step does not know, such as a misspelled one, or more steps than the run's
   execution limit allows.
3. The run opens in the Subagents tab of the [right panel](panel.md), and the
   chat shows a Workflow card where it started, with its status, steps done out
   of the total, when it started and the elapsed time. Each run's row in the Subagents tab also
   says when it started, so runs of the same plan stay apart; hovering it shows
   the full date and the run ID.
4. When the run ends, its results come back to the conversation as one
   message.

The agent stays free to answer with subagents or plain work when that fits
better: a workflow is a tool it may reach for, not an obligation.

## What a plan can say

| A step can | Example |
| --- | --- |
| Wait for other steps | Write the report after the fixes |
| Run once per item of a list | Review each file the scan returned |
| Run only if a condition holds | Fix only when the reviews found bugs |
| Repeat a group of steps | Fix, then review, until the review approves |
| Return a fixed shape of data | A list of bugs, each with a line and a text |
| Stop at a checkpoint | Hold the fixes until the agent has read the scan |
| Run on another model or level | A Codex reviewer at high effort |
| Work in its own Git worktree | A fix on a branch of its own |
| Run on another machine of your group | A step in that machine's copy of the project |
| Run on the host of a [shared project](contacts.md#share-a-project) | A step in the host's checkout |

A step without a model runs on the conversation's agent, account, model and
reasoning level. A step on a shared project's host uses the host's model,
permissions and checkout. It counts toward the run's limit on steps running at
once, and the host applies its own limit too. The agent can add steps to a run that is still going, after
it read the first results.

## Checkpoints

A step marked as a checkpoint holds the steps after it once it ends. When the
agent started the run, it reads the checkpoint's result in a new turn and can
change a step that has not started, skip one or add new ones before it lets the
run go on. A run you started waits for you instead: a note above the graph
names the checkpoint with a Continue button, the checkpoint's card says
Waiting to continue, and its detail offers Continue too. Steps that do not depend on the checkpoint keep running, and the run
does not finish while a checkpoint holds it.

A step marked as a milestone holds nothing. Once it ends, the agent that started
the run reads its result in a new turn and can correct the steps that have not
started, while the run goes on. It suits a long job delivered in usable
versions: each version is a milestone, so a wrong direction is seen at the first
one. A step is a checkpoint or a milestone, not both.

Open a step that has not started to Skip it: it ends skipped and the steps
after it go on without it. Steps inside a loop keep their plan.

## Read the graph

![The return arrow marks a loop in round two of three](images/workflow-loop.png)

[See the loop on a phone](images/workflow-loop-phone.png).

For a run without a loop, compare the [desktop graph](images/workflow-desktop.png)
with the [phone graph](images/workflow-phone.png). The two cards in phase 3
can run together once the review finishes.

- The run draws top to bottom: one row per phase, the steps of a phase side by
  side, an arrow down from each step to the steps waiting for it.
- A card shows the step's status, model, reasoning level, context when it differs
  from full, elapsed time and reported tokens.
  A known local model requested by a waiting step is marked Requested until
  the step has its execution model.
  A step that runs once per item shows `done/total` and a segmented bar.
- A loop draws a dashed arc back to the step it starts from. It is amber while
  the loop runs, green once its condition held, red once it ran out of rounds.
  The closing step shows the round, such as `2/3`. Cards keep the reported
  tokens from earlier rounds while the next round waits. A missing measurement
  from an earlier round keeps the total partial.
- A phase with more steps than fit turns the run into a plain list of phases.
- The header totals the reported tokens. It marks a total as partial when some
  started executions still have no measurement, or unknown when none reported.
- The header's time counts only while steps work: a pause, a restart or the
  wait before a retry is left out. A step's card and its executions count
  the same way, earlier attempts and rounds included. The header also shows when the run started
  and its run ID, which tells runs of one plan apart on a phone too.
- A step that waits, or that never started because the run stopped or another
  step failed, says so on its card.

Click a step to open its detail: dependencies, condition, loop, each
execution with the task it was given and its output (its answer when the step
asked for no data shape), and Open conversation to go to its conversation. In a loop past its
first round, the detail also lists the previous round's execution and its
output. Back to the graph returns to the run.

## Pause, stop and retry

- Pause starts nothing new; steps already running finish. Resume picks up.
- Pause, Resume and Stop are named in words in the run's header. Stop asks
  first, then stops the running steps. The rest never starts and finished
  steps keep their results. The question closes by itself if the run ends
  first. Stop workflows on the line above the message box asks the same way.
- Stop subagents in the Subagents tab pauses the team, which holds the runs; a
  paused run counts as paused in the tab's header, not at work.
- A failed step blocks steps that depend on it. Independent steps and other
  items keep running. Retry starts a fresh conversation for a failed or
  stopped step with the previous error and keeps the earlier conversation's
  history. The red banner of a failed or stopped run says why in your language
  and carries a Retry button.
- Stopping or archiving the conversation stops its runs too.
- An update, a restart or a crash of Boite does not stop a run: its agents stay
  at work, and a step that was cut goes on. After you closed Boite, or when it
  stayed stopped for more than an hour (Go on by itself after an outage, in
  Settings, General, changes that), running runs pause until you or the agent
  resume them. A finished or failed run with a summary still waiting
  sends it after restart, once the conversation is free.
- The owner can pause, resume and stop from a phone. A paired phone can
  follow the run, stop it and skip a waiting step unless it is a checkpoint.
  Only the owner can skip a checkpoint or press Continue in the panel.

## Templates

A plan can be kept as a template under a name and started again later.
Templates are saved, listed and started by the agent from the command line,
not from the panel: ask the agent to save the plan, or to start a template by
name. An agent never replaces a template already saved under that name. A
save of yours under a used name replaces that template and says so.

## Limits

| Limit | Default | Maximum |
| --- | --- | --- |
| Steps in a plan | | 32 |
| A plan's name | | 80 characters |
| A step's ID: a letter, then letters, digits, `_` or `-` | | 32 characters |
| Executions in a run, items and loop rounds included | 24 | 64 |
| Rounds of a loop, the first included | 3 | 10 |
| Executions running at once | 3 | 8 |
| Unfinished runs per conversation | | 3 |
| A step's task | | 12,000 characters |
| Answer kept per execution | | 4,000 characters |

- Steps share the conversation's folder unless a step has its own worktree, so
  parallel steps need distinct files.
- Workflows run even when subagents are turned off for the conversation. Only
  a paused team holds them.
- The agent can pause, stop and retry only the runs it started. You control
  all of them.

## Going further

- [Subagents](subagents.md): children, model profiles and worktrees.
- [Council](council.md): several models review one request.
- [Panel](panel.md): the right panel and its tabs.
- See the technical reference on [workflows](internals/workflows.md).
