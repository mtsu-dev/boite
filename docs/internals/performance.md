# Performance

This guide describes bandwidth, startup and rendering mechanisms and their
bench commands. Dated reports hold measured results. A claim about speed or size needs
a fresh run of the bench that covers it, with the command and the date.

## Concurrent-agent resource use

The [2026-09-29 audit](../../bench/results/2026-09-29-resources.md) records paired
Linux measurements against `606bc56d`, workload limits and remaining candidates.
Its subsystem results exclude provider memory and do not establish a whole-app
CPU or RAM reduction.

Message reads overlay current buffered parts only for the selected rows. They
leave the adaptive persistence timer alone instead of rewriting every dirty
stream. Completion, explicit persistence and shutdown still write all pending
text. Load-only thread updates patch team rows without invalidating their
history. Semantic changes coalesce per team, and the client permits one active
refresh plus one pending refresh. Navigation and client identity isolate old
responses.

Linux sampling shares parent links across threads for 500 ms. Stat lines are
reused at their capture timestamp; later samples read fresh per-PID CPU ticks.
Ordinary samples avoid each process's task directories when the global procfs
scan is available. Killing a tree still takes a fresh scan and reads task
children. Windows samples the PIDs already assigned to each job rather than
filtering the global tracked-process map. Process history has an index on
`(thread_id, started_at DESC)`.

The offline benchmarks use fresh temporary journals and no provider login:

```sh
bun bench/streaming-load.ts 128 32
bun bench/delegation-load.ts 8 16
bun bench/process-load.ts
bun bench/process-load.ts --live --roots 64 # Linux procfs; forced scan each tick
bun bench/process-load.ts --live --roots 64 --wall-clock # real clock, no sleeps
bun bench/core-idle.ts <boite> [<another boite>] --seconds 60 --runs 10
bun bench/beside.ts <boite> [<another boite>] --runs 5 # an agent beside a program of the person
bun bench/project-files.ts <boite> # what a project of 50,000 files feels of an agent
bun bench/core-day.ts <boite> # what a day writes, and what is left of it
bun bench/page-aside.ts <boite> <built interface> [<another>] # a window beside a game
bun bench/shell-at-rest.ts <boite-shell.exe> # Windows: the app covered, minimised, locked
bun bench/shown-windows.ts <boite-shell.exe> # Windows: what Boite shows by itself
bun bench/apps-beside.ts one=<boite-shell> other=<boite-shell> # start, memory and rest of two windows
```

The audit records samples, workload limits and remaining candidates, including
queue admission, WebSocket fan-out and retained tool bodies in the browser.

### Server and client hot paths

The [2026-11-11 measurements](../../bench/results/2026-11-11-client-server.md)
compare local read, queue and rendering costs on synthetic data. Visible thread
lists filter archives before decoding rows. Page turn reads look up requested
IDs and active turns through indexes. An agent's final answer reads inline text
and the current stream overlay without decompressing tool blobs.

Schema 50 adds lazy per-message compaction counts. The first context-statistics
read fills them; message writes invalidate only their own counts, in the same
transaction, without scanning JSON on the streaming write path. Pending result
mail for paused or disabled teams stays in SQLite; ordinary letters still
reach the expiry pass.

An open tool disclosure pins the fields it fetched. After the last body finishes
closing, those fields return to their original previews and deferred markers;
reopening fetches them again. Concurrent tool and end-of-turn diff readers keep
their acquisition until both close. The body, formatted input and cached diff
documents then leave the DOM and renderer state. Live or subsequently replaced
fields remain intact.
Streaming paragraph and drawing scans reuse completed lines and record append
provenance locally, resetting for replacements. Windowed lists share one scroll
listener and root geometry read per frame, while each list keeps measuring its
own position. Workflow run updates reuse the conversation's template library,
including a parent mochi's library when a child uses a different project.
Template writes invalidate the owning library across conversations, and
reconnects revalidate it. A child's empty library revalidates on template
writes until its owning project is known. Older cores' root-scoped
invalidations remain supported. A run event that names a run already in the
loaded list fetches only that run and replaces it in place; a first load, an
unknown or empty run ID, a missing run and a reconnect still read the whole list.

These measurements do not establish an application-wide RAM, CPU, frame-rate or
remote-latency improvement.

### MCP servers per Claude session

On 2026-10-17 a Windows machine ran 20 Claude sessions with three stdio MCP
servers in the user's config. Each session started all three: 4 processes and
64 MB private for a Blender bridge, 2 and 22 MB for an SSH bridge, 4 and
138 MB for a code search. That is about 10 processes and 220 MB per session,
for tools most sessions never called. With
[MCP servers on demand](providers.md#claudes-mcp-servers-on-demand), a session
whose servers answered once before starts none of them; it lists the same 54
tools and starts one server on the first call to it. Measured with the real
CLI 2.1.302 and the real servers against a test core:

| Run | Server processes under the CLI | Started by the core | MCP tools at `init` |
| --- | --- | --- | --- |
| Servers as configured | 3 trees | 0 | 0 (all `pending`) |
| On demand, first session | 0 | 3 | 54 (all `connected`) |
| On demand, later session | 0 | 0 | 54 (all `connected`) |

The servers are also connected when the session's `init` arrives, so their
tools are there on the first turn.

### The `boite mcp` tool list

A client sends the `tools/list` result to the model with every session, so its
size is paid before the first call. `bun bench/mcp-catalog.ts` prints it in
bytes, with tokens approximated as bytes / 4. On 2026-11-07, for 24 tools:

| Part | Before | After |
| --- | --- | --- |
| Whole result | 22,271 B (~5,568 tokens) | 12,927 B (~3,232 tokens) |
| Descriptions | 4,022 B | 3,798 B |
| Input schemas | 7,395 B | 6,027 B |
| Output schemas | 7,056 B | 0 B |
| Annotations | 1,608 B | 1,296 B |

Each tool had declared the same result envelope as its output schema, and each
schema carried a `$schema` line naming JSON Schema 2020-12, the MCP default.
Both are gone; results still carry `structuredContent`. `test/mcp.test.ts`
keeps the list under 14,000 bytes.

## Long threads in the journal

Measured on 2026-10-05 with `bench/rpc-actions.ts --journal` on a copy of a
1.7 GB journal ([results](../../bench/results/2026-10-05-rpc-actions.md)). A turn
that reads screenshots back keeps each PNG as base64 in its tool output; one
message held 33.5 MiB. Large values now live in `part_blobs`
([architecture](architecture.md)), so a streaming message rewrites only the
parts that changed: 20 s of text on top of 93 stored screenshots spent 396 ms
in writes instead of 3,838 ms. Between whole-row writes, a streaming message
writes only its changed parts to `streaming_parts`: 60 s of text on a row of
100 tool parts wrote 4.2 MiB of WAL instead of 95.7 MiB
([results](../../bench/results/2026-10-15-perf-journal.md)). WAL checkpoints run
in a Worker instead of inside whichever commit crossed 1,000 pages, and the
statement cache holds 128 statements instead of Bun's 20. `delegation.get` reads the messages that
`native_agent_messages` names instead of every part of the thread: 30 ms
instead of 1,051 ms on a 115 MiB thread. Partial indexes on the events read
back took the core's start on that journal from 1.9 s to 0.38 s once settled,
and peak core RSS over the bench from 1,023 MiB to 370 MiB. The first start
after the upgrade migrates once (7.9 s there), and the move of older inline
values held the event loop for up to 2.1 s on its largest row.

Schema 36 compresses `part_blobs` values with zstd, moves tool outputs of
4 KiB and more out of the message row, stores each process command line once
in `command_lines`, cuts every thread past 2,500 trace rows back to what it
keeps, and stops writing `message.part` and `artifact.published` events
([architecture](architecture.md)). Measured on 2026-10-18 with
`bun bench/journal-compact.ts --journal <copy> --runs 3 --gap 250` on a copy of a
4,176 MiB schema 35 journal ([results](../../bench/results/2026-10-17-journal-compact.md)):
`processes` went from 1,149 to 519 MiB, `events` from 748 to 188 MiB,
`part_blobs` from 1,864 to 1,452 MiB and `messages` from 393 to 238 MiB. The
passes did 86 s of work in ticks 250 ms apart, with a p99 event loop block of
35 ms or less in every row pass and one 1.4 s block on the largest value; the
statistics after the prune ran as one 497 ms tick. The next
start found 1,622 MiB of free pages and ran the one VACUUM: 60.8 s, the file
from 4,176 to 2,164 MiB, then incremental auto-vacuum; the start after it
checked in 3 ms. The page the app reads, with tool previews, reads a
compressed output's preview column and decompresses nothing (6 to 116 ms on
the five largest threads); a full read decompresses every value and was 2 to
3 times slower, up to 617 ms on a 260 MiB thread.

A tool that returns a picture also keeps it in the part's `documents`, which
stayed in the message row until 2026-12-23. On that day a 16-thread Linux core
with about 60 agents running spent 63.5 % of 30 minutes in stalls of a second
or more, the longest 140.5 s (the sum of its `core.stall` lines): each read of
a team's answers, each compaction tick and each whole-row write of a streaming
message walked rows of up to 16 MiB. Moving the pictures of 662 of the 797
rows over 1 MiB to `part_blobs` brought those rows from 2,406.8 to 167.2 MB.
`delegation.get` and `delegation.wait` keep each child's last answer until its
thread changes, and read the missing ones in slices of 16 ms. In the 21 minutes
after its next start, that core spent 7.1 % of the time in such stalls, the
longest 14.3 s, while builds kept the load average between 100 and 280.

A fresh session (model switch, resume after an update) carries the opening
12,000 and the latest 62,400 characters of the thread. `continuationInput`
reads only the stored parts of the rest, without their `part_blobs` values,
to count them, then reads whole the messages it keeps and the images it
sends. Files keep their reference line per thread, so a later fresh session
checks each copy with one `lstat` instead of hashing and reading it again.
On 2026-10-15, `bench/continuation.ts` took 345 ms to 29 ms with 100 tool
outputs of 1 MiB and 25 files of 1.1 MB, and 83 ms to 4.6 ms with 200 of
200 KiB ([results](../../bench/results/2026-10-15-perf-runtime.md)).

Held turns cost one pass over the queue each time a turn ends anywhere. The
scheduler keeps each queued turn's parent from enqueue and reads a team's
setting once per pass, so the pass reads no thread row: on 2026-10-15
`bench/queue-admission.ts` took one pass from 46 ms to 2.0 ms at 1,024 held
turns. A team event looks for held workflow summaries only in a conversation
the core knows has one, and the delegation tick neither parses result letters,
which never expire, nor tries to deliver mail of a paused or disabled team.

### What a Claude turn leaves behind

Measured on 2026-10-15 with `bench/claude-turn-heap.ts`, a scripted turn of 20
Write calls with 1 MiB results and a 5 MiB image on a warm session
([results](../../bench/results/2026-10-15-perf-drivers.md)). Once the turn ended,
the core's heap stayed 33.7 MiB above its start: the session's query loop and
its context kept the first turn, its tool outputs and the image. It now keeps
1.8 MiB. A finished call's input and output live only in the stored part, and a
late `tool_use_summary` patches that part, so a follow-up that cuts a running
turn frees the cards it closed: 26.8 MiB held during the turn, now 1.6 MiB.

### A running Codex command

A running command's card is redrawn once a second with the last 4,000
characters of its output; the completed item still carries all of it. Each
redraw is a journal write and a `message.part` frame per client. For a 6 s
command printing a line every 5 ms, `bench/codex-live-output.ts` measured 25
redraws carrying 381,400 characters before, 7 carrying 28,000 now
([results](../../bench/results/2026-10-15-perf-drivers.md)).

## Event loop stalls

One thread runs every request, event and timer of the core. While a
synchronous read or pass holds it, a thread the user clicks waits too,
whatever its own cost. On 2026-12-02, with about 40 agents running on a
16-thread Linux box (CPU pressure about 90%), a client calling the
synchronous `delegation.get` every 50 ms for 4 minutes saw a p99 of 236 ms,
about 30 waits over 0.5 s and one of 17.6 s. `rpc.slow` named some of them
(`delegation.get` 3.3 s, `agents.snapshot` 2.0 s); most, the 17.6 s one
included, matched no request.

The core now logs each stall of a second or more as `core.stall` (`info`, a
warning from 5 s, `loop-watch.ts`): how late a 1 s tick came, the CPU the
process spent meanwhile and the labelled work that ran in it: an RPC's
handler up to its first await or its throw, or a background pass of the journal
(`journal compaction (free pages)`, `deleted history erase`). A statement of 50
ms or more adds its own line, its verb and its table (`sql select messages`,
`journal/statement-names.ts`), whoever ran it: a request past its first await, a
timer, a turn that ends. Two lines can so name the same time. The CPU counts every thread of the process, Workers included, so it hints at
the cause without settling it: far below the stall's length suggests the core
was not running (a starved CPU, swap, a blocking system call); close to it,
unlabelled JavaScript or SQL, or a Worker busy while the main thread waited.

`EXPLAIN QUERY PLAN` over the 1,060 distinct statements the core test suites
run, captured that day, found one full scan of `turns` on the event loop:
`sessionReferenced`, asked before each provider session file is removed
(deleted threads, a dropped background compaction, the transcript passes).
The deletion purge asked it for every session of an expired family in one
synchronous loop. Indexes on the session each turn's `execution` and
`checkpoint` name replace that scan: `bun bench/session-referenced.ts 200000 20`
went from a median of 193.5 ms (max 324 ms, 4.1 s for the 20 asks) to under
0.2 ms. Building both indexes on those 200,000 turns took 750 ms, once, at the
first start of a core that has them.
The same question went on reading all of `threads` and `settings`, 6,900 pages
and 18 ms in memory on a journal of 14,357 threads (2026-12-23), until an index
on `threads (session_id)` and a range of keys replaced both.

