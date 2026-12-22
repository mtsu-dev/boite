# Incidents

A private register of incidents per project, kept by the core of the machine
that holds the project. Behind the `incidents` experiment, tagged `nightly`
and switched by the machine setting `incidents` (missing reads as off,
[experiments](experiments.md)). With it off, every `incidents.*` method is
refused with `incidents are off` and nothing is written or sent.

## Contract

`packages/contracts/src/incidents.ts`: `Incident`, `IncidentActor`,
`IncidentHistoryEntry`, the methods `incidents.list`, `incidents.create`,
`incidents.update` and the event `incidents.changed`.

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
so a thread of project B never reaches project A. The actor stays the mochi's
conversation. The CLI passes it with `--project <id>` on `boite report` and
`boite incidents`.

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
(`packages/core/src/incidents-cli.ts`).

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

`packages/core/test/incidents.test.ts`: the switch, the life cycle, the
deduplication, the masking, a restart on the same data directory, and the
isolation of an agent from another project.
`packages/core/test/incidents-mochi.test.ts`: a trigger only on a granted
project, the quoted event without title or body, the read by id with
`--project` and its refusal to a mochi without the grant, no wake from the
mochi's own note, `criticalOnly`, nothing while the setting is off, and the
coalescing of changes that arrive while the mochi is busy.
