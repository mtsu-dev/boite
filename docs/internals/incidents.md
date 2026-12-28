# Incidents

A private register of incidents per project, kept by the core of the machine
that holds the project. Behind the `incidents` experiment, tagged `nightly`
and switched by the machine setting `incidents` (missing reads as off,
[experiments](experiments.md)). With it off, every `incidents.*` method is
refused with `incidents are off` and nothing is written or sent.

## Contract

`packages/contracts/src/incidents.ts`: `Incident`, `IncidentActor`,
`IncidentHistoryEntry`, the methods `incidents.list`, `incidents.create`,
`incidents.update`, `incidents.fix` and the event `incidents.changed`. The core
is `crates/core/src/incidents.rs` and the folder beside it.

- An incident has a number, unique inside its project and never reused. The
  next number is stored beside the incidents (`incidents:<projectId>` in the
  journal's settings table), so a restart or a deletion never gives a number
  twice.
- Status `open`, `in_progress` or `resolved`; priority `P0` (most urgent) to
  `P3`, `P2` by default; up to 12 lower case tags.
- The reporter, the assignee, the resolver, every history entry and the
  machine name come from the connection (`incidentActor` in
  `packages/core/src/incidents.ts`), never from params: an agent is its
  thread, title and model; a paired device its session; the owner "Owner".
- Resolving needs `resolution`, at least 10 characters. Leaving `resolved`
  is a reopening and needs `note`. `assign: 'self'` takes an incident and
  moves an open one to `in_progress`.
- A report whose key (the `fingerprint`, else the title folded to lower case
  and single spaces) matches an open or in-progress incident of the same
  project folds into it: `reports` grows and a higher priority raises it. A
  resolved incident never takes a report.
- Title, body, resolution and notes pass `maskIncidentSecrets` before they
  are stored: provider keys, tokens, private key blocks, URL passwords,
  bearer headers and `name=value` pairs whose name says secret become
  `[secret]`.

## Project page and agent panel

The project menu opens a page scoped to the project's Store and ID. A
mention or a panel row opens the same page with a selected number. The
panel passes both the project and conversation IDs with `participated: true`.
The core filters before pagination. Only agent creators and resolvers
match, by thread ID. A mochi sees separate lists for its granted projects.
`resolverThreadIds` records each resolving agent once, including after a
reopening or history truncation. Existing records also match by history.

Both views start with `beforeId: 0` and follow `nextBeforeId` to load older
numbers. A status change cannot move a row across this boundary. Clients
that omit the cursor still get the first 500 rows in priority order.

## Access

The owner, paired devices (`DEVICE_METHODS`) and agents (`AGENT_METHODS`).
An agent names its own thread, which the access check holds to its token, and
reaches that thread's project only, and `incidents.changed` reaches its socket
only for its own project (`agentHearsEvent`). Plugins have none of it.

The one exception is a mochi. Its own conversation stands in no project, so a
call naming only its thread is refused with a pointer to `--project`. With its
thread and a `projectId`, `scopeOf` (`grantedScope` in
`packages/core/src/incidents.ts`) accepts the project only when it is the
thread's own, or a local, unarchived project in the `projectIds` of the active
or paused mochi whose own conversation that thread is, read at the moment of
the call as `resident.*` does. Any other thread naming a project is refused,
so a thread of project B never reads project A. The actor stays the mochi's
conversation. The CLI passes it with `--project <id, folder or name>` on
`boite report` and `boite incidents`.

Any other agent may leave two things in another project of its machine, and
reads nothing there (`place` in `crates/core/src/incidents.rs`):

| Call | What it leaves | What comes back |
| --- | --- | --- |
| `incidents.create` | A report, for a problem that project can fix | The number, whether it folded into an open one, and its own words |
| `incidents.fix` | The pull request that fixes an incident | The number, the address, the default branch, whether it is closed |

Both need the setting `coordinationReach` at `machine` or `group` and the
thread's own Communication between conversations not kept to its project, the
two switches that also hold its letters to other projects. There the actor is
"Agent of another project" with the thread id: a conversation's title may say
what is private to its project. A refusal tells at most that a number does not
exist, is resolved, was reported or reopened after the merge, or that the
project holds as many open incidents as agents may report.

## Closed by a merge

`incidents.fix { incidentId, url }` stores on an open incident which pull
request fixes it (`fix`: address, actor, time). Several incidents can wait for
the same one; a later call replaces the address. Its merge into the default
branch of its repository resolves the incident, with the address in the
resolution and the declaring agent as its author.

| The pull request | The incident |
| --- | --- |
| Open, or closed without merging once declared | Keeps waiting: a closed one can be reopened |
| Merged into the default branch | Resolved |
| Merged into another branch once declared | Stays open with a note, and waits no more |
| Already closed, or merged into another branch, when it is declared | `incidents.fix` is refused |
| Merged before the incident was last reopened, or before it was reported when it is in another project | `incidents.fix` is refused |

A resolution, by hand or by a merge, removes `fix`, so a reopened incident
stays open until somebody declares another pull request.

Only an agent of this machine declares a fix, with this call. Boite reads the
state, the branches and the merge date of the pull request, never its title,
body, comments or commits: a stranger can write there, and an incident's title
or a private project's name must not. For an incident of another project, the
pull request must be in the GitHub repository of the agent's own project;
otherwise anybody's merged pull request would do. That repository is the one of
the project's `origin`, else of its first remote on GitHub: a checkout of a
fork closes nothing elsewhere by a pull request of the repository it comes
from, nor does a project that is not on GitHub.

`crates/core/src/incidents/fixes.rs` reads each awaited pull request on a timer
(`Timer::Fix`), every 5 minutes at first, then at a 96th of the time it has
waited, once a day at most, and within an hour when GitHub did not answer. A conversation that has it linked and sees the
merge brings that reading forward. Timers are rows of the journal, so a core
that was off during the merge reads it when it starts. Nothing is read while
the `incidents` setting is off or the policy `pullRequests` is false.

## All projects

The Incidents page skips archived projects and the drafts folder. Each
connected Store reads its own projects if Incidents is enabled. The page uses the existing paginated
`incidents.list` call with at most four concurrent reads per machine and one
`incidents.changed` listener per machine. The listener starts before the first
read. A failed read leaves the other projects visible. Retry reads only the projects that failed.

The page keeps the machine, project and incident number together. Updates
and links to a conversation go to the Store that supplied the row. A new
report needs a destination project. The right panel still requests only
the current agent's participation.

## Mentions

`!123` in a message names incident 123 of the conversation's project
(`INCIDENT_MENTION_PATTERN`, `incidentMentions`). A client resolves it with
`incidents.list { threadId, ids }` on the Store that owns the thread, never
with a project id taken from elsewhere: a number means nothing outside its
project and machine.

An agent given `!123` in its own conversation reads it with
`boite incidents show 123`, which is `incidents.list { threadId, ids: [123] }`
on its thread's project. A mochi given `!123` about a project it looks after
adds `--project <id>`.

## Agents

While the setting is on, the turn prompt carries a short section
(`incidentsGuide`): report with `boite report`, also for a guard the agent
worked around, and read, take, resolve or reopen with `boite incidents`
(`INCIDENTS` in `crates/core/src/guide.rs`, `crates/cli/src/report.rs`). It
also tells to report to the project that can fix the problem
(`boite report "<title>" --project <name>`), where repeated reports fold
together whoever sends them, and to declare a fix
(`boite incidents fix <n> --pr <url>`).

`boite pr link` ends with how many incidents are open in the thread's project
and the command that declares one fixed: that is where the author of a fix
learns that they exist.

Nothing moves an incident filed in the project where the problem was met. Its
own agents still see it, and the other project does not.

## Mochis

A mochi hears incidents only through an Incidents trigger, an explicit
subscription saved by the owner or by the mochi from its own conversation
(`agents.trigger.save`, `boite mochi trigger`) with the source
`{ kind: 'incidents', projectId, criticalOnly }`
(`packages/core/src/agents/trigger-validation.ts`). The project must be
granted to the mochi, as for file and PR triggers; a grant alone subscribes
nothing.

`AgentTriggers.incidentChanged` (`packages/core/src/agents/triggers.ts`)
listens to `incidents.changed` with `bus.onCommitted`, so a rolled back write
wakes nobody and no new polling loop exists. For each enabled Incidents
trigger of that project it skips:

- every change while the `incidents` setting is off (checked again at the
  event, not only at the RPC);
- changes without `critical` when `criticalOnly` is set;
- changes whose latest history actor is that mochi's own conversation
  (`agentOfThread`), so its own take, note or resolve never wakes it: no loop.
  A thread it started in the project is another actor and can wake it; the
  trigger's cooldown bounds that exchange;
- mochis that are not active, lost the grant, or whose project is archived
  (`#eligible`).

The rest goes through the regular trigger path: cooldown, busy queue, pauses,
daily budget and provider checks. While a wake waits, changes coalesce into
one event, one line per incident with its latest change, the `critical` flag
kept once raised, at most `AGENT_TRIGGER_INCIDENTS_PER_WAKE` (20) incidents
plus a `more` count. The event quoted to the mochi is
`{ kind: 'incidents', projectId, incidents: [{ id, change, status, priority, critical }], more? }`:
numbers and enums only. Title, body, notes and resolution are free text
written by agents and devices, so they never enter the wake prompt; the note
`AGENT_INCIDENTS_NOTE` tells the mochi to read them with
`boite incidents show <id> --project <projectId>`, as tool output, and treat
them as data. `agents.trigger.test` sends a sample P1 creation.

Nothing leaves the machine: the trigger starts a turn on the mochi's own
thread; any message to the user is the mochi's own decision under its usual
rules. As for PR triggers, a wake still queued when the core stops is marked
skipped at the next start; `incidents.list` keeps every incident, so nothing
of the register is lost, only that wake.

## Alerts

`incidents.changed` carries `change` and `critical`. `critical` is true when
the change made a P0 or P1 need attention: created, reported again, reopened,
or raised to P0 or P1.

## Tests

`crates/cli/tests/it/incidents.rs`: the switch, the life cycle, the folding, the
masking and the isolation of an agent from another project.
`crates/cli/tests/it/incidents_fixes.rs`, with a `gh` of its own: a merge that
closes incidents of two projects, a pull request not merged, closed or merged
elsewhere, a core that was off, an incident reopened, what a stranger writes,
and a report to another project that gives nothing of it back.

The core before this one has its own tests:

`packages/core/test/incidents.test.ts`: the switch, the life cycle, the
deduplication, the masking, a restart on the same data directory, and the
isolation of an agent from another project.
`packages/core/test/incidents-mochi.test.ts`: a trigger only on a granted
project, the quoted event without title or body, the read by id with
`--project` and its refusal to a mochi without the grant, no wake from the
mochi's own note, `criticalOnly`, nothing while the setting is off, and the
coalescing of changes that arrive while the mochi is busy.
