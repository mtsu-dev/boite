# Workflows

A workflow is a JSON plan of steps that the core runs for a conversation. Each
step is a child agent on the conversation's own harness, account, model and
effort, on a model and reasoning level the step names, or on a
[delegation](delegation.md) profile. A step starts once
every step it depends on has ended. When the run
ends, its results come back to the conversation as one message. No model sits
in the middle deciding what runs next, so the plan behaves the same whichever
provider wrote it or runs its steps.

The main agent writes a plan and runs it with `boite workflow run`, and keeps
one as a template with `boite workflow save`. Nothing has to
be enabled or configured first: a plan whose steps name no profile runs in any
conversation, on the model already chosen there.

A plan is a template the agent may reach for, not an obligation. When a request
mentions a workflow, every driver receives the runner commands and is asked to
give the run ID of a run it starts. A conversation with an enabled team receives
them on every turn, beside its profiles. The agent stays free to answer with
native subagents or plain work when that fits better.

## A plan

```json
{
  "name": "Review the parser",
  "limits": { "maxConcurrent": 3, "maxSteps": 24 },
  "steps": [
    { "id": "scan",
      "task": "List the source files of src/parser that changed this week.",
      "output": { "files": ["string"] } },
    { "id": "review", "forEach": "scan.files",
      "task": "Review {{item}} for malformed-input bugs. Do not edit files.",
      "output": { "bugs": [{ "line": "number", "text": "string" }] } },
    { "id": "fix", "when": { "path": "review.bugs", "notEmpty": true },
      "task": "Fix confirmed bugs and report the checks run: {{review.bugs}}" },
    { "id": "report", "after": ["fix"],
      "task": "Summarize what was reviewed and fixed: {{review}}" }
  ]
}
```

Every step above runs on the conversation's model. A step that should run on
another one names it, as `boite delegate spawn --model` does:
`{ "id": "review", "model": "codex/gpt-6.3-astra", "effort": "high", ... }`, or a
profile: `{ "id": "review", "profile": "reviewer", ... }`. `boite delegate
models` lists the choices. The model is matched again when the step starts. A
model missing from its provider's list then, as when an account change dropped
the list a moment before, waits while that list is read again, as a spawn does,
and the step fails only if the model is still missing.

