# Restart handoff

This is how the TypeScript core stops for the next one. In the Rust core the agents
live in the host, which a restart leaves alone
([closing and restart](architecture.md#closing-and-restart)); what goes on after one
that did not survive is in `crates/core/src/turns/restart.rs`
([a turn](rust.md#a-turn), [taking over](rust.md#taking-over)).

An update or graceful restart records eligible turns before stopping them,
then lets the next core continue that work. The journal owns the record;
`packages/core/src/threads/handoff.ts` owns its lifecycle.

## What the stopping core does

1. Close admission and persist the running and queued turns before requesting
   any stop. A core killed during the wait therefore leaves a handoff.
2. Stop each running turn between tool calls. An active tool has up to
   30 seconds to finish; after that, Stop applies at its current position.
   A tool already running for 30 seconds when the restart starts gets no
   wait: on 2026-10-22 two updates each spent the whole grace on such a call
   (a nine-minute script, a polling loop) and cut it anyway: 30.6 and 30.2
   seconds between the `core.handoff.started` and `core.shutdown.started`
   events of `%LOCALAPPDATA%\boite2\logs\core.*.ndjson`, each line's `at`
   subtracted. On Windows:

   ```powershell
   Get-Content "$env:LOCALAPPDATA\boite2\logs\core.*.ndjson" | ConvertFrom-Json |
     Where-Object event -in 'core.handoff.started', 'core.shutdown.started' |
     Sort-Object at | Select-Object at, event
   ```
   Normal stop enforcement ends processes after 10 seconds and force-settles
   a remaining turn two seconds later.
3. Exit after draining. Eligible queued turns remain queued in the journal.

An agent update still waiting for one of those turns is left to the next core,
which runs it before it resumes them ([agent updates](agent-updates.md#restarts)).

RPC stays open during the grace so tool calls to `boite` and permission answers
can complete. An explicit user Stop cancels that thread's pending handoff. It
is recorded on the turn it names, and on each turn the handoff drops, before
the handoff is cleared. The journal keeps it on the turn's row
(`turns.stop_requested`, never sent to clients): settlement and a later write
of the turn leave it, and removing the turn removes it. A recorded Stop still
blocks recovery, dispatch, either handoff mode, a cut of the turn and its
continuation if clearing the handoff fails, on this core and every later one.
Schema 55 moves the `turn-user-stop:<id>` settings of older journals there.
A subagent's Stop still settles and reports its result when that clearing
fails. A turn that finishes or fails during the grace needs no continuation.

## What the next core does

Construction validates the record without deleting valid entries. After the
server listens, each eligible entry is handled separately:

- A queued turn re-enters the scheduler with its existing prompt and identity.
- A cut running turn gets a continuation shown as "Resumed after a restart".
  It resumes the native session and asks the agent to check interrupted command
  results before continuing. It carries the complete request, any corrections
  made during the turn and the current task list. Attachments follow the
  provider's capabilities and the usual per-turn limits.
- A turn left running when the old core was killed is closed as stopped, without
  an error part, then gets the same continuation.
- A cut usage-limit resume keeps the model confirmed for its original selection.
  If the account, model or provider changed, the continuation checks the new
  selection's quota before admission. A new send takes precedence, a paused
  team stays paused, automatic resume turned off refuses it, and the
  continuation checks whether the selected model can accept the images it needs
  to send. A missing or signed-out account requires a new selection. A remote
  subagent also waits for its parent's confirmation, asked last, after that
  quota check and for the current selection, so a Stop filed during the check
  still refuses it. The check and the parent's answer hold only while the
  selection, its account's quota readings (a sign-in again as the same login
  included) and its provider route stay as they were. That is compared once
  the read lands and again once the parent answers. Otherwise both are
  dropped, and the quota is read and the parent asked again, even on the
  selection the turn ran. A parent that cannot be reached leaves no reading
  behind: the next attempt reads again, even when nothing changed. A remote
  subagent is checked first against what this machine still allows (group
  threads on, the parent's machine still a member, its team still taking
  work): otherwise it is refused before any quota read or question. A Stop
  committed here after the parent's answer still refuses the continuation. A refused continuation of a
  remote subagent reports the stopped turn to its parent once, as a local one
  does. The owed result commits with the clearing of its handoff entry or cut,
  in one write: a failed write owes nothing and leaves the cut to be decided
  again, and the results recovery sends a committed one. A failed write is
  decided again by the same core after the limit-resume step delay, at most
  three times; past that, the entry waits for a later wake or core. While the
  continuation is being decided, the cut turn remains pending for the parent. A targeted Stop
  ends that wait and reports the stopped turn to the parent, including across
  machines. The Stop is recorded with the result policy before clearing the
  handoff. If the admitted turn is still queued at another restart, it goes
  back in line with its existing ID, even if the previous core failed to put
  it in the scheduler. An admitted quota continuation or usage limit resume
  carries an in-memory proof of the check that admitted it: its frozen
  selection, its account's reading generation, its route, its effective
  model and the remote assignment with its applied Stop sequence. Once
  dispatched, it stays queued in the journal through its preparation (its
  worktree, shared execution, file checkpoint and the images its history
  carries): a Send now, a Stop or a restart meanwhile finds a queued turn,
  not a running one with no agent. That preparation takes nothing: held
  input, letters and memory, the history marked carried and the uploads
  classified all wait for the context's build. The driver environment also
  comes from the account at launch. The guard runs once preparation is done.
  What this machine still allows
  is checked every time. A proof taken in the admission's own tick that is
  unchanged and that no newer reading contradicts keeps its room; if a
  preparation step actually waited, a remote parent, whose answer came before
  that wait, is asked again. Otherwise (a turn held in the queue, a sign-in
  again as the same login, a route switch, a proof no restart keeps) the guard
  reads the quota once more on the pinned model and asks a remote parent
  again. A parent out of reach is no answer: while the turn stays queued, it
  is asked again after `startDelayMs`, up to three times, what this machine
  allows and the room checked again first; a refusal ends it at once. A
  resume admitted with no read, on the reset its provider reported for the
  selection that hit the limit, records `quotaBasis: reset` and the
  `quotaRoute` on the turn. A native route includes the account's opaque
  login revision when recorded. A gateway route includes its kind, API
  address with path and opaque client key revision when recorded. Revisions
  persist across restarts and contain only a random identifier. Removing an
  account removes its login revision.

  The source turn records `launchRoute` for providers a gateway can serve
  and for accounts with a login revision. The reset read, resume plan and
  restart cut carry that route. A gateway address, path or client key change
  invalidates the old route. A verified identity change, successful guided
  sign-in or usable check after the login terminal closes invalidates the
  old native route. An unchanged routine account check preserves the login
  revision. A restart continuation on the same selection and route can
  keep its reset basis, since a provider may have
  no quota reader, across a queue wait or a restart. An agent list
  announced while the parent is asked keeps that basis too: the parent is
  asked again, and only a room that was read is read again. On another route (a
  gateway now serving the provider, another gateway address) the basis
  proves nothing: the plan, the continuation and the guard read the room on
  the route in force, then ask a remote parent. A gateway that does not
  serve the provider changes no route. A turn from an older core recorded
  no basis: its own `limit-resume_` receipt, an opening that names the
  reset rather than a switch, and the failed turn's own selection prove one,
  only for a provider no gateway can serve, on an account the journal saw
  no other login sign in to; otherwise its room is read. A
  limit on Codex's own model resumes on the model the agent served the
  failed turn, which its usage limit carries (a resumed session can keep
  another than its configuration names): its reset, its room and the
  resumed turn all go by that model's bucket. An owner's switch, of a
  subagent or an ordinary conversation, while the turn that hits the limit
  still runs, reads the new selection as soon as the failure settles. A
  reading that shows a window of its route unexpired and used up still
  refuses a reset basis; an expired window, or no reading, says nothing. A
  Stop, its team and its parent's answer refuse it too. Admission after a
  selection change always reads the room. The guard hands back the proof it
  accepted, taken in the step that accepted it. Then one synchronous step
  checks that the driver can run on the account and that shared consent
  still holds (the check every launch makes), refuses a proof that changed
  since or a newer reading that contradicts it, carries a turn a handoff or
  shutdown has taken over meanwhile, commits the turn running, builds its
  context and starts the agent. A refusal settles the still-queued turn
  under its own ID and error, never started, with no new receipt; a
  subagent's result is owed in that same write, and its parent gets it
  once, from the next core if delivery failed. Each later attempt of the
  running turn (a capacity retry, a lost session) goes by the proof
  accepted last: one that still stands, with no newer reading against it,
  goes on with no read or question; any other reads the room again, never
  on a reset, asks a remote parent again, and is checked once more in the
  step that starts the agent. Still the same turn and receipt, with no
  second start; a refusal there ends it as an error, a subagent's result
  owed in that write unless a resume was planned in it. Stopped before its launch,
  the turn goes on with the next core as queued when a handoff or shutdown
  stopped it, unless a durable Stop overrides that; a Send now or a Stop
  ends it once as never started. Send now commits the Stop of the exact
  queued turn it replaces before interrupting it, so a restart that starts
  meanwhile cannot carry it on; it stops no team. A Stop can end that queued
  turn by its receipt, including when the composer names the exact turn it
  intends to stop. A planner refusal before admission, a selection that
  cannot take the history's images included, ends the plan and stages any
  result owed in one write; a failed write leaves the plan as it was, never
  marked dispatching, and the refusal is decided again after `maxStepMs`, a
  bounded number of times.
- If an ACP attempt ended after a queued-input cancellation was requested, the
  handoff keeps the outcome when the terminal write misses the deadline.
  Recovery records the reported usage and restores the session if the thread
  still owns it. A completed answer also updates the saved history of its
  original account across repeated switches if it still refers to that native
  session. An acknowledged cancellation, interruption, or explicit Stop
  recovers the turn as stopped. The composer owns
  the follow-up and respects its pause. A delegated child or workflow step
  waiting for that follow-up stays open, and its parent receives no final result
  for the interrupted turn until the user sends or discards the follow-up or
  stops the child. A prompt already admitted by the composer keeps its queued
  turn on a delegated thread. If a queued goal or loop was admitted before its
  first turn, the step still waits for it, and the activity requires an explicit
  resume. An already queued loop turn keeps its iteration until it finishes.
  The composer waits for worktree cleanup before admitting a follow-up there.
  The owner can pause or discard that input while cleanup runs. A targeted
  Stop records its pending result before terminal persistence and keeps it
  through cleanup and automatic team pause. A remote final result also waits
  in the paused parent's inbox until the team resumes. Usage and session data
  can still be recorded if the provider reports them after Stop.
  Older cores that support interrupted queued input read a completed outcome as
  an interruption and can still recover the other turns in the handoff.

A core that dies without a handoff (a crash, a kill, the shell's Quit) leaves
its work to [automatic resumes](#turns-that-stop-before-their-answer).

A continuation uses a stable request identity derived from its interrupted turn.
Admission persists the request-to-turn mapping before scheduler dispatch. The
handoff retains accepted-but-queued continuations and failed admissions until
the continuation starts or the entry is explicitly excluded. Repeated recovery
reuses an accepted continuation rather than creating another turn. A second
restart retains pending entries; a repeated resume note does not quote itself.
Each admission rechecks ownership and stopping state, including a user Stop
triggered while an earlier continuation starts. A new turn on the thread
cancels its pending continuation while the provider's version check runs.
Cache pings leave that continuation pending.

An unreadable record or one older than one hour resumes no recorded turn. Archived,
deleted or non-runnable threads are excluded; failed admission logs its reason.
This protects admission identity, not exactly-once execution of arbitrary shell
side effects. The agent must inspect what completed before relying on it.

Delegated and workflow children, a child whose parent is on another machine
included, are cut the same way but never counted as finished: a cut child sends
its parent no result and a cut workflow step waits again with "Interrupted by a
core restart", its run still running. Once the next core listens, each cut child
gets the continuation above, with its task when its parent is here, and each run
launches its waiting steps again. A child the owner stopped, steered or archived
meanwhile, or whose team was paused, stays as it is. After a crash, or when the
record is past its hour, recovery pauses the team and the runs instead, marked
as held by a restart: the parent agent resumes them with `boite delegate resume`
([delegation](delegation.md#stop-pause-and-resume),
[workflows](workflows.md#failure-stop-and-restart)).
The next core also attempts delivery of pending summaries for successful and
failed workflows. If it finds an already admitted summary turn that never
started, it queues that same turn with its stored ID and prompt.

A conversation's running turn resumes whoever opened it. Another agent's
letter, a child's result, a routine, an event or pull request news reaches the
agent once: nothing sends it again. The agent's session holds it, and the
continuation quotes only messages of the user's and a wake the agent scheduled
for itself. Compactions and cache pings are excluded. A mochi's thread resumes
like any conversation; a wake that was waiting for its thread to be free
survives the restart ([mochis](mochis.md#wakes)).
Native processes and terminals follow the ordinary [shutdown limits](trace.md#linux-and-macos).

## Turns that stop before their answer

`packages/core/src/threads/auto-continue.ts` resumes a conversation whose turn
stopped before the agent gave its answer, with a `resume` turn whose prompt
says why and asks the agent to carry on without repeating work:

| Trigger | Label | When it goes out |
| --- | --- | --- |
| The turn failed: an API or stream error, a process exit | Resumed after an error | 1 min, then 5 min |
| The core died mid-turn | Resumed after a crash | As the next core starts, before anybody can look |
| The turn ended on a compaction part, nothing after it | Resumed after a compaction | 1 min, then 5 min |
| Background work the agent waited on ended without waking it (failed, vanished, cut by a restart or an [agent update](agent-updates.md#background-work)) | Resumed after background work was interrupted | 1 min, then 5 min; at once after a restart |

A crash resume quotes the cut turn's request like a handoff continuation. When
the turn carried corrections, the continuation includes their full text and the
thread's current task list. The same input is used after a compaction or a
manual resume of interrupted work. When automatic recovery is exhausted or
blocked, the thread shows the reason and offers Resume.

A failed turn's error card offers Resume too: `turns.resume` carries on in the
same session with the continuation above; the prompt is never sent again.
The core accepts it for the thread's latest turn when that turn failed, even
when no recovery was offered (a refusal such as capacity, a delegated agent's
turn). While an automatic resume is planned the card reads Resume now, which
replaces the plan, beside its countdown and Do not resume.

When a crash paused the conversation's subagent team or workflow runs, the prompt
asks the agent to check them and run `boite delegate resume`; a parent that had
no turn running gets a resume for that alone.

After a recent crash, an unsent conversation prompt returns to the queue with
its original input and selection. So does a usage limit resume that never
started, known by its own receipt in its own thread (`limit-resume_` of
the turn that failed, an older core's included, or `restart_` of a cut
that was one), a local or remote subagent's included, unless it is older
than an hour, held, stopped or archived: recovery and the startup pause of
its team follow that one rule, so its team is not held for it, and its
launch guard runs as above. A subagent's one that recovery fails instead,
or stops as too old, owes its parent's result in the write that closes it,
unless a Stop already set its result policy; a team the crash paused gets it
once its owner resumes the team. A planned resume stays in the journal while
its provider's version check runs, and an admitted turn waits with its existing
ID. Stop cancels a plan or queued turn while it waits. Long-idle or explicitly
held prompts stay held for an owner decision. If the provider acknowledged the
first prompt or emitted its first native response, the running turn and
conversation already record the resumable session ID.

Automatic recovery skips a turn that answered, a turn the user stopped,
a refusal at capacity or at a usage limit, which retries on its own
([usage](usage.md#when-a-provider-refuses-a-turn)), a turn whose folder is gone
(`cwdGone`), a Claude turn the CLI ended on "Autocompact is thrashing"
(`contextFull`, `drivers/claude/context-full.ts`: its error names the
instruction files over 40,000 bytes from the thread's folder up), a compaction
or a cache ping, a turn another agent's letter opened that failed by itself, a
sub-thread, or background work a Stop or an archive ended.
A handoff ends the agent processes without ending their background work in the
journal: it stays running until the next core marks it cut by a restart
(`core-restarted`), so a thread at rest that waited on it resumes. A core
stopped on purpose records it ended with its session instead.
After a crash, nothing resumes when the previous core wrote its last thread
event over an hour ago, or when it was stopped on purpose without a handoff
(`core.shutdown`, `SIGINT`, `POST /shutdown`), which leaves the journal setting
`auto-continue-stopped`.
An uncaught error is a crash too: the core logs it as `core.fatal` and leaves at
once, without the drain that records a stop on purpose (`fatal` in `main.ts`).

Each plan sits in the journal setting `resumes` with the usage limit resumes
(`threads/resume.ts`; a core that still has the older `auto-continues` or
`limit-resumes` reads them into it once), so a restart arms it again. A plan that
was dispatching can be rearmed if there is no admission receipt. An admitted
continuation keeps its existing turn ID. The row shows an armed plan as `retry`
(`kind: 'auto-continue'`) with Do not resume. When it fires it is dropped
instead if the thread was archived, answered or is busy, a card waits for the
user, or the user paused its team. A cache ping in the way stops and lets it go.
Two resumes in a row that stop again end
the row: the third stop stays on the thread and notifies like any failure. The
user's next message, or a turn of another kind that answers, starts a new row;
a resume that answers but leaves background work that dies again does not.

## Scheduled wakes

An agent that paces itself with Claude Code's `ScheduleWakeup` tool arms a
timer inside its CLI, which dies when the core closes that CLI.
`packages/core/src/threads/scheduled-wakes.ts` keeps the call's wake
(`prompt`, `reason`, and when it is due from the tool's `(in Ns)` answer) in
the journal setting `scheduled-wakes`, one per thread: a newer call replaces
it, and `stop: true`, Stop, the owner's pause or an archive cancels it; an
unpause does not bring it back. The row shows it as `wake`, and
`boite thread show` prints `wake: due <time> (<reason>)`.

A CLI still alive fires its own timer (`command_lifecycle` `started` with
`wakeup_source: loop_wakeup`, CLI 2.1.318, then the run up to its result):
that consumes the wake, and the `background` turn labelled Scheduled wake
opens on that frame, before the first API request, so no idle window closes
the CLI in between. A run for a wake cancelled, replaced or paused since writes
nothing: interrupted when no turn is attached, dropped up to its result beside
one, unless that result names the attached turn's prompt, which the CLI folded
in: then the run is that turn's. A wanted run that starts beside another turn shows in that turn without
ending it. Otherwise, 30 s past its time with the thread free, the core opens a
`resume` turn with the wake's prompt, and the commit that queues that turn
takes the wake off the record, so a core that dies in between keeps it. A busy
thread gets it 30 s after its turn ends, and a restart arms it again, 3 s
after the start at the earliest.

The jobs a Claude CLI keeps in its own process (`CronCreate`, the CLI's
`/loop`, `ScheduleWakeup`) also hold that process past the warm window. The
driver registers a Stop hook and reads its `session_crons` list (CLI 2.1.325):
while the last Stop listed a job, the idle window does not run and the next
turn reuses that CLI. A `CronCreate` or `CronDelete` call makes the count
unknown, which holds the CLI too, until the next Stop says. A Stop with an
empty list, or a CLI that sends no list, gives the warm window back. Stop on
the thread, an archive, a changed setup and shutdown still end the CLI
(`packages/core/src/drivers/claude/crons.ts`).

## What starts it

| Caller | Trigger |
| --- | --- |
| Desktop update | Shell `POST /shutdown-for-update?pid=<core pid>` after installation confirmation |
| Service manager or reboot | `SIGTERM`; a second skips tool grace, a third exits |
| Owner script | Same loopback POST with the owner token; returns 202, 412 for a different PID, or 409 while an [agent updater](agent-updates.md#restarts) runs |

`SIGINT`, `SIGHUP`, `POST /shutdown` and `core.shutdown` stop without handoff.
With the [keeper](keeper.md) on, thread shells stay running through every
stop but `POST /shutdown` and `core.shutdown`, and the next core takes them back.
`POST /shutdown-if-idle` refuses a busy core; the manual Windows installer uses
that path. See [desktop updates](updates.md) for installer behavior.

A service manager must allow the grace and signal only the core to preserve
running tools. systemd's default `KillMode=control-group` signals the agents
immediately; eligible turns can still resume, but their tool calls are cut.
While the handoff runs, an error from an agent that dies (a process exit, no
provider refusal) ends its turn as stopped, with no error part, so the turn
resumes instead of reading as a crash. [Server](server.md) owns the unit
configuration.

## Close fences

Core drain shares its shutdown promise and closes automatic launchers before
waiting for turns. Coordination cancels its local acknowledgement waits so a
completed warm turn cannot block driver teardown. Its letters remain uncertain
when acceptance is unknown. Late acknowledgement paths cannot write after
coordination or the journal closes. Workflow callbacks check closed state and
cannot admit an output correction after teardown begins.

## Verification

`packages/core/test/restart-handoff.test.ts` covers tool grace, queued turns,
owner cancellation, expiry, pre-listen replacement loss, durable admission,
partial recovery, repeated restart and reentrant Stop.
`coordination-lifecycle.test.ts` covers acknowledgement waits released by close
and late resolve/reject callbacks. `auto-continue.test.ts` covers each
automatic resume trigger, a team a crash held, the two-resume limit,
cancellation, a cache ping in the way, a crash older than an hour, a
deliberate stop and a plan carried across a crash. These use deterministic fixtures and reopened
temporary journals; they do not prove physical power-loss recovery or provider
side-effect replay. `apps/shell/src-tauri/src/update_stop.rs` covers the shell
request and older-core fallback.
