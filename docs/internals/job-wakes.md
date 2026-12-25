# BoiteOS job wakes

An agent on BoiteOS starts long builds and tests as BoiteOS jobs
(`os job run -- <cmd>`). When such a job ends and nobody waited for it,
BoiteOS wakes the Boite thread that started it, so the agent does not poll
with sleep loops. Owner: `packages/core/src/threads/job-wakes.ts`.

## The CLI contract

BoiteOS's daemon runs its wake script as root when a job ends unwaited. The
script runs, as the Boite owner's user on the host:

```sh
boite threads job-wake <thread-id> <job-id>      # wake text on stdin, at most 16 KiB read
```

- `<thread-id>` is `BOITE_THREAD_ID` from the job's environment, `<job-id>`
  the BoiteOS job id (`j123`; letters, digits and `._:-`, at most 128).
- It is an owner command: it authenticates with the owner token in
  `core.json` (or `--core <url>` with `BOITE_TOKEN`), and it is refused,
  exit 1, from an agent's environment (`BOITE_CORE_URL` or
  `BOITE_AGENT_TOKEN` set), like `boite journal-check`. `BOITE_THREAD_ID`
  alone, which the wake script may inherit from the job, does not refuse it.
- It exits 0 and prints one line `job-wake: <outcome>`:
  - `started`: a turn opened now;
  - `queued`: the thread is busy (or held, see below) and wakes after;
  - `duplicate`: this job id was already taken for this thread;
  - `ignored: <reason>`: `unknown or deleted thread`, `archived thread`,
    `empty text`, `the thread is paused`, `the thread moved to another
    machine`, or `a workflow step or a reviewer answers its run once`.
- It exits nonzero only when the core cannot be reached or the call fails
  (a refusal while the core stops included), so BoiteOS retries later.
  `--json` prints the `threads.jobWake` result instead of the line.

## The core

`threads.jobWake { threadId, job, text }` is owner-only (it is in neither
`DEVICE_METHODS` nor `AGENT_METHODS`). Its result is a `JobWakeResult`
(`packages/contracts/src/job-wakes.ts`).

- **Journal.** The setting `job-wakes` holds, per thread, the pending wakes
  (job id, text, time) and the last 200 job ids taken (`JOB_WAKE_SEEN`). A
  wake leaves the record in the commit that queues its turn
  (`persistAdmission`), so a core that dies under the start neither loses it
  nor sends it twice. The next core delivers what is left a few seconds after
  its start and drops the entries of threads that are gone, archived or moved.
- **Delivery.** A free thread gets a `background` turn at once, labelled
  `Job ended` (shown under "Background work finished", `chat.wakeJobEnded`
  in the UI strings). Its prompt opens with "A BoiteOS job this thread started
  ended; BoiteOS has marked it read. Act on its result, or end your turn if
  you already have it." followed by `Job <id>:` and the text, cut at 8 KiB
  of UTF-8 (`JOB_WAKE_TEXT_MAX`) with a note. A busy thread keeps its wakes
  until `turn.finished`, then gets one turn carrying every pending job, oldest
  first; past 20 pending jobs (`JOB_WAKE_PENDING_MAX`) a job is named without
  its text. The cut and the prompt are `jobWakeText` and `jobWakePrompt` in
  `packages/contracts/src/job-wakes.ts`, shared with the fake client.
- **Holds**: the user's pause, or Stop until the user's next prompt (the
  `background-loss-hold:` setting, so coordination off holds too), drops
  pending wakes and ignores new ones (a Stop that drops one reports
  `stopped`); a blocked machine move
  keeps them until the move fails or the next turn end; an agent turn held by
  `AgentRuntime.admit` waits for `whenAdmitted`; an archive or a removal drops
  the thread's entry, ids included.
- **Delegated agents.** A delegated child's wake turn is a `background` turn,
  so its answer goes to its parent like its pull request watch's turn does,
  quiet while it watches a pull request (`delegation/results.ts`). A child
  with a pending wake is not retired until its wake turn ends
  (`delegation/retirement.ts`). A workflow
  step or a reviewer is ignored: its run reads its one answer.
- **Logs.** Each step is a `core.logs` record with source `turns` and event
  `job-wake.taken`, `.started`, `.duplicate`, `.ignored`, `.held`, `.failed`,
  `.cancelled` or `.dropped`, the job id in its data.

Tests: `packages/core/test/job-wakes.test.ts`, and with Claude `packages/core/test/claude.background-attempts.test.ts`.