| Field | Meaning |
| --- | --- |
| `id` | Letters, digits, `_` and `-`, starting with a letter |
| `model` | Optional. `provider/model`, a model id or a unique part of one, matched like `delegate spawn --model`. Refused when the owner turned off "Let the agent choose the model" and it is not a suggested one |
| `effort` | Optional. One of the model's reasoning levels. Left out: the parent's level on the same model, else the model's default |
| `profile` | Optional. A delegation profile id of this thread. With neither `model` nor `profile`, the step uses the conversation's model |
| `context` | Optional. A [context mode](context-modes.md): `"light"`, `"neutral"` or `{ "preset", "keep", "drop", "tools", "rules" }`. Checked against the step's provider before anything starts |
| `task` | The brief. `{{step}}`, `{{step.field}}`, `{{item}}` and `{{index}}` are filled in when the step starts |
| `after` | Steps that must end first. A step named in `forEach`, `when` or the task is added automatically |
| `forEach` | A path to a list. The step runs once per item |
| `when` | `{ "path", "equals" }`, `{ "path", "notEquals" }`, `{ "path", "in": [values] }`, `{ "path", "notEmpty": true }` or `{ "path", "empty": true }`, with a string, number, boolean or null. A false condition skips the step |
| `repeat` | Optional. `{ "from", "until", "max" }` runs the steps from `from` to this one again until `until`, a condition like `when`, holds ([loops](#loops)) |
| `checkpoint` | Optional. `true` holds the steps after this one, and the run's end, once it ended done, until the run continues ([checkpoints](#checkpoints-and-changes-on-the-way)). Not on a step a loop runs again other than its closing step |
| `output` | The JSON shape the step must return: `"string"`, `"number"`, `"boolean"`, `"any"`, `[shape]` or `{ "key": shape }` |
| `worktree` | Optional. `true` runs the step in a git worktree of its own on a new branch from the conversation's HEAD, as `delegate spawn --worktree` does ([delegation](delegation.md#children-in-their-own-worktree)). The step's `worktree` record, `boite workflow show <run-id> <step-or-execution>` and the run's summary name the branch to merge, or say it was removed with nothing in it |
| `machine` | Optional. Another machine of the group, by name or core id prefix as `delegate spawn --machine` takes it. The step runs there ([below](#steps-on-another-machine)). Not with `compute` |
| `project` | A personal mochi may name an active local project, or must name a project on a remote `machine`. Ordinary local threads stay in their project. Incompatible with `compute` |

### Steps on another machine

A step with `"machine": "pc"` runs as a subagent of the run's conversation on
that machine of the group, the way `delegate spawn --machine` starts one
([delegation](delegation.md#on-another-machine-of-the-group)): in the project
`project` names there, or the one named like this conversation's, on this
conversation's model there or the `model`, `effort` and `profile` the step
names, matched against that machine's list. With `worktree` its branch stays on
that machine; the step ends once that machine kept or removed the worktree, and
the summary names the branch as for a step here. Each attempt asks with a request id made from the run, the
execution and its attempt, so a lost answer or a restart here finds the same
subagent there instead of starting another.

The plan check refuses a machine that is not in the group with the words of
`delegate spawn --machine`. A machine whose owner keeps `groupThreads` off fails
the step at launch with that refusal, which names the setting to propose. A model
that machine lacks, or a project it does not have, fails the step at launch with
that machine's list. A brief that
passes 12,000 characters once the step's instructions wrap it fails the step.

The step settles from that machine's reports, with no polling: once its
background work ends without a wake, it asks for the final answer; an
interrupted wait fails the step rather than using its checkpoint. Once its
subagent ends a turn there, the run reads its whole answer (up to 64,000
characters, page by page from the offset each page gives, in code points), takes
the last `json` block when the step has `output`, and asks that subagent once
more on a mismatch, as for a step here. That correction is saved before it is
sent and sent again under the same request id until that machine takes it, a
restart here included; its turn settles the step once. `boite workflow
output` does not reach the run from there, so its brief asks only for the block.
Its result and questions never reach the conversation as mail, and `delegate
list` does not show it: its run does. Stop and archive stop it there once that
machine takes the stop, and a subagent whose start answer was lost stops as
soon as an answer or a report names it, a restart here included; a step that
failed on a lost answer stops it the same way. Retry starts a new subagent
there and stops the old one. A restart here leaves it at work there: once the
run resumes, the same request id finds it and its last report settles the step.
A restart there cuts its turn and reports it `restarting`: the step stays at
work, and the turn that machine resumes settles it. `instance.machine`
keeps the machine, the request id, that machine's thread id (never a local
`threadId`) and the last turn judged.

The optional `compute` field selects an explicitly offered shared-project host:
`{ sharedProjectId, host: { ownerCoreId, coreId, projectId }, profileId, baseCommit }`.
The base is a full commit ID. The host owns model, effort, permissions, context
and checkout; combining this target with `model`, `profile`, `effort`, `context`,
`worktree` or `machine` is refused.

`host.coreId` may differ from `host.ownerCoreId` when an explicitly associated
project executes on a group member. Preserve the complete tuple from the
shared directory; a public relay thread alias is not an execution host or an
owner credential. Restart and cancellation keep the captured host/job identity.

A path reads a step's structured output, or its final answer when it has none.
On a fanned-out step, `review.bugs` collects the bugs of every item into one
list. A condition on such a path holds when every item matches: `equals`
`"APPROVE"` on three reviews needs three approvals and `notEquals` is its exact
opposite. An empty list holds no `equals`, `in` or `notEmpty`, so it holds
`notEquals` and `empty`. The core checks the whole plan before anything starts: a name that is no profile,
a model that is not installed or not allowed, a level the model lacks, cycles, a path to a step that does not exist and a bad shape are refused with
the field named.

`forEach`, `when` and `extend` make a plan dynamic. `forEach` sizes a step
from an earlier step's output. `when` skips a step from one. `boite workflow
extend <run-id> <steps>` adds steps to a run that is still running or paused,
so an agent can plan the next phase after reading the first one.

### Checkpoints and changes on the way

A step with `"checkpoint": true` that ends done holds every step that depends
on it, directly or not, and the run's end: those steps stay waiting and the run
stays running, even when the checkpoint is its last step. Steps that do not
depend on it go on, and a step failing among them fails the run only once the
checkpoint is continued and the steps after it have run. In a run the agent started, the conversation then gets one
turn for the checkpoints that came to hold since its last notice
(`checkpointsNoticed` records each), after any failure notice:
the step's output or result, the steps waiting behind it, the steps still
running and the commands below. The owner's runs hold the same way and are
continued from the panel.

While it holds, the run's conversation may change the steps that have not
started:

- `boite workflow edit <run-id> <json>` (`workflows.edit`) changes one step.
  It names the step by `id` and gives only the fields to change; `null` removes
  a field, as `"when": null`. The step is checked again as `extend` checks a
  new one, cycles and missing paths included. Only a step that has not started,
  in a running or paused run and outside every loop, changes, and `repeat` is
  refused: a loop is added with `extend`.
- `boite workflow skip <run-id> <step>` (`workflows.control` `skip`) ends such
  a step skipped, its error `Skipped on request`, as a false `when` does.
- `boite workflow extend` adds steps, which may depend on the checkpoint.
- `boite workflow continue <run-id> [step]` (`workflows.control` `continue`)
  lets the steps after every checkpoint that holds start, or after the one
  named. A named checkpoint that has not ended yet may be continued ahead: it
  then never holds. A checkpoint continues once.

An agent changes only the runs it started. Paired phones and plugins may skip
ordinary waiting steps. They cannot skip or continue a checkpoint because
either action can start more work. A retried checkpoint that was not continued
holds again when it ends. `boite workflow show` marks a checkpoint that holds
with `checkpoint: waiting for boite workflow continue`.

### Loops

`repeat` closes a loop on the step that judges it:

```json
{ "id": "fix", "task": "Fix the lexer per issue 412." },
{ "id": "review", "after": ["fix"], "task": "Review the lexer diff.",
  "output": { "verdict": "string", "notes": "string" },
  "repeat": { "from": "fix",
              "until": { "path": "review.verdict", "equals": "APPROVE" },
              "max": 3 } }
```

The loop is `from`, this step and every step between them. When this step
ends and `until` does not hold, each step of the loop waits again and runs one
more round in its own conversation, so it keeps what it did and read. A
fan-out reuses a conversation when the same item occurs exactly once in
each round, even if it has moved. New items and duplicates open fresh conversations. Its
prompt says which round it is, which condition failed, and, for the steps
before the closing one, what that step answered in the last round: `fix` reads
the review's notes without naming `review`, which comes after it. `max` counts
the first round and goes from 2 to 10, 3 by default. Every round counts toward
`maxSteps`.

Once `max` rounds pass without the condition, the closing step fails with
the condition in its error and the run fails the usual way. `boite workflow
retry <run-id> <step>` on it runs one round more in fresh conversations and
passes on the last review.

The plan check refuses a loop whose `from` is not this step or one it depends
on, an `until` that reads a step outside the loop (its value would not change
between rounds), `worktree`, `machine` or `compute` on a step of the loop,
nested or overlapping loops, and a step outside the loop that reads one of its
steps other than the closing one: a step that reads the loop reads it through
the closing step, so it gets the round that held. `extend` may add a loop that starts on
a step it adds.

## Structured output on every provider

A step with `output` returns it one of two ways. The agent can run
`boite workflow output '<json>'`, which checks the shape and says what is wrong,
or it can end its answer with one fenced `json` block. The second way needs no
tool at all, so it works for any driver. On a mismatch the core persists one correction
as a waiting execution with
the error. After the preceding turn is idle, the normal runner admits that
correction under the run's current pause, stop and archive state. A pause keeps
it waiting; stop or archive prevents launch. A second invalid result fails it.
The correction retains the execution's attempt count and original start time;
it does not bypass the scheduler with a detached callback.

A turn that delivers a valid result ends the step even when the agent leaves
background work running (a watcher, a build): dependents start at once, and the
core ends that agent and its process tree so the leftover work never wakes the
finished step (`workflows/step-result.ts`). A step on another machine does the
same from that machine's report: a checkpoint whose answer holds a valid `json`
block is kept as the step's result (`machine.accepted`), and the stop goes to
that machine, which settles the subagent's worktree once that work is stopped;
the step ends on that kept result, with no second read, when its worktree there
is kept or removed. The answer is read over the network, so a turn that began
there meanwhile is not stopped for it: that turn's own answer settles the step.
Without a valid result, a turn that ends on background work is a checkpoint:
the step waits for that work, and its worktree stays in use.

The step's brief tells it where it sits in the run, that other steps share the
checkout, and that its answer is collected automatically. Steps share the
parent's working directory: give parallel steps distinct files, or set
`worktree` on a step so it works on a branch of its own and is told to commit
there. A step's result is collected once its worktree is kept or removed.

## Limits

| Limit | Default | Maximum |
| --- | --- | --- |
| Steps in a plan | | 32 |
| Plan `name` | | 80 characters |
| Step `id` (a letter, then letters, digits, `_` or `-`) | | 32 characters |
| Executions in a run, fan-out and loop rounds included (`maxSteps`) | 24 | 64 |
| Rounds of a loop (`repeat.max`), the first included | 3 | 10 |
| Executions running at once (`maxConcurrent`) | 3 | 8 |
| Unfinished runs per conversation | | 3 |
| Task after substitution | | 12,000 characters |
| Final answer kept per execution | | 4,000 characters |
| Structured output | | 16,000 characters of JSON |

`checkPlan` (`packages/contracts/src/workflow-plan.ts`) refuses a step field
outside the step schema, naming it, and a plan with more steps than its
`maxSteps`: every step runs at least once, so its last steps would fail at run
time.

`maxConcurrent` controls this run. The team adds no concurrency or turn quota.
For a plan containing shared-compute steps, the default and maximum concurrency
ceiling in this table do not apply. A positive explicit plan limit still holds,
and each host enforces its own contribution/resource settings. This permits
four host-local and five remote shared executions without changing ordinary
local plans or adding an exchange/hop limit. In a mixed plan, ordinary steps
keep the default local concurrency of three unless the plan specifies an
explicit limit. Shared steps can still start while those local slots are full;
an explicit plan limit counts both kinds together. Existing step and payload
bounds remain.

Shared executions keep `instance.compute` with their job, owning endpoint,
worker and verified Git result. A remote worker ID is never used as a local
`threadId`. The durable job identity is saved before dispatch, so reconnect or
restart before the response reattaches the same job. A host restart leaves an
interrupted job uncertain; retry first confirms its cancellation before asking
for another job. Results arrive through scoped Contacts notifications; no extra
runner or polling timer is created. Shared result shape mismatches fail the step
and require explicit retry; the local runner's automatic correction is not sent
to another owner's host.

## Failure, stop and restart

A failed step blocks the steps that depend on it. Independent steps and
the other items of a fan-out keep running. The parent hears of each failure
once, when its own conversation is idle. To read the full error, pass the
notice's failed key to `boite workflow show <run-id> <step-or-execution>`.
The run sends its failed summary after the independent work finishes.

`boite workflow retry <run-id> <step>` starts the named step's failed
executions in fresh conversations, with the same task and, for a local
worktree, the previously resolved base commit when available. For a local
retry, `boite workflow show <run-id> --json` includes the earlier conversation
IDs under `previousAttempts[].threadId`. Read one with `boite threads read <thread-id>`.
A message to an earlier attempt starts a follow-up whose answer goes to the parent.
A step that succeeds on retry can unblock
its dependents while other failures remain. Omitting the step retries every
failure. Automatic output correction and restart continuation use the
conversation that was already running.

The summary gives each step its status, error, worktree and value. A run whose
summary fits in 20,000 UTF-8 bytes, header and envelope included, gets each value
cut to an equal share of 10,000 characters. A larger one is held to those
20,000 bytes: every execution keeps its status and up to 120 bytes of its
value (less only when the floors of every text together pass the budget, all of
them shrinking alike), errors and the answers of the last steps (those no other
step reads) then grow evenly, then the other values. Each shortened text ends in `[cut]`, and the
summary's first line counts them and points to `boite workflow show`. Read a result with
`boite workflow show <run-id> <step-or-execution>`, or the whole run with
`boite workflow show <run-id> --details`. Each step's conversation keeps its
full answer.

Handing the summary back is a turn of the parent. If the team is paused before
delivery, the run keeps the reason as `deliveryError` and the panel shows it.
The summary goes again when the parent ends another turn or the owner resumes
the team.

Stop cancels every running step and marks the steps that did not start as
stopped; retry runs them again. Stopping or archiving the parent conversation
stops its runs too. A parent turn that ends in an error or is cut by the system
(a provider at capacity, an agent update) pauses nothing: its runs go on and
their summary reaches it when they end. A team that is
merely disabled holds nothing: only a paused one does. Pause launches nothing new, but
the steps already running still finish, and a paused run whose every step ended
is done.

The agents of a run live in the host, so an update, a restart or a crash of the
core cuts no step: the next core finds them. An agent that did not survive is
taken up again by itself. After Boite was closed by its owner, or was away for
more than an hour, running runs pause, marked as held by a restart, and each
interrupted execution waits on its own thread with "Interrupted by a core
restart". Resume runs it again with the same line in its prompt. At startup, the core also attempts
delivery of pending summaries for successful and failed runs. A busy parent
receives the result after its turn finishes. Admission of the summary turn and
the delivery record commit together. If the core stops before starting that
turn, the next core queues the same turn with its original prompt and ID.

A step sent back to work in its own conversation still counts for its run. When
the owner stops a step, the run fails with it; a turn started later in that
step's conversation, by the owner or a letter, takes the step back: the run
runs again, the "Not started" executions wait again, and the step's answer
feeds the steps after it as if it had never stopped. A paused run takes such a
turn too, since the turn runs either way; the pause still holds the steps after
it until the run resumes.

The pause of a team stops the steps at work, and whatever resumes the run then,
be it `boite workflow resume` or the retry of another step, has them go on in
their own conversations.

A step that finished, or one of a run that is over, keeps its result when its
parent sends it more work with `boite delegate send`: that turn answers the
parent as a subagent's does, a result letter that wakes it. A restart handoff
that cuts such a turn continues it on the next core like a subagent's.

A pause records who set it (`pausedBy`), and that decides who lifts it:

| Paused by | The agent that started the run resumes or retries it |
| --- | --- |
| The agent itself | at any time |
| A restart | at any time |
| The owner's Pause | once the owner wrote to the conversation again |
| The team's pause in Subagents > Settings | never; the run takes the team's origin |

`boite delegate resume` resumes every run a pause held that the agent may lift,
with the team. The owner resumes any of them. An agent pauses, stops, retries,
extends, edits, skips and continues only the runs it started. An agent saves new templates but never
replaces one already saved under that name. A paired phone can follow a run and
stop it; Pause is not offered there, since a phone resumes nothing.

The summary reaches the conversation once it is idle. When the run ends during
one of its turns, delivery waits for that turn to finish.

## Following a run

`boite workflow run` opens the run in the Subagents tab of the
[right panel](panel.md), which lists every run of the conversation above its
subagents.
The chat shows one card per run where it started, with the run's status, steps
done out of the total, one bar per phase and the elapsed time. Clicking it
opens the run.

A run draws its plan top to bottom, the way the panel is shaped: one row per
dependency level, the steps of a row side by side, and an arrow down from each
step to the steps waiting for it. An arrow already implied by another path is
left out. The default panel width and a phone fit two steps in a row. A row
with more steps than fit turns the run into a plain list of phases. A card
shows the step's status, its model, `done/total` and a segmented bar for a
fan-out, and its elapsed time.

A loop draws a dashed arc in the right margin, from the step that closes it
back up to the step it starts from, with an arrow into that step and a repeat
mark on the arc. The arc is amber while a step of the loop runs, green once its
condition held and red once it ran out of rounds. The closing step's card
carries the round out of `max`, as `2/3`, and the bare round once a retry went
past `max`. In the list layout, without the arc, the closing step's card says
which step the loop goes back to. A step's detail gives the loop's condition
and the round the step is in.

Clicking a step run by one subagent opens that subagent's conversation in the
chat, under a "parent / step" header. A step with several executions, or none
started yet, opens its detail: dependencies, condition, loop, each execution and its
structured output, with "Open conversation" for the execution picked. The arrow
in the run's header goes back to the list. Templates are saved, listed and started from the
CLI only.

Captures: [the graph on the desktop](../images/workflow-desktop.png) · [a step's
detail](../images/workflow-step.png) · [the graph on a phone](../images/workflow-phone.png) ·
[a loop in its second round](../images/workflow-loop.png) · [the step that closes
it](../images/workflow-loop-step.png) · [the loop on a phone](../images/workflow-loop-phone.png)

## Commands

```sh
boite workflow help                     # plan format and command help
boite workflow check <plan.json|json>   # validate and print the columns
boite workflow run <plan.json|json>     # start a run and open its panel
boite workflow list                     # run summaries, including in JSON
boite workflow show <run-id>            # execution states and thread IDs
boite workflow show <run-id> <step-or-execution>  # selected result
boite workflow show <run-id> --details  # full plan and results
boite workflow extend <run-id> <steps>
boite workflow pause|resume|stop <run-id>
boite workflow retry <run-id> [step]
boite workflow edit <run-id> <json>     # change a step that has not started
boite workflow skip <run-id> <step>     # skip a step that has not started
boite workflow continue <run-id> [step] # let the steps after a checkpoint start
boite workflow output <json>            # submit from inside a step
boite workflow templates
boite workflow save <name> <plan|run-id>
boite workflow start <template>
```

After `run`, the agent should do other work or end its turn. Results arrive as a
message; polling `show` keeps the parent busy and can
delay their delivery.

## Where it lives

The graph shows each step's resolved route, reasoning effort and cumulative reported tokens,
with the run's total in its header. The UI marks missing usage as unknown
and a sum across both measured and unmeasured executions as partial.
Counts include input, output, cache reads, cache writes and previous attempts,
including a retry that replaced an archived child. Step cards retain measured
usage across loop rounds. Fan-out details show each execution's tokens, and in
a loop those of the round shown: rounds that go on in one thread are told apart
by when their turns finished.
The UI displays reported counts, including Codex usage that arrives after a
turn finishes. A revised group-machine report replaces the measurement for
that turn. A stop receipt identifies the turn stopped on the member even if
another turn starts in its conversation.

The plan checks and the path rules are shared by the core and the UI in
`packages/contracts/src/workflow-plan.ts`. The core's runner is
`packages/core/src/workflows.ts`. It keeps a durable JSON record per run and
rereads it across synchronous turn completion and later admission. Close
fences prevent callbacks from launching after teardown begins. Step threads
are ordinary child conversations, recorded in `workflow_steps`. The CLI is
`packages/core/src/workflow-cli.ts`; `WorkflowRunPane.svelte` displays the run
inside `DelegationSurface.svelte`. The fake client
runs plans in memory in `packages/ui/src/lib/fake-client/workflows.ts`. A task
that contains the word "fail" fails there, so retry can be tried on `?fake=1`.