The index of the transcript archive had a rollback journal, whose commits each
wait for the disk several times over: 35 ms on a busy btrfs server, on the
event loop, up to a second when the disk is loaded. There, filing 45
conversations held the loop for 5.5 s in all, and noting whose files they were
for 1.8 s in one go. With a WAL checkpointed from a Worker the same writes take
12 ms and 2 ms; the pass waits for the disk itself, 8 ms at a time and off the
loop ([the pass](transcripts.md#the-pass)).

On a 17 GB journal whose disk took 10 to 15 ms per page, the length of a stall
is the number of 4 KiB pages one tick reads. On 2026-12-23, counting them on a
synthetic 157 MB journal (heavy rows up to 10 MB, 4 expired families) named the
work that read the most in one go: the purge of the 4 families (13,806 pages in
one transaction), an incremental vacuum tick (4,066), the pass that moves old
pictures (2,598 for a 10 MB row), the statistics of the search index's own
tables (2,465), and requests that read a whole conversation. Each now reads
less, goes in slices or has its rows [read ahead by a
Worker](architecture.md#reading-ahead). With the journal out of the system's
cache on a Windows machine, the longest the loop was held went:

| Work | Before | After |
| --- | --- | --- |
| Purge of 4 expired families | 4,812 ms | 183 ms, over 153 turns of the loop |
| Incremental vacuum, one tick | 2,714 ms | 70 ms |
| Old pictures, a 2.4 MB row | 970 ms | 24 ms |
| Planner statistics | 286 ms | 31 ms |
| `threads.stats`, first count | 174 ms | 10 ms |
| `files.changes` | 141 ms | 18 ms |
| `threads.get` | 96 ms | 17 ms |
| `delegation.get` | 52 ms | 13 ms |

Medians of 3 runs on an NVMe disk, one operation at a time; the effect on a
loaded server was not measured. `agents.snapshot` (4 pages) and `usage.history`
(3, already in a Worker) read little and are unchanged.

A page of 10 messages of another agent's conversation, against `476ab7c78`,
which already read it from the end on the event loop. On 2026-12-23, on the same
machine, out of the system's cache, medians of 5 runs over a conversation of
3,000 messages with 40 KB answers; the ranges span a journal in incremental
auto-vacuum and one without:

| Page | Answer before | Answer after | Loop held before | Loop held after |
| --- | --- | --- | --- | --- |
| The newest | 9 to 10 ms | 21 to 22 ms | 9 to 10 ms | 1 ms |
| 1,500 messages back | 647 to 1,006 ms | 222 to 236 ms | 647 to 1,007 ms | 8 ms |
| 2,900 messages back | 1,170 to 1,871 ms | 399 to 408 ms | 1,170 to 1,871 ms | 14 ms |

The newest page waits about 10 ms more for the Worker to start, unless it
already runs.

## Concurrent agent stress

```sh
bun run test:stress
bun run bench:stress --threads 1000 --concurrency 64 --clients 12 --output stress.json
bun run bench:stress --threads 1000 --concurrency 64 --clients 0 --output stress-solo.json
```

These are offline tests on fresh temporary data directories. The benchmark
checks every streamed answer and persisted turn, workload concurrency, mass
cancellation, a reader reconnect and recovery after killing the core. It runs
both six turns at a time and the requested concurrency, bounded by the load
generator rather than scheduler quotas. Cancellation and crash scenarios start
all 1,000 long-running turns together. Mass cancellation covers both cold and
already-used threads, and verifies their stopped history after recovery. Additional readers
alternate local connections with compressed, paced remote connections.
An independent process probes HTTP health, so parsing the load generator's
WebSocket frames cannot delay the observer. Mass start/stop phases record
accepted starts and health too, including diagnostics when an RPC expires.

`test:stress` checks 24 real child processes across the scripted ACP, Codex
and pi protocols, warm reuse, simultaneous stops and recovery after agent
exits. It also opens the production UI in a hidden browser with 1,000 sidebar
threads and a 256-turn burst, checks a foreground reply and writes desktop and
phone captures. `BOITE_STRESS_ARTIFACTS` selects the capture directory.
An HTTP 503 fixture verifies that failed health checks mark both the scenario
and the overall benchmark report failed even when every agent stops normally.
The benchmark's per-PID memory reads use Linux `VmRSS` or Windows working sets.
The separate snapshot-based process tree and continuous sampler still require
Windows.
The smaller six-process regression runs in the normal core suite and starts a
fresh core so earlier tests cannot hide a race in first-use imports.

Authenticated RPC requests rotate between connections in four-millisecond
slices. At most eight handlers per connection and 64 overall can wait on
asynchronous work. Each connection has two lanes: background, the slow reads
listed in `BACKGROUND_METHODS` next to the queue (pull requests, their files
and reviews, `git.status`, `git.diff`, `worktrees.list`, `providers.probe`,
`delegation.models` and `quotas.list`), and interactive,
everything else. Frames start in arrival order, but background requests hold
at most six of a connection's eight slots: once six run, the connection's
first queued interactive frame goes ahead of the background ones that wait.
`bun bench/saturated-ui.ts --throttle=6 --probe-delay=800 --runs=5` measures
a thread read behind eight model refreshes over one connection, then drives
the production UI in headless Chrome with a sixfold CPU slowdown. It checks
the chosen model against the core, waits for each conversation's last answer
and reports the first frame with that answer and the last change of scroll
position or height before three stable frames. Add `--capture` for desktop
and phone screenshots in `tests/e2e/.artifacts/saturated`.
Each lane keeps its own order. With eight 300 ms pull request reads queued, a
`settings.get` behind them started after 302.7 ms before the lanes and 1.4 ms
after (`bun test test/frame-queue.test.ts` in `packages/core`, 2026-11-15). Authenticated agents can occupy at most 48 of those slots,
leaving capacity for owner actions, paired clients and authentication while
agents wait for replies. Each connection retains at most 1,024 frames or 32 MiB of
text; the total stays below 4,096 frames or 64 MiB, including active requests.
A sender exceeding its limit closes with a reconnect reason. At the shared
limit, the largest queued contributor closes to leave room for other readers.
Active work keeps its capacity until completion or until its connection
closes; when only active work fills the shared byte limit, a new request is
refused. Disconnect and shutdown discard work that has not started. A
disconnect also gives back at once the slots and the byte budget of its
started requests, and aborts the `signal` their handlers get in `RpcContext`:
a handler stuck on a gone client no longer holds one of the 48 agent slots,
and a wait that serves only that caller stops. Work the handler must finish
goes on as detached: it keeps its byte budget until it really ends, and its
late end frees nothing twice. A handler that ignores its signal could
otherwise pile up, eight more for each reconnection, so detached work has caps
of its own that mirror the active ones: 48 for agents and 64 in all
(`MAX_AGENT_DETACHED`, `MAX_DETACHED`). An agent starts a request only while
fewer than 48 of its kind run detached, which keeps active and detached agent
handlers under 96 together, and any request under 128. Past a cap a new
request is refused at once, never queued, with an `Unavailable` error that
says how many requests of closed connections still run and names their
methods with counts (`browser.command x40, threads.wait x8`); the first
refusal of each episode logs an `rpc.detached-refused` warning with the same
counts. Requests are admitted again as soon as the detached work drops under
the cap. A handler that honours its signal, such as `browser.command`, leaves
the detached count as soon as its client leaves
(`packages/core/src/server/frame-queue.ts`).
The prompt and its queued status commit together before its driver starts.
The running turn and thread status share a second transaction before driver
startup. The finished
turn and final thread state also commit together; awaited driver work and
pending moves stay outside these transactions. In-process listeners stay
synchronous; network notifications wait for commit and are discarded on rollback.
Pending wakes, completed activity dismissal and stopped-child admission change
in memory only after the queued prompt commits.

Scheduler notifications publish the newest snapshot in each 16-millisecond
window. Other events go out as soon as their storage writes commit.
`scheduler.get` always reads the current state.
The core constructs one snapshot per microtask batch. Enqueue checks the new
turn; settings changes and completions reconsider the held queue. Queued
diagnostics remain ordered before start, stop and drain.
Sidebar pull-request lookups share requests for the same thread and run four
at a time per client. A manual refresh goes ahead of background lookups, so
mounting or remounting thousands of rows cannot flood the RPC connection.

Desktop and phone navigation keep the full thread model but mount only the
visible rows once a list exceeds 80 entries. Measured heights, six rows of
overscan and machine-qualified keys preserve scroll anchors as rows change.
Keyboard navigation reaches unmounted entries; search still addresses the full
model. Parent move eligibility uses one reactive index instead of scanning the
thread list for every mounted card. Closing the command palette retains its
last results for the closing animation and stops ranking until it opens again.

The [task manager](trace.md#agent-task-manager) reads cached snapshots. Its
two-second refresh does not sample processes itself. Linux TCP collection uses
one lazy Worker, outside the core event loop, while any visible client holds a
lease. Transport failure preserves that demand and retries on existing sample
ticks with bounded backoff; a missing Worker response has a two-second deadline.
Worker transport recovery starts a new observation interval.
A failed native TCP dump displays unavailable. If the next valid dump has the
same socket and process identities, its actual counter delta spans the elapsed
interval since the last valid reading.
Linux load samples share the registered-root ownership index until a process
is added or removed. A missing sample discards its detailed resource baseline,
so a returning process starts a new interval.

Merged-PR archive maintenance inspects at most 128 thread rowids per pass and
admits at most eight proof lookups. Its cursor advances over blocked roots,
with a fixed end rowid per cycle so new rows and replacements cannot keep the
scan chasing the tail. Initial SQLite column checks avoid hydrating unrelated
history; selection yields every eight rows and shares a scheduler snapshot only
within that synchronous group. Family, input, result and checkout guards remain
fresh after asynchronous validation and immediately before the archive write.
Large retained families and unindexed branch-holder checks can still cost more.
Proofs share one `git remote -v` and one page of PRs per repository with the
sidebar badges, and a thread without a merged PR waits 5 minutes, then up to
an hour, before its next proof. Four unmerged worktree threads cost 2 processes
on the first pass and none on the next ones, against 12 and then 8 a minute
before ([bench/results/2026-10-15-perf-git.md](../../bench/results/2026-10-15-perf-git.md)).
Those counts hold for a repository with fewer than 100 PRs, whose page is
complete. On a full page, a thread whose branch the page does not show also
walks its checkout's status and reads its branch alone before a proof.

Short git reads (30 seconds or less) share eight slots per core; a read waits
for a free one before its git starts, and the wait does not count against its
deadline. The Changes panel sends the rename origin its list gave, so
`git.diff` runs one `git cat-file --batch -z` instead of a status walk and
three gits: 24.2 to 5.9 ms on a 500-file repository. `worktrees.list`
describes four worktrees at once and resolves only the threads of the project
and of its folders: 50 worktrees list in 279 ms instead of 606 ms.

The [dated stress report](../../bench/results/2026-09-29-resources.md#stress-measurements-2026-09-29-and-2026-09-30)
preserves the Windows Bun 1.4.2 runs, tables and failed 1,000-start attempts from
2026-09-29 and 2026-09-30. These fixtures do not establish a supported real-agent
count, provider quota, native shell performance or physical-phone behavior.

## Load on press

`bun test tests/e2e/press-preload.test.ts` opens sidebar threads in a hidden
browser on the fake core with a simulated 200 ms round trip
(`?fake=1&rtt=200`), the mouse button held 120 ms, and times the release to
the thread's messages in hand, each sample on a fresh page with nothing cached.
On 2026-10-12 in the Linux container, three runs of four samples each: a plain
click had medians of 222, 230 and 232 ms, and Load on press 95,
96 and 100 ms. The Windows CI job measured medians of 225 and 92 ms the same
day. The press saved about the 120 ms it was held, up to one round trip. The fake does not delay pushed events or model payload size, and a real
core adds its own handling time to both paths.

## Read ahead when idle

`bun test tests/e2e/idle-preload.test.ts` loads the fake core in a hidden
browser with a simulated 200 ms round trip (`?fake=1&open=recent&rtt=200`),
leaves the page idle 3 s, clicks the first sidebar thread that is not open,
and times the release to the first message drawn in the timeline, four
samples each on a fresh page. On 2026-11-16 in the Linux container
(`BOITE_E2E_BROWSER=chrome-headless-shell`, under `nice`), the code before
the read-ahead had medians of 261 and 257 ms, the loading view shown every
time; with it, four runs had medians of 115, 59, 38 and 55 ms, the loading
view never shown. The spread after is the timeline's own drawing time. The
fake does not model payload size, and a real core adds its own handling time
to the cold path.

## Open after a reload

`bun test tests/e2e/thread-snapshots.test.ts` loads the fake core in a hidden
browser with a simulated 200 ms round trip
(`?fake=1&rtt=200&coreid=snapshot-bench`, the id kept across reloads), opens
`t-descriptors`, waits 2.5 s for its snapshot to be written, reloads the page
and times the call that opens the thread again to its first message drawn,
four samples. On 2026-11-16 in the Linux container
(`BOITE_E2E_BROWSER=chrome-headless-shell`, under `nice`), origin/main
(7d3bdee43) had a median of 226 ms [223, 227, 226, 224], the loading view
shown every time; with the snapshots, 33 ms [17, 33, 15, 34], the loading view
never shown. The fake does not model payload size; the time after is the
IndexedDB read, the decryption and the timeline's own drawing.

## Back into the last conversation

`bun run bench/startup-restore.ts` times the launch people do every day: the
app opens again on the conversation left open, on a device that keeps its
encrypted copy. The real core holds the 200-message conversation of
`tests/e2e/lib/long-thread.ts`. Each run is a fresh browser profile that opens
it once, waits until the copy is written and a startup list kept after the open
names that conversation (the store's `boite:startup-list` mark), then starts
again, measured from navigation start:

- desktop: a browser at 1280x900 with the owner's token. It is not the desktop
  app, which loads its UI from itself, with no entry page or service worker;
- phone: 390x844, paired, its CPU slowed 4 times as in `ui-latency.ts --cpu 4`.
  It taps the conversation's row when it opens on its list, then the field,
  each once it has stopped moving (a fade does not count).

Each runs on loopback and behind a relay that adds 150 ms of round trip to the
entry page and the socket; the service worker serves the cached assets. The
relay does not delay the TCP handshake, so the slow link's times are a floor.
A phase counts from the start of the first animation frame that shows it.
A run keeps the key only if the long conversation's transcript was drawn, the
field's first input event left that conversation's field holding the key
alone, and that conversation's field still does so at the end. The field may
take the key before the transcript is drawn (desktop, slow link). The first tap takes the field only when the field's focus was seen after it.
The typed phase counts only a kept key: a lost one reads "never" in that row,
and its raw input time stays in the run's line and the JSON (`typedAny`).

On 2026-12-06, Linux container, `chrome-headless-shell`, production build of
`d2bfc2a4d`, 5 runs each, load about 3 on 14 threads,
medians in ms (worst run in brackets):

| phase | desktop, loopback | phone, loopback | desktop, +150 ms RTT | phone, +150 ms RTT |
| --- | ---: | ---: | ---: | ---: |
| first contentful paint | 40 (48) | 68 (68) | 192 (204) | 236 (380) |
| socket open | 116 (122) | 389 (393) | 413 (415) | 965 (974) |
| first frame from the machine | 120 (127) | 469 (474) | 565 (566) | 1138 (1165) |
| phone on its list: row tapped | never | never | never | 979 (987) |
| transcript drawn | 270 (274) | 987 (992) | 412 (413) | 1438 (1454) |
| composer drawn | 270 (274) | 987 (992) | 346 (349) | 1198 (1220) |
| composer focused (phone: tapped) | 254 (257) | 1133 (1164) | 335 (337) | 1665 (1720) |
| typed key in the composer | 276 (289) | 1159 (1185) | 350 (353) | 1687 (1807) |
| store ready (`boite:ready`) | 129 (135) | 511 (515) | 757 (761) | 1574 (1589) |
| Send live with the key typed | 283 (296) | 1169 (1195) | 767 (773) | 1723 (1842) |
| field moved after it was drawn, px | 0 (0) | 0 (0) | 0 (0) | 0 (0) |
| first tap on the field took it | - | 5/5 | - | 5/5 |
| effort chip drawn with the field | 5/5 | 5/5 | 5/5 | 5/5 |
| typed key kept | 5/5 | 5/5 | 5/5 | 5/5 |

On the desktop over the slow link the key goes in at 350 ms, before the
transcript at 412 ms. Runs of earlier revisions of this change, on
2026-12-05 at loads about 3 to 7, kept every cell at 0 px moved, 5/5 keys
kept and 5/5 first taps, with the phone's typed key on the slow link between
1499 and 1602 ms; at load about 12 the phases ran 10 to 50% later, as the
load does.

What the numbers show:

- On a phone on the slow link, the field used to rise 48 px after it was
  drawn. The saved copy held the conversations but not the agents, so the
  composer drawn from it showed a grey model chip and no effort control. When
  the machine's agents and models came, the model's name and the effort
  control filled in and, below 420 px, the row no longer fitted: the context
  ring wrapped onto a second line. A tap aimed at the field in that gap
  reached the effort control instead. The copy now also keeps the agents, the
  accounts and the models of the open conversation's account
  (`StartupList.agents`), so the row is drawn whole from the copy and stays
  as it is when the machine answers. Before and after builds, alternated
  three runs at a time, each a production UI build copied into
  `packages/ui/dist` before
  `BOITE_E2E_PREBUILT_UI=1 bun run bench/startup-restore.ts --runs 3 --only phone --link slow`,
  four rounds each. The after build is commit `3599087ba`; the before build
  is the same tree with `connection.svelte.ts`, `startup-list.svelte.ts` and
  `thread-snapshots.ts` taken from `dd5f743bd`; the bench is the one of
  `ff3433151`. The bench now keeps a key only in the conversation its field
  names (`data-composer-thread`), which neither build has: rerunning this
  comparison takes `git show ff3433151:bench/startup-restore.ts`.

  | phone, +150 ms RTT | before | after |
  | --- | ---: | ---: |
  | field moved after it was drawn, px, CPU 4x | 48 (48) | 0 (0) |
  | typed key kept, CPU 4x, 12 runs | 3/12, others reached composer-effort | 12/12 |
  | composer drawn, CPU 4x | 1088 (1194) | 1106 (1317) |
  | transcript drawn, CPU 4x | 1275 (1506) | 1280 (1428) |
  | typed key in the composer, CPU 4x | 1445 (1720), the 3 runs that kept it | 1510 (1738) |
  | field moved after it was drawn, px, CPU 1x, 5 runs | 48 (48) | 0 (0) |
  | typed key in the composer, CPU 1x, 5 runs | 743 (761) | 741 (750) |

  The other phases do not change beyond the run-to-run spread. The before
  build's typed key, 1445 (1720) ms in the 3 runs that kept it, is not a
  baseline: those are the runs whose tap came before the move, and a
  sequence that keeps only them reads faster than the after build, whose
  every run types. At full CPU speed the tap comes after the move, so every
  key went in before as well.
- On a phone the main thread is busy without a break from the first script
  to the conversation drawn, about 990 ms on loopback with the CPU slowed 4
  times. The machine is ready at 511 ms; the next 476 ms build the first
  screen. A `--profile` of the phone launch on 2026-12-05, read with source
  maps, spreads it over Svelte's runtime building the app, the
  conversation view and its message list (about 120 ms for the rows); no part
  dominates, so there is no contained fix there.
- On desktop loopback the machine answers within 120 ms, while the first
  screen is still being built, so its live data lands first: the composer is
  drawn about 150 ms later, once the store has handled the machine's answers
  (its page of the conversation is about 130 KB). On the slow link the saved
  copy draws the composer at 346 ms, 219 ms before the machine's first frame,
  and Send turns live with the machine's page, 10 ms after the ready mark.
  The key goes in at 350 ms, 215 ms before the machine's first frame; on
  loopback it waits for the machine's answers and goes in at 276 ms.
- A phone on the slow link opens on its saved list, then the conversation
  slides in after the row is tapped: its composer is drawn about 220 ms after
  the tap, and the tap on the field lands about 470 ms later, once the 220 ms
  slide has ended and the field has stopped moving.
  On loopback the machine answers before the list is placed, and the phone
  opens on the conversation itself.

### On a folder of thousands of conversations

`bun bench/heavy-journal.ts <boite> <folder>` writes a journal of 7,025 listed
conversations, and `--folder <folder>` restores the first of its list. On
2026-12-24, a shared Linux runner with 4 processors, 4 runs each, the interface
of `59a0a8b4a6` and this one (`--against`) in turn on one core built with the
`quick` profile, medians in ms (worst run in brackets):

| phase | desktop, loopback | phone, loopback | desktop, +150 ms RTT | phone, +150 ms RTT |
| --- | ---: | ---: | ---: | ---: |
| transcript drawn, before | 1576 (1972) | 2512 (2568) | 1189 (1222) | 4920 (5446) |
| transcript drawn, after | 711 (770) | 2638 (2797) | 917 (1231) | 2319 (2504) |
| store ready, before | 653 (659) | 2074 (2110) | 3260 (3278) | 8853 (9010) |
| store ready, after | 469 (534) | 2205 (2260) | 1264 (1753) | 1899 (1933) |
| Send live with the key typed, before | 1657 (2090) | 3112 (3186) | 1401 (1432) | 6219 (6302) |
| Send live with the key typed, after | 789 (846) | 3091 (3306) | 1156 (1589) | 2483 (2743) |
| longest the page was held, before | 1046 (1439) | 2754 (2868) | 643 (661) | 2553 (2572) |
| longest the page was held, after | 346 (354) | 953 (1062) | 309 (419) | 832 (1000) |

- The copy used to stop at 2 MiB of text, some 1,500 of these rows of 1,413
  bytes, so each launch read the whole list again. Packed, all of them fit
  ([machines.md](machines.md)), and a launch asks only for what changed since:
  1,456 bytes for a list of 2,825.
- A project draws its rows once it is placed on screen, and the copy is written
  a row at a time between frames, where it used to hold the page in one piece
  after Send was live.
- The phone on loopback gained only its shorter holds: the machine answers while
  the copy is still being read, and the first picture held the page past the
  250 ms a launch waits for that reading, so the whole list was read again.
  That wait now counts a free page's time (`StartupListState.#restored`). On
  another runner of the same kind, 5 runs each, Send live was 1966 (2789)
  before and 2086 (2237) after: one run of five read the whole list before,
  none after.
- What still holds a phone is the first screen itself, on a processor slowed 4
  times: on 2,825 conversations, 140 ms to put the copy in place, 290 ms to
  build the navigation, 90 ms for its first layout and 70 ms for the first rows
  (a `--profile` of the same day). No part dominates, and nothing on screen
  takes a tap before it ends.
- The mochis at the sidebar's head are not in the copy: they are asked for once
  the settings came, and push the list down when they are drawn. A connection
  after a cut asks for them again (`AgentDirectory.refresh`).

### On an agent that names a model's scale late

`--agent acp` runs the same launch with the conversation on the ACP fixture
(`packages/core/test/fixtures/acp-agent.ts`) on its `fake-smart` model at
`high`. Like OpenCode, it names a model's effort scale only once a session is
on that model, so its general list gives `fake-smart` no scale and a second
read for that model alone does. Before each measured launch the bench changes
the agent's descriptor and puts it back, so the machine forgets every list it
read, as after a restart, while the device's models cache still matches the
agent. The "effort chip drawn with the field" row says whether the effort
control was on screen in the frame the field first was reachable.

On 2026-12-05, same container, 5 runs each, before and after builds run one
after the other with
`BOITE_E2E_PREBUILT_UI=1 bun run bench/startup-restore.ts --agent acp --runs 5`:

| | desktop, loopback | phone, loopback | desktop, +150 ms RTT | phone, +150 ms RTT |
| --- | ---: | ---: | ---: | ---: |
| field moved after it was drawn, px, before | 0 (0) | 48 (48) | 0 (0) | 48 (48) |
| field moved after it was drawn, px, after | 0 (0) | 0 (0) | 0 (0) | 0 (0) |
| effort chip drawn with the field, before | 5/5 | 0/5 | 5/5 | 2/5 |
| effort chip drawn with the field, after | 5/5 | 5/5 | 5/5 | 5/5 |
| first tap on the field took it, before | - | 4/5 | - | 4/5 |
| first tap on the field took it, after | - | 5/5 | - | 5/5 |
| typed key kept, before / after | 5/5, 5/5 | 4/5, 5/5 | 5/5, 5/5 | 4/5, 5/5 |
| typed key in the composer, after | 377 (445) | 1597 (1900) | 453 (483) | 2850 (4052) |

The machine's load was 15 during the before runs and 28 during the after runs,
from other work: the times are not comparable between the two and are given
for the after build only. The counts are what changed. Those runs started
the measured launch a fixed 2.5 s after the open; the bench now waits for the
store's `boite:startup-list` mark naming the conversation and its model's
effort scale. On 2026-12-06 that bench, `--agent acp --only phone --runs 5`
on `d2bfc2a4d`, at load about 3, kept 0 px, 5/5 chips,
5/5 first taps and 5/5 keys. The key was typed at 1206 (1218) ms on loopback
and 1711 (1831) ms on the slow link; Send was live at 1216 (1229) ms and
1746 (1865) ms, within 2% of the same bench on `5a02d3ac6` that day (1185
and 1684 ms typed).

Two causes put the phone's field 48 px off, both on the way the models
reach the composer:

- The plain models cache was read back only when the account list answered,
  and compared with the providers then on screen. When the account list came
  first, the providers were still empty, the cache was refused, and the
  composer was drawn with no model at all. It is now read back once the
  machine has sent both lists.
- The agent's general list, answered by a restarted machine, names no scale
  for `fake-smart`. The cache and the copy showed one; the answer took it off
  until the model's own read put it back, and the row under the field changed
  height each time. The scale the list on screen showed
  now stays drawn until that read answers, whatever list showed it: the copy,
  the cache or an earlier answer ([machines](machines.md)).

Desktop is unaffected: at 1280 px the effort control fits on the same row,
so the field does not move when it comes and goes.

### Not measured

- The Android app. It loads its own `--mode mobile` files in Android's
  WebView, with no service worker and no entry page to fetch
  ([android-native](android-native.md)). The phone cells run the web bundle in
  Chromium at phone size with a slowed CPU; they share the store, the
  composer and the row that moved, not the WebView's start or its file
  loading. Measuring it needs an arm64 phone on `adb`, which this run did not
  have, and a build whose WebView a DevTools client can drive: the CI's APK is
  a release build of a `tauri` without its `devtools` feature.
- The desktop app. It loads its UI from itself in the system webview:
  WebKitGTK on Linux has no DevTools protocol for this bench to drive, and
  WebView2 needs Windows. Its start is in `bench/startup.ts`.

## Naming a long conversation

`bun run bench/retitle.ts` creates 5,000 messages containing about 40 MB of text
on a temporary core and regenerates the title with the offline echo driver.
It warms up once, then reports six samples. On 2026-09-22, the median fell from
103.08 ms to 0.26 ms after replacing a full history load with a journal iterator
that stops after the first user message and nonempty assistant answer.
This measures local history lookup and title persistence, not provider latency.

## A workflow's completion summary

`bun bench/workflow-notice.ts [--root <checkout>]` builds finished runs in memory
and prints the UTF-8 size of the summary their conversation reads. On 2026-11-07,
a run of 64 executions (a scan, 62 reviews of which 3 failed with a
2,000-character error, a report, every answer 4,000 characters) went from 52,367
to 19,992 bytes in Japanese and from 23,879 to 19,998 bytes in French once the
whole summary was held to 20,000 bytes. A three-step run stayed at 637 bytes,
byte for byte the same. Fitting a large run takes about 2.3 ms, once per run.

## Persistent-agent history

`bun run bench/agents-snapshot.ts [steps]` gives one agent's thread a finished
turn per step (prompt and answer, a third of them routine wakes, one in six
quiet, each with its cost) and leaves a 20 KB work row of the older agent model
per step in `agent_entities`, on a temporary core. It then reads
`agents.snapshot` over RPC and looks up the agent of its thread, six samples
each after a warm-up. On 2026-10-23, at 2,000 steps, on Linux:
snapshot 1,018 bytes, median 8.15 ms, and 2.39 ms once the last answer walks
the thread's own index (below); thread lookup median 0.010 ms. The
snapshot no longer carries history: the conversation is the thread's, paged
like any thread, and the status (today's turns and spend, the last answer)
reads the turns table with SQL instead of loading the thread.

The older model measured, on 2026-09-24 at 2,000 steps, 43.0 MB and 351.78 ms
on main `11631eb` and 121 KB and 3.66 ms with a bounded snapshot of messages,
memories and work.

### Ten agents at weeks of scale

`bun run bench/agents-load.ts [turns-per-agent]` gives 10 agents 5,000 turns
each, a desk of 100 watched threads (a third with a linked pull request), 10
routines each and 20,000 rows of the older agent model, then counts the SQL
statements each step runs by wrapping `db.query`. On 2026-10-23, on this Linux
LXC, before and after the desk and status reads were batched:

| Step | Before | After |
| --- | --- | --- |
| `agents.snapshot` over RPC | 407 ms, 4,106 statements | 29 ms, 96 statements |
| One agent's own snapshot | 71 ms, 415 statements | 3.0 ms, 14 statements |
| Context block, turn that sends nothing | 7.0 ms, 298 statements | 0.8 ms, 7 statements |
| Context block, fresh session (5.7 KB) | 7.8 ms, 296 statements | 2.0 ms, 9 statements |
| Stall check, every 10 s | 13.5 ms, 1,000 statements | 0.13 ms, 1 statement |
| `turn.finished` of a thread in an entrusted project | 3.4 ms, 35 statements | 1.1 ms, 15 statements |
| Idle core with 10 agents | 86 statements/s | 3.2 statements/s, as with none |

The snapshot stays 353 KB at this scale: every agent's desk rides in it. The
batching: a desk's threads are one `listThreadsIn`, their linked pull requests
one `settings` read, those of the threads they delegated one recursive read
over `threads_parent` for the desk threads that linked none (on 2026-11-15,
read-only on a copy of a real journal of 1,864 threads, Windows: 0.05 ms for
one desk thread, 1.9 ms for the 100 threads that delegated most), the stall check one read of the threads at work, the
context block reads the desk only when it goes out, the last answer walks
`turns_by_thread` (SQLite picked `turns_by_status` and read every done turn of
every thread, 31 ms per agent), today's sums go through `turns_by_thread_queue`
and are kept per thread until a turn or row of that thread changes.
`agents.changed` goes out once a second while an agent works (6 in 6.1 s of 20
parts a second). The 500 ms agents tick costs 5 µs and no statement when
nothing is due.

## Usage page

`bun bench/usage-history.ts [--root <checkout>] [--dir <dir>]` writes a
synthetic journal (1,800 threads in 40 projects, 110,000 turns over 100 days,
ten messages each, 1.2 GB) into a journal the measured core creates, then reads
`usage.history` over 7, 30 and 90 days: once after dropping the file's pages
from the OS cache (cold, Linux), then the median of 5 (warm). `--root` measures
another checkout on the same rows. On 2026-11-19, on boite-m1 (Linux, Bun
1.4.4) under a load average of 27 to 36 on 16 threads, two alternating runs
each, `29a4c974b` before `usage_slots` and this branch after:

| Range | Before, cold | Before, warm | After, cold | After, warm |
| --- | --- | --- | --- | --- |
| 7 days | 557 to 624 ms | 84 to 103 ms | 81 to 364 ms | 19 to 34 ms |
| 30 days | 1,724 to 1,813 ms | 462 to 507 ms | 294 to 968 ms | 131 to 156 ms |
| 90 days | 5,437 to 6,499 ms | 2,060 to 2,898 ms | 1,935 to 4,348 ms | 408 to 445 ms |

Building the slots for these 110,000 turns took 9.9 s, once, in migration 53.
The synthetic turns are spread over many threads at once, so the slots hold
105,359 rows for 110,000 turns: a journal where a few threads run at a time
folds more turns into each row. What is left is about half the slots read and
half the thread ranking, which still sums the turns themselves.

## Message search

Schema 54 adds `message_search_keys` and two FTS5 indexes, `messages_fts` (word
and prefix) and `messages_fts_infix` (trigram). On SQLite 3.43+, both tables use
`content='', contentless_delete=1` so message bodies are not stored twice; on
older system SQLite builds (such as macOS 13 with SQLite 3.39.5), both fall back
to standard FTS5 tables so startup migration still succeeds. For
`messages_fts_infix`, builds lacking `trigram remove_diacritics 1` (SQLite
3.34 to 3.44, including macOS 13 to 15) fall back to plain `tokenize='trigram'`
so substring search remains active, and the table is skipped only if the
`trigram` tokenizer itself is unavailable. `threads.search` runs in a worker on
a read-only connection, ranks at most four candidates per thread
(`position <= 4`) in one bounded query (`LIMIT` 400 to 1,600) per pass without
`OFFSET` rescans or nested `MATCH` joins, overlays `streaming_parts` by
`part_index` on top of `messages.parts`, and skips the prefix and infix passes
once the exact pass fills the page with higher-scoring matches. Very long
threads with many matches for a common word may stop inspecting candidates
beyond their top four BM25 hits per pass. While a response streams,
`refreshStreamMessageSearch` updates the message's FTS rows only on flushes
where searchable text or an attachment name changed, skipping tool and
thinking deltas. The attachment index uses file names without directories.
The `message-search:attachments` setting records the trigger replacement.
That update also restarts the background scan for existing attachments.

The find bar (`FindBar.svelte`) counts the matches of the messages it holds,
and a long conversation opens on its last page. With the `messageFind` feature
it asks `messages.find` for the messages of the whole conversation that hold
every word of the query, newest first, and counts in those the window lacks
with the same `findHits` (`lib/find-whole.svelte.ts`). An answer stops past
256 KiB, or 4,000 messages read, and gives the cursor of the next in `before`.
It carries the texts, plans and titles a search reads; any other part is an
empty thought, so part indexes hold. Until the last answer the bar says
"Searching" rather than "No match". A match outside the window reads the page
around it with `messages.list` before the bar goes there. A core without the
feature is searched in the loaded messages alone.

Migration 54 creates the empty tables and their triggers only. The messages
already in the journal are indexed after startup by
`scheduleMessageSearchBackfill` (`journal/retention.ts`): 30 s after start, then
one batch per 250 ms tick, sized by a `Pace` to about 40 ms, resumed from the
last message id kept under the `message-search:indexed-through` setting. Search
finds an old message once its batch has run; the triggers index every message
written since the migration. Building the index inside the migration held
startup for 136 s on a 14 GB journal (102,000 messages, 61,000 visible), past
the 30 s health check of a server update, which then rolled back every time.

`bun bench/message-search.ts` builds synthetic 120,000-message journals of
~900-byte messages (`125.3 MB` before migration 54, WAL truncated before and
after; most of the +272 MB growth is the trigram index), times migration 54,
the backfill at its largest batch of 400 messages, and representative queries.
On 2026-11-29, Linux, Bun 1.4.4:

| Journal shape | Size after backfill | Migration 54 | Backfill, all batches | Longest batch of 400 | Common word (`deploy`) | Short + word (`the error`) | Substring (`ploy`) | Worst-case 3-pass (`test the build`) | Miss (`xyzzynotfound`) |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| 120,000 messages, 20 threads | 396.8 MB | 9 ms | 34.2 s | 396 ms | 237.2 ms | 349.9 ms | 225.4 ms | 257.1 ms (4 hits) | 1.0 ms |
| 120,000 messages, 500 threads | 397.0 MB | 11 ms | 40.9 s | 749 ms | 220.9 ms | 246.0 ms | 232.1 ms | 132.9 ms (20 hits) | 1.1 ms |

## Local and remote connections

The core decides per connection. A WebSocket whose `Host` header is
`127.0.0.1`, `localhost` or `::1` is the shell or a browser on the same
machine: frames are uncompressed and deltas leave immediately. Other `Host`
values enable compression and delta batching.

- Every frame is deflated. Bun runs permessage-deflate without context
  takeover, which takes a 30 KB JSON answer to 1.6 KB. The mode with a shared
  context was measured too and rejected: on Bun 1.4.2 it shrinks small frames
  ten times but only Huffman-codes a large one, 30 KB to 20.9 KB. The Rust core
  keeps the context both ways, at zlib's level 6: opening a long conversation
  takes 18.4 KB, where it took 26.2 at level 1 and takes 21.6 with Bun. A piece
  of 16 KB costs 0.65 ms of one processor instead of 0.2, and holds a road of
  1 Mbit/s for 128 ms when it is not compressed.
- The text of an answer opens at once: each text part's first sentence leaves
  as it is written, ended by a stop and a space or by the first line break.
  After it, text is held per message part and leaves at each blank line, one
  whole paragraph at a time, and at the latest 250 ms after the first character
  held, so a long paragraph, a code block or a list never stalls. A thinking
  part's deltas and a tool's streamed input are held for 80 ms and joined per
  part. A small deflated frame keeps about 84 % of its size, so fewer and
  larger frames are what saves bytes while text streams. Held deltas always
  leave before any other event, a tool call included, and before any response,
  so the order on the wire stays the order of the turn.

  `bun run bench/bandwidth.ts --only reply --runs 7` streams a fixed 933
  character reply (paragraphs, a code block, a list) at about 270 characters a
  second behind a 150 ms round trip. On 2026-11-16, Linux, medians of 7 runs:

  | text pacing | first word | first sentence | delta frames | longest wait | down KB |
  | --- | ---: | ---: | ---: | ---: | ---: |
  | 80 ms window, before | 259 ms | 443 ms | 39 | 101 ms | 15.2 |
  | sentence, paragraphs, 150 ms cap | 186 ms | 381 ms | 28 | 201 ms | 13.9 |
  | sentence, paragraphs, 250 ms cap | 194 ms | 380 ms | 22 | 283 ms | 13.1 |
  | sentence, paragraphs, 400 ms cap | 182 ms | 365 ms | 19 | 404 ms | 12.7 |
  | sentence, paragraphs, 600 ms cap | 190 ms | 375 ms | 16 | 601 ms | 12.3 |
  | sentence, paragraphs, 1000 ms cap | 189 ms | 378 ms | 15 | 731 ms | 12.2 |

  The cap is where the frames stop falling fast: 150 to 250 ms takes 6 frames
  off for 82 ms more of the longest wait, 250 to 400 ms only 3 for 121 ms more.

The bounds of this section are those of the TypeScript core. Those of the Rust core
are in [its own page](rust.md): it sends an answer of any size, in pieces to a
client that asks for them, and cuts the long texts of an error.

The core checks each complete RPC response against 16 MiB of serialized UTF-8,
including its envelope, caller ID, turns, memory notices and other metadata.
An oversized result or error becomes a bounded `Refused` response with
`field: response`, the measured bytes and the limit, matched to the request.
The connection remains usable. A very large caller ID may require a smaller
matched refusal or a 1009 close when even that refusal cannot fit. A successful
response is serialized once; paced deltas still flush before it.

Each connection admits a frame only when Bun's `getBufferedAmount()` plus
that frame's serialized UTF-8 size fits within 32 MiB. Events also obey the
16 MiB frame limit; oversized events close with 1009. A socket whose last
`threads.get` with `open` asked for `compactTools` or `compactToolParts`
receives each finished tool call's `message.part` the way its pages carry it,
so a call that ends with a 30 MB output or Write reaches it as a preview
instead of closing it. With `compactFiles` or `compactImages`, the files and
large pictures of a live `message.started` (a prompt, an artifact) and of a
`message.part` are deferred the same way. A picture goes without its blur,
which is queued for the next page. A remote window opened this way received
4,273 bytes for a prompt with a 1 MiB picture, against 1,057,351 before
(`bun bench/fanout.ts`, 2026-10-15). A broadcast serializes each event once
per projection rather than once per socket: a 1 MiB tool output took 9.1 ms
to emit to four local sockets, against 19.0 ms before. A backed-up socket
closes with reconnectable 1013 after 10 seconds without draining, or before
a frame would exceed the byte budget. Further sends are ignored and timers
and pending parts are cleared. This closes only that client; the journal and
other connections continue. Reconnecting clients load a fresh thread snapshot.
The server's `backpressureLimit` is set to the same 32 MiB, so Bun never drops
a frame (its default is 16 MiB) below the budget the code enforces.

A relayed socket (`/group/relay/<core id>/rpc`) keeps the same budget: past
32 MiB unread, a dropped send or 10 seconds without a drain, it closes with
1013. The relaying machine dials the member's addresses 250 ms apart rather
than one after the other: with a first address that takes the connection and
never answers, the relayed hello was answered after 4,008 ms before and 253 ms
after (`bun test test/group-relay.test.ts -t "never answers"` in
`packages/core`, 2026-11-15). Its half to the member is pinged after 10
seconds of silence and closed with 1013 after 25, where Bun's 120-second idle
close was the only bound before (`test/group-relay-pipe.test.ts`, fake clock). It is deflated when its Host is not loopback, as a direct remote socket
is. `terminal.output` goes only to the connections that attached that shell
with `terminals.open` or `accounts.loginTerminal`; `terminal.exited` still
reaches every owner window.

When a socket backs up (Bun's `send` returns -1), subsequent frames stay queued
within these limits except `message.delta`, which is dropped. Catch-up tracks
at most 1,024 distinct parts and 16 MiB of UTF-8 keys before closing with 1013.
Pacing flushes at 1,024 parts or 16 MiB of serialized held frames, preserving
wire order without an additional transport queue. Text merged into a held
delta counts as 6 bytes per UTF-16 unit until that bound could cross 16 MiB;
only then is what is held serialized and counted exactly. On `drain` the core resends the text
parts those deltas belonged to, one `message.part` each, and nothing else: a
finished tool output in the same message never goes out twice. Deltas the bus
still holds are dispatched before that resend, so they fold into the part
instead of arriving after it as a second copy.

A request frame may carry `progress: true`. A response between 64 KiB and
16 MiB then leaves as chunk frames, each `\u001e{"id","bytes","total"}`, a
newline and a slice of the JSON, cut between UTF-16 surrogate pairs. The client
joins the slices and reports `bytes` against `total`, the core's own count of
the whole response. Slices go out as the socket drains, at most 1 MiB buffered
ahead, and every frame written meanwhile queues behind the last slice, counted
in the 32 MiB budget, so the order on the wire is unchanged. Bun's `send`
returned 0 (dropped) for a 31 MB frame with 29.8 MB already buffered on
2026-10-05; slicing keeps a long answer off that path. A slice resets the
call's 120 s timeout. The UI asks for progress on a first open's `threads.get`
when the core advertises `chunkedAnswers`.

### Reconnecting

A remote client checks and replaces its socket by the rules in
[machines](machines.md#connecting-a-machine); these are the times they give, on the
fake clock of `packages/ui/src/lib/ws-client-timing.test.ts`, with a handshake
of 100 ms (the socket opens after 50 ms, the hello is answered 50 ms later):

| From | To | Before (2026-11-15) | After |
| --- | --- | --- | --- |
| `resume()` after 30 s hidden, the old socket dead | ready | 4,100 ms | 100 ms |
| a ready socket's close | first retry | 1,000 ms (800 to 1,200) | 188 ms (125 to 250) |
| the last frame of a socket that died silently, page in sight | ready on another | 35,100 ms | 14,100 ms |

The first row was the 4 s `hello` the old socket got before a new one opened;
away 8 seconds or more, the new socket now opens beside it. The third is the
idle probe, 12 seconds of silence instead of 25: when it stays unanswered for
2 seconds another socket opens beside the silent one, where the probe's whole
10 second deadline ran out before. A call that hears nothing for 3 seconds
starts the same probe, and so does an answer whose words stop in the middle
(`ws-client-pause.ts`).
Run with `cd packages/ui && bun x vitest run --silent=false
src/lib/ws-client-timing.test.ts`; the before column is the same file run on
the parent commit, where `resume()` ignores how long the page was away.

### Across a weak network

`bench/weak-link.ts` drives the built page in a Chrome of 390 by 844 with its
processor slowed four times, on a real core, across a road that the kernel
makes slow (`bench/lib/road.ts`: `netem` on the loopback, for the trip, the rate
and the losses). It takes `sudo`, on a machine that measures nothing else. From
the tap, median (worst) of 5 runs in turns on 2026-12-24, shared Linux runners
with 4 processors, 150 ms both ways together and 1 Mbit/s each way; "before" is
`8313407a7`:

| Case | Before | After | TypeScript core |
| --- | --- | --- | --- |
| a photo of 4 MB sent, first word of the answer | 18,367 (18,400) ms, 2,181 KB up | 7,286 (7,365) ms, 721 KB | 12,600 (12,743) ms, 1,448 KB |
| Stop while that photo goes up, until the turn ends | 10,698 (10,706) ms | 327 (550) ms | 10,661 (10,677) ms |
| a conversation with four pictures, the first of them (7 runs) | 1,980 (2,089) ms, 146.3 KB down | 1,422 (1,487) ms, 70.9 KB | 1,490 (1,620) ms, 87.2 KB |
| 200 messages with 3,000 tools, readable | 568 (586) ms, 26.2 KB down | 484 (522) ms, 18.4 KB | 548 (562) ms, 21.6 KB |
| the app opened again, its list | 1,482 (1,562) ms, 42.7 KB down | 1,407 (1,477) ms, 31.8 KB | 1,404 (1,528) ms, 35.3 KB |
| the app opened the first time, its list | 10,519 (10,685) ms, 1,172 KB down | 10,558 (10,772) ms, 1,162 KB | 10,569 (10,870) ms, 1,162 KB |
| the next words of an answer once the network is back, cut for 4 to 6 s and unannounced (10 runs) | 1,762 (2,784) ms | 1,166 (1,761) ms | 1,233 (1,922) ms |
| the same, cut for 41 to 43 s (10 runs) | 2,215 (3,862) ms | 1,733 (2,726) ms | 1,754 (2,418) ms |
| back after a minute in a pocket, where an answer came meanwhile (6 runs) | 746 (761) ms | 733 (736) ms | 819 (844) ms |
| how long the radio is up in two minutes with nothing happening, 60 ms and 5 Mbit/s (6 runs) | 99 (99) s | 45 (46) s | 46 (46) s |

A photo went up three times, for its draft and for the message; it goes once
now, in pieces that the core says it has, so that a Stop leaves between two of
them.
One that is taken out of the box leaves the road to the next: with the wrong
photo first (`--cases swap`), the first word comes after 6,216 (6,260) ms
instead of 10,676 (10,717), and 716 KB go up instead of 1,274.
Four fifths of a first opening are scripts.
A phone's radio stays up for about ten seconds after each frame. While nobody
uses the page it asks its core every 48 seconds instead of 12, and the core asks
only a client that said nothing for 55 seconds, where it asked every 30 before.

### Stream channels

A socket picks, per thread, what it receives of the streaming messages:
`text` (text and thinking parts and their deltas), `tools` (the tool cards,
their streamed input and status) and `liveOutput` (what a running call printed
so far). `threads.subscribe` and an opening `threads.get` carry `channels`;
none named means all three, a later call replaces them, and an unknown name is
refused with `InvalidParams` on `channels[<i>]`. A core that narrows advertises
`features.streamChannels`; an older core ignores the field. Every other event
of the thread (a message starting or ending, permissions, questions, a
finished call) is sent whatever the channels.

Without `liveOutput`, a running call reaches the socket once with its output
emptied and `outputDeferred` set, and a redraw that changed only the output is
not sent again (the core remembers the last such frame of up to 1,024 running
calls per socket). The finished call is sent as before and stays readable with
`messages.toolPart`. A channel turned back on is caught up before the
subscribe answer: the core sends the parts its streaming messages hold on
it, the running output included for `liveOutput`. Parts of messages that
already ended are not replayed; the next page carries them.

The desktop window names no channels, so it receives what it did before. A
phone window (`onPhone`, 720 px or narrower outside the shell) subscribes with
`text` and `tools`, and asks for `liveOutput` on a thread while at least one
card of a running call is open there (`StreamChannels` in
`packages/ui/src/lib/store/stream-channels.ts`); a reconnect asks the channels
it last asked. A `threads.get` page still carries a running call's output,
bounded by the driver's 4,000 characters.

For a 20 s command whose card is redrawn every second with its last 4,000
characters, then a short answer, a remote phone received 51,108 bytes after
deflate with every channel and 28,731 without `liveOutput` (44 % less), its
`message.part` frames carrying 85,677 bytes of JSON against 2,159
(`bun run bench/live-output-channels.ts`,
[results](../../bench/results/2026-11-07-live-output-channels.md)). The rest is
the turn's other events, which no channel holds back.

## What the UI asks for

- Returning to a recent thread selects its cached history synchronously. The
  subscription, unread acknowledgement and fresh snapshot run in the background.
  Unchanged messages and turns keep their identities through revalidation.
  If the snapshot only proves part of the held window, bounded pages
  start revalidating the rest at once. The snapshot's replacements appear
  while those reads are in flight. The completed window can wait for idle
  to reconcile, up to 100 ms or until visibility changes. Navigation
  cancels that wait.
  The cache retains up to 16 visits, at most 4 MiB of text per thread and
  16 MiB in total, with a 2,000-message bound per thread. The open thread
  maintains the weight of its held messages in blocks of 64. Those blocks
  stay with the held window, so a return can reuse them. A leave reuses the
  weights to reserve space or reject an oversized page. The cache
  projects eligible pages at idle or on a quick return. An unchanged page
  keeps its reactive row projection, message placement and slot totals within
  the visit bounds. Off-screen Markdown preparation starts at idle.
  Compacted pages and visits without a prepared projection keep a plain copy.
- Once a machine is ready and the page idle (`requestIdleCallback`, else
  1 s), its first sidebar threads are read ahead into the same cache
  (`IdlePreloads` in `lib/store/thread-preload.ts`): up to 4, one at a time,
  in the Recent order (pins, then the latest message), skipping the open
  thread, archived and incognito ones and those already held; 1 on a
  connection with `saveData`. Then those of 2 mochis, in the same order, none
  with `saveData`: 150 ms from the core, the first opening of one showed its
  messages in 254 ms, now in 54 (`bench/ui-latency.ts --moves --only threads
  --rtt 150`, medians of five runs, 2026-12-24, a shared Linux runner,
  4 processors). Each is the first page an open would ask, as a
  plain `threads.get` with a sync proof and no `open`, so it subscribes
  nothing. It enters the cache only where it fits without pushing a visit
  out. Nothing is read while a thread opens or a turn runs in the open one;
  an open or a drop drops the read in flight and the rest, and the reads left
  resume at the next idle moment after an open. Opening such a thread then
  paints at once and asks only for what came after the page, like any visit.
  An answer whose thread was deleted, archived, rewound or truncated while it
  was read, or is no longer one to read ahead, is dropped.
  Off under automation unless `__BOITE_IDLE_PRELOAD_TEST__` is set.
- A summary written over the open thread (`thread.updated`, a load tick)
  writes only the fields that changed (`patchFields`), so a tick that moves
  `load` alone wakes only what reads `load`.
- Cores advertising `threadSnapshots` receive one `threads.get` for an open.
  Its receipt includes pending cards, subscribes this socket, replaces the
  previous subscription and acknowledges unread content after a successful read.
  Older cores keep the four-call burst for subscription, snapshot and cards.
- A first visit requests 40 messages within 128 KiB (`maxBytes`,
  `INITIAL_PAGE_BYTES`), about one desktop screen, then pages by 120 within
  256 KiB (`READING_PAGE_BYTES`) as the reader scrolls either way. A list too
  short to scroll asks for the page beside it at once, again after each one
  lands, until it reaches 400 px past the viewport or the thread is whole
  (`fillShort` in `lib/reading-window.ts`). A hidden list, with no height,
  waits until it is shown. Once a page above has landed and
  the window is drawn, the row that was first is put back where it stood on
  screen: counting the new rows at their estimates had moved the text being
  read by 850 px at 1280x900 (`pullOlder`). A cached visit allows up to 200
  messages to catch up before falling back to a page. These limits affect the
  displayed window; the journal retains the history.
- Every page a core with `messagePositions` sends says where its first message
  sits (`messageOffset`, `offset`), and the store keeps each held message's
  position (`lib/store/message-positions.svelte.ts`). The timeline then sizes
  every stretch it does not hold as one row worth 80 px per missing message,
  so the scrollbar spans the whole thread from the first 40 messages on and a
  drag to the top lands on the first one. A frame after the view moves, the
  stretch within a screen of it is read with `messages.list`, 120 messages and
  256 KiB at most: `from` 0 for a drag to the top, `before` the first message
  held for a scroll up, so a page its bytes cut short keeps the messages next
  to the reader, never the pages in between. Read with `from` instead, a page
  of long answers held the far end of its range and left the reader under a
  gap that took six more pages to close. A message cut in rows weighs more
  than the 80 px its gap counted, thousands of pixels for a page of long
  answers: as the page goes in, the window is put on the row at the top of
  the view, then that row is put back where it was on screen. Without the
  first step the row left the rows drawn and the view stayed where the rows
  above had pushed it: on 2026-10-18, a wheel up a 2,571-message thread moved
  the reader 20 messages up the thread in one frame, onto the skeleton. A
  glide to the latest page asks for nothing on its way down. A core without
  positions keeps the cursor paging above (`lib/history-gaps.ts`).
- A history page sends a successful call's output only up to 256 characters
  (`TOOL_OUTPUT_FOLDED_CHARS`): its folded card draws none of it. A longer one
  arrives empty with `outputDeferred`, and opening the card fetches it. A
  message is a whole turn, and a turn of 90 commands with a few kilobytes of
  output each made pages of megabytes that nobody had opened. A failed or
  refused call's output above 16,384 characters arrives as a 1,024-character
  preview, where the opened card reads its error line while the rest loads.
  Live `message.part` events keep the 16,384 threshold, so a card open on a
  running call keeps its output when the call ends. On a core advertising
  `deferredToolParts`, pages also ask for
  `compactToolParts`: an input above 16,384 serialized characters arrives cut to
  about 4,096, its first strings and entries, with `inputDeferred`, and
  documents above 65,536 characters together arrive as stubs that keep their
  kind, path, title or caption, with `documentsDeferred`. A Write of a large
  file carries that file in its input and again in its diff. The card's line
  reads from the preview; a card with deferred documents stays folded and shows
  its document chip. Opening it retrieves the whole call with
  `messages.toolPart`, `messages.toolOutput` on older cores. On a core
  advertising `features.diffOnlyToolParts`, `messages.toolPart` accepts
  `diffsOnly: true` to strip non-diff inputs, outputs and attachments before
  the 16 MiB frame check. `threads.get` and `messages.list` also accept
  `omitThinking: true` to strip unchecked reasoning text and `omitTools: true`
  (or `'running'`) to drop tool calls before page and frame limits are
  measured, while `messages.list` accepts `fullText: true` to re-read complete
  prose without lifting `compactToolParts`. A proposed plan
  whose input was cut is completed as soon as it is drawn. Running tools remain
  complete unless `omitTools` drops them. Older cores that ignore the preview
  options still return full content; disclosures fall back to their existing
  history methods if needed. An expanded output refreshes after compact
  revalidation: matching preview prefixes cannot prove that the omitted text
  stayed unchanged.
- On a core advertising `deferredThinking`, pages ask for `compactThinking`:
  a finished reasoning step above 400 characters (`THINKING_INLINE_CHARS`)
  arrives as its first 200 (`THINKING_PREVIEW_CHARS`, cut at a space in the
  last fifth) with `textDeferred` and `title`, the folded line the core reads
  from the whole text with the timeline's own `ThoughtTitleScan`
  (`contracts/src/thought-title.ts`), so the fold reads as before. Opening the
  step shows the preview and fetches the rest with `messages.thinking`
  (`store/deferred-parts.ts`), shared by duplicate opens and kept while the
  thread stays open; a read the connection drops asks again once it is back.
  A streaming message keeps its reasoning whole, since its deltas append to
  it, and live events never cut it. The export asks without the flag, and
  `omitTools` ignores it, since it renumbers the parts `messages.thinking`
  addresses. A step comes whole when its preview would be blank or, with its
  title, save under 200 JSON bytes (`contracts/src/transport.ts`), so a plain
  ASCII step needs about 430 characters plus its title's length; the title
  stops at 200 characters.
  Measured with `bench/transfer/reasoning.ts` on 40 long local sessions per
  agent (2026-12-12), the first phone page of the same messages lost 3.5 %
  decoded and 4.7 % wire bytes for Claude, whose steps are short (median 305
  characters), and 57.4 % decoded and 66.3 % wire for OpenCode, where
  reasoning was 65.6 % of the page; Codex rollouts carry only encrypted
  reasoning, so none reached the page.
- File links arrive with their name, MIME type and decoded byte count. Their
  base64 data loads through `messages.attachment` when opened or downloaded.
  Video and audio players ask for a file ticket within 400 px of the screen;
  the browser fetches their metadata and streams their bytes over HTTP, outside
  the thread's JSON frames. Older cores and desktop relay connections fall back
  to a separate base64 read. An assistant's PDF keeps its bytes for signature
  checking before preview. An assistant's picture above 8 KiB is deferred like
  a prompt's, with its size and blur, and `ChatFile` loads it within 400 px of
  the screen in a box of its proportions. Nine screenshots an agent attached made a 40-message
  page of one thread weigh 12,020,008 bytes, 7,472,667 deflated (measured on
  2026-10-07). The same page projected this way weighs 50,961 bytes, 13,679
  deflated.
  Older cores return full files, and a cached deferred file can fall back to
  their history methods after a downgrade.
- On a core advertising `readingPages`, pages ask for `compactImages`: a
  picture above 8 KiB of base64 arrives as its decoded size, and loads through
  `messages.attachment` once within 400 px of what the timeline shows. The
  observer is rooted at the scrolling timeline, whose clipping would otherwise
  hide the margin. The picture is asked for a frame after it came that near:
  the timeline first draws its rows at their guessed heights, and one that the
  measured heights drop from the page asks for nothing (`onView`). Edit fetches a prompt's deferred files and pictures before
  it fills the composer.
- A deferred picture also carries its `width` and `height`, read from its
  header (`packages/contracts/src/image-size.ts`): PNG, GIF, WebP and JPEG, with
  JPEG's EXIF orientation applied as a browser applies it. It also carries
  `preview`, a ThumbHash blur of at most 32 px that `Bun.Image.placeholder()`
  makes, about 1.2 KB. The core makes three at a time on Bun's image worker,
  refuses pictures above 8K UHD, and keeps them in `media_previews`
  (`packages/core/src/media.ts`).
- A deferred picture on screen is drawn from a light copy:
  `messages.attachment` with `display` answers a WebP at quality 80, at most
  1,280 px on its longer side, made once on Bun's image worker and kept in
  `media_displays`. Six 1,541 to 2,467 KB PNG screenshots measured 51 to
  130 KB this way on 2026-10-07, about 130 ms each to make. A kept copy is
  read by message, part and thread before anything else, so it answers without
  loading the original's base64. AVIF would be
  smaller, but Bun's Linux build cannot encode it. A GIF, a copy that would not
  be lighter and any other file come as they are. A click opens the original
  in the viewer, and a download or an edit also fetches the original
  (`store/display-images.ts`). The client keeps 120 copies and 24 M characters
  of them at most, since a GIF or an original can weigh several MB, and drops
  them when the Store switches to another machine.
- The Rust core draws the same copies with libwebp at quality 70 and effort 2
  (`crates/core/src/attachments/copies.rs`). On five screenshots of
  `docs/images` at 1,280 by 800, nine runs each on 2026-12-24 on a shared Linux
  runner with 4 processors: 22 to 59 KB in 17 to 21 ms, against 84 to 142 KB in
  16 to 17 ms for the JPEG at quality 80 it made before, no sharper to the eye,
  and 22 to 59 KB in 43 to 49 ms at quality 75 and effort 4, Bun's own.
- A prompt's thumbnail asks for `thumb`, a WebP at quality 75 and at most
  320 px, made once from the kept 1,280 px copy (or the original when there is
  none) and kept in `media_displays` beside it, so it leaves with its thread.
  `ChatImage.svelte` asks for it while the box's longer side times
  `devicePixelRatio` stays within 320 px: a 16:9 tile of 88 px is 313 device
  pixels on a 2x screen and takes it, a 3x phone or a panorama takes the
  1,280 px copy. Pictures in an answer and the viewer keep the larger copy and
  the original.
- The copies the timeline draws come as `ticket` addresses on the core's
  file route rather than base64 in a JSON frame: the `<img>` loads
  `/file/<ticket>` itself, with `immutable` caching, and the same part keeps
  the same ticket while it lives, so the browser cache answers a scroll back.
  Each load renews the ticket, so it dies ten minutes after its last use; one
  that no longer loads (an expired ticket, a restarted core) is asked again
  once. An incognito conversation's tickets answer `no-store` instead, so no
  disk cache outlives it, and a copy the journal could not keep comes as
  base64, since the route would have nothing to read. The desktop shell
  through another member's relay keeps base64: its policy admits `/file/`
  only at a machine's own address. The core also answers an original by
  ticket, but the viewer, a download and an edit still fetch it as base64:
  they hand its bytes to the part.
  `bun run bench/media-wire.ts --browser` on 2026-10-17, ten 1920 by 1080
  PNG screenshots of 1.77 MB, medians of 5:

  | link | answers | down KB | ms to pictures | Chromium decode ms |
  | --- | --- | ---: | ---: | ---: |
  | loopback | base64 large copies (before) | 1,762 | 110 | 93 |
  | loopback | ticket, thumbnail copies | 86 | 19 | 12 |
  | remote, 150 ms RTT, 8 Mbit/s (`--rtt 150 --rate 1000000 --remote`) | base64 large copies (before) | 1,327 | 1,611 | 93 |
  | remote, 150 ms RTT, 8 Mbit/s | ticket, thumbnail copies | 86 | 525 | 364 |

  The remote decode column counts the fetches, one more round trip than
  base64: at 150 ms with no rate cap, ticketed thumbnails took 488 ms against
  299 ms for base64 large copies, and ticketed large copies gain no bytes over
  deflated base64 (1,325 against 1,327 KB) while taking that round trip.
- A light read queues missing blurs while projecting its messages and answers
  without waiting for image conversion. It does not scan surrounding messages
  for previews before reading the page. Cached blurs accompany later reads;
  a picture without one still reserves its dimensions while its copy loads.
- `ChatImage.svelte` draws each picture in a box of its own proportions from
  the first frame: the blur, then the picture fading in over it. A picture that
  came with its bytes reads its size from their header. Nothing around the box
  moves when the bytes land: the 180 by 120 place it replaced grew to the
  thumbnail and pushed what followed. An unmeasured prompt counts its
  thumbnails on top of the 80 px base estimate (`estimateSlot`), so the spacers
  are closer to what scrolling up mounts. `tests/e2e/thread-loading.test.ts` checks
  this on a real core with 24 screenshots: the fetches on opening, and the
  reader's text keeping its position to the pixel while the scrolled pictures
  land.

- While a first page downloads, the chat shows a bar and "192 kB / 1.3 MB",
  the bytes received against the total the core put in each slice. A page
  under 64 KiB comes whole and the bar runs without numbers; it shows after
  150 ms, so a fast open does not flash it.
- A first visit with a saved reading position (an anchor message, not pinned
  to the bottom, no cached visit) asks `threads.get` for the page `around`
  that message on a `readingPages` core: 20 messages before it and 20 from
  it, when more than 40 follow it. Both halves share the 12 MiB page budget;
  larger windows drop their farthest messages while retaining the anchor
  and cursors in both directions. Each cut cursor names the retained edge;
  a single complete anchor may exceed the byte budget. The requested message
  count also applies to the combined window, including a limit of one.
  `messagesAfter` is the cursor below that
  window; `messages.list` with `after` pages down as the reader nears the
  bottom, and "Jump to latest" replaces the window with the last page. Live
  messages wait for the pages below, except a prompt, which brings the last
  page with it. Positions are kept in memory for 32 threads.
  A letter or a card on top of the screen is saved by the nearest message above
  it, and a core that does not know the message named answers the last page.
- `threads.get` takes `after`, a message the client already holds. The answer
  then starts at that message and says so in `messagesFrom`; the UI keeps what
  it had before it. With snapshot support, a SHA-256 proof covers the complete
  resume tail and its representation options, including deferred bytes.
  A matching proof sends no message bodies; metadata and turns stay fresh.
  Without this feature, a quiet reconnect still sends the last message.
  An unknown message, or a tail above the requested count or 12 MiB of
  serialized UTF-8 message data, gets a normal page without `messagesFrom`.
  A reconnect tail is complete or replaced by a page; it is never truncated.
- History pages carry at most 120 messages by default, 200 for `messages.list`,
  and 12 MiB of serialized UTF-8 message data, including JSON escaping and array
  separators, or the lower `maxBytes` the client asks for. A resume tail is
  never cut to `maxBytes`. The journal iterates its thread index and stops at the count or
  byte boundary, retaining complete messages and a gapless backwards cursor.
  Current buffered parts count toward the budget. Both budgets measure each
  message as the client receives it: with `compactTools` a finished tool's
  output counts as its 1 KiB preview, so a turn whose stored image reads total
  18 MB still opens. One complete attachment-sized message can exceed 12 MiB
  so pagination advances. With `compactToolParts`, no message is refused for
  its size: one still above 8 MiB once compacted (`MESSAGE_SENT_MAX_BYTES`)
  has every finished call and image it holds deferred whatever their size, then
  its longest texts cut, each with the count of characters it lost in
  `omitted`, which the chat states under the text. Without that option, a
  message or complete RPC response above 16 MiB as sent is refused explicitly
  rather than losing content. Internal reads of the journal (a fork's boundary,
  a memory notice's anchor) send nothing and are neither measured nor refused.
  The size check walks a message and stops early; only a message holding more
  than about 1.3 MiB of content is serialized to be counted.
  Turns, thread metadata and memory events also occupy that RPC response budget.
- On a reconnect, the open thread's `threads.get` leaves before the boot lists,
  so the missed text does not wait for the slowest of them. The fresh
  `threads.list` is laid over the rows already held: a row keeps its object and
  only the fields that changed are written, so the sidebar redraws the rows that
  moved and no others. A `thread.load` sample patches the row's `load` alone,
  about 4x fewer bytes than the whole row an older client still gets.
- A reconnect and a launch read only the sidebar rows that changed since the
  client's last list (`threads.listChanges`, `features.listChanges`). The core
  keeps the place of each thread's last change in its journal (`changes`,
  `store/schema.sql`), under the journal's own id, so a cursor stands across
  restarts and updates. The client keeps the cursor of its last applied list and
  sends it back; the answer holds the unarchived threads changed since, every
  thread with live processes, with its load, and the ids deleted or archived
  since. A held row left out keeps its fields and loses its load, and a row that
  says the same is not looked at. The list is only set again when a row came,
  went or moved, so nothing that reads it works again for nothing.
  The device's copy keeps that cursor too (`StartupList.since`), when it holds
  every row of the list, each as the machine has it: none left out for room, none
  incognito, no pin, archive or read mark still waiting for its answer. A launch
  asks from it, over the rows the copy drew or, when the hello came first, over
  the copy's own, waited for 250 ms at most. The whole list is read, in pages,
  by a device without a copy, after a purge, from a core of another version than
  the one that listed those rows, and from an older core without the method.
  A list that has lived on its changes for a day, across launches, is read whole
  again once the page is at rest (`Connection.#readWhole`): a row gone wrong is
  put right by then, and no launch waits for it.
  2000 idle rows plus one pinned while away, UI test `store-reconnect-list.test.ts`
  (2026-10-28): 1,088,237 bytes of list before, 1,320 bytes after.
  The other boot reads stay whole: the projects list is about 15 rows and is
  recomputed from git and archived counts that no event announces, and the
  pending cards, secrets and settings are small.
- A streamed delta, part or turn looks up its message or turn from the end of
  the loaded timeline, where the item being written sits.
- The owner reads the trace only while Trace or Work details is open.
  The UI drops `process.started` and `process.exited`, about 180 a second
  under sixteen agents, until then. Both views share the newest
  `TRACE_LIMIT` (200) rows, what `trace.get` returns. The old handler copied a
  list that only grew: 0.6 ms a start and exit after 10 minutes, 11 ms after
  an hour, past a core at that rate (plain arrays in Bun, 2026-10-17).
- Sidebar cards display their last pull request from device storage by core,
  thread and checkout. Fresh matches and misses skip extra reads on mount
  and reconnect. Incognito conversations keep the badge in the open view.
  Visible cards share a timer per connection and cadence: 15 seconds while
  working and 60 seconds at rest. The core shares a repository list for 15
  seconds, so an idle round generally runs one `gh` call per repository. Hidden
  pages skip these rounds. Turn completion and Refresh PR request a new answer
  so a new pull request on the same branch can appear immediately.
- An open Done or Archived fold reads the archive again only when a project's
  archive count, the listed projects or a connection change, not when a prompt
  re-sorts the list, and keeps its rows on screen while it reads.
- The sidebar sorts each project's rows once, for its section and for
  Alt+1 to Alt+9, and a change in one project sorts that project alone.
- A process exit updates five columns of its trace row instead of rewriting it,
  and a thread keeps its newest 2,000 rows (`bun bench/process-rows.ts`).
- A spawn of a bare name (`gh`, git when its lookup found no real binary)
  reuses the remembered PATH lookup (`bun bench/spawn-lookup.ts`).
- On Windows new processes inside 100 ms share one audio-session walk, and
  the jobs Worker drops the global job's copy of every start and exit. A new
  audio session is reported by Core Audio, so with no traced session the walk
  runs every 30 seconds instead of every second
  ([the audio mute](trace.md#the-audio-mute), `bun bench/guard-cpu.ts`).
- A project names its icon by version or stack id only. The image, up to
  256 KB, is a `projects.icon` call made once per project and version, when a
  tile first draws it; a list never carries it ([project icons](project-icons.md)).
- The quotas of a gateway name each logo by version only. A client keeps what
  `subscriptionProxy.logo` answers for good ([usage](usage.md)).

The timeline renders a window above 24 messages, with four extra messages on
either side when reading history and two above the live end. It starts at
the saved message and offset, or the latest message,
using the previous viewport height and row measurements. Historical messages
skip entrance animations. File summaries are computed for visible turns only.
Phone navigation reveals the conversation immediately after selection.

`bun bench/thread-switch.ts --delay 300 --runs 7` measures an optimized fixture
bundle with 400 messages and delayed thread RPC replies. Use `--phone --cpu 4`
for a 390 px viewport and slower CPU, or `--ui <checkout>/packages/ui` for a
baseline checkout. `--cached 16` first reads 16 more threads of 400 messages
to the top, then reports the synchronous leave time of each click and the JS
heap after a forced collection. The [2026-10-02 measurements](../../bench/results/2026-10-02-thread-switching.md)
record samples, reading-position drift and the subsequent t3code comparison.
`tests/e2e/thread-switch.test.ts` separately exercises the production UI with
a real temporary core, a 750 ms snapshot delay and a large folded tool output.

`bun run bench/thread-open.ts --runs 3` seeds a fresh data directory with a
200-message thread shaped like a real long one (1.1 MB attached files every
eighth prompt, a picture every 25th, 30 tool outputs per answer, 48.9 MB
of parts) and times `threads.get` on loopback and through a 150 ms relay, then
the click to the first message in headless Chrome, plain and throttled. `--base`
skips the parameters an older core does not take, `--rpc-only` the browser. The
[2026-10-05 report](../../bench/results/2026-10-05-thread-open.md) has the numbers,
and the [2026-10-13 report](../../bench/results/2026-10-13-thread-open.md) the
screen page against main: 1,305 KB to 129 KB, and 1,902 ms to 297 ms from click
to first message on a throttled link;
`tests/e2e/thread-open.test.ts` captures the bar at both widths and checks
its total against the page the core sends. `tests/e2e/thread-reopen.test.ts`
drives the rest at phone and desktop widths on a real core: a deferred picture
fetched while still above the screen, Edit of a prompt whose file stayed on
the core, and a return to a message read far up, its pages below and "Jump to
latest".

`bun bench/thread-traffic.ts --rtt 150 --mbps 2 --runs 7` compares both opening
protocols through a paced TCP relay on the same temporary core. It counts actual
compressed WebSocket bytes in each direction and cold and quiet-return RPC
latency. `--attachment-kib 0` measures text alone. The
[2026-10-03 report](../../bench/results/2026-10-03-thread-traffic.md) records both
fixtures and limits. `tests/e2e/thread-loading.test.ts` checks compact first
reads, unchanged returns and byte-exact downloads in the production desktop
and paired-phone browser UI.

## Static files

The UI build writes a `.br` and a `.gz` beside every text file of 1 KB or more
(`packages/ui/vite.config.ts`). The core serves the one the browser accepts and
never compresses anything itself. A browser only offers `br` over https, so a
phone on the LAN gets the gzip.

Every static answer outside `/assets/` carries an `ETag` and a `Last-Modified` of the variant sent,
so revalidating the shell, `sw.js` or the manifest is a 304 without a body.
Fonts and icons are fresh for a day: a phone on plain http has no service
worker and would otherwise fetch the two default faces, 118 KB, on every load.
A view is gzipped once when it is published and sent compressed to a client
that reads gzip. The [2026-10-15 report](../../bench/results/2026-10-15-perf-media.md)
has the bytes before and after.

The command palette, the project picker, the import dialog and the right panel
are separate chunks. They load when first asked for, and all of them once the
app has booted and the page is idle, so a PWA that goes offline later still has
them in its cache. A link that asks to save data, or reads as 3G or slower,
skips that prefetch and fetches each one when it opens (`lib/prefetch.ts`). The
tour is prefetched only for a device that has not seen it.

Settings, the Mochis page with its first snapshot and,
for the owner, the terminal's xterm modules are fetched in the same idle pass.
The Mochis view lives as long as its machine's store: a return visit draws the
last snapshot at once and refreshes it, and nothing follows `agents.changed`
while the page is away. `bun run bench/agents-page.ts` measures a click on
Mochis until its first mochi row, behind an emulated 40 ms, 4 Mbit/s
link, on a temporary core with twelve mochis. On 2026-10-11 in this Linux
container, medians of five against `origin/main` at `4762402b`: first visit
164 ms before and 110 ms after, return visit 55 ms and 32 ms. The rest of a
first visit is rendering.

Day labels and clock times in an agent conversation reuse one
`Intl.DateTimeFormat` per language (`lib/format.ts`), as hover titles already
did: `toLocaleString` with a locale builds a new formatter per call.

Every catalogue and the quota window are chunks of their own too, so a page
downloads and parses only the language it speaks (`docs/internals/language.md`). Nine
components the first frame does not draw load the same way
(`lib/deferred-parts.ts`): the image viewer, the
diff, the quota overview, the coordination panel, the updates notice, the
robot face and the dictation button, prefetched in the idle pass. The
dictation button draws a disabled microphone of the same size until its chunk
lands. `qrcode` loads when a code is drawn. The modules the boot shares with a
lazy chunk are one `boot` chunk (a Rolldown `codeSplitting` group in
`vite.config.ts`), because the core speaks HTTP/1.1 and a browser fetches six
files at a time. Geist Mono ships as latin, latin-ext and rest subsets with
its weight axis; its latin cut carries the arrows and box drawing a terminal
draws. The text faces (Inter, Atkinson Hyperlegible Next, Source Sans 3, IBM
Plex Sans) ship as latin and latin-ext.

The HTML paints a localized Starting message with inline styles while it
preloads the stylesheets. The entry applies them before mounting the app.
Mobile pairing can open with the conversations navigation, chat, sidebar and
Agents views still unloaded. The service worker precaches those views when
it installs so a subsequent offline launch can still use them.

A part whose chunk has not landed says it is loading, one whose chunk failed
offers a retry, and every failed part asks again when the browser is back
online (`components/Deferred.svelte`). Chromium keeps a failed `import()` for
the life of the page, so a retry that fails at once loads a fresh page when
the core answers (`lib/retry-load.ts`, `tests/e2e/chunk-retry.test.ts`). A change waiting for permission cannot
be allowed before its diff shows. When no catalogue loads at all, the page
draws a notice with a retry in place of the app (`lib/boot-failure.ts`), and
the service worker precaches the catalogue of the language the page last
spoke, so an installed phone still opens offline.

On 2026-10-18 on Windows, `bun run build:ui` of `b611c01f` and of this
change. The static rows count what `index.html` names plus the device's
catalogue, gzip at level 9 and brotli at 11:

| Measure | Before | After |
| --- | ---: | ---: |
| Entry chunk | 595,295 | 484,682 |
| UI files, excluding `.br` and `.gz` | 5,036,764 | 4,723,056 |
| Files `index.html` names, English device | 65 | 6 |
| Their raw bytes, English | 1,597,482 | 1,381,747 |
| Their gzip bytes, English | 482,282 | 405,875 |
| Their brotli bytes, English | 405,523 | 336,131 |
| Files `index.html` names, French device | 66 | 6 |
| Their raw bytes, French | 1,748,228 | 1,401,950 |
| Their gzip bytes, French | 532,196 | 411,337 |
| Their brotli bytes, French | 448,185 | 341,227 |

The page fetches more than that before it is usable. The cold boot to
`.app.ready` was measured on the same day with a real core (`tests/e2e/lib/core.ts`)
serving each build and a fresh headless Chromium profile per run, the request
graph read from the page's Resource Timing up to the frame where `.app.ready`
appears: five runs per row, medians, transferred bytes as the browser counts
them (headers included). The slow link is 150 ms of latency, 1.6 Mbit/s down
and 750 kbit/s up (`Network.emulateNetworkConditions`).

| Cold boot to ready, slow link | Before | After |
| --- | ---: | ---: |
| English: time | 3,963 ms | 3,006 ms |
| English: requests | 72 | 19 |
| English: bytes | 586,774 | 480,634 |
| French: time | 4,171 ms | 3,028 ms |
| French: requests | 73 | 19 |
| French: bytes | 629,736 | 485,730 |

Of the 19 requests after the change, 9 are scripts: the entry, the runtime,
the `boot` chunk, the catalogue, the phone navigation the boot screen waits
for outside the shell with a module it shares, the dictation button with its
recorder, and the pointer interactions; the rest are styles, the two
fonts, the manifest and the icons. The slow link's runs vary by under 260 ms.
Without throttling both builds reach ready in 148 to 547 ms on this machine,
a spread wider than any difference between them, and the idle prefetch starts
before the ready frame and adds four requests.

The service worker still asks the core for the app shell first, but waits
100 ms at most before serving the cached one; the late answer is stored for the
next open. Across a network of 150 ms the answer never comes in that time, so
what is longer only holds the app back.

## Picking a model

Claude and Codex list their models from a process of their own. Measured on
2026-10-11 in this Linux container with the real CLIs, no prompt sent: Claude
answered in 1.6 to 2.9 s and took another 0.8 to 1 s to exit, Codex 0.9 to
2.3 s and 0.1 to 0.3 s; a cached list answered in 3 to 15 ms. The picker used
to wait for that read whenever the list was more than five minutes old, so a
click on a model could hang for 2.6 to 3.7 s before it closed. A row from a
list the core already gave is now picked at once, the core keeps that list for
its checks while the fresh read runs, and the answer leaves before the process
exit ([providers](providers.md#the-models-probe)).

## Preparing the first prompt

Typing into a visible draft makes its folder and starts its agent, with no
prompt. So does typing in a conversation that is on the screen, or leaving it
there for a second. Send takes that process when it is ready and still fits
what was chosen. One that is still starting goes on and takes the prompt as
soon as it can. An agent stays as long as its conversation is on a screen, 30 s
after it left, and for `warmProcessMinutes` after a turn
(`crates/core/src/turns/ahead.rs`, `session/due.rs`).

A turn whose agent does not run yet starts it while the files of the folder are
copied for a later rewind. The prompt waits for the agent. With Claude Code it does
not wait for the copy, which its calls wait for instead; with the others it waits
for both (`rust.md`, A turn). Git answers its questions about the folder at once
instead of one after the other.

Selected attachments upload before Send, once: the draft that waits for them
names the same upload (`features.sharedUploads`), Send waits for one that is on
its way, and a draft that is opened again uploads nothing. One that is taken out of
its box on the way goes no further. Expired uploads use the original bytes.

Measured on 2026-12-24 on a shared Linux runner with 4 processors:

```sh
bun bench/first-word.ts <before> <after> --agents claude --runs 7 --files 30000 --cases new,old,next
bun bench/first-word.ts <before> <after> --agents claude --runs 7 --busy 2 --cases new,old,next,typed
```

Real Claude Code 2.1.357 and Codex 0.179.0 with a scripted model that answers at
once, so the time is that of Boite and of the program. Two cores in turns,
milliseconds from Enter to the first word, median [worst]. `new` and `old` have
no process yet, `next` has the one of the turn before, `typed` the one that
typing started.

| Case | One after the other | At once |
| --- | ---: | ---: |
| Claude, 30,000 files, new | 249 [287] | 202 [209] |
| Claude, 30,000 files, old | 247 [257] | 196 [208] |
| Claude, 30,000 files, next | 109 [111] | 105 [106] |
| Claude, machine with no rest, new | 615 [815] | 556 [630] |
| Claude, machine with no rest, typed | 242 [274] | 203 [247] |
| Codex, 30,000 files, new | 424 [590] | 345 [367] |
| Codex, 30,000 files, old | 419 [481] | 326 [346] |

With 3,000 files and a machine at rest both are the same: 180 [198] and
195 [212] for a new conversation with Claude, 65 and 63 for the next message.

Measured on 2026-12-30 on a shared Linux machine with 14 processors and a load of
23 to 41, the same way with 3,000 files: the prompt told after the copy, and
ahead of it. For `slow git` each call of git took 45 ms more, which puts the copy
at 119 ms. On a Windows PC in daily use it took 213 ms (median of 24 turns).

```sh
bun bench/first-word.ts <before> <after> --agents claude --cases next,calls --files 3000 --runs 7
```

| Claude, `next` | After the copy | Ahead of it |
| --- | ---: | ---: |
| The prompt is told, slow git | 121 [176] | 12 [17] |
| The model is asked, slow git | 318 [483] | 167 [211] |
| The prompt is told | 36 [74] | 23 [53] |
| The model is asked | 275 [451] | 257 [389] |

What one command of an answer costs (`calls`) stays within the noise: 53 [213]
and 59 [83], then 44 [52] and 35 [49] at a lower load.

Sending a 68-byte PNG and a 256 KiB text file reduced the serialized
`turns.start` request from 349,909 to 385 bytes. The earlier upload requests
totaled 349,916 bytes, bringing combined request bytes to 350,301. Both paths
preserved journal bytes, the native image URL and file contents. These counts
exclude compression, responses, release calls and other RPCs.

## First word of a new thread

`BOITE_BENCH_HARNESS=1 bun run bench/harness-startup.ts --runs 4 --ab-titles`
sends one short prompt to a new thread of each logged-in agent through a real
core on a fresh data directory, and times the agent's own process and the
first word of the answer's text, reasoning left out. `--ab-titles` adds a row
where the echo provider writes the title, so the two rows differ only by the
title call. `--core <main.ts>` measures another checkout's core; `--verbose`
prints each process and event of the turn. Rows alternate their order each
run. Every run spends one turn per row on the agent's account.

The first title used to start with the turn, so its own `codex app-server` or
`claude` process started beside the agent's. It now starts once the agent
writes text, reasoning or a tool call ([titles](titles.md)): in every `--verbose`
run on 2026-11-21 the title process started within 20 ms of its first message,
after the first word or with it.

On 2026-11-21, Linux, load average 23 to 36, Codex 0.171.0 on its default
model, the previous core (`--core`) and this one, one run each per round, four
rounds in alternating order:

| first word, median (slowest) | before | after |
| --- | ---: | ---: |
| codex | 6,681 ms (8,029) | 5,039 ms (6,675) |
| claude | 4,809 ms (5,459) | 6,564 ms (7,027) |

The Claude rows are noise at four runs: six more runs of the new core with
`--ab-titles` gave 5,448 ms with the title and 4,886 ms with the echo title,
and the slowest default run's title process started 2 ms after the first
message, after 7.1 s of Claude's own wait.

What remains is the agent itself. Without Boite, four `codex app-server` runs
with the same arguments and thread config took 0.6 to 2.3 s to `turn/started`
and 2.5 to 3.5 s more to the first text, 4.0 to 5.7 s in all. A heavy Codex
home slows the first part: with 4,095 rollout files (12 GB) and a 176 MB
`state_5.sqlite`, `initialize` and `thread/start` took up to 5 s at a load
average near 45, and each new thread's start logs a `state db returned stale
rollout path` line per missing rollout. Codex keeps each thread's first user
message in that database.

## Watching a pull request from several threads

`bun bench/pr-read-sharing.ts` runs scripted 55 minute sessions where three
threads watch one pull request, the UI polls its badges and the user
refreshes and merges, and counts every `gh` launch by read type with how many
repeat an equivalent read made shortly before. The
[2026-12-02 run](../../bench/results/2026-12-02-pr-read-sharing.md) found
30% of all reads repeated within 15 s, all of them watch reads, and measured
41% fewer reads once watches shared them across passes, with every thread told
the same news.

## Core startup

The entry loads the CLI for commands and the Core/server graph for server
startup. Version metadata lives in `packages/core/src/version.ts`.
The compiled launcher awaits the main module before dispatch. Its embedded ESM
bytecode is split into chunks so the core can load the startup code separately
from commands and drivers. The compiler limits bytecode depth to one. Compiling
fewer nested functions ahead of time reduces the embedded bytecode cache.
`packages/core/test/main-entry.test.ts` checks command imports, port refusal,
the compiled binary and graceful lock release.

Composer writes load the Zod schema when needed. The load happens before the
outbox read, so validation and its compare-and-swap write run together.
`packages/core/test/startup-imports.test.ts` checks that importing the core
leaves Zod unloaded.

Activity restoration selects threads with saved activities. Coordination
recovery selects active threads and threads with potentially pending letters.
The core validates visible thread JSON once, where activity's own check ran,
so both keep the original error order, archived-thread handling and recovery
writes; each still validates when built on its own. Delegation reads child
threads and pending roots, turn recovery the queued, running and waiting
threads, and title recovery the threads with a title state, not every thread
(`bench/journal-reads.ts`).

Claude and ACP join the other native drivers behind a lazy factory. Listing
providers, capabilities or cached models does not load their protocol runtime.
The first operation shares one import; a failed import can retry. Stop, thread
release and shutdown retire pending sessions before a late factory can start a
process. `packages/core/test/lazy-driver.test.ts` covers these boundaries.

`fflate`, the unzip library behind provider installs and the local speech
runtime, is imported where it unzips. Evaluating it builds its Huffman tables,
about 8 ms per core start measured on 2026-09-25, for code most starts never
run. `packages/core/test/startup-imports.test.ts` fails if a static import
brings it back. The same test keeps `node:util` and `node:dns` out of the
static graph: terminal escapes are stripped by `packages/core/src/ansi.ts`, and
the MagicDNS lookup imports its resolver when it runs. The recommended plugin
list is parsed on the first plugins call. The compiled Linux server carries
ESM bytecode like the desktop sidecar. Measurements:
`bench/results/2026-10-15-perf-media.md`.

The core lists its providers twice before it listens (the registry loads, then
the default accounts ask which ones are available), and again for every client
that boots. Each listing looks up every candidate program on the PATH, with
every PATHEXT extension on Windows. `packages/core/src/providers/which.ts`
keeps each answer for 30 seconds, so a burst of listings scans the PATH once,
and forgets them all on a providers reload, an install or an agent update.
An `npm` candidate's script and a managed install's release record are kept
the same way: on 2026-10-15 a listing took 378 us instead of 486, and a
listing plus pi's and OpenCode's summaries 40 file syscalls instead of 95
(`bench/provider-list.ts`,
[results](../../bench/results/2026-10-15-perf-drivers.md)). Focusing a thread
and preparing a draft resolve their one provider, not the list.
`packages/core/test/providers-which.test.ts` counts the lookups.

## Shell startup

The shell spawns the core before it builds the WebView2 window, and polls for
`core.json` every 10 ms instead of every 120 ms. `setup` starts the core as soon
as its state exists, before the WebView version query and the second-launch
listener; the `pre-setup` phase record times the process start to `setup`.

On Windows the main page drops to WebView2's low memory level while the window
waits in the tray, from a close or a login start, and returns to normal before
it shows. A minimized window keeps the normal level for the main page. A
hidden page the user browses drops to the low level and is suspended
([browser tabs nobody uses](#browser-tabs-nobody-uses)).

The window is built hidden. It appears once the page has painted and either the
core answered or two seconds passed, so a fast start shows no empty frame and a
slow one shows the page's "connecting" state. After ten seconds it appears
whatever the page said, so a broken bundle still gets a window to quit from.

## App update restart

On Windows an in-app update closes the window when the shell starts the
installer, and the new window shows once the installer has written the app's
files, the new shell has started and its core has answered
([shell startup](#shell-startup)). On 2026-11-07 that gap was 6.2 seconds
(nightly 20261107.2, Ryzen 7 9800X3D, NVMe), from `shell.update.install` to
the next `shell.window.show` in the shell's log, split with the install
directory's times: 1.2 s until the installer began writing, 3.4 s writing
148 MB in 828 files, 0.7 s to the new `shell.start`, 0.9 s until its core
answered and the window showed.

Most of the writing was LZMA decompression. The installer now packs with zlib
(`bundle.windows.nsis.compression` in `tauri.bundle.windows.conf.json`).
`bench/installer-extract.ps1` packs an installed copy with each NSIS
compressor into an installer that only extracts it, then times a silent run
(median of 5, same machine, 2026-11-08):

| Compressor | Installer | Extraction | makensis |
| --- | --- | --- | --- |
| lzma, before | 55.3 MB | 5.21 s | 53.3 s |
| zlib, now | 70.5 MB | 2.27 s | 12.1 s |
| bzip2 | 66.0 MB | 6.25 s | 9.6 s |
| none | 148.3 MB | 1.54 s | 0.7 s |

The bench times the installer's start and its extraction, not a whole update:
the 2.9 s it gives zlib is an estimate of what the closed-window gap loses, for
15 MB more download, which happens while the old window still runs. The next
update's `shell.update.install` to `shell.window.show` measures it. No compression would save another
0.7 s for 78 MB more. LZMA's cost grows on a slower CPU: Tauri's own
documentation gives it 10 to 20 MB/s at 2 GHz.

## What a frame costs

Rendering regressions are measured with `bench/ui-frames.ts`. The current UI
limits expensive work while streaming, typing and scrolling:

- Window-wide scrims use `--color-scrim`; backdrop blur stays on bounded
  floating surfaces such as the composer, activity panel and notifications.
- The media viewer blurs the workspace behind the picture with one filter.
  Blurred piece by piece, pills and cards kept sharp outlines around soft text.
  Measured 2026-12-27 with `bench/ui-frames.ts --only "streaming answer"` and
  `--css` adding the filter and a box scaling over the page: 59.7 fps before and
  after with `--gpu` at 1920 x 1080 @ 1.5, 60 then 29 fps with software compositing.
- Endless animations use opacity or transforms, apart from the small repainting
  boxes named in `render-cost.test.ts`; the running group's shimmer moves in 33
  steps a sweep, so it repaints 15 times a second instead of every frame. They
  pause with the window at rest, and those on screen while agents work step on
  a shared 60 Hz grid ("What the UI costs at rest"). Outer app containers avoid
  `:has()`.
- A closed fold's body skips its content once the close transition has run
  (`content-visibility: hidden`), so a group opened once no longer weighs on
  every layout of its row.
- A long finished tool output is drawn in its card's one `pre` as chunks of
  whole lines, each `content-visibility: auto` with its line count in `lh` as
  its estimated height, so a log arriving lays out only the chunks near the
  view. Short, live or unbroken output stays one text node.
- Entrance animations run for arriving messages, rather than history remounts.
- An approval grows in when it is asked for on screen. One that waited comes
  whole with its conversation (`lib/arrival.ts`): growing, it moved the page for
  200 ms at every opening.
- The marks of the outline rail keep their places and animate transforms: their
  number follows its height and not the number of prompts. Message
  heights come from `ResizeObserver`; reading anchors are captured after the
  scroll render so immediate navigation restores the same message.
- Wheel listeners are passive: they release bottom following without
  cancelling browser scrolling. `MessageList.test.ts` guards the listener
  options.
- Icon shapes and locale date formatters are reused. The Markdown regression
  suite checks malformed links on lines of 32,000 characters. Inline link
  lookahead skips unfinished labels when no closing bracket or destination
  parenthesis remains. Finished Markdown markup
  has a four-million-character cache bound, highlighted code a
  two-million-character one shared by every view of the same text. A diff
  document's rows are computed once per whitespace mode and kept with it. A
  long inline diff opened in one column draws only the rows in its box through
  `WindowList`, starting from the heights of the rows drawn before it opened so
  the line in view stays put; split view and the Changes panel draw every row.
- The composer uses `field-sizing: content` where supported. Elsewhere a key
  that only adds text the box still fits reads the box's height and writes
  none (`growHeight` in `lib/composer-size.ts`); a deletion, a paste over a
  selection or a resize measures it again. IndexedDB draft
  writes wait for a typing pause. Bottom following runs after layout and before
  paint through `ResizeObserver`.
- On a phone, the chat behind the thread or activity list gets
  `content-visibility: hidden` once the exits the cover started have ended
  (`--dur-whip`): a stream keeps writing to it without layout or paint, and it
  comes back at the same position. Skipped content advances no animation, so
  E2E captures wait through `settleAnimations()`, which ignores it. The "phone
  streaming behind list" scenario measures it.

### Composer synchronization

The core persists changed composer records independently of message history.
Typing coalesces over 400 ms; attachment bytes upload separately once, and
subsequent puts and broadcasts contain metadata only. Asset validation reads
stored kind, MIME type, name and byte count without loading the body. Queue
wakeups use an index of records with pending prompts, targeted by thread.

On 2026-10-27, `bun test tests/e2e/composer-persistence.test.ts
tests/e2e/chat-steering.test.ts` passed both production-UI scenarios. The first
used a real core, desktop browser and paired phone-width browser. Adding a
1 MiB file and making 100 text edits at 10 ms intervals sent one asset upload
and five composer puts containing 2,000 bytes total. None of those puts carried
attachment bytes. Scheduling can change the put count; this measures wire
payload, not network framing or a before/after latency comparison. The same
test verifies that queues drain with both browsers closed and that drafts and
consumed state survive a core restart.

### A long turn is many rows

Inline view placement keeps the same timeline array when streamed text leaves
the message order unchanged. Checking a new placement line still happens as
the answer grows, but downstream row and scroll effects do not rerun merely
because a view exists. A changed placement, turn status, or republished page
still reaches the timeline. The sidebar also uses its row index for full
thread updates, including provider progress heartbeats, as it does for load
samples.

`bun run --cwd packages/ui test src/components/MessageList.test.ts -t 'four hundred messages'`
covers 400 messages and 200 deltas both with and without an inline view. Before
the change on 2026-10-25, the view case made 400 height reads during the deltas
and failed the existing layout budget; the case without a view passed.
`src/lib/store-thread-index.test.ts` covers progress updates as well as load
samples, and `src/lib/inline-view.test.ts` checks placement changes and
replacement message objects. These checks do not measure native WebView2
frame times or establish an improvement in whole-machine CPU use.

A long agent session leaves a thread whose weight is tool calls: four real
ones of 15 to 23 MB read on 2026-10-07 held 4,000 to 6,200 calls, and one
assistant message carried a whole turn, up to 3,106 parts. The window counted
messages, so such a message was mounted whole whenever any of it was near the
viewport, and every scroll event read each call of the turns on screen again
for the files card. `?fake=1&heavy=1` seeds that shape: forty messages,
11.5 MiB, a last turn of 1,300 calls in runs of about ten.

- `lib/timeline-rows.ts` cuts a message of more than 64 parts into rows of at
  least 40, each starting on a paragraph the page draws. An activity run never
  spans a cut, so the rows draw what the whole message drew, and a continuing
  row keeps the 12 px a paragraph takes inside a message. The window measures,
  anchors and estimates rows; the first row keeps the message's id.
- A part arriving on a streaming message changes its last row only: the rows
  above stay the same objects and draw nothing again. Inside a row, a run over
  the same parts stays the same object, and the runs never read the streaming
  last text, so a text delta rebuilds no run and no group. A live thought's
  title resumes after its last complete line.
- The window hands back the same object while it covers the same rows, and
  the files card reads tool calls only for a turn whose last row is drawn: a
  scroll inside the rows on the page runs neither. Each turn end reads its own
  turn, so a part arriving on the running turn rereads no finished one. A
  finished turn compares its part objects, and fields only for a deferred
  call. The last 24 turns read stay cached, so a turn end that scrolls back
  reads nothing.
- A reading position saves the message and the row of it on top; a find hit
  names its part, and opens the row that draws it.
- An anchor is read from the rows by id instead of searching every node, a
  wheel notch away from the bottom reads no layout, a diff's width comes from
  its `ResizeObserver` entry, page visibility has one listener for every call
  clock, and a call's description is kept by its input object.
- At the bottom, the rows drawn above the screen stop at two, or sooner once
  one screen is drawn there (`overscanAbove` in `lib/message-window.ts`). A row
  of a session that writes a sentence before each call is taller than the
  screen, so it is its own overscan. Reading history keeps four rows each side,
  or as many as make two screens (`overscanBelow` for the other side): four
  slices of a long answer are thirty screens of a phone, and a reader who left
  the bottom of one had them all built in the frame that scrolls. What grows is
  followed a frame before it is weighed: a wheel between the two is past every
  row counted, which is the end of the list, or the answer read there would be
  taken out and built again. An
  unmeasured row is worth 100 px per paragraph when that beats 11 px per part,
  and a row's `data-gap` is set when it mounts, so its first measure writes
  nothing to the page.

Medians of five runs on 2026-10-07, 1280 x 890, software compositing, the base
being `89556311`: a wheel up the long turn went from 1,895 to 784 ms of
main-thread CPU per three seconds, with 3,271 nodes under the scroller down to
849; six jumps across the thread from 825 to 56 ms of long tasks; a flick from
435 ms of long tasks to none, covering 47,000 px of its gesture instead of
26,000. The ordinary 400-message thread measured 878 then 870 ms.
[Heavy-thread report](../../bench/results/2026-10-07-heavy-thread.md).

ADEMark's A11 opens a turn of 1,000 steps, a sentence and a `Read` each, from
a short thread. Rows of twenty steps measure about 2,900 px; at the bottom of
an 830 px view the window drew the last one and the two above it: 73
paragraphs, 1,366 nodes under the timeline, all built by the click. Drawn
alone, the last row is 25 paragraphs and 482 nodes. On 2026-11-14, production
builds alternated behind one core in headless Chrome on a machine at load 12
to 21, nine opens of each after a first: main-thread CPU per open went from a
median of 213 to 124 ms, the first open after a reload, on estimates, from 241
to 501 ms to 82 to 180 ms, and the elements a style pass recalculated from
1,719 to 675. Each open still forces two layouts, the first of them the one the
frame would run. The page's last mutation after the click now lands with the
long task, about 70 ms in; A11's clock starts before the harness finds and
clicks the row over devtools. Those numbers come from a build that also bounded
the overscan of a history read in pixels, since removed; the open runs the same
code.

A11 itself, on the build of this change against main's, the two alternated
behind one core on 2026-11-14, five runs of five opens each, the machine at
load 15 to 56 from other work (`bench/ademark`, `run.ts --ade boite --tests A11`
with `ADEMARK_BOITE_UI` set to each build):

| Run | Load | main | This change |
| --- | --- | --- | --- |
| 1 | 47, 56 | 750 ms | 261 ms |
| 2 | 37, 30 | 346 ms | 245 ms |
| 3 | 25, 20 | 346 ms | 186 ms |
| 4 | 15, 22 | 305 ms | 264 ms |
| 5 | 29, 25 | 331 ms | 274 ms |

The median run went from 346 to 261 ms, and every run of the change is under
every run of main. The open draws one row and 482 nodes at 1600 x 1000, 475 at
390 x 844. From there, three wheel notches or finger drags up and then twelve
more in a row never showed the unmounted space above the rows: 0 px of it on
screen in each of 267 frames on the desktop and 318 on the phone.

### A long opened run

An opened run of tool calls goes through the sidebar's `WindowList`. Under 80
steps it keeps every step mounted, on screen or not; from 80 on, only the steps near the chat's view and
six more on each side, the rest spacers of their measured or estimated height
(34 px, one folded step and its gap). One path for both lengths: a live step
that takes a run to 80 remounts no card and the focused step keeps its focus.
A step the user opened or closed, or whose input they showed whole, keeps that
while its row is away. At 20 steps
the run mounts the same 20 cards as before, with 41 more nodes (the row
wrappers) in jsdom. Measured on 2026-11-16 in headless Chrome at
1280 x 800 on `?fake=1&run=1000&open=recent`, opening the 1,000-step run mounted
1,000 cards and 13,214 nodes in 703 ms before, 24 cards and 382 nodes in 40 ms
after (click to the second frame, one run each). `ToolGroup.window.svelte.test.ts`
holds an opened 1,000-step run to the rows in view and their overscan, and
covers an appended step, a step opened and scrolled away, the keyboard, and a
live step that crosses the threshold under a focused step.

`packages/ui/src/render-cost.test.ts` rejects unbounded blur, forbidden endless
animation properties, outer-container `:has()` and outline width transitions.
The [frame report](../../bench/results/2026-09-30-ui-frames.md) and
[typing/scroll report](../../bench/results/2026-09-30-typing-and-scroll.md) retain
2026-09-30 measurements and the streaming-fixture correction. They use software
compositing and mobile emulation, with uncontrolled background load.

### A long answer is many rows

A heavy conversation can also weigh in its text: answers of 20 to 40 KB of
Markdown and code. `?fake=1&markdown=1` seeds twenty of them (`t-markdown`);
`bench/ui-frames.ts` opens that thread inside its measured window ("open heavy
thread") and wheels up it ("heavy answers scroll"). Its last column counts the
long animation frames of the window and their total.

- An unmeasured row is worth the mean height the session measured for its
  class: its role, text only or not, and the log2 of its characters
  (`SlotClasses` in `lib/message-window.ts`). A class never measured counts its
  characters as lines of 90 at 24 px, never under 80 px; a prompt with
  pictures keeps its row of thumbnails. A row's estimate is taken once, so a
  mean that moves never shifts the rows under it.
- A text part from 8 KB (`SPLIT_FROM`) is cut at top-level Markdown blocks into
  rows of at least 4 KB (`textCuts` in `lib/timeline-rows.ts`): after a blank
  line, never inside a fence, a list or an indented block, never on the line
  after a list. The fences are read as the renderer reads them (`FenceScan`), a
  fence opened on a list bullet included. A table is whole up to 100 rows
  (`TABLE_ROWS`); a longer one is cut every 100 rows, and the slice that goes on
  with it draws the header again (`TextSlice.head`), which Find skips. A
  paragraph over 8 KB (`PARAGRAPH_CHARS`), a log without a blank line, is cut at
  a line break where no mark stands open (`OpenMarks`), and the next slice
  follows with no gap (`TextSlice.line`). One line of any length stays whole. The
  renderer has no reference links or footnotes, so
  a `[label]: …` line binds nothing across a cut. Rows are
  `<message>#<part>.<block>`, the first keeping the message's id. Only whole
  lines decide, so a streamed answer keeps its row ids when it ends. A long
  turn (`rowCuts`) that ends on a long answer takes both cuts, its rows of parts
  then named `<message>#<first part>`. A written plan (`# Plan`) stays one row:
  its card copies, downloads and saves the whole text. A slice's
  bubble drops the edge it shares with the next one and reaches up through the
  12 px between their rows. Rows of 2 KB from 4 KB opened faster but cost the
  most to scroll through; rows of 8 KB from 16 KB saved nothing on open.
- The finished answers of the rows the window has not drawn are split into the
  blocks `Prose` draws and, from 16 KB of text, rendered in a lazy worker
  (`prepareBlocks` in `lib/markdown.ts`, `lib/markdown-prepare.worker.ts`). The
  HTML lands in the block cache, so a row scrolled to later only inserts it.
  The rows on screen still render on the main thread, and so does every row
  when the worker is missing or answers after 50 ms (`PREPARE_WAIT_MS`). The
  rows are not held back until the worker answers: a page is inserted by the
  store, outside the list, and a list that hid rows it was given would move the
  reader's anchor. The slices of the answers at the window's two edges go to
  the worker first, in a batch of their own, and the rest of the page after.
- The slices of a cut answer at either edge of the window mount in idle time
  (`SliceWarmth` in `lib/row-cost.ts`), below the window first, until the
  whole answer is drawn, so a wheel moving into it finds its rows there. Each
  slice takes two steps: a mount, then its style and layout (`layOut`). A step
  runs in a `requestIdleCallback` only while the idle period has more time left
  than the last step took, with no timeout: a busy main thread mounts nothing
  (where the browser has no idle callbacks, one step per 200 ms). Nothing warms
  until two frames after the opened thread first had a slice to warm. Only
  slices of one text part count: the rows of a turn's work are not warmed. Past
  256 warmed ids, it forgets those outside the window, so an answer of more
  slices than that is still warmed to its end.
- A slice of a finished cut answer is `content-visibility: auto`, its
  `contain-intrinsic-size` its slot as measured or estimated: off screen it
  skips style and layout, so a mount costs the DOM alone. Its paint clip reaches
  up through the gap to the slice above (`overflow-clip-margin`), where the
  bubble joins it. In a turn that published a page, the slice's first and last
  runs of text join the slices around it, except at a cut with a page's line on
  either side of it: the page stands there between two closed bubbles.
- Each slice draws only its own characters. Plans stay whole, so a heading
  inside a slice cannot turn it into a plan card. All slices of a text part
  share its position in the message. While the message streams, or if a call
  or reasoning step follows the part, the slices keep the answer's spacing
  with a transparent background and border. Each slice (`TextSlice` in
  `lib/timeline-rows.ts`) carries the pages placed by the lines at its two
  cuts (`textSlice`). A long system message is not cut. Text left out of a long
  answer is said once, under its last slice. A `#heading` link to a heading
  another slice draws finds the heading in the whole answer (`headingAt` in
  `lib/markdown.ts`) and goes to the row that holds it, mounted or not, aligned
  on the heading.
- Find opens the slice that holds the match (`FindHit.at`, `rowIndexOf`) and
  the list then lets go of that row's top, which can be screens above it, and
  every slice of a cut answer takes the whole reading measure, so a short last
  slice is as wide as the slices above it.

On 2027-01-02, an answer of one table of 5,000 rows, opened by its address in
headless Chrome at 1280 x 900 on a loaded machine (1 min load about 30), three
loads each, longest task from a `longtask` `PerformanceObserver`: 551, 548 and
491 ms with about 40,600 nodes and 5,001 table rows mounted before the table was
cut, 88 ms and twice none over 50 ms with 5,479 to 8,726 nodes after. An answer
of 600,000 characters in 9,400 lines without a blank one (`[flood:600000]` to
the echo driver) while 38 characters are typed, same day and browser, load 31
to 42, six runs each: longest task 86 to 146 ms before its paragraph was cut,
none over 50 ms in five runs and 80 ms in the sixth after.

On 2026-11-15, `nice bun bench/ui-frames.ts --cpu 4 --runs 2 --only "long
thread scroll,open heavy thread,heavy answers scroll"`, 1280 x 890, software
compositing, two runs each, long animation frames in ms, the base being
`d43ed1ee` with the fake thread added:

| Build | Open heavy thread | Heavy answers scroll | Long thread scroll |
| --- | --- | --- | --- |
| Base | 1,061, 963 | 0, 0 | 2,464, 2,264 |
| Class estimates | 643, 740 | 0, 0 | 1,464, 1,490 |
| And rows of 2 KB | 216, 316 | 814, 814 | 1,711, 2,053 |
| And the worker | 160, 174 | 934, 1,211 | 1,223, 874 |
| Rows of 4 KB instead | 278, 213 | 782, 676 | not run |

On 2026-11-16, same command (`BOITE_E2E_BROWSER=$(which chrome-headless-shell) nice
bun bench/ui-frames.ts --bundle <dir> --cpu 4 --runs 2 --only "long thread
scroll,open heavy thread,heavy answers scroll"`, each build made with `--build
<dir>`), a loaded machine, so compare rows of one day only:

| Build | Open heavy thread | Heavy answers scroll | Long thread scroll |
| --- | --- | --- | --- |
| Base | 1,761, 1,103 | 0, 54 | 2,636, 2,634 |
| Idle slices, at the live end too | 2,245, 627 | 161, 66 | 2,753, 2,182 |
| Idle slices once the reader left the live end | 631, 355 | 636, 858 | 2,393, 2,561 |

The first is what 916467a4 committed: the wheel up the answers was back near
the base, the open was not. A trace of one idle mount of a 4 KB slice at CPU x4
(the open, six mounts, 36 to 93 ms each) split it: style 21 ms, the prepared
HTML parsed into the DOM 20 ms, layout 9 ms, script 7.5 ms (Svelte; no Markdown
parse or highlight, the worker did them), all of the style and layout forced in
the same task by the pinned list taking its bottom (`BottomEdge.follow` reading
`scrollHeight`), then 10 to 15 ms of rendering in the frame. On 2026-11-16,
same command, machine load (1 min) from 32 down to 9:

| Build | Open heavy thread | Heavy answers scroll | Long thread scroll | Load |
| --- | --- | --- | --- | --- |
| Base | 986, 885 | 0, 0 | 2,367, 2,436 | 32 to 35 |
| 916467a4 | 1,070, 695 | 73, 73 | 1,823, 2,459 | 29 to 30 |
| Off-screen slices skip layout | 702, 222 | 124, 165 | 1,938, 2,200 | 33 to 28 |
| And idle steps that fit, after paint | 223, 466 | 214, 51 | 1,518, 1,399 | 23 to 29 |
| And the layout as a step of its own | 341, 139 | 52, 56 | 2,116, 2,084 | 28 to 20 |
| Final, before the clip margin | 189, 175 | 0, 57 | 1,121, 1,574 | 14 to 12 |
| Base again | 1,127, 477 | 0, 0 | 2,104, 2,214 | 12 to 9 |

The long thread's scrollTop moved about a third of the base's in the window
above (main ms per 1000 px three times the base's), but the text did not.
About 0.9 s into the wheel, the store lands a page of 120 older messages above
the reader. Counted at their class estimates, they grow the list by about
5,000 px in one frame (scrollHeight 33,500 to 38,600), and the list moves
scrollTop by as much, against the wheel. The base counted them at 80 px and
grew them as they were measured, about 3,000 px over the whole wheel. A probe
logging every frame's rows (`?fake=1&long=1`, the bench's wheel of 9,000 px,
CPU x4) found the same text distance for both: base 8,996 to 9,003 px, this
branch 9,009 to 9,183 px, ending on the same prompt (`m-long-320`). The same
page landing with no input moved the text 0.3 px (base) and 0.6 px (branch).
Since then the bench counts the distance the text moved on screen, not
scrollTop. Same command, 2026-11-16, load 8 to 26:

| Build | Open heavy thread | Heavy answers scroll | Long thread scroll | Long thread, main ms per 1000 px | Load |
| --- | --- | --- | --- | --- | --- |
| Base | 495, 426 | 0, 0 | 1,437, 1,628 | 328, 326 | 8 to 9 |
| 57957a49 (clip margin) | 143, 247 | 114, 0 | 1,491, 504 | 310, 311 | 9 to 21 |
| Final (review fixes) | 276, 223 | 66, 126 | 1,890, 1,880 | 326, 314 | 21 to 26 |
| Final again | 201, 177 | 66, 195 | 809, 765 | 338, 338 | 5 to 9 |
| Base again | 604, 1,401 | 0, 0 | 1,952, 1,033 | 360, 337 | 9 to 8 |

The open stays under 500 ms a run; the wheel up the answers stayed under 150
in five runs of six, 195 in the last. Per 1000 px of text, the long thread
costs the base's main thread time; its long frames moved with the machine's
load.

Cutting answers trades the open for the scroll: one answer drawn whole is
2,681 nodes the open lays out at once and a wheel only composites, where cut
rows mount and style as they come. The load of the machine was not controlled.

### While an agent writes

`bun bench/ui-latency.ts --work` opens a conversation whose agent writes, on a
desktop (1440 x 900) and on a phone (390 x 844, a real finger), on the in-memory
client, its events batched as those of a socket are (`ClientEvents`). It watches
2.5 s of frames, types 27 keys in the composer, scrolls up, reads there, and
comes back. Its cases (`bench/ui-latency/work-fixture.ts`): an answer at 50 and
at 400 tokens a second, alone and with fifteen other agents at work, a new answer,
a block of 2,000 lines, a table of 200 rows, a command that prints 10,000 lines,
a turn of 300 calls, pictures. `--against <dir>` plays an older bundle turn by
turn with the new one, `--trace <dir>` keeps a CPU profile, a capture and the
place of every row at each frame of the scroll.

- The block being written is drawn in parts (`DraftParts`, `Draft.svelte`): runs
  of sixteen complete lines, each a block of its own, whose nodes and layout stay.
  A word changes the end of the last run alone. It was one paragraph, laid out
  whole for every word: a block of 2,000 lines froze the page. Code is drawn as
  code from its first line, where it stood as plain text until its fence closed.
- A finished block of code has its copy button at once and keeps its nodes when
  the answer ends.
- What a person selects stays selected. New words are written at the end of
  their text node (`writtenText`), as a node set whole again drops the selection
  in it; and when its nodes leave the page, a paragraph that completes, a long
  answer cut in one more row or, as it ends, in all of them, the selection goes
  to the same words where they are now (`keptSelection`, on the timeline). The
  rows it ends in, and those between, stay drawn as it is dragged over other
  screens, up to 200 rows (`holding`, `lib/message-window.ts`): a row that left
  took the selection. `tests/e2e/answer-hold.test.ts` drags over the words an
  agent writes, points at a link and opens a fold in them.
- What a person reads stays where it is when they leave the end. The rows drawn
  above it then enter at a counted height, often less than their own, and the
  difference is taken from the scroll in the same frame (`EnteringRows`,
  `lib/reading-anchor.ts`), whatever still streams under them. The first pixel of
  a scroll up in an answer of 20 rows threw its text 1,174 px down on a desktop
  and 15,685 px on a phone; now it moves by what the person scrolls.
  Chrome's own scroll anchoring may take the difference first and say so a frame
  later, so the place is read from the page even when nothing is left to move
  (`restoreAnchor`): from the old one, the window drew the answer's rows one
  screen after the other up to its first, all in that frame. `MessageList.test.ts`
  counts the rows built.
- What the parts of a message add up to (a call that runs, its last call, its
  last text, the files it changed, its weight) is a `PartFold`
  (`lib/part-fold.svelte.ts`): one sum for all that ask, kept by blocks of 64
  parts. A call that comes has its own block read again. Every row and card of a
  turn of 300 calls used to read them all.
- A row or a paragraph that comes has its own style read, and nothing beside it.
  Two rules of the app's sheets made the engine read more: `h2 + *` in
  `settings.css` had everything beside a new node read again, a whole answer at
  each of its paragraphs, and `.app:not(.shell):has(...)` the whole phone at each
  row a scroll drew. Over a turn of 300 calls on a phone, 34,569 elements read
  became 9,634; over an answer, 14,063 became 10,087 (`--trace`, one run each).
  `render-cost.test.ts` refuses both forms.

2026-12-24, on a shared Linux runner, 4 processors, `--cpu 4 --runs 5 --against
<before>`, median (worst) of interleaved runs, the build at `847c8642f` before:

| Desktop, CPU 4x | Frames lost a second | Page, ms a second | Key to its picture, ms |
| --- | --- | --- | --- |
| a block of 2,000 lines, before | 56 (57) | 998 (998) | 767 (1342) |
| after | 0 (0) | 530 (537) | 14 (64) |
| a table of 200 rows, before | 0 (1) | 823 (852) | 35 (145) |
| after | 0 (0) | 674 (677) | 20 (73) |
| a turn of 300 calls, before | 0 (0) | 527 (538) | 11 (88) |
| after | 0 (0) | 388 (424) | 9 (63) |

| Phone, CPU 4x | Frames lost a second | Page, ms a second | Key to its picture, ms |
| --- | --- | --- | --- |
| a block of 2,000 lines, before | 57 (57) | 998 (998) | 830 (2080) |
| after | 0 (0) | 658 (671) | 20 (73) |
| a table of 200 rows, before | 0 (0) | 797 (804) | 28 (99) |
| after | 0 (0) | 555 (567) | 19 (74) |

The longest wait for a frame as a person leaves the bottom, ms, same command, the
build at `b55b91499c` before:

| | Desktop, before | after | Phone, before | after |
| --- | --- | --- | --- | --- |
| an answer of 20 rows, CPU 1x | 50 (50) | 17 (17) | 67 (67) | 17 (17) |
| the same, CPU 4x | 200 (217) | 67 (67) | 417 (450) | 33 (50) |
| a turn of 300 calls, CPU 4x | 117 (117) | 67 (83) | 133 (133) | 67 (67) |

### A long prompt

`bun bench/ui-latency.ts --compose` types 27 keys in a composer that already
holds a text of 20,000 characters, at its end and in its middle, while the agent
of its conversation writes; it undoes, opens the file menu over 50,000 names, and
pastes ten pictures, 100 KB of prose, 100 KB without a line break and 1 MB. The
key is timed from the press to the frame that shows it.

What is left of a key in a long text is the browser's own: it lays out the whole
paragraph the caret is in again, with none of our style in the cost. The same
20,000 characters cost a third of it once they hold line breaks. So a pasted text
of more than 50,000 characters is a file beside the box (`takeLongText`,
`lib/composer-attachments.ts`): as text, 100 KB without a line break held each key
0.7 s on a phone, and 1 MB of it froze the page for over a minute.

2026-12-24, on a shared Linux runner, 4 processors, `--runs 5`, median (worst):

| CPU 4x | The act, desktop | Key, desktop | The act, phone | Key, phone |
| --- | --- | --- | --- | --- |
| a key at the end of 20,000 characters | | 17 (40) | | 18 (35) |
| a key in their middle | | 18 (36) | | 18 (40) |
| an undo, then a key | 35 (38) | 19 (39) | 46 (49) | 19 (37) |
| the file menu opens, then narrows | 59 (60) | 16 (74) | 60 (64) | 17 (80) |
| ten pictures pasted, then a key | 101 (105) | 37 (104) | 130 (142) | 40 (128) |

| CPU 1x, `--against 8313407a7b` | The act, before | after | Key, before | after |
| --- | --- | --- | --- | --- |
| desktop, 100 KB of prose pasted | 37 (45) | 18 (19) | 14 (18) | 12 (16) |
| desktop, 100 KB without a line break | 58 (60) | 18 (20) | 37 (46) | 12 (16) |
| desktop, 1 MB of prose | 208 (211) | 38 (39) | 23 (41) | 7 (19) |
| phone, 100 KB of prose | 34 (70) | 15 (15) | 14 (17) | 13 (16) |
| phone, 100 KB without a line break | 69 (72) | 15 (16) | 717 (1357) | 13 (15) |
| phone, 1 MB of prose | 238 (261) | 36 (38) | 24 (39) | 6 (12) |

## What a tap costs

`bun bench/ui-latency.ts --moves` goes through what a person opens, folds,
picks and leaves, on a desktop (1440 x 900) and on a phone (390 x 844, real
touches), on the in-memory fake client in headless Chrome
(`bench/ui-latency/move-steps.ts` holds the list). For each one it says, from
the press: the first frame that answers, the frame that shows what was asked
for, the frame after which nothing moves any more, the longest hold of the
page's thread, how long a loading placeholder stood, the work of the thread, the
layout shift, and what was asked of the core. `--cpu 4` slows the page four times,
about a mid-range phone's WebView; `--rtt 150` puts a distant core behind it;
`--against <dir>` plays an older bundle turn by turn with the new one;
`--trace <dir>` writes a CPU profile of each step. "System Back" is
`history.back()`, a browser's Back and the Android app's before it answered Back
itself; "app Back" is `answerAndroidBack()` ([Back](android-native.md#back)).

What makes a Back quick:

- The thread or activity list stays built under a conversation and under
  Settings (`.mobile-list.covered`: hidden, inert, `content-visibility:
  hidden`). Back shows it instead of building every row again. A phone that
  lands in a conversation builds it once the page is idle. Kept, it answers
  to `mobile-list-kept`, so what looks for the list on screen (toasts, the
  return from Activity) never finds the hidden one.
- A phone back on its list from Activity or Contacts draws the list alone. The
  chat under it is built once the page is idle (`ChatCard.svelte`), for the
  conversation tapped next, and a list that comes back reads no row's place:
  its rows slide only from where they were on screen.
- Settings opened from the chat is a layer over it (`.settings-layer`), at
  every width, and the chat and its sidebar stay built under it, skipped by
  layout and paint. Leaving Settings used to build the whole chat again. On a
  desktop the right panel and the terminal do leave, for they hold native views
  and streams, and what was open in the chat closes as on a press elsewhere.
  Opened from Mochis or Contacts, Settings still replaces the page, so no chat
  is built for nothing.
- A Settings page opened again is whole in its first picture: what it held for
  that machine when it was last left (`recall`, `lib/page-memory.ts`), read
  again behind. Nine pages began empty at every visit, then filled and moved. A
  change made over what was kept waits for what the core holds now.
- A Settings page opened for the first time holds still while it is read. In
  Brain and Diagnostics the cards under the first one wait for its answer out
  of sight (`.page.coming`), asking for theirs meanwhile; the telemetry rows are
  drawn before their switches. Brain moved by 0.34 of the screen on a desktop
  and 0.32 on a phone, General by 0.05 and 0.06; now 0, and 0.01 for General on
  a phone (Chrome's layout shifts, 2026-12-24).
- General and Keyboard are several windows tall. Their first picture holds the
  cards the window shows; each of the others is built behind it, one per idle
  moment, and all at once for a link to a card or another machine picked on one
  (`lib/page-parts.svelte.ts`). With the CPU 4 times slower General came in 98
  ms (worst 99) and Keyboard in 145 (157), 241 (256) and 255 (272) before; the
  page's thread is held 71 and 114 ms, 203 and 207 before, and the last card is
  there about 50 ms later, below the window (medians of 7 runs of each build,
  `bench/ui-latency.ts --moves --only settings --cpu 4`, 2026-12-24, a shared
  Linux runner, 4 processors).
- A prompt that begins by itself, from the queue or another device, takes at
  once the room its answer begins in (`lib/prompt-room.ts`), so the answer's
  first line moves nothing. A queued message went up by 99 px (worst 99) as its
  turn began on a desktop and 127 (127) on a phone, and by 1 (36) and 1 (40)
  since (medians of 5 runs of each build, `bun bench/send.ts --cases queued`,
  2026-12-24, a shared Linux runner, 4 processors).
- The dots of an answer that ends leave their room under the last words on a
  desktop (`DotsRoom`, `lib/prompt-room.ts`). The words came down 29 px (worst
  29) as a long answer ended, and move 1 (1) since; stopped, 32 (32) and 4 (4).
  A phone keeps what it had, 13 px, because its turn's line grows by its
  buttons in the same picture (medians of 6 turns of each kind on a real core,
  painted positions, 2026-12-24, a shared Linux runner, 4 processors).
- An icon is one component and one effect that writes its shapes at once
  (`icon-plugin.ts`): a page of the settings holds a quarter of its elements in
  icons, each of which was two components, eight derived values and an effect
  for every shape. The keyboard's page went from 225 ms (worst 230) to 200
  (209), a first opening of Settings from 167 to 154, a conversation on a phone
  from 203 to 198, in a build that also catches a press on what moves (`bench/ui-latency.ts --moves --cpu 4`, medians of five runs of each build,
  2026-12-24, a shared Linux runner, 4 processors).
  What all icons do is written once, in the calls Svelte's compiler makes: a
  copy in each of the 287 drawn weighed 131 KB of the interface. 1,200 icons
  take 5.0 ms either way, and 8.1 ms with the attributes spread on, the short
  way that Svelte offers (medians of 139 rounds, 2026-12-25, Chrome on Linux).
- An opening goes through the core's answer, and asks for the exchanges with
  other agents, before its first picture. Painted first and asked once idle, a
  conversation came 8 to 18 ms sooner with the CPU 4 times slower, and one with
  an exchange in sight moved by 72 px at every opening, 0 this way (medians of
  10 openings of each build, twice, 2026-12-24, a shared Linux runner, 4
  processors).
- The right panel slides only when it is opened or shut beside the conversation
  on screen. With another conversation or page it is there, or gone, in the same
  picture (`Closing.drop`, `still`): the slide moved the whole chat again while
  it was being read, and a mochi's conversation was laid out at three widths.
  Nor does a panel whose code comes after it was opened: its stand-in holds its
  room already. The first mochi opened after a launch settled 750 ms after the
  click and shifted by 0.38, now 362 ms and 0.003 (medians of 5 runs of each
  build, CPU 4 times slower, `bench/ui-latency.ts --moves --only threads`,
  2026-12-24, a shared Linux runner, 4 processors).
- A menu, a page or a sheet shows in the frame that answers the press. Its
  animation starts one frame in (`--motion-lead`, `styles/tokens.css`). From
  its first keyframe, at opacity 0, it stayed invisible for two or three frames.
- A notice (`lib/notify-corner.ts`) takes its place in the frame that draws the
  page under it: a page, a bar or the composer that comes, leaves, slides or
  grows places it again. A timer read the layout every 300 ms before, so on a
  phone the notice lay over the composer for 610 to 700 ms after a conversation
  opened, and on a desktop it flew across the conversation for 350 to 430 ms
  after Settings closed. Now 0 ms in both (two runs of each build, 2026-12-24,
  a shared Linux runner, 4 processors). Another slot is taken at once; within
  one, notices still glide around each other. So does the foot of the page in
  front (`data-stays`), while it stays there: gliding in its own slide, a
  conversation was laid out again at each frame. A phone's move between the
  list and a conversation takes 4 to 8 layouts, 14 to 16 with that glide, and
  13 to 35 ms less work with the CPU 4 times slower (`bench/ui-latency.ts
  --moves --only phone/threads --cpu 4`, medians of five runs, same day and
  runner). Its first picture comes no sooner.
  The room a page keeps for it (`--corner-room`) is not inherited: it was, and
  each notice restyled everything the page holds, 10 to 30 ms on a phone's
  Settings with the CPU 4 times slower.
- What loads says nothing for its first 200 ms (`.loading-notice`,
  `--dur-quiet`), the outline of a conversation included: a quick machine
  answers sooner, and the outline was three frames of flicker.
- Keys held down open the conversation they stop on. A step says where the next
  one starts from at once, and one conversation is opened per frame
  (`lib/command-table.ts`).
- The Android app answers Back in the page, without a round trip through the
  WebView's history.

First frame, median of 5 runs in ms, two interleaved rounds of the build before
(`24f44f9fd`) and after, with the phone's bench of that day, five runs,
2026-11-19, on a shared 16-thread Ryzen under load from other jobs:

| Step | CPU 4x before | CPU 4x after | CPU 1x before | CPU 1x after |
| --- | --- | --- | --- | --- |
| Open a conversation (tap) | 195, 177 | 173, 184 | 87, 72 | 77, 73 |
| Back to the list (arrow tap) | 406, 410 | 170, 161 | 94, 103 | 71, 63 |
| Back to the list (system Back) | 355, 249 | 136, 83 | 76, 51 | 16, 16 |
| Back to the list (app Back) | | 82, 96 | | 17, 14 |
| Open Settings (tap) | 161, 142 | 139, 179 | 60, 70 | 76, 54 |
| Leave Settings (system Back) | 445, 407 | 89, 84 | 65, 71 | 15, 19 |

A tap's numbers include the 40 ms the finger is down: the action runs on
release. The move after the first frame is the slide, `--dur-3` (220 ms).
At 4x, what is left of a Back is mostly the style of the revealed list, worked
out for its first frame.

### With 7,000 conversations

The rows of `store.threads` are deep reactive proxies, and reading one costs
about a hundred times a plain object. No list reads them: `store.glances`
(`lib/store/glances.svelte.ts`) copies what a list, a count or a search needs
out of every row, 64 rows to a derived run, so a row that changes copies its run
alone and gives the other rows back as the same objects. The sidebar, the
phone's lists, Activity, the rail's badge, the palette and the read ahead go
over those (`lib/list-entry.ts`), and ask `store.rowOf(id)` for the live row of
what they draw.

Each copy carries the state the lists say of it (`listed`: its own, its
helpers' and the requests held for it), so ordering a list looks nothing up.
`glancesOf(project)` gives the same array back while none of that project's
conversations moved: a conversation that is read or starts working sorts its own
project's card, not the 7,000 rows of the others.

The palette reads the words of every conversation while the page rests, between
its opening and the first letter, the done and archived ones as they come
(`ThreadSearch.prepare`). What the conversations of one project, model and state
share is looked up once for 64 rows. A letter only scores the rows: where each
word lands is worked out for those that are drawn (`ThreadMatcher`).

`bun bench/ui-latency.ts --moves --bundle <after> --against <before> --runs 5
--only list-7000,phone/list-7000 --cpu <n>`, 2026-12-24, on a shared Linux
runner, 4 processors, 5 ms to the core and back: the picture asked for, median
(worst) of 5 interleaved runs in ms, the build at `2f2ac0a99` before.

| Gesture | CPU 1x before | after | CPU 4x before | after |
| --- | --- | --- | --- | --- |
| open a conversation | 230 (238) | 40 (41) | 1089 (1269) | 174 (182) |
| open one already read | 140 (142) | 32 (34) | 679 (755) | 146 (151) |
| a name that changes in the list | 81 (92) | 14 (15) | 398 (428) | 30 (35) |
| palette, whole | 144 (179) | 38 (46) | 564 (612) | 185 (333) |
| palette, first letter | 173 (182) | 43 (46) | 714 (732) | 167 (184) |
| palette, second letter | 205 (213) | 21 (23) | 859 (927) | 80 (84) |
| Activity | 81 (82) | 23 (24) | 400 (467) | 98 (100) |
| phone, back to the list | 52 (54) | 23 (23) | 271 (282) | 98 (101) |
| phone, conversations tab | 118 (123) | 32 (34) | 620 (637) | 136 (140) |
| phone, search, first letter | 171 (180) | 36 (41) | 698 (707) | 164 (170) |

## What the UI costs at rest

A loop on screen, a spinner of a few pixels included, keeps the compositor
drawing on every refresh of the monitor. Sixteen working threads put one on
every row of the list: the GPU process near half a core with the window in
front, and as much with Boite left visible beside a game.

- `lib/at-rest.ts` marks `<html data-at-rest>` while the page is hidden,
  another application is in front of its window, or nobody has touched the PC
  for two minutes, and every endless animation reads its play state from
  `var(--loops)`, paused there. In the shell the answer comes from
  `user_presence` (the window in front and the system's last input, polled
  every 5 s, and every 10 s at rest) and the shell's `window://focus` event, since the webview's own
  focus moves to a browser surface of the same window. Any input on the page,
  or the window brought to front, plays them again at once. A tour picture is
  the exception: it plays while seen (`.agents/DESIGN.md`, 2026-10-16).
- What the page looks at by itself goes through `lib/beat.ts`: whether the
  system slept and whether the page froze. Each keeps its own pace while
  somebody uses the page, comes round once in ten seconds at rest, at once when
  the person is back, and never while the page is hidden.
- The loops on screen while agents work turn in `steps()` or ease down a
  `--loop-*` staircase of `app.css`, one step a 60th of a second, and
  `lib/loop-phase.ts` starts each on the same 60 Hz grid of the document
  timeline, when it starts and when it resumes: together they make 60 frames a
  second, not one a refresh of a 144 Hz monitor or of headless Chrome.
- An answer that streams reaches the page ten times a second at rest and once a
  second while it is hidden (`ws-client-frames.ts`), not at every frame: beside a
  game its layout is the cost, and nobody reads word by word there. What
  tells the person something still arrives at once, with all that came before it.
- `render-cost.test.ts` rejects an endless animation that ignores
  `var(--loops)` and a working-state loop off the 60 Hz grid.

`bun bench/ui-at-rest.ts --runs 2`, 2026-10-17, headless Chrome on ANGLE
Direct3D 11 (RTX 5080), `?fake=1&working=16`, 6 s windows, CPU per wall
second of the renderer and GPU processes, the base being `7c7327ab` with this
change's fake client:

| Scenario | Renderer ms/s | GPU ms/s | Frames/s |
| --- | --- | --- | --- |
| Nothing working | 3 to 4, then 3 to 4 | 3 to 5, then 3 to 4 | 1.8, then 1.8 |
| 16 working, in front | 136, then 75 | 414 to 436, then 135 to 143 | 352 to 357, then 63 |
| 16 working, another application in front | 124 to 126, then 12 to 40 | 376 to 387, then 7 to 8 | 353 to 359, then 2.8 |
| 16 working, phone list | 108 to 110, then 60 to 84 | 88 to 374, then 110 to 122 | 345 to 360, then 61 |
| 16 working, one answer streaming | 439, then 435 to 457 | 458, then 440 to 454 | 357, then 331 to 345 |

Renderer and GPU together drop 62 % with the window in front and 93 % behind
another application. A streaming answer still draws on every frame: the fake
agent writes a token every 16 ms, about 2,000 characters a second, and its
layout, not the loops, sets the cost. Headless Chrome follows no monitor, so
its frame rate stands for a fast one; at 60 Hz the staircases save little in
front and the rest still saves the whole cost. Not measured in WebView2.
[Report](../../bench/results/2026-10-17-ui-at-rest.md).

`bun bench/page-aside.ts <boite> <before> <after>`, 2026-12-24, a shared Linux
runner, 4 processors and no graphics card, so what a card would draw is in it: an
answer of forty words a second that stays in view, 5 windows of 5 s of both
pages in turns, processor time a second, median and worst:

| The window is | Page before | After | Whole browser before | After |
| --- | --- | --- | --- | --- |
| In front | 221 ms, 225 ms | 218 ms, 229 ms | 412 ms, 416 ms | 415 ms, 433 ms |
| Beside another program | 196 ms, 210 ms | 93 ms, 103 ms | 252 ms, 268 ms | 134 ms, 144 ms |

Half of the gain is the ten a second, the other half that the paragraphs of the
answer do not ease in there: at four a second one was always on its way.

### What a page left running holds

Beyond the loops, a page left open kept a few costs that nothing on screen
needed:

- The model cache was rewritten in `localStorage` on every probe answer, and a
  restore serialized the provider and account lists three times to compare
  them. `saveModels` now writes at most once a second, the last state, and on
  `pagehide`; `restoreModels` compares the lists field by field (`sameJson`).
  A `thread.load` sample, one per working thread at each load report, found its
  row with `Array.find` through the store's proxy; `Threads.rowOf` reads the
  row's position from an id index and checks the id there, so a row replaced
  in place is still found, and builds the index again when the list is
  replaced, grows or moves.
- A composer tile drew its picture as a `data:` URL, the whole picture decoded
  for a 56 by 42 tile, with a multi-megabyte string in the DOM.
  `lib/attachment-previews.svelte.ts` makes one WebP thumbnail at twice the
  tile's size when the picture is attached, and the enlarged preview draws the
  bytes through an object URL; each URL is revoked when its picture leaves the
  prompt. What is sent does not change.
- A hidden terminal kept its xterm and its WebGL context. It now loses the
  context through `WEBGL_lose_context` as it leaves the page (xterm's addon
  only removes its canvas, which holds the context until a collection), and
  drops the whole xterm after five minutes hidden
  ([terminal](terminal.md#the-screen)).
- Every row of a windowed list had its own `ResizeObserver`, and every
  threshold an `IntersectionObserver` crossed read the list's place again. The
  rows of a list share one observer, and those notifications read the layout
  once a frame. Deferred pictures and files had one `IntersectionObserver`
  each, rooted at an ancestor found by reading `getComputedStyle` up the tree;
  `lib/on-view.ts` shares one observer per scrolling root and margin, and the
  timeline marks itself `data-scroll-root`.
- A text from 20,000 characters goes through its grammar in a worker
  ([panel](panel.md)).

The second clock (`lib/clock.svelte.ts`), which the working rows read for
their elapsed time, keeps ticking at rest and stops only while the page is
hidden: a window left visible beside another application is at rest and
still shows its times.

`bun bench/ui-at-rest.ts --only working --runs 3 --wait 120`, 2026-10-17,
headless Chrome on ANGLE Direct3D 11 (RTX 5080), `?fake=1&working=16` with
nobody at the PC, 6 s windows, the base being `1c168fd6` and the heap read
after 120 s. After is measured again on 2026-10-18, merged with `origin/main`
at `9ffdb977`, with the second clock ticking at rest:

| Measure | Base | After |
| --- | --- | --- |
| Frames/s | 2.7 to 3.0 | 2.8 to 3.0 |
| Renderer ms/s | 10 to 15 | 8 |
| GPU ms/s | 6 to 7 | 4 |
| Renderer main thread ms/s | 5 to 7 | 4 |
| Long tasks since load | 2 to 4 (191 to 740 ms) | 0 to 1 (0 to 51 ms) |
| JS heap, MiB | 9.9 to 14.5 | 11.2 to 13.8 |

The long tasks are the page's load, which this change does not touch and the
lean boot on main shortened, and the heap stays within run-to-run noise.

With five terminals opened then hidden, `bun bench/ui-at-rest.ts --only
"hidden terminals"` (2026-10-18, xterm on WebGL, the base being `origin/main`
at `b611c01f`) counts the contexts still live, neither lost nor collected,
before the window's two forced collections and after them:

| Run | Base | After |
| --- | --- | --- |
| `--runs 2`, window 1 s after hiding | 5 live, then 5; heap 12.5 and 16.4 MiB | 0 live, then 0; heap 10.2 and 10.1 MiB |
| `--wait 310`, window 310 s after hiding | 5 live, then 5; heap 12.9 MiB | 0 live, then 0; heap 12.5 MiB |

The base keeps every hidden screen's context; after, each is lost as its
screen leaves the page. Past five minutes the xterms are gone too, which
moves the heap by less than its run-to-run spread.

`bun bench/ui-frames.ts --only "<scenario>" --runs 3`, 2026-10-17, headless
Chrome at 1280 by 890:

| Scenario | Base | After |
| --- | --- | --- |
| Large file highlight, grammar on the main thread | 108 to 242 ms | 0 to 2 ms |
| Large file highlight, long tasks | 2 to 3 (2,706 to 5,423 ms) | 1 to 2 (204 to 616 ms) |
| Typing with a 1920 by 1080 PNG attached, key p95 | 16.7 to 17.6 ms | 16.0 to 17.5 ms |
| Typing with a 1920 by 1080 PNG attached, long tasks | 0 | 0 |
| The same picture, as the tile decodes it | 1920 by 1080 | 149 by 84 |
| Long thread scroll, long tasks | 2 (112 ms) | 0 |
| Heavy thread jumps, long tasks | 0 to 2 in 8 runs (0 to 147 ms) | 0 in the last 4 runs, 2 to 5 (117 to 436 ms) in 4 earlier ones |

The picture rows are from 2026-10-18 with the base at `15fdbb81`: the bench
draws a 1920 by 1080 PNG in the page from a fixed seed, 1,311,112 base64
characters, and waits for the tile to show it. Typing costs the same on both
sides; what the thumbnail changes is the picture the tile keeps decoded, about
7.9 MiB of pixels on the base against 49 KiB after. An earlier version of this
table compared bytes the decoder rejected, so neither side drew a picture.

The large file task left after the change is the browser building 23,000
highlighted nodes, not script. The heavy thread jumps scenario is noisy on both
sides; in its profiles the long tasks are rows mounting (`innerHTML` and the
scroll anchor's layout read in `remember`), none of it code this change
touched, and yielding from script would not split them, so nothing yields
there.

## What the core costs at rest

Nothing in the core or in the host of its agents looks whether something
changed: it is told, by the system for a file and by its own journal for the
rest. `bun bench/core-idle.ts <before> <after> --seconds 60 --runs 10 --folder <heavy>`,
2026-12-24, a shared Linux runner, 4 processors. Both run at once, each case with a
core of its own, and the first window is the first minute after the start.
Median, then the worst minute:

| Core at rest | Wakes a minute before | After | Processor after | Own memory |
| --- | --- | --- | --- | --- |
| Nobody connected | 57, 73 | 5, 20 | 0.3 ms | 5.2 MiB |
| The app open on a conversation | 57, 72 | 6, 22 | 0.4 ms | 6.5 MiB |
| A paired phone connected from afar | 66, 79 | 13, 26 | 0.7 ms | 5.1 MiB |
| 20 conversations, their agents ready | 57, 74 | 5, 21 | 0.4 ms | 8.2 MiB |
| A repository of 50,000 files | 57, 75 | 5, 17 | 0.3 ms | 6.8 MiB |
| A mochi with a routine and a trigger on those files | 61, 72 | 9, 25 | 0.7 ms | 11.2 MiB |
| 2,900 conversations in the journal | 57, 74 | 5, 20 | 0.4 ms | 8.1 MiB |

On a shared Windows runner, 4 processors, `--runs 7`, the same day: nobody connected
62, 78 before and 6, 26 after; the app open 60, 75 and 6, 23; a mochi with a
trigger 122 and 7, but for the minute of its first turn. There the core maps 16
to 36 MiB.

The host wakes 0 times in all of them, and neither writes a byte after the
first minutes. Almost all of the wakes before were a look at the policy file
every 3 seconds. A phone is asked whether it is still there. While an agent
works the core measures it each second, every 5 seconds with nobody connected:
0.4 % of one processor for both, on Linux, where the host reads `/proc`.

## Beside the person's own work

Agents run on the machine somebody plays and builds on, so all that they start
comes after what the person does ([how](rust.md)). `bun bench/beside.ts <before> <after> --runs 5`, 2026-12-24,
a shared Linux runner, 4 processors, with systemd: an agent and a program of the
person each count on every processor for the same 4 seconds. Median, then the worst:

| | Before | After |
| --- | --- | --- |
| The person's program keeps, of what it reaches alone | 57 %, 55 % | 83 %, 81 % |
| The agent's gets | 56 %, 59 % | 32 %, 35 % |
| Boite answers while both work | 0.5 ms, 6.6 ms | 0.5 ms, 8.4 ms |
| First word of an agent while both work | 90 ms, 102 ms | 69 ms, 83 ms |

An agent alone still has the whole machine. The core itself stays at the
priority of a person's program: what it does is an answer somebody waits for,
and its one writer must not wait behind a build.

Windows goes by rank alone. On a shared runner (4 processors, 8 runs of 4 s,
2026-12-24) the person's program keeps 101 %, 90 % at worst, and beside it an
agent gets 0.0 %: a new one says its first word after 3.9 s, about when that
program ends, against 0.3 s with nothing beside it. Boite answers in 1.0 ms
meanwhile, but the last answer of nearly every round took 0.3 to 0.5 s; why is not
known. In two of 27 rounds this bench, a program of the usual rank like Boite, was
itself held for 3 s, and in a third an answer took as long.

macOS has no way that gives the person the processors and leaves the agent some.
The same two programs on a shared macOS runner (15.8, Apple silicon, 3
processors), 2026-12-24, medians of 5 runs of 3 s, of what each reaches alone:

| The agent runs with | The person's keeps | The agent's gets | With nobody beside it |
| --- | --- | --- | --- |
| Nothing | 49 % | 50 % | 100 % |
| A niceness of 10 | 49 % | 50 % | 101 % |
| `taskpolicy -c utility` | 49 % | 51 % | 99 % |
| `taskpolicy -c background` | 98 % | 1 % | 25 % |
| `taskpolicy -b` | 98 % | 0 % | 52 % |

An Intel Mac (4 processors) shows the same: 66 % with nothing, 72 % with a niceness
of 10, within what one run differs from the next. The disks do obey: beside four
programs that write, one that reads 16 KiB here and there reaches 31 MB/s, and 60
when they have `IOPOL_UTILITY`, of 68 alone; of its hundred reads the slowest takes
1.3 ms, and 0.5.

## In the files of a project

Boite reads a project through git and leaves nothing in it: beside its own refs
and their objects, turns change no file of `.git`, neither its index nor a
lock. `bun bench/project-files.ts <boite>`, 2026-12-24, 50,000 files, shared
runners of 4 processors, median and worst:

| | Linux | Windows |
| --- | --- | --- |
| First turn, which reads all of it once | 426 ms | 1,000 ms |
| A turn that changes 100 files, with its checkpoint | 264 ms, 271 ms | 756 ms, 781 ms |
| `git.status` | 84 ms, 89 ms | 99 ms, 101 ms |

Windows refuses to rename a folder while anybody reads a file in it, and git
reads the files that changed. A program that replaces, renames and deletes
100 files and their folder without a pause was refused 154 of 7,901 times beside
turns without a pause, 15 of 6,920 beside `git status` alone and never beside
nothing. In a folder that git ignores, where builds write, it was refused never.
On Linux nothing is ever refused. No git runs for a conversation at rest.

## What a long day holds

The desktop page of a machine with many agents at work stays open for days,
often minimized. `bench/ui-heap.ts` plays that stream on the fake client
(`?fake=1&load=<n>`, `lib/fake-client/load.ts`): each busy thread types two
deltas and starts one short-lived process per tick, sends its row and load
every ten ticks, a tool call with a 16 KiB output every thirty, a new turn
every three hundred. `&machines=1` gives the second machine the same load in
its own store. The bench samples the JS heap with garbage collected twice, the
DOM, the listeners and the renderer's private bytes, and `--core` plays echo
agents on a real core instead.

What the UI held without bound:

- The open thread's live end. Messages arriving on the subscribed thread were
  appended for as long as it stayed open, while a thread left keeps 4 MiB in
  the reading cache. Now, while the list follows the bottom,
  `store/live-end.ts` checks the budget on message arrival. It reuses the
  weights of unchanged messages in blocks of 64. Past the reading cache's
  live window bound (8 MiB of UTF-16 data or 2,000 messages), it keeps the newest 4 MiB or
  1,000 messages with their turns
  and sets `messagesBefore` to the first one kept: scrolling up reads the rest
  again from the core. The heights and rises the list measured for the rows
  that left go with them.
- The trace panel's process rows, about 850 bytes of heap each, at one row per
  process the open thread starts. The client now keeps at most `TRACE_LIMIT`
  (200) of them, and none while the trace view is closed.

Not growing: thread rows, delegation refreshes, Tauri IPC callbacks and the
module caches (Markdown, highlighting, measured heights, media sizes) stay
flat, as does the DOM of a visible list. A hidden page runs no frame callback
and no `ResizeObserver`, so a long answer streamed while minimized mounts its
rows until the window comes back.

`bun bench/ui-heap.ts --bundle <dir> --machines --load 4 --tick 25 --switch 0 --minutes 9 --sample 60`,
2026-10-17, Windows 11, headless Chrome on the GPU, same bundle with the bound
turned off for the first column:

| minute | heap before, MiB | messages held | heap after, MiB | messages held | trace rows |
|---:|---:|---:|---:|---:|---:|
| 0 | 51.3 | 22 | 51.3 | 22 | 5 |
| 3 | 53.6 | 68 | 54.6 | 68 | 7,165 |
| 4 | 58.2 | 84 | 56.4 | 38 | 9,553 |
| 6 | 64.1 | 114 | 59.4 | 44 | 14,250 |
| 9 | 72.4 | 150 | 64.9 | 30 | 20,092 |

The heap still rises 1.5 MiB a minute in the after column: the trace rows,
about 16 MiB at minute 9. Without them the heap after the change stays between
48 and 49 MiB from minute 3 on, while before it rises from 48 to 57 MiB. With
the trace bound beside it, so no trace row while the trace view is closed, the
same command on a prebuilt `--bundle` measures 51.3 MiB at minute 0, then 45.3
to 47.2 MiB from minute 1 to 9 (46.8 at minute 9), 28 to 68 messages held and
140 to 146 MiB private in the renderer.

Sixteen agents, and a person who opens another of their conversations every four
seconds: `bun bench/ui-heap.ts --load 16 --tick 20 --switch 4 --minutes 8
--sample 60`, five times the pace of the fake's day, about 48,000 deltas and 80
turns a conversation. 2026-12-24, on a shared Linux runner, 4 processors:

| minute | heap, MiB | DOM nodes | listeners | an opening, ms: median (worst) |
|---:|---:|---:|---:|---:|
| 0 | 78.8 | 14,232 | 1,684 | 412 (412), the first |
| 1 | 85.9 | 15,267 | 1,900 | 222 (330) |
| 4 | 79.5 | 5,253 | 450 | 77 (120) |
| 6 | 80.9 | 6,078 | 537 | 89 (290) |
| 8 | 78.9 | 4,942 | 407 | 90 (209) |

Nothing grows, and an opening at the end is no slower than at the start. The
pictures and other files the page holds go from 70 to 194 at most and to 25; it
keeps no worker.

## Script text at launch

Chrome keeps the text of every script a page ran, for V8 to compile lazy
functions from (Blink's `parkable_strings`), and JavaScriptCore does the same.
A string holding only Latin-1 takes one byte a character; one character past
U+00FF (a curly quote, an arrow, `…`) makes the whole string two bytes a
character. Before this, six chunks a cold start loads (the boot, the
conversations, the settings, the right panel, the terminal and the English
catalogue) each held a few such characters, in strings, patterns and a
library's tables: 5.43 MiB of the 6.03 MiB of script text the page kept.

`one-byte-scripts.ts` sets Rolldown's `charset: 'ascii'` on the app and on each
worker bundle, so the bundler writes those characters as `\u` escapes: the
same values in strings, templates, identifiers and patterns (a pattern's
`.source` shows the escape, and no code reads one with such a character).
What the bundler cannot escape fails the build with the file and the
character: the text of a tagged template like `String.raw`, a script imported
with `?url` and emitted as a file, and a script under `public/`, links
followed as Vite follows them, which are copied as written. A `?url` script small enough to be inlined becomes a base64
`data:` address the check does not decode. After minification the plugin writes Latin-1
letters from U+00C0 through U+00FF directly in catalogue strings and plain
templates when there is no source map. It keeps escaped backslashes and
tagged templates intact. The catalogue still fits a one-byte string in the
engine. The original measurements below used escapes for those letters too.

`bun bench/ui-script-memory.ts --bundle <dir> --runs 1 [--phone | --android <emulator serial>]`,
2026-12-02, base `2c6644ec8` and the same commit with this change, one run of
each bundle in turn: six pairs on Linux x64 in chrome-headless-shell, five on
an Android 16 emulator (x86_64, 2.4 GB) in Chrome 133 with low-end mode on,
where each phase is a fresh page measured 25 s after it loads (the bench says
why). Since these runs, the bench also refuses to measure such a page unless
its traffic shows it listed the conversation, and for `open` that the core
answered its opening. Script text is what the page fetched, at the width the engine stores
it; parkable is Blink's own count; private is the renderer's Private_Clean +
Private_Dirty, median:

| Where | Phase | Script text, MiB | Parkable strings, MiB | Renderer private, MiB |
| --- | --- | ---: | ---: | ---: |
| Desktop 1280x860 | cold | 6.03, then 3.32 | 5.85, then 3.13 | 82.54, then 80.07 |
| Desktop 1280x860 | conversation open | 6.03, then 3.32 | 5.85, then 3.13 | 87.87, then 84.63 |
| Phone 390x844, low-end mode | cold | 6.06, then 3.35 | 5.89, then 3.17 | 80.30, then 78.73 |
| Phone 390x844, low-end mode | conversation open | 6.06, then 3.35 | 5.89, then 3.17 | 86.27, then 84.33 |
| Android Chrome, low-end mode | cold | 3.47, then 1.85 | 3.42, then 1.79 | 59.20, then 55.12 |
| Android Chrome, low-end mode | conversation open | 3.48, then 1.84 | 3.42, then 1.79 | 57.02, then 56.18 |

A few runs of either build put the headless renderer near 40 MiB private
instead of 80, so the medians sit among the 80 MiB runs. The French
catalogue, the math renderer, the code highlighting and Markdown workers and
the terminal's WebGL addon held 0.95 MiB more such text, loaded when used, now
one byte a character too. Not measured in WebView2 or WKWebView.

## Browser tools and review bundle size

Measured on Windows with Bun 1.4.2 on 2026-10-02, using `bun run build:ui`
for both `83ae9b4` and the browser tools, recording, linked PR review and remote
preview changes. Totals exclude precompressed `.br` and `.gz` copies, as
`scripts/ci/budgets.ts` does.

| Build | UI entry | Complete UI |
| --- | ---: | ---: |
| `83ae9b4` | 407,290 bytes | 3,751,358 bytes |
| Browser tools and remote review | 478,371 bytes | 3,835,773 bytes |

The added dialogs, browser controls, recording encoder support and translations
add 84,415 bytes (2.25%) to the complete UI. The WebM duration parser, removed
since recordings became MP4 only, loaded only when finalizing a recording. The total UI budget increases by 84,000 bytes to
3,880,000, leaving about 44 KB of headroom; entry and core budgets are unchanged.

### Phone navigation and remote viewport controls

After integrating `main` (`1bc9d2d`), `bun run build:ui` on Windows with
Bun 1.4.2 on 2026-10-02 measured 3,883,595 bytes for the complete UI.
The desktop CI build at `2cd9f84` measured the same total. Main's desktop CI
reported 3,761.8 KiB; this mobile follow-up reports 3,792.6 KiB, about 30.8 KiB
more for the top navigation, pairing recovery, viewport controls and their
translations. These totals exclude precompressed copies.

The total UI budget increases from 3,880,000 to 3,920,000 bytes, leaving
36,405 bytes of headroom. The entry and core limits stay unchanged. This
records the feature cost; it does not claim a size or startup improvement.

### Chat reply activity

On 2026-10-03, `bun run build:ui` with Bun 1.4.2 on Linux measured
4,010,822 bytes for the complete UI and 537,206 bytes for its entry chunk,
after integrating `main` at `2ba18d9b`. Main's 4,020,000-byte UI limit covers
this build with 9,178 bytes of headroom; entry and core limits stay unchanged.
Totals exclude precompressed copies, as `bun scripts/ci/budgets.ts` does.

Before that integration, the same command measured 3,984,925 bytes after
integrating `main` at `1c6d8319`, matching desktop CI. The steering-activity
fix adds 126 bytes to the 3,979,995-byte build at `46388ac4`; the intervening
usage changes add another 4,804 bytes. The earlier UI limit adjustment is
superseded by main's text-alignment budget.

### Agent discussions

On 2026-10-11, `bun run build:ui` with Bun 1.4.2 on Linux measured 4,483,627
bytes for the complete UI and 585,725 bytes for its entry chunk. Main's desktop
CI at `4762402b` reported 4,366.7 KiB complete and 567.8 KiB entry; the
discussion rows, the Discussions tab with its conversation view, the avatar and
their translations add about 12.1 KB, net of the removed message bubble. The
total UI budget increases from 4,475,000 to 4,500,000 bytes, leaving 16,373
bytes of headroom; entry and core limits stay unchanged. Totals exclude
precompressed copies, as `bun scripts/ci/budgets.ts` does.

### Update everything

On 2026-10-13, after integrating `main` at `8ac1d98f`, `bun run build:ui` with
Bun 1.4.2 on Linux measured 4,888,826 bytes for the complete UI and 522,879
bytes for its entry chunk. Main measured 4,864,454 and 523,647 at that commit
([CI](ci.md#build-cost)). The sidebar's update card, its plan, its rows that
land one at a time, its two buttons and Restart, and the Update all button in
Machines add 24,372 bytes: the card's chunk, its styles, the icon chunks split
out now that it draws machine icons, and the translations. The entry chunk is
768 bytes smaller. The total UI budget
increases from 4,872,000 to 4,898,000 bytes, leaving 9,174 bytes of headroom;
entry and core limits stay unchanged. Totals exclude precompressed copies, as
`scripts/ci/budgets.ts` does.

### Process load pacing and trace rows

On 2026-10-16, after integrating `main` at `0f480824`, `bun run build:core`
with Bun 1.4.2 on Linux measured 4,246,842 bytes of core JavaScript. Main
measured 4,237,867 at that commit. The load pacer, the bare-name spawn
resolver, the trace row pruning, the jobs packet filter and the batched audio
walk add 8,975 bytes. The core JavaScript budget increases from 4,240,000 to
4,249,000 bytes, leaving 2,158 bytes of headroom; UI and core entry limits stay
unchanged.

## The desktop browser on a phone

A paired phone watching the desktop's browser tab, before the agent's browser
moved to the conversation's machine ([the agent's browser](browser.md)), waited a fixed 300 ms after
each frame, on top of the trip itself: two frames a second on a quick link. It
now asks again as soon as a frame arrives, never closer than 250 ms to the last
request, with one request in flight. The desktop captures the tab at q75
instead of q90 before shrinking it to the phone's width: the frame sent is the
same size, and the capture to shrink is a third smaller. Through a scratch core
on 2026-10-03, a moving page went from 2.0 to 4.0 frames a second with 80 ms
of added latency, and from 1.6 to 3.3 with 200 ms
([results](../../bench/results/2026-10-03-remote-browser-frames.md)). The
desktop's capture and shrink take 100 to 140 ms a frame. The phone decodes each
frame before showing it, so a frame never appears half loaded; that decoding
was not measured on an iPhone.

Since 2026-10-05 the frames come from the agent's browser on the machine of the
conversation ([the agent's browser](browser.md)). Through a scratch core on the
Linux container `boite`, a moving page gave 4.0 frames a second with no added
latency, 3.4 with 80 ms and 2.5 with 200 ms; the capture in the core's browser
takes about 200 ms a frame for that page
([results](../../bench/results/2026-10-05-remote-browser-frames.md)).

Since 2026-10-15 the frames come from a screencast of the tab on its own
DevTools session ([the agent's browser](browser.md#watching-it)). Chrome sends a picture
only when the page draws, and a viewer naming the frame it shows gets
`unchanged` on a still page. On a still page a viewer went from 163 to 15 KiB/s
of base64 and the core's Chrome from 8 % to 0 % of a core; on a moving page the
trip lost about 72 ms at the same four frames a second and the same Chrome CPU
([results](../../bench/results/2026-10-15-perf-browser.md)).

## A remote browser view

Since 2026-11-11 the agent's browser draws without the GPU at a device scale
of 2, and a viewer is pushed its screencast on a socket of its own instead of
asking for each frame ([the agent's browser](browser.md#watching-it)), the way
T3 Code's browser does. Measured on 2026-11-11 with
`bun bench/remote-browser-frames.ts --seconds 8 --rtt 0,80` and its `--still`,
`--width 2400`, `--webgl` and `--webgl-heavy` variants, on `origin/main`
(07124676) and on the branch, on a Windows 11 desktop (Ryzen 7 7800X3D,
Radeon RX 6750 XT, Chrome 157), a page of 1200 × 1300 CSS pixels watched at
780 px ([results](../../bench/results/2026-11-11-remote-browser-stream.md)):

| Moving page | Pictures/s | KiB/s | Chrome CPU | Change shown after |
| --- | --- | --- | --- | --- |
| Before, polled | 4.0 | 433 | 29 to 40 % | 377 ms |
| After, polled by an older client | 4.0 | 414 | 117 to 132 % | 372 ms |
| After, pushed | 25.6 to 27.7 | 2444 to 2638 | 127 to 147 % | 39 to 64 ms |
| After, pushed, 80 ms of latency | 12.4 | 1181 | 128 % | 107 ms |

A still page sends nothing either way and Chrome stays under 3 % of a core. A
viewer 2400 px wide was sent 1200 px stretched; it is now sent the 2400 px the
page drew, 536 KiB a picture and 20 to 21.7 pictures a second.

The cost is processor time and bytes. Chrome draws four times the pixels on
the CPU: about four times the processor time on a plain animated page, and the
page's own animation runs at 53 frames a second instead of 260. A push carries
about six times the bytes of the four frames a second a poll took. WebGL has
no GPU: on Windows Chrome uses Direct3D's software rasterizer, and a simple
shader went from 44 % of a core to 300 to 400 % at 30 frames a second in the
page, a heavy one (24 steps a pixel) from 46 % to twelve or thirteen cores at
16 frames a second.

On the Linux machine the agents run on (Ubuntu 24.04, Ryzen 7 8745HS, Radeon
780M, Chrome 157, at work during the run), the same page went from 4.0
pictures a second and 386 ms to 22.6 pushed and 71 ms, for 118 % of a core in
Chrome instead of 21 %, and its own animation from 60 to 23 frames a second.
WebGL runs on SwiftShader there: 26 % to 351 % of a core and 60 to 16 frames a
second in the page for the simple shader, 25 % to 814 % and 60 to 8 for the
heavy one, which the viewer then sees at 8 pictures a second. These WebGL figures predate the GPU: since 2026-11-14 the browser
draws WebGL on the machine's GPU where it has one and has no software WebGL
otherwise ([which browser](browser.md#which-browser)); they were not measured
again.

### On a server without a GPU

Since 2026-12-07 a browser drawn in software renders at a device scale of 1,
a viewer's input lets the held picture go at once and paces the stream at
33 ms for a second, scrolling under 960 px stays at full size, two viewers
of a page at rest no longer take stills for each other, and a click leaves
as one batch ([watching it](browser.md#watching-it)). Measured on 2026-12-07
with `bun bench/server-browser.ts --idle`, `--relay` and `--shapes`, on
`6a19ac100` and on the branch, on a Windows 11 desktop with the core and its
Chromium held to four cores, Chrome 158, the production UI as the viewer
([results](../../bench/results/2026-12-07-server-browser.md)):

| Median, ms or % of a core | Before | After |
| --- | --- | --- |
| Click to picture, animated page, default panel, density 2 | 124 | 36 |
| Click to picture, animated page, panel maximized, density 2 | 208 | 68 |
| Click to picture, text page, phone | 38 | 16 |
| Key to picture, form, panel maximized, density 2 | 102 | 27 |
| Chromium, animated page, panel maximized, density 2 | 176 % | 73 % |
| Page's own frames a second there | 33 | 60 |
| Drag on a pad, pictures a second | 12 to 20 | 33 to 39 |
| Awake tab, nobody watching | 22 % | 10 % |

Scrolling sends 23 to 32 → 44 to 54 pictures a second, each at full size
under 960 px instead of half: 1.5 to 9 times the bytes while the page moves. A busy
page (its scripts take 30 ms in every 50) still answers a click in 59 to
112 ms, most of it Chromium's own work and the page read each picture
carries. Sent as WebCodecs video instead, the same pages would take 4 to
100 times fewer bytes and 40 to 90 % more of Chromium's processor without
a GPU ([prototype results](../../bench/results/2026-12-07-server-browser-video.md));
nothing of it is wired.

Since 2026-12-09 a viewer gives the page the size of its panel instead of the
window's 1264×705. Measured that day with `bun bench/server-browser.ts --cores 4
--dpr 1 --pages anim,text` and `--fit off`, `on` and `1900x1000`
([results](../../bench/results/2026-12-09-server-browser-fit.md)), Chromium
watching the animated page takes 37 % of a core in the default panel
(418×904) against 51 % at the window's size, 79 % against 67 % in a maximized
one (1590×904, 19 pictures a second against 25), and 100 % at 1900×1000. A
page at rest costs 2 to 4 % at every size.

## Browser tabs nobody uses

The agent browser runs every tab as shown, focused and unthrottled, so a page
left open runs at full speed with nobody on it. On 2026-10-17 one renderer of
M2's agent browser had run 16 hours at 38 % of a core, and on the Windows
desktop two renderers of the shell used 0.4 and 0.25 of a core with nobody
looking; a hidden native tab of another conversation ran 30 minutes at 1.5
cores and grew to 14 GB. A tab of the agent browser now sleeps 30 seconds
after its last use once no viewer or recording holds it and no running turn
used it in the last 5 minutes, and a
hidden native page of the desktop is suspended with its memory level low
([the agent's browser](browser.md#a-tab-nobody-uses-sleeps)).

`bun bench/browser-sleep.ts` opens a page that draws a canvas every animation
frame and runs a timer every 10 ms in a scratch core's browser, as an agent
would, and reads the CPU of that browser's processes for 20 s while the tab is
still within its wait, then 20 s after it. On Windows 11 (headless Edge,
Bun 1.4.2) on 2026-10-17:

| Tab             | Renderer | GPU process | Other browser processes | Next command |
| --------------- | -------- | ----------- | ----------------------- | ------------ |
| Awake (before)  | 19.1 %   | 22.7 %      | 4.1 %                   | 3 ms         |
| Asleep (after)  | 0.2 %    | 0.1 %       | 2.7 %                   | 59 ms        |

Percentages are of one core. The first command on a sleeping tab pays the
wake, two DevTools round trips and the page's first frames. The same freeze
through `Page.setWebLifecycleState` alone, with focus emulation left on,
changed nothing: the page drew 1,095 animation frames in the 10 s it was
frozen (`Emulation.setFocusEmulationEnabled` keeps it shown). The desktop's `TrySuspend` was not measured in the app; it is
covered by a unit test of which pages it applies to.

## Browser recordings

A recording used to ask the tab for a screenshot every 125 ms and wait for
it: 6.5 frames a second, at three minutes and 50 MiB at most. The shell now
subscribes to the page's screencast and acknowledges each frame on a worker
thread at the chosen rate, so Chromium never sends faster than 30 or 60 frames
a second and never more than two at once. The JPEG reaches the UI as raw bytes
over a Tauri channel, without base64 or the core. The UI decodes only the
newest frame, draws it on a canvas and asks the MediaRecorder for exactly that
frame. WebView2's H.264 encoder took about 0.7 s to start once per process
and dropped what it received meanwhile; its software AV1 encoder froze the first
1.1 to 2.6 s of a take. Opening a page therefore starts the encoder of the
desktop's codec on a 64 × 64 canvas, once per process, and so does picking a
codec in the menu. A take never waits for that warm-up: it records at once and
warms its own codec for the next takes. Its first frame is one capture of the
page, or a streamed frame if one arrives meanwhile; a start no longer waits
1.5 s for a still page to stream.

Time from `recording-start` to its answer, first take of a fresh shell, the
page open for 6 s before, on 2026-10-04 (Windows 11, Edge WebView2 154). The
desktop's codec is H.264, so only that one was warmed at page open; AV1 started
cold. Before is the release shell before this change, whose start waited for
the warm-up and for a streamed frame:

| Page | Codec | Before | After | After: frames, longest gap |
|---|---|---|---|---|
| 358 × 748, animated | H.264 | 550 ms | 34 ms | 93 in 3 s, 43 ms |
| 358 × 748, animated | AV1 | 547 ms | 37 ms | 93 in 3 s, 40 ms |
| 358 × 748, still | H.264 | 480 ms | 25 ms | 5 in 3 s, 1023 ms |
| 358 × 748, still | AV1 | 482 ms | 29 ms | 5 in 3 s, 1023 ms |
| 1920 × 1080, animated | H.264 | 584 ms | 51 ms | 150 in 5 s, 133 ms |
| 1920 × 1080, animated | AV1 | 552 ms | 60 ms | 152 in 5 s, 45 ms |

The cold AV1 takes kept their frame rate from the first second. A still page
repeats its frame once a second by design. Command, per row:
`BOITE_E2E_SHELL_EXE=<release shell> BOITE_RECORDING_CODEC=h264|av1
BOITE_RECORDING_SECONDS=3|5 [BOITE_RECORDING_STILL=1]
[BOITE_RECORDING_PRESET=desktop-1920x1080] bun test tests/e2e/browser-recording.test.ts`.

A still page streams nothing, so its last frame is repeated and the page is
captured once a second. A capture that differs from the previous one means the
page moves while the stream is silent: it is then captured at the frame rate,
one request at a time, until a streamed frame arrives or two captures match.
The CLI downloads a recording in 4 MiB chunks; a core from before this change
reads 512 KiB at a time, which is what the desktop sends unless asked for more.

`tests/e2e/browser-recording.test.ts` records an animated page through the
shell's CLI and counts the frames with ffprobe. With `BOITE_E2E_SHELL_EXE` set
to a release shell on 2026-10-04 (Windows 11, other agents' builds running):

| Requested | Length | Measured | Frame gap median / p95 / max | Size | Shell tree CPU, page alone |
|---|---|---|---|---|---|
| 30 fps | 10 s | 30.0 fps | 31 / 40 / 43 ms | 8.2 MiB/min | 68 %, 33 % of one core |
| 60 fps | 10 s | 60.0 fps | 19 / 21 / 25 ms | 14.8 MiB/min | 106 %, 33 % |
| 30 fps | 120 s | 30.0 fps | 31 / 42 / 50 ms | 8.1 MiB/min | 79 %, 35 % |
| 60 fps | 240 s | 58.2 fps | 18 / 25 / 1033 ms | 14.4 MiB/min | 100 %, 38 % |

The 240 s take's 58 MiB stopped and downloaded in 12.2 s. Its slow frames
came between 145 and 190 s, while the machine was loaded at 60 to 100 %.

The same test per codec, 30 s takes of the 358 × 748 page on 2026-10-04
(Windows 11, Edge WebView2 154, Radeon RX 6750 XT):

| Codec | Requested | Measured | Frame gap median / p95 / max | Size | Shell tree CPU, page alone |
|---|---|---|---|---|---|
| H.264 | 30 fps | 30.0 fps | 32 / 39 / 78 ms | 8.1 MiB/min | 67 %, 36 % of one core |
| H.264 | 60 fps | 59.9 fps | 19 / 23 / 55 ms | 14.8 MiB/min | 99 %, 82 % |
| AV1 | 30 fps | 30.0 fps | 32 / 41 / 52 ms | 4.4 MiB/min | 70 %, 35 % |
| AV1 | 60 fps | 58.7 fps | 18 / 24 / 108 ms | 7.5 MiB/min | 112 %, 34 % |
| HEVC | 30 or 60 | refused | | | |

AV1 is half the size of H.264 for about 15 points more CPU at 60 fps; WebView2
encodes it in software. Every file decoded whole with ffmpeg and played in the
review dialog and in chat. WebView2 154 reports no HEVC for MediaRecorder in
MP4, `hvc1` or `hev1`, even with its `PlatformHEVCEncoderSupport` feature on,
so HEVC is greyed out in the menu and refused by the CLI. An HEVC MP4 made by
ffmpeg's `hevc_amf` encoder played in chat on this PC; an MPEG-4 Part 2 MP4
showed the chat's download fallback. Encoding HEVC would need WebCodecs, which
reports it only behind that feature, and an MP4 muxer in the UI.

A noise page at 1920 × 1080 and 60 fps grows 88 MiB a minute: H.264 stopped
by itself after 62.8 s at 92.3 MiB, below the 100 MB cap that leaves room for
the container. The file decoded whole, the dialog played it and gave the
reason, and the CLI result's `note` named the limit. Stopping and downloading
took 8.4 s.

`BOITE_RECORDING_SECONDS`, `BOITE_RECORDING_FPS`, `BOITE_RECORDING_CODEC` and
`BOITE_RECORDING_KEEP` set the length, the rate, the codec and a folder that
keeps the video. `BOITE_RECORDING_PRESET` sizes the page,
`BOITE_RECORDING_NOISE=1` records noise to reach the cap, and
`BOITE_RECORDING_PLAY` lists other videos (`;`-separated) to play in chat.

The core's own recorder (`browser/recorder.ts`, a tab of the agent's browser)
paces frames to the take's rate and acknowledges each when it leaves, so
Chrome encodes about one picture per slot of the take. Its helper page decodes each frame's base64 with
`Uint8Array.fromBase64`: 0.2 ms instead of 18 ms for a 1920 × 1080 frame. On
2026-10-15, a 10 s 30 fps take of a moving 1920 × 1080 page went from 19.7 to
29.4 frames a second by ffprobe, and the core's Chrome from 453 % to 339 % of
a core ([results](../../bench/results/2026-10-15-perf-browser.md)), with a
version that asked every second frame; the late acknowledgement that replaced
it has not been measured.

## Checkpoints and the agent browser on disk

File checkpoints took 2,830 MiB of the user's data directory on 2026-10-17:
80,430 blobs written before the shared store stayed private copies in their
thread folders, every blob and manifest was raw, and every turn of every
thread kept its checkpoint. A blob is now a zstd frame when that saves a
tenth, a manifest always one, a background pass links or moves the old copies
into the shared store, and each thread keeps the newest 50 turns, none once
archived or done for 7 days ([context](context.md)). A snapshot no longer
reads a shared frame whole before linking it: its size and its first four
bytes, then the hash check of the rewind.

`bun run bench/checkpoint-store.ts --source <checkpoints>` on a copy of that
folder, 2026-10-17, Windows 11
([results](../../bench/results/2026-10-17-checkpoint-store.md)):

| | Files (inodes) | Bytes | Manifest bytes |
|---|---:|---:|---:|
| Before | 100,096 | 3,034 MiB | 200 MiB |
| After adoption and compression | 25,685 | 353 MiB | 41 MiB |
| After 50-turn retention | 14,532 | 183 MiB | 37 MiB |

20 rewinds sampled across the folders restored 243 files byte for byte
afterwards. The one-time pass read 856 MiB and ran 1,062 s without pauses.

The agent browser's `browser/default` held 664 MiB the same day, 394 MiB of
Edge components and 198 MiB of caches. It now starts with
`--disable-component-update` and `--disk-cache-size=67108864`, and a profile
loses those folders once before its next start
([browser](browser.md#processes-and-profiles)); the size of a profile after
that was not measured.

## Where an agent's tokens go

Each model call re-reads its whole context, from the cache while it is warm,
so a block costs its size times the calls it stays for.
`scripts/token-audit.ts` reads Claude Code transcripts and splits that sum by
what the context holds; its header explains the attribution.

```sh
bun scripts/token-audit.ts --days 7 --chars-per-token 2.5
```

The original audit on one owner's machine selected transcript files modified
in the 7 days to 2026-10-27, including older calls inside those files:
86,238 calls in 1,561 stretches
between compactions, a mean context of 104k tokens, compaction at 166k (the
`autoCompactWindow: 200000` of that user's settings) down to 44k at the median. At API rates relative
to input, cache reads made 52% of the cost, 1 hour cache writes 28% and output
20%.

| What the context held | Share of the sum of context |
|---|---|
| System prompt and tool definitions | 17.7% |
| Claude Code attachments: instructions files 5.4%, files attached again after a compaction 5.0%, skill listing 3.5% | 17.5% |
| Read results | 16.6% |
| Earlier thinking | 13.2% |
| Shell results | 10.7% |
| Compaction summaries, 20k characters at the median | 6.8% |
| Grep results | 6.7% |
| Text Boite adds: guide, notices, delegation and coordination messages | 1.3% |
| Tool calls the agent wrote: shell 3.5%, Write 1.9%, Edit 1.4% | 7.8% |
| The rest: the agent's and the user's text, other tool results, images | 1.7% |

The original audit replayed the same calls under other policies. These are
pre-hook estimates using the measured 44k base and a fixed 8.3k summary output;
they do not measure a configured summary prompt:

| Policy | Sum of context | Cost |
|---|---|---|
| Compact at 120k | −26.1% | −6.6% |
| Compact at 150k | −11.7% | +0.8% |
| Clear tool results older than 10 calls, cache rewrites not counted | −22.2% | not modelled |
| Cap each tool result at 5k tokens | −2.2% | not modelled |
| 5 minute cache instead of 1 hour | unchanged | +9.2% of input cache cost |

The cache row uses input cache cost as its denominator in this historical
measurement. The script now reports that difference against full cost, like
the compaction rows. The original transcripts were not re-audited.

A lower threshold costs a summary and a rewritten cache at each extra
compaction, which is why the cost falls far less than the context. Automatic
compaction is the owner's setting ([context](context.md#automatic-compaction)).

### Pull request file pages

`threads.pullRequestFiles` returns 30 changed files a page. Their patches
share 60,000 characters, about 15,000 tokens: a file under its fair share
stays whole and leaves the rest to bigger ones, and a bigger file is cut the
same way across its hunks, so small hunks stay whole and long ones keep their
first lines. A cut patch ends with a note giving its page and path; the same
call with that `path` returns the file alone, up to 100,000 characters. Lock
files and generated files, known by their path, keep one stat line. Before, each patch kept up to
100,000 characters, so a page could reach 3 MB and one large file could fill
a reader's context ahead of the small files after it.

`bench/pr-review-context.ts` rebuilds the files API pages of squash commits of
this repository from git and reads every page through the service, with no
network. Measured on 2026-11-07, before against the previous
`pull-request-review.ts` with `BENCH_REVIEW_MODULE`:

| Pull request | Files | All pages before | All pages after | Largest page before | Largest page after |
| --- | --- | --- | --- | --- | --- |
| #614, one strings file per part | 185 | 628,053 B | 398,304 B | 271,909 B | 65,752 B |
| #621, one contracts file per domain | 44 | 413,740 B | 126,800 B | 306,462 B | 64,037 B |
| #524, with a 51,000-line results file | 62 | 250,241 B | 131,179 B | 174,421 B | 63,469 B |

## ADEMark's tests

[ADEMark](https://github.com/zqkra/ademark) times agentic development
environments against Claude Code alone in a terminal, on macOS. `bench/ademark/`
plays its twelve ranked tests on Linux: Boite as the compiled core and the
production UI in headless Chrome, the Bare CLI as Claude Code in a
pseudo-terminal. `run.ts` is Track A (start, new thread, first word, typing,
a long thread, memory and CPU) on ADEMark's replay server, with no token
spent; `tokens.ts` is Track B, live; `rank.ts` places the results beside the
published ones in the default order of ADEMark's grid, which is not a score
and not an ADEMark result. The Tauri shell is not measured, times are read in the page
and not on a screen recording, and a loaded machine moves every time: the
[report of 2026-11-14](../../bench/results/2026-11-14-ademark.md) has the
method, its limits, the numbers and what is left.

Claude Code names every new session with one request on the session's model.
The Claude driver passes the thread's title as the session's, and a fixed one
for a blank title and for its one-shot title and side-question queries, so a
new session sends no such request: a first `hi` went from six requests and 27,466 tokens to three and
22,553, live, 2026-11-14, against 20,044 for Claude Code alone.

## A browser agent on eight tasks

`bench/browser-agent.ts` measures what `boite browser` costs an agent on
eight tasks against a local fixture site (`bench/browser-agent/site.ts`,
Bun.serve on a free loopback port): a sign-in with a refused password then the
right one, a search narrowed by a category, a value read on page 3 of an
invoice table, a draft deleted through a confirmation modal, a 3-step
checkout, a field behind a tab and a closed accordion, a todo list changed in
place (add 3, remove 1) and one row of a 320-row inventory. The site keeps
each app's state, so a task succeeds only when the server's checker says so.

```sh
bun bench/browser-agent.ts                         # replay: 3 repeats, the CLI from the sources
bun bench/browser-agent.ts --repeat 5 --cli "<path>/boite"   # a compiled CLI, or another checkout's
bun bench/browser-agent.ts --tasks long,todo       # some tasks only
bun bench/browser-agent.ts --live --tasks signin,todo --effort low   # real Claude turns; spends tokens
```

Replay, the default, spends no tokens. Each repeat starts a fresh core on a
temporary data directory with one echo thread and runs every task as a fixed
script of real CLI processes in that thread's environment
(`BOITE_CORE_URL`, `BOITE_AGENT_TOKEN`, `BOITE_THREAD_ID`): `open`, then for
each action the action on a ref read by its label out of the page the script
last saw. Each action prints the page it leaves, a whole list, a diff the
script applies or a line saying nothing changed, and `snapshot -i` runs only
after an output without one. A ref the CLI refuses, or a label missing from
the page, gets one `snapshot -i --full` and one retry.
The first `open` of each core starts the browser and is reported apart.
`--cli` replaces `bun packages/core/src/main.ts cli` and must accept
`browser <command>` after it.

| Replay number | Meaning |
| --- | --- |
| calls | CLI processes of one run of the task, retries included; median over repeats |
| ref retries | refs that failed and were retried |
| bytes read | stdout plus stderr of every call: what the agent reads |
| est. tokens | bytes / 4, an estimate, not a tokenizer count |
| call median, p95 | wall time of one CLI process, spawn to exit, over every call of every repeat |
| task wall | the whole script of one run |

The per-command table splits call times by subcommand: a `snapshot -i` is
mostly CLI startup, a `click` or `fill` also waits for what the page does next.
Comparing two branches means running the same command in each checkout on the
same machine; the report records the commit, the CLI and the load average at
the start, because a loaded machine stretches every call.

Live, opt-in with `--live`, sends each task's goal in words as one turn to a
new Claude thread (`--model`, default `claude-opus-5-5`, `--effort`, default
`medium`, `--runs`, `--timeout` in seconds, default 300) on a fresh core with
the Boite guide on. It reaches the login the way `test/claude.live.test.ts`
does: the bench's opt-in `BOITE_BENCH_CLAUDE=1` lets the test harness use the
host's agents, and the thread runs on the machine's Default Claude account.
It reports the checker's verdict, the tool calls and the `boite browser`
commands inside them, the turn's usage as the core stored it (input, cache
read, cache write and output tokens, disjoint) and the wall time.

Results go to `bench/results/<date>-browser-agent.md` and
`-browser-agent-live.md`, with the raw runs in the `.json` beside them, which
git ignores. The [2026-11-14 baseline](../../bench/results/2026-11-14-browser-agent.md),
on `5975582c5` with a load average near 50 on 16 threads: 24 of 24 runs
succeeded, 93 calls and 38,601 bytes (about 9,650 estimated tokens) for the
eight tasks, a call median of 148 ms and p95 of 508 ms; the 320-row page alone
read 24,901 bytes in 4 calls. With [snapshot diffs](../../bench/results/2026-11-14-browser-agent-diff.md),
on `112aa099c` under the same load: 24 of 24 again in the same 93 calls, 26,451
bytes (about 6,613 tokens), the 320-row page 12,742 bytes; the seven small
tasks changed by at most 6 bytes, the diff header. With
[the page printed after each action](../../bench/results/2026-11-14-browser-agent-observe.md),
on `a4e651969` with the change uncommitted and a load average near 23: 24 of
24 in 48 calls instead of 93, since no action needs a `snapshot -i` of its
own, and 35,366 bytes. The seven small tasks read 14,589 bytes against 13,709
with diffs alone; the 320-row page read 20,777 bytes in 3 calls, because `open` prints
its first 8,000 characters and the row is further down, so the script reads
the whole list once more. A [live run](../../bench/results/2026-11-14-browser-agent-live-observe.md)
of the same change, Claude Opus 5.5 at medium effort, three runs per task,
succeeded 24 of 24. Its first runs, the ones comparable with the single runs
above, made 29 tool calls and 62 `boite browser` commands against 34 and 79
with diffs alone, and read 984,667 cache tokens against 1,143,695. The
[live run](../../bench/results/2026-11-14-browser-agent-live.md), Claude Opus 5.5
at medium effort, one run per task, succeeded 8 of 8 on both sides with 33 and
34 tool calls: totals follow the call count, since each call rereads the
prompt, and only the 320-row task wrote fewer new tokens (27,462 then 22,051).

## Benches

```sh
bun bench/ademark/run.ts --ade boite            # ADEMark's Track A on Linux; ADEMARK_DIR and BOITE_E2E_BROWSER set
bun bench/remote-browser-frames.ts --rtt 0,80,200   # frames a second a viewer gets from the agent's browser
bun bench/server-browser.ts --idle --relay        # gesture to picture by step, fps, bytes, CPU per panel size, browser in software
bun bench/server-browser.ts --sizes= --shapes <dir>   # proportions of every picture two viewers paint, with a capture per step
bun bench/server-browser-video.ts --scale 1          # the same pages as WebCodecs video against the JPEG screencast: bytes, CPU, delay
bun bench/browser-agent.ts --repeat 3             # CLI calls, bytes and call times of eight scripted browser tasks
bun run build:ui
bun run bench/bandwidth.ts --rtt 150          # bytes and time per scenario behind a delayed relay
bun bench/weak-link.ts <core>[,<ui>] [<core>[,<ui>]] --road 150/1/0 --cases photo,busy   # a phone's waits across a weak network, two builds in turns (Linux)
bun run bench/bandwidth.ts --only reply --runs 7   # first word, first sentence and delta frames of one streamed reply
bun run bench/bandwidth.ts --core <other checkout>/packages/core/src/main.ts --sequence sequential
bun run bench/startup.ts --exe <boite-shell.exe> --runs 7
bun run bench/startup-restore.ts --runs 5 --rtt 150   # launch back into the last conversation: transcript, typed key, Send live
bun bench/ui-frames.ts --noblur                # fps and main thread per UI scenario, software compositing
bun bench/ui-frames.ts --ui <other checkout>/packages/ui --cpu 4 --size 1920x1080@1.5
bun bench/ui-frames.ts --trace --only "typing,long thread scroll"   # layouts per window, and how many a script forced
bun bench/ui-frames.ts --runs 5 --only "heavy thread scroll,heavy thread flick,heavy thread jumps,heavy scroll while streaming"
bun bench/ui-frames.ts --gpu --only "heavy thread scroll"          # composited on the machine's GPU, never a software renderer
bun bench/ui-frames.ts --gpu --size 2560x1440 --only "sidebar scroll,long thread scroll,scroll beside files,scroll while streaming,scroll beside files while streaming"
bun bench/ui-latency.ts --moves --bundle <dir> --cpu 4 --runs 5    # every move of a person, desktop and phone, worst first; --against <older dir>
bun bench/ui-latency.ts --census --bundle <dir>                    # elements, listeners, effects and components of one message of each kind
bun bench/ui-latency.ts --presses --bundle <dir>                   # presses while the page moves under them: how many miss, and what they hit
bun bench/ui-at-rest.ts --runs 2                                   # renderer and GPU CPU, frames, with 16 threads at work, in front or behind
bun bench/rpc-actions.ts --journal <journal.db> --runs 6   # latency, core CPU, bytes and RSS per RPC (Linux)
bun bench/claude-turn-heap.ts                  # heap a scripted Claude turn leaves; STEER=1 IMAGE_MIB=0 for a follow-up cut
bun bench/codex-live-output.ts                 # redraws and characters of one running Codex command's live output
bun run bench/live-output-channels.ts --seconds 20   # bytes a remote phone receives for a long command, with and without liveOutput
bun bench/provider-list.ts                     # time per providers list() and summary(); ONLY=1 under strace -c
BOITE_BENCH_HARNESS=1 bun run bench/harness-startup.ts --ab-titles   # first word of a new thread per logged-in agent; spends turns
bun run bench/continuation.ts 100 1024 25 1100            # history a fresh session carries: messages, tool KiB, files, file KiB
bun run bench/queue-admission.ts 1024 16                  # one scheduler pass over held child turns: turns, teams
bun bench/ui-heap.ts --machines --load 4 --tick 25 --switch 0 --minutes 9   # heap, DOM and private bytes of a page left open on busy agents
bun bench/ui-script-memory.ts --runs 5 --phone            # script text a cold start and an open conversation keep; --android emulator-5554 on an emulator
bun bench/process-log-replay.ts <logs directory>          # process records a log directory holds, and what this store writes of them
bun run bench/checkpoint-store.ts --source <checkpoints>  # store passes and retention on a copy: bytes, inodes, 20 rewinds
bun bench/pr-review-context.ts [commit ...]               # bytes of each pull request file page, from real commits, no network
powershell -File bench/installer-extract.ps1 -Work <scratch>   # Windows: time to extract the installed app per NSIS compressor
```

`bench/bandwidth.ts` puts a TCP relay between the client and the core, counts
the bytes each way and delays each direction by half the round trip. `--core`
measures another checkout's core and the UI build beside it, and
`--sequence sequential` plays the client that checkout shipped. `--only reply`
streams one fixed reply at a model's pace on the echo driver, `--runs` times,
and reports when its first word and its first sentence reach the client, its
delta frames and the longest wait between two of them; it needs no UI build. The bench
client sends a non-loopback `Host`, otherwise the core would treat it as local.

`bench/startup.ts` starts the hidden shell on a fresh data directory and a fresh
WebView2 profile, and reads the page's own timings over the debugging port.

`bench/ui-frames.ts` builds the fake-client UI in a child process, serves it,
and plays each scenario in headless Chrome without a GPU by default. It counts
animation frame callbacks (the display can present fewer frames), long
tasks and main-thread time, per 1,000 px for the scroll scenarios, and each
key's latency for the typing ones. `--noblur` repeats each one with backdrop
filters off, `--css "<rules>"` with the rules it is given, `--ui` measures
another checkout. `--trace` counts the layouts of each window, those a script
forced and the paints, and the last two columns give the main thread's own
CPU time and the nodes under the scroller: numbers that hold on a busy
machine. `--profile <dir>` writes a CPU profile per scenario. `--gpu`
composites on the machine's GPU, as an accelerated WebView2 does, and stops
when Chrome only finds a software renderer. On Windows it uses ANGLE with
Direct3D 11. The two scrolls beside Files use the same 400-message thread
as the closed-panel runs. The heavy scenarios play the
11.5 MiB thread of `?fake=1&heavy=1`.

`bench/rpc-actions.ts` starts a core as a child process and times the boot
calls, the reads of a thread and the common writes, with the core's CPU and
RSS read from `/proc`. `--journal` runs it on a copy of a real journal taken
with `VACUUM INTO`; the copy's projects, accounts, sessions and network
settings are pointed at the temporary directory first.

`bench/remote-browser-frames.ts` starts a scratch core, opens a moving page in
the core's own browser and has a paired phone client watch it behind an added
latency: polled on the viewer's schedule, then pushed on the stream's socket
when the core has one. It reports pictures and bytes a second, the processor
time of the core and of its Chrome (`/proc` on Linux, `Win32_Process` on
Windows), what the page itself draws and how long a change takes to reach the
viewer; `--webgl` and `--webgl-heavy` draw the page in a shader.

Results: [bench/results/2026-10-15-perf-runtime.md](../../bench/results/2026-10-15-perf-runtime.md),
[bench/results/2026-10-15-perf-drivers.md](../../bench/results/2026-10-15-perf-drivers.md),
[bench/results/2026-10-05-rpc-actions.md](../../bench/results/2026-10-05-rpc-actions.md),
[bench/results/2026-11-14-ademark.md](../../bench/results/2026-11-14-ademark.md),
[bench/results/2026-12-07-server-browser.md](../../bench/results/2026-12-07-server-browser.md),
[bench/results/2026-12-07-server-browser-video.md](../../bench/results/2026-12-07-server-browser-video.md),
[bench/results/2026-12-09-server-browser-fit.md](../../bench/results/2026-12-09-server-browser-fit.md),
[bench/results/2026-11-11-remote-browser-stream.md](../../bench/results/2026-11-11-remote-browser-stream.md),
[bench/results/2026-10-05-remote-browser-frames.md](../../bench/results/2026-10-05-remote-browser-frames.md),
[bench/results/2026-10-03-remote-browser-frames.md](../../bench/results/2026-10-03-remote-browser-frames.md),
[bench/results/2026-09-19-wire-and-startup.md](../../bench/results/2026-09-19-wire-and-startup.md),
[bench/results/2026-09-30-ui-frames.md](../../bench/results/2026-09-30-ui-frames.md),
[bench/results/2026-09-30-typing-and-scroll.md](../../bench/results/2026-09-30-typing-and-scroll.md),
[bench/results/2026-10-07-heavy-thread.md](../../bench/results/2026-10-07-heavy-thread.md).

## The Windows sidecar is the signed runtime

Windows ships Bun's signed baseline runtime as `boite-core.exe`, with the core
JavaScript beside it. The baseline supports x64 CPUs without AVX2. Compiled
Linux/macOS sidecars and x64 server builds keep their platform packaging.
[Releasing](releasing.md#what-each-step-produces) owns runtime download,
checksum/signature validation and bundle layout.

The [dated runtime measurements](../../bench/results/2026-09-29-resources.md#runtime-and-bundle-measurements-2026-09-19-to-2026-09-29)
retain the Windows compiled-versus-signed startup results, baseline comparison
and account-change bundle sizes. No corresponding Linux/macOS startup gain
was measured. Current emitted-size checks live in
[CI](ci.md#bundle-growth).
