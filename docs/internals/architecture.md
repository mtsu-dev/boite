# Architecture

Boite is one program, `boite-core`, that runs on the machine that holds the
project folders, and clients that connect to it: the desktop app, a browser, a
phone, another machine. This page says how they fit together. [The Rust
core](rust.md) is the map of the program itself, part by part, and
[the last section](#the-typescript-core) describes the core it replaced.

## The core is the host, the shell is a client

| Process | Owns |
| --- | --- |
| Core (`crates/core`, started by `crates/cli`) | conversations, accounts, settings, the journal, what starts and when, and the door every client comes through |
| Host (`crates/host`, the same program under another command) | the agents, terminals and commands the core asked for. It has one thread and no journal, and outlives the core |
| Shell (`apps/shell`, Tauri) | windows, tray, native dialogs, desktop updates, and starting the local core |
| UI (`packages/ui`, Svelte) | what a person sees, in the shell, in a browser and on a phone. It keeps no truth of its own |

The UI connects to a local or remote core. The [phone client](phone.md),
including the [native Android app](android-native.md), connects to an existing
core. The separate [Android server](android-server.md) runs a core and agents on
the phone in Termux. `crates/app` is a client drawn without a web page: the window
of a Nightly, in the place of the shell's ([which window](releasing.md#which-window-is-packed)).

The core and its host are two processes so that the core can end without ending
work: an update, a restart or a crash of the core leaves every agent writing to
the host, and the next core reads on from the byte where the last one stopped
([a turn](rust.md#a-turn)). Every agent, terminal and command is a child of the
host, in a process group on Linux and macOS and in a job object on Windows
([what agents may not do to the machine](rust.md#what-agents-may-not-do-to-the-machine)).

A desktop core runs in the user's session. Windows session 0 cannot use the
user's DPAPI state, OAuth loopback callback or profile. Local cores are resident
by default: quitting the shell leaves work running until an owner calls
`core.shutdown`. Tests can set `BOITE_CORE_RESIDENT=0`; on Windows that mode
keeps the shell's `KILL_ON_JOB_CLOSE` Job Object. Adopted and remote cores remain
independent. [Mochis](mochis.md) describes background work.

The shell passes `--data-dir` and adopts a local core only when its PID is alive
and `/health` reports the shell's version. A core of another version, one that an
install by hand left running, is stopped through `POST /shutdown` and replaced:
its agents end with it. An [update](updates.md) goes another way and leaves them
at work. Startup failure includes the last output lines. A resident core still
starting after 60 seconds stays alive for the next endpoint request, and
`core.starting.json` asks the shell to wait longer while a core reads a large
journal. The UI asks the shell the moment it loses a core it was connected to,
and four seconds after a first connection that has no answer; until then the
page says nothing of it, as a core that died there is mostly back. The shell
answers as soon as that core serves again, or as its process is gone, and then
resolves the next one; it gives a silent process three seconds, and holds the
question while an update of the app installs. A live core that cannot answer is
reported without interrupting its turns. A start that failed is asked for again
after 4, 8, 16 and 32 seconds, then every minute while the socket is
reconnecting.

The shell's bundle identifier selects the stable or dev data directory. Stable
and nightly update tracks share the regular installation's data; Boite Dev is
separate. Desktop updates use main-webview-only IPC and signed installers on the
local machine. See [updates](updates.md) and [release layout](releasing.md).

## One WebSocket, one contract

The core serves JSON-RPC 2.0 at `/rpc`. The `Origin` must be absent for a native
client, a permitted shell origin, the core's own origin, an origin a machine of
its [group](groups.md) gives or is served at, or an exact origin the owner added
under Advanced. The origin check only keeps arbitrary websites out: the first
frame must still be `hello` with an accepted credential within five seconds, or
the socket closes with `4001`.
The owner token is 32 random bytes generated on first start and stored in
`<dataDir>/core.json` with the port, PID and start time, and on Linux a start
key: the boot id and the start in clock ticks since boot. The shell takes a
live PID for another process that got the number, not for the core, when its
start key differs (Linux) or when it started more than two seconds after that
time (Windows, macOS). The Linux start time follows every step of the wall
clock, so it is never compared there. `core.lock` carries the same key.

| Principal | Credential and authority |
| --- | --- |
| Owner | Core token, a group ticket from a member, or an owner pairing; may configure the core |
| Session | A device of the group, signing with its own key; limited to `DEVICE_METHODS` and `DEVICE_EVENTS` |
| Agent | A token of its conversation, given to each process Boite starts for it and good until the conversation is put away. The journal keeps its hash; limited to `AGENT_METHODS` and that conversation |

`hello` also names the client and, optionally, its `device`: the shell sends
the computer's name, which its own core reported, and the web app sends `phone`
or `browser`. Only the shell and the web app of the owner or a paired device
count, and the `boite` command when it speaks as the owner with no terminal on
any of its three streams, which calls itself `script`
([a script is not the owner](cli.md#a-script-is-not-the-owner)). A prompt keeps
that origin on its text part as `sentFrom`; the UI shows it for a script only.
Before a prompt from an app the core adds
one line telling the agent where it came from, such as `[Boite: the user sent
this from the Boite desktop app on the computer "office-pc". ...]`. It says
this when the agent session starts and when the origin differs from the
previous prompt that had one within the last 100 messages, not on every turn. Turning off the Boite guide
turns it off too. A shell on the loopback that
names no device is given the core's hostname. The name is whatever the client
said, so it is information for the agent and never grants anything.

The contract is written twice: `packages/contracts` for the UI, `crates/api` for
the core. `crates/api/tests/contract.rs` fails when a method, an event or who may
call it differs between the two. Device and agent access lists and method
reasons live in `packages/contracts/src/access.ts`, and in `crates/api` as
`DEVICE` and `AGENT` beside the name of the method. New methods remain
owner-only unless they are listed there. The
[in-memory client](development.md#contract-scenarios) of the UI's tests follows
the same contract. The [CLI](cli.md) uses the agent credential inside a thread.

Project, settings, provider and account changes reach authenticated connections
allowed to receive them. Message, permission, question, panel, process and
activity events are scoped to subscribed threads as well as principal access.
Questions from mochis' threads also reach owner and paired-device
clients without a subscription, so an agent's row and desk see a card the user
must answer.
`composer.updated` reaches owner and paired devices without a thread
subscription. The owning core stores revised drafts, replies and pending
prompts separately from message history; their attachments are content-addressed
assets. Compare-and-swap and tombstones protect edits across reconnects.
Removing references collects unused assets; live records and pending uploads
retain their bytes without loading attachment bodies during text saves.
The core is the sole queue runner, including for incognito input. Private
records and assets stay in memory, restricted to their originating connection.
The core keeps the terminal's incognito queue in memory across reconnects;
other connections receive no composer record for it.
Private delivery receipts stay in memory to protect reconnects; durable receipts
are stored in the journal.
The core sends accepted queues even when every client is closed.
Subscribing does not prepare a provider session. A reconnect reads pending cards
from `permissions.list`; an answered, ended or withdrawn request leaves the list
and emits `permission.resolved`. An agent that cancels its request takes the card
away with it.

## Where each part is described

| Question | Page |
| --- | --- |
| How a request is answered, and what one change does | [One request](rust.md#one-request), [One change](rust.md#one-change) |
| What is stored, and how the journal changes shape | [The journal](rust.md#the-journal) |
| How a prompt becomes a turn, and what follows a cut | [A turn](rust.md#a-turn) |
| How an agent is found, installed, updated and spoken to | [The programs of the agents](rust.md#the-programs-of-the-agents), [Providers](providers.md) |
| Who may do what from another machine | [Several machines](rust.md#several-machines), [Groups](groups.md), [Contacts](contacts.md) |
| How the folder of the TypeScript core is taken over | [Taking over](rust.md#taking-over) |
| Where a new method, event or agent goes | [Adding something](rust.md#adding-something) |

The journal is the truth. A record is a row that holds its JSON document in the
shape the clients receive, and what a query filters on is generated from that
document. A change is one transaction: the rows are written, the clients hear of
them, then a process starts or a file goes. An effect never holds the only copy
of what has to be done, so a core that stops anywhere goes on from its rows.

## The UI streams, and stops streaming

Each machine owns its `Client` and Store. IDs can collide across machines.
Only the open thread on the visible machine streams; other rows use summaries.
Asynchronous reads and actions capture their client and navigation generation.
A stale thread read, trace response, page completion or folder dialog cannot
replace a newer selection or publish an error into another machine's view.
A thread creation already accepted by its original core still belongs there;
a later navigation does not redirect its prompt or overwrite the newer draft.

Streaming Markdown renders closed paragraphs. At more than sixty messages, the
timeline uses a measured window with at most four rows of overscan on each side.
Unmeasured messages start at 80 px; measurements above the reading position
adjust `scrollTop`. The same UI runs on local RPC, remote RPC and the in-memory
client. [Machines](machines.md) describes connection and routing behavior.

Minor file-opening, download and clipboard errors dismiss after five seconds.
Unknown errors, connection failures and core or turn errors stay until dismissed.
Error sources explicitly mark minor failures; repeating one restarts its delay.
Switching between desktop and phone layouts preserves the current error's expiry.

## Module boundaries and complexity

A crate depends on those above it in [the map](rust.md#map), never on one below,
and `cargo` refuses a cycle. The [house rules](rust.md#house-rules) say how large
a function and a file are.

`lib/fake-client.ts` is the in-memory socket entry. Domain handlers live under
`lib/fake-client/`, with state in `context.ts` and shared refusals in `checks.ts`.
Handlers validate inputs and results against the contract. Common
[contract scenarios](development.md#contract-scenarios) run against real and fake
cores; a fixed known divergence must leave its explicit exception list.

`bun run check:architecture` checks production runtime imports, including literal
dynamic imports. It rejects cycles, runtime cross-imports, contracts importing
runtimes, native backends imported outside their boundary and internal imports
of entry modules. Svelte component scripts count as modules; type-only imports
do not. Rust, Kotlin and Java have no import graph here. Unmapped workspace
exports fail. The same check enforces 900 source lines, `crates/`, the shell's
Rust and the Android sources included, or a shrinking allowance in
`scripts/architecture/size-budget.json`.
`bun run audit:complexity` provides an advisory ranking, not a CI threshold.
[Development](development.md#architecture-checks) owns the commands and scope.

## Agent coordination

Ordinary conversations default to communication across projects and linked
machines, subject to explicit owner restrictions and directional remote read
grants. The core owns discovery, durable inboxes and attributed delivery.
Per-thread RPC tokens identify local senders; signed Ed25519 exchanges identify
trusted remote cores. Read permissions are checked again after asynchronous
responses before returning data. Pause controls delivery without revoking an
otherwise authorized lookup. [Coordination](coordination.md) owns trust and
message semantics.

## Closing and restart

How a core ends says what ends with it (`Ending` in `crates/core/src/server/mod.rs`):

| What asks | Agents |
| --- | --- |
| **Stop this core** in the app (`core.shutdown`), `POST /shutdown`, Ctrl+C or a closed terminal | end with it, and their turns are stopped, not failed: each waits for a person |
| A service that is stopped (`systemctl --user stop`, `boite-server stop` on a phone), SIGQUIT | end with it, and the next core takes their turns up |
| A restart asked by a client (`core.restart`), an update (`/shutdown-for-update`, `/shutdown-if-idle`), any other SIGTERM | go on with the host |
| A core that is killed or that crashes | go on with the host |
| A machine that restarts, a container that stops | end with the machine |

`/shutdown-for-update` and `/shutdown-if-idle` name the PID they mean, and are
refused while an agent's program is being updated. The second is refused too
while a turn runs or waits, something is left running or a side question is
open. A core that ends closes its doors first, then says goodbye to each
connection, for one second at most.

The next core asks the host what still runs and goes on with it. A host it cannot
speak to, since `VERSION` in `crates/host/src/frame.rs` changed, is ended with all
it runs, and another takes its place. A turn whose
agent is gone is taken up again when the core was away for less than an hour
(`crates/core/src/turns/restart.rs`); after that it waits for a person. It is
stopped and goes on before the core opens its door, whether the last core was
told to end or was killed: nobody reads that it failed. A host whose core never
comes back ends its agents an hour after their last word.
[A turn](rust.md#a-turn) has the rules, and [restart handoff](restart-handoff.md)
those of the TypeScript core.

## Groups

A group is one roster every member core holds: the machines of one owner, their
public keys, addresses and the origins their pages are served at, and the
devices of the group, each with one Ed25519 key a member signed in. Members
exchange it through the signed coordination endpoint and merge it by revision.
A device says `hello` on any member with a signature made for that member; a
member's desktop app gets a signed ticket from its own core for the others.
Browser origins and coordination peers are read off the same roster. A member
listens on its tailnet address beside the one it started on. [Groups](groups.md)
describes the trust this assumes and where it stops.

Contacts link different owners rather than adding group members. Explicit
shared projects keep their association and execution on the
selected original cores. A group gateway forwards only the bounded
`contact.project` protocol under a current exact project grant, with canonical
source/target endpoints and admission checks before and after the wait. It
never turns that peer into an owner RPC client. File/tool enforcement and
captured cancellation remain on the execution host. [Contacts](contacts.md)
documents the protocol, acceptance evidence and unavailable provider isolation.

## The phone keeps the app

The service worker registers after first paint on the core's HTTP(S) origin.
Navigation is network-first with a cached shell fallback; hashed assets are
cache-first. RPC, upgrades, the worker and the manifest are never cached.
An offline phone can draw the shell and reconnect when the core returns.
[Phone](phone.md) owns adding a device, secure origins and device limits.

## The TypeScript core

The rest of this page describes `packages/core`, the Bun core that shipped before
the Rust one and stays in the repository as the way back
([which core is packed](releasing.md#which-core-is-packed)). What it says of a
Worker, a schema number or a file under `packages/core` holds for that core
alone. Below, "the core" is that one.

A shell that starts its split JavaScript bundles also compares their SHA-256 with
the one captured at the start of that core.

Batching, activity command parsing and permission auto-decisions live in contracts
and are shared with the render fixture. The core drains accepted durable queues
even when every client is closed, waking only
records with queued input and targeting thread events to that thread's record.

### Its modules

Driver entry files compose protocol modules. Framing, sessions, turns, model
mapping and wire types stay separate; internal modules do not import their entry.
The server separates handshake, buffering and dispatch under `server/`; Git
separates parsing, bounded reads and diff assembly under `git/`. Git refs resolve
to object IDs before reads, and working files are sized and read on one handle.

### The journal is the truth, the tables are a projection

`bun:sqlite` uses WAL mode with SQLite's automatic checkpoint off
(`journal/wal-checkpoints.ts`). A Worker with its own connection, started at the
first checkpoint after a write, runs a passive checkpoint once the WAL passes 4
MiB and truncates it after 30 s without writes. The truncation takes the write
lock, so the Worker asks for it only when its passive pass copied the whole WAL
and no write landed meanwhile. The main thread checkpoints when the Worker is
unavailable or when the WAL reaches 16 MiB because writes kept landing during
the Worker's passes, and it truncates the WAL at close. The time the main thread
was held does not count as time without writes. The Worker never waits for a
lock: a truncation that meets a reader gives way and is tried again. The main
connection waits up to 60 s for one (`busy_timeout`), because a write that gives
up throws inside a timer, which stops the core and every turn with it; its own
checkpoints wait 5 s at most. It caches up to 64
MiB of pages (`journal/statements.ts`): SQLite's default 2 MiB is less than one
thread list on a journal of a few thousand threads, and a machine short of
memory reads those file pages from the disk on the event loop
(`bench/results/2026-10-28-journal-cache.md`). A write that binds more than 64
KiB, such as a message's parts, runs on a statement finalized after use
(`journal/statements.ts`): a cached statement keeps its last bound values alive.
An append to `events(id, thread_id, ts, type, version, payload)` and its
projection changes commit in one transaction. Events have versions but are not
replayed to rebuild the tables. Retention runs one minute after startup and
daily. Its first ticks build the planner statistics a migration left missing,
one `ANALYZE` per indexed table that has none, reading about 400 rows per index;
the open itself analyzes nothing. The tables behind the search index are left
out: no plan uses their statistics, and `ANALYZE` reads them whole. It then deletes events older than 30 days in
paced batches while retaining the latest agents revision, and after each prune
it rebuilds the statistics that prune made stale, the same way. An
event-retention error keeps the pending statement and pass state for a retry
after 30 s. Waiting for the WAL to catch up uses the same delay before any
statistics or pruning work, without changing the batch size. Stopping retention
or closing the journal prevents further ticks. Project removal sets
`projects.removed_at`, archives the project's saved threads and hides the
project and its threads from the app's lists. Saved turns still count toward
usage totals. Their ranking entries stay available to the owner and return to
paired devices with the project. Adding the same folder again clears
`removed_at` and reopens the saved threads that were open. Removal erases
incognito threads and their transcripts, as on any close. Foreign keys are
disabled, so a purge clears thread-keyed tables explicitly. The purge of deleted
conversations first keeps each finished turn's time, provider, model and usage
in `removed_turn_usage`, so [`usage.history`](usage.md#usagehistory) still
counts them. A newer journal schema is refused before writing, with the file and
both versions.

`message.part` and `artifact.published` events are not written: the message row
holds the content and nothing reads them back. Those already stored, from
before schema 37, are kept 3 days; retention walks them forward from the
`events:trail-pruned-through` setting. Event ids are rowids that SQLite hands
out again once the newest events are deleted, so every deletion of events
brings that cursor back to the last id in the same transaction. `message.started` keeps only the first
1,024 characters of each string. The types that are read back (`question.asked`,
`question.answered`, `thread.memory`) keep their whole payload and have partial
indexes, so a thread open no longer scans the events table. An asynchronous
question nobody answered lives in `pending_questions` (`journal/questions.ts`),
written in the transaction of the event that asks or closes it, so its card
comes back at startup after its events are pruned (schema 45 fills it once from
the events still kept).

Another connection can hold the write lock: the checkpoint Worker while it
truncates the WAL, or a tool that opened the file. A transaction takes the lock
before its first read (`lockFirst` in `journal/write-lock.ts`), because SQLite
skips `busy_timeout` when a transaction that already read asks to write. A
throw from a timer, a microtask or a native callback reaches nobody and stops
the core, so journal work started there goes through `journal.unattended`. It
tries the lock without waiting. While the lock is held the work has not begun:
it stays in memory, in order, and is tried again every 200 ms, with one
`core.log` error once the lock has lasted 5 s. Only a held lock is waited for;
any other error still stops the core.

A lock taken after that try makes the work run again from the start, so a
`catch` inside it lets a held lock through (`journalLocked` in `errors.ts`) or
puts the work back itself. Work that opens a turn records what the turn
delivers (a wake, a subagent's result, a council's answers) through
`persistAdmission`, in the commit that queues the turn: a separate write after
`startTurn` could fail alone and send it twice. A turn whose start meets the lock
stays queued, with no agent launched, and starts once the lock is gone.

The blur a deferred picture is drawn with before its bytes arrive is a
`media_previews` row, keyed by message and part, and the light WebP copy the
timeline draws is a `media_displays` row, both with no event: they are made
again from the message when missing ([performance](performance.md)).

A tool output of 4 KiB or more, a tool input text, file or image of 32 KiB or
more, and a picture of 32 KiB or more in a tool's `documents` are stored in
`part_blobs`, one row per value, and the part in the message row names each
under `$blob`. A document's diff stays in the row. A value UTF-8 cannot hold as
it is (an unpaired surrogate) stays inline, where JSON keeps it as an escape. A
value is stored as zstd (`codec` 1) when that saves at least 5 %, else as text
(`codec` 0); `chars` holds its length in characters, and a compressed tool
output keeps its first 1,024 characters as text in `preview`. Journal reads put
the values back. A page asked with `compactTools` reads whole a finished tool's
output of up to 16 KiB; past that it reads only `preview` (or the first 1,024
characters of a text value), and sends them only for a call that failed or was
refused; its resume proof hashes a digest of the whole value. A streaming
message stores only the parts that changed since its last committed write, and a
value whose digest matches the stored one is not written again. Rows written
before schema 31 kept their values inline, and before schema 37 kept tool
outputs under 32 KiB inline and every `part_blobs` value as text. Three minutes
after startup the core brings them to the current shape in ticks 250 ms apart
(`journal/retention.ts`): it moves values one message per tick, then outputs,
recodes `part_blobs` rows and moves the pictures of `documents` written inline.
The [read-ahead Worker](#reading-ahead) reads a message's row before the tick
does. While a message streams, which on a core with many agents is always, it
rests 50 times what its last tick held the loop, 2 % of the time at most, and at
least as long as the tick lasted, Worker included. It
records where each pass stopped in a setting (`part-blobs:moved-through`,
`part-blobs:outputs-moved-through`, `part-blobs:recoded-through`,
`part-blobs:pictures-moved-through`). A finished pass is never scanned again.
Each step sizes its batch to the time its last tick took, aiming at 40 ms, and
compresses on Bun's thread pool (`Bun.zstdCompress`) before a write guarded on
the row it read, so a write made meanwhile wins, and a row is written only under
the id and thread it was read with. A tick is skipped while the WAL is over
twice its 4 MiB limit, so the passes give the checkpoints room before the WAL
reaches 16 MiB, where the main thread checkpoints it. The check comes before a
tick, not during it: a tick that writes more than the room left, such as one
value larger than its byte budget, can still cross that mark. The idle
truncation empties the WAL with no further write, on the Worker or on the main
thread without one.

A new journal is created in incremental auto-vacuum, so it gives free pages
back from its first compaction ticks. A journal created before that gets its
space back once. When every one-time pass has finished and
the trace was cut once, the next core start checks the journal before opening
it (`journal/vacuum.ts`): with free pages over a quarter of the file and over
256 MiB, and room on the volume for the live pages plus 512 MiB, it writes
`core.starting.json`, copies the journal with `VACUUM INTO` in incremental
auto-vacuum, checks the copy, syncs it and renames it over the journal. The
shell waits past its start timeout while that file names a live core, the run
that wrote it by pid and start as for `core.json` (a crash leaves the file,
and a later process may get the pid), and a whole timeout after it last saw
the file, since the core still opens its journal before it writes
`core.json`. A core another shell started that exits during that work is
replaced at once. The
window says the history is being compacted. From then on the compaction ticks
give free pages back with `PRAGMA incremental_vacuum`, down to 16 MiB kept for
later writes, and no VACUUM is needed again. A tick moves pages one by one and
stops at the first one past 40 ms. The VACUUM runs before the
journal opens because its copy takes the journal's place: `VACUUM INTO` reads
one snapshot, so a copy made beside a live core would leave out the writes
committed while it ran. A VACUUM that does not finish (an
error, a kill) leaves the journal as it was and its attempt in
`journal.vacuum-failed.json`: a later start tries again only a day after the
last attempt, three attempts in all, so a failure that repeats does not cost
every start the whole copy. A file cut short counts as one attempt made when
it was last written, and an attempt dated after the clock (set back since)
counts from that start. A VACUUM that took the journal's place removes the
file.

A process trace row names its command line through `command_lines`, which holds
each distinct line of a thread's trace once, found by thread and an xxHash64
digest. Keyed by thread, a line goes with its thread: removing a thread, a
project or an incognito conversation deletes its lines in the same
transaction, and a line another thread also ran stays as that thread's own
row. Schema 36 moves the lines of older rows there in paced batches. The same
background passes cut a thread's trace back to what it keeps once it holds 500
rows past the 2,000 it keeps, one thread at a time and again daily, and delete
the lines only the deleted rows named ([trace](trace.md)).
A daily-prune date ahead of the current clock is removed before a pass resumes
from its stored cursor. The date stays absent during the incomplete pass;
completion records the current time and removes the cursor.

`native_agent_messages` names the messages holding an Agent, Task or subagent
call, or a `nativeAgents` list, so `delegation.get` parses those messages only.
Schema 31 fills it once from the stored parts; writes keep it current.

Text deltas coalesce per thread every 16 ms. Streaming message parts stay in
memory and overlay stored rows on reads. Writes normally happen at most every
500 ms, adapt to slow storage up to 5 seconds, and also happen on completion,
turn end, explicit persistence and close. A timed write puts only the changed
parts in `streaming_parts`, one row per part; the message row is written whole
on completion, at turn end, at close and every 30 seconds while the message
streams, so a raw SQL reader of `messages.parts`, such as the search inside a
chat, lags by about that much. A row whose write is slow waits longer, a
thousand times what it took, up to 10 minutes, and a commit that spent 50 ms on
whole rows leaves the others for the next: after a stall they are all due at
once. At startup the core folds any
`streaming_parts` rows a stopped core left into their messages. While writes
succeed, a crash can lose the last write window. Failed background writes retain
dirty parts and retry with exponential backoff up to 5 seconds. Buffered deltas
for completed messages are dropped after three failed flushes, with a
diagnostic. Thread activity is a settings row; detected project icons are
derived rows that can be rebuilt.

Terminal persistence retries independently of provider execution. The scheduler
keeps the turn until its terminal transaction commits, retaining the original
result and publishing completion once. A changed execution identity prevents a
late result from overwriting a replacement turn or session. Shutdown ends this
retry; startup applies the normal recovery rules to any unfinished rows.

Threads marked done, by the user or by their agent (`agent.done`), and the
automatic archives older cores made after a PR merge, record a durable
`doneAt` date. They are deleted after 30 days where the machine keeps
conversations for 30 days ([one choice](transcripts.md)), else never. Startup and minute passes delete expired idle families through the normal
recoverable deletion flow. Restore cancels expiry, and a later Mark done starts a
fresh delay. Manual and legacy archives without a done date remain conserved.
Paired phones can mark done under the owner's retention policy and delete a
conversation with its undo; the deleted list and policy changes stay owner-only. Cleanup preserves the done date until its
recoverable deletion record commits, so interrupted cleanup can retry after restart.

Deletion stops a conversation and its children before hiding them behind durable
markers. Restore retains history and previous archive flags without restarting
agents. The same choice purges them 30 days after the deletion, and after the
machine turned to it when that was later, or never.
Startup and minute passes purge expired families, one per turn of the event loop, each checked again when
its turn comes: a family restored meanwhile stays. One transaction removes the
family's threads, turns, settings and trash markers and keeps its usage; from
then on it is gone for everyone. A history that fits one slice (64 rows and 512
KiB) goes with it. A longer one is named by a `thread-erase:<thread id>` setting,
and its messages, values, events and trace follow one slice per transaction, 50
ms apart (`journal/thread-erase.ts`). The setting goes with the last slice, so a
core stopped in between takes the rest up 30 s after its next start. A row's size
comes from its header, or from its value read whole on an SQLite before 3.43,
which has no `octet_length`. Reads and restoration also check expiry.
A removed project's pending deletions expire on their own schedule. Files, worktrees and branches
stay on disk; the
[settled worktree cleanup](development.md#settled-worktree-cleanup) later removes
a deleted thread's worktree when nothing in it would be lost. See
[thread lifecycle](development.md#thread-lifecycle).

A purge, and the erase of an incognito conversation, also removes the native
transcripts of a Claude account Boite isolated itself
([accounts](accounts.md#transcripts-boite-removes)): every session the thread
and its turns named, that no remaining thread names (a fork can resume its
source's session). The user's own `~/.claude`, and any directory Boite did not
make, keep theirs. Other providers' transcripts and a removed project's threads
stay on disk. On 2026-10-17 a desktop core's isolated account held 887 Claude
sessions (5,090 MiB): 360 named by a live thread (3,892 MiB), 494 by a deleted
thread waiting for its purge (1,026 MiB, what the purge frees as those
deletions expire) and 33 by nothing (172 MiB, 0.8 MiB of it untouched for 7
days, so no sweep of older files was added), read from a read-only copy of its
journal.

Session imports probe the entered project path before its canonical path and
retain the entered path as the imported thread's working directory. Shared
transcript files appear once, with an explicit account choice when several
accounts can read them. The journal reserves current native session IDs while
conversations remain recoverable in the trash, including deleted children;
imports keep their existing global refusal of an already owned session ID.

The journal does not replace a provider's native transcript. A turn resumes the
selected account's `sessionId`. An account change starts a fresh session seeded
with bounded journal excerpts. A confirmed missing native session permits one
retry on a fresh session; other failures retain the ID. Each accepted turn
freezes its execution target, so later picker changes cannot redirect queued
work. Permission modes follow the current selection, including during a running
turn. [Model switching](model-switching.md) owns transfer and revision rules.

File checkpoints live beside the journal, not in it: `checkpoints/<thread>/`
holds one zstd manifest per turn and hard links into the content-addressed
store `checkpoints/objects/`, whose blobs are zstd frames named by the SHA-256
of their original bytes (`threads/checkpoint-store.ts`). Each thread keeps the
newest 50 turns, and none once archived or done for 7 days; a background pass
moves older layouts to this one and collects unlinked blobs
([context](context.md)).

In a repository each manifest also records HEAD and its branch beside both
snapshots (`threads/checkpoint-git.ts`). When HEAD moved during the turn, even
back to the same commit, each reflog entry written meanwhile is one move (the
entries of one rebase, from its `(start)` to its `(finish)` or `(abort)`, resumed or not, make a
single move, a commit that resolves a stop included; a rebase on a detached HEAD, which writes no `(finish)`, ends at its last own entry; a branch with no commit yet, or a folder that became a repository during the turn, starts from the empty tree), either one of the agent's own commits
(`commit`, `commit (amend)`, `commit (initial)`, `revert`) and other Git
operations. They are read from `logs/HEAD` by byte offset, or through
`git log --walk-reflogs` by entry count in a reftable repository, which has no
such file. A reflog that does not chain from one head to the other counts as
one Git operation. More than 64 moves, or a reflog grown by more than 4 MiB or 4096 entries, leaves the
turn without a file rewind: as one operation, a pull that a later move took back would go unseen. A changed file that only Git operations touched and that
ends as the new HEAD holds it is `incoming`, any other file those operations
touched is `mixed`, as is a file Git is told not to compare (assume-unchanged,
skip-worktree). That comparison runs none of the repository's filter commands
(`filter.<driver>.clean`, `.process`), so a file such a filter converts (Git LFS)
is `mixed`. When a Git operation changed a `.gitignore`, in the project's folder or above it, a file that appeared
during the turn and that the new HEAD does not hold is `mixed` too: it may have
sat ignored before the turn, and a rewind would delete it. So is a file that left
the listing but is still on disk, which the new rules hide. Each head also keeps
the stash entries; a file that an entry dropped during the turn (`stash pop`,
`stash branch`) had put aside, untracked files included, is `mixed`, whether HEAD
moved or not: it is work from before the turn. An entry is its commit and its reflog entry's time and
message, so the same commit stored again after a pop is another entry; the entries that stay are matched in
order from the bottom of the list, where new ones never go. A head keeps the newest 64 entries and a digest
of the older ones; a turn that drops an older one gets no file rewind, nor does a turn in a repository whose
stash Git cannot list (an error or a timeout) at either end. A file that a
stash entry dropped without a pop (`stash drop`, `stash clear`) had put aside is `mixed` too, as nothing
tells the two apart. An entry that stays listed is not seen: `stash apply`, a pop that stops on a conflict,
or a pop then a `stash store` of the same commit with the same message within the same second. What it
brought back is still in the stash, and a rewind may take it off the disk. HEAD is read before and after the turn's last files, in a folder outside any
repository too, and a Git operation that lands in between (left running in the background, a clone)
leaves the turn without a file rewind. Only Git's own reflog actions, before an entry's first `: `,
open or close a rebase run, never a commit subject that reads like one. No Git read runs
the repository's signature program (`gpg.program` under `log.showSignature`). A squash merge committed by the agent is the agent's commit:
nothing records where its content came from. A file that the two commits of
a move hold alike is not Git's: a `reset --hard` that discarded an uncommitted
edit is undone and the edit comes back, which leaves the working tree differing
from the new HEAD by that edit only. Without a reflog, a move that comes back
to the commit it left leaves no trace, so its files count as the agent's edits.
An agent's commit that a `pull --rebase` drops because upstream made the same
change is the agent's: its file goes back, and the new HEAD keeps the upstream copy.
A rebase that a turn leaves stopped and the next one resumes is seen in halves:
the agent's commits it replayed are refused rather than undone.
A rewind leaves `incoming` and `mixed` files as they are and reports them in
`ThreadRewind.files.git`. Git that cannot answer at the end of the turn, or
that only answers at the end, leaves that turn without a file rewind, a `.git` that points nowhere included; one that
answers at neither (a folder with a dubious owner) keeps the rewind of the
files, as before Git was read.

`threads.rewind` with `keep` (the composer's `/undo`) holds, in memory, the
rows its cut deletes, the thread record before the cut and the file changes it
restored (`threads/rewind-hold.ts`). `threads.unrewind` checks that the thread
still ends on the message the cut left, with the same session generation,
folder, provider and account, and that each restored file is still as the
rewind left it; it then writes the files as the removed turns left them,
inserts the same rows at the end of the thread, gives back the session the cut
dropped under a new generation and emits `message.restored`. The next turn of
the thread, any other rewind of it and a core restart end the hold.

#### Reading ahead

A message row past one page is a chain of 4 KiB pages that SQLite reads one
after the other, 2,600 for a 10 MB row, and a column stored after `parts`
(`state`, `created_at`) sits behind all of them. On a journal larger than the
machine's memory each page can wait for the disk. `journal/read-ahead.ts` has a
Worker read the rows first on a read-only connection, one per read; the core
then runs its own statement, which finds the pages in the system's cache. Only
that statement decides and writes, so an answer is never older than the journal,
and a Worker that is late, fails or is absent costs time, not correctness. It
starts at the first read and ends after 15 s without one. A read not over after
60 s is left to the core, with those that wait behind it, and no other is sent
until it ends: the Worker cannot stop inside a read.

A journal has two of them. `ahead` serves the background passes: the purge, its
slices and the old values. `pages` serves what someone waits for. A request on a
conversation (`threads.get`, `messages.list`, `threads.stats`,
`delegation.get`, `files.changes`, `files.changeDiff`, `threads.fork`,
`threads.rewind`) asks it for its rows once one of them held the loop 250 ms
since the core started (`server/cold-reads.ts`): until then no request waits for
a Worker. The handler itself stays synchronous, so a snapshot still leaves in
the tick it was read in, with the text still in memory, and the frames a
connection sent after it wait their turn.

Reading another agent's conversation always asks for its rows first. Permission
is checked before they are asked for, and again once they are read, on the state
of that moment. The Worker and the page take the same walk: the rows of the
conversation from its end, in the order they were written, until the page is
full. An older page skips the rows written since by the date the search
index keeps, and reads a row's own only for a message that is not in it. Only
the messages shown are read whole.

### The scheduler tracks independent turns

Independent conversations start immediately, including on the same account.
There is no global or per-account interactive turn ceiling. A conversation has
one in-flight turn and can stay queued while its account is being configured or
its team is paused. Process resource guards are separate from admission.

Stop is accepted from the start of turn setup, including while entering a
delegated worktree. A stop received there is retained through setup and settles
the turn as stopped before its first code checkpoint or native preparation.
If Stop kills a preparation process and worktree entry rejects, the turn still
ends stopped. A preparation failure without an accepted Stop remains an error.
A delegated worktree records its base before mutation and reserves its ref with
an atomic ownership reflog, as draft preparation does. If Stop preceded that
transaction, a pending retry reserves the still-absent ref at its saved base,
not the parent's later HEAD. Read errors and foreign refs are refused.
Preparation registers the worktree without checkout. Git builds a missing
index in an exclusively allocated temporary directory; after Git exits, the
core publishes it synchronously under the ordinary exclusive index lock.
Stop can therefore kill Git without stranding a lock on the shared index.
An existing index or foreign lock stays untouched. Recovery accepts only
the owned ref and registered path and checks out absent indexed files without
overwriting existing edits, notes or staging.
The accepted input remains in history, and the next turn starts normally.

After an unplanned restart, an ordinary queued prompt that never started stays
held with its original turn, input receipt and execution selection. Desktop and
phone offer Resume and Discard through `turns.recover`; neither creates a second
input. Work that may already have reached a provider is never replayed by this
recovery path. Explicit restart handoff keeps its own authorization rules.
A turn the restart closes as failed leaves its thread `error`, the status a live
failure leaves: `threads/lifecycle.ts` is the only writer of a thread's status,
and `finishTurn` in `threads/turn-settlement.ts` closes every turn, settled,
never started, crashed or handed over.
Server-owned composer queues may resume never-started turns admitted by their
durable delivery ledger. A native submission whose acceptance is uncertain
stays held for review; it is never submitted again automatically.

A turn a provider refused for availability retries at capacity within the same
turn, or, with `autoResumeLimitedThreads`, resumes after a usage limit's reset;
`ThreadSummary.retry` shows either
([usage](usage.md#when-a-provider-refuses-a-turn)). Any other turn that stops
before its answer (an error, a crash, a compaction, background work that ended
without waking the agent) resumes by itself, twice in a row at most
([restart handoff](restart-handoff.md#turns-that-stop-before-their-answer)).
Both kinds are one `ResumePlanner` (`threads/resume.ts`): one plan per thread
with its reason, journalled under `resumes`, checked again when it fires. Their
prompts and labels live in `threads/resume-text.ts`.

Owner and paired-device connections name one visible conversation through
`threads.focus`. Claude, Codex, ACP, pi and Muse can prepare their traced process
and native session before a prompt, without creating a turn, message or model prompt.
Preparation waits until the thread has been the connection's visible thread for
`FOCUS_DWELL_MS` (one second, `threads/focus.ts`): arrowing through ten threads
otherwise launched ten agents of a few hundred MB that lived 30 s for nothing. A
thread left sooner prepares nothing and starts no grace. There is no wait when the
connection reports protected input for the thread (the composer has text,
attachments or queued input, so the first keystroke prepares a waiting thread), when
another connection already shows or prepared it, or when its process is live.
Viewed sessions stay ready across completed turns even when
`warmProcessMinutes` is zero. The last viewer leaving starts a 30-second grace,
extended by a longer configured warm period. Hidden pages and machine or phone
navigation release focus. Preparation uses the normal account isolation and
install leases; failure is logged and a later prompt can start normally.

A visible draft with text or attachments reserves its final directory or
worktree through `drafts.prepare`. Each connection holds one invisible workspace;
the reservation expires after ten minutes. No prompt text, turn or conversation
is published during preparation. `threads.create` joins a matching preparation
even before it answers. A person never waits for the remote of a project: see
[worktrees](development.md#projects-and-worktrees). The client keeps follow-up prompts
with their draft until the first send settles, so a queued prompt cannot start
a separate conversation. The core can subscribe before answering, allowing the first turn to start while the
UI hydrates its conversation. The first prompt travels with `threads.create` as
`first`: its turn starts once the answer has left, so a client far from its core
waits for one trip and not for two. The client asks for that turn with
`turns.start` all the same, under the same `clientRequestId`. The answer is the
turn that it became, or why there is none, and an older core starts it then. An
answer lost with its connection is asked for again under that id. On 2026-12-24, on a shared Linux runner with 4
processors, `bun bench/send.ts <old>,<ui> <new>,<ui> --rtt 150 --cases new` had the agent's first word on screen after
308 ms and not 491 at 1440x900, and after 298 and not 488 at 390x844. Late snapshots
preserve newer streamed messages, turns and summary updates. Selection changes, abandonment and disconnect release
the native session and reserved workspace. Older cores use ordinary creation.
Private ownership intent is journalled before creating a reserved folder or
worktree. Startup recovery preserves published conversations and retries cleanup
of abandoned reservations. Active reservations and pending cleanup share limits
of four per connection and 32 globally; failed cleanup keeps its ownership intent.
Reserved git operations have a ten-second deadline. Expiry stops the reservation's
registered process group or Windows job and allows up to three seconds to drain
inherited pipes before cleanup. A reserved branch is created atomically with an
ownership reflog entry. Rollback checks that entry and the branch registered at
the checkout path before overriding its initialization lock; a competing branch,
checkout and its commits remain untouched.
Cleanup failures preserve the original creation error and are logged. During
shutdown, draft and upload cleanup failures do not prevent process or journal
closure; retained ownership remains available for recovery.

Checkpoint capture and native preparation can run together, but prompt dispatch
waits for the checkpoint. This transient preparation does not extend post-turn
retention. Stop or checkpoint failure releases it before a prompt can leave.

Direct sends upload attachments through connection-owned leases.
Completed upload IDs replace only the wire bytes when sending; durable drafts
retain the original bytes. The core validates ownership, metadata and SHA-256
before restoring the original attachment for validation and journaling. Leases
expire after ten minutes, have per-connection and global byte/count budgets, and
are removed on release, disconnect or shutdown. Expired references retry inline
with the same input receipt. Upload instances record their owning process before
writing bodies. Startup removes only instances whose recorded owner is proved
dead, including reuse of the current PID with a newer start identity. Live owners,
unavailable identities, other hostnames and unknown legacy directories remain
untouched: a local process probe cannot establish another host's owner is dead.
Rejected uploads retain their selected entry, so typing does not retry them.
Sending uses the original bytes; deselecting and reselecting permits a new upload.
One taken out of its box ends there, and the pieces that did not leave never do.

### Delegation shares the scheduler

Ordinary conversations start with delegation enabled and the built-in
`conversation` route: the current harness, account, model and effort. Only an
owner can add named routes or change the setting. Children are ordinary threads
with separate native sessions, a durable parent relationship and the parent's
checkout and permission mode. Briefs and bounded results cross the relationship;
transcripts and tool output stay with the child.

[Delegation](delegation.md) owns child lifecycle, delivery and usage limits.
[Workflows](workflows.md) execute checked plans over the same scheduler. They
need no enabled delegation team or extra orchestration model, but a paused team
holds launches. Output corrections remain durable waiting executions until the
runner can admit them after the preceding turn settles.

### Process tracking follows the host OS

Every process starts through `procs.spawn`, `procs.spawnChild` or
`procs.spawnPiped`. `ProcessPlatform` owns native tracking and protection under
`packages/core/src/platform/`; drivers and RPC handlers do not import backends.
The shell has its own native boundary under `apps/shell/src-tauri/src/platform/`.

Protected tools install a host-owned `procs.protection` capability before their
first spawn. It captures association/grant/checkout identity, optional selected
provider/account/mode, credential paths and exact read overrides. Its immutable
fingerprint belongs in the provider's warm-session key. The Linux implementation
uses a private filtered checkout inside bubblewrap user/mount/PID/network
namespaces and an inherited seccomp filter. All three registry launch APIs enforce
it, and revocation kills namespace roots before removing their private view.
Only validated project edits are copied back after tools exit and authority is
rechecked. [Contacts](contacts.md#native-linux-tool-execution) describes setup,
adapter obligations and native tests. This backend alone does not admit a provider.

Windows protected tools use the same capture/publication policy with a private
LPAC identity, task-owned directory ACLs and a non-breakaway Job Object. The
native launcher atomically installs the lowbox, job and standard-handle allowlist
before the process runs. The job's last handle kills descendants on launcher
death, and root exit drains descendants before publication. Account/control
processes stay separate. [Windows setup](contacts.md#native-windows-tool-execution)
requires an explicitly built userspace helper. macOS has no protected execution
backend and refuses these routes.

Windows Job Objects provide tree membership events and resource caps. Linux and
macOS record direct children. Stopping a live child signals its group and
captures its current descendants, including those that started a separate session.
[Trace](trace.md#platform-boundary) owns process records, caps, guards and shutdown.

### Drivers, one interface

Brain skills marked `disable-model-invocation: true` stay out of the model catalog; the core expands a leading `/<name>` into their body before recording and delivering user input, unless the driver advertises that command.

`Driver.startTurn(ctx)` returns a `TurnHandle`. A driver maps its protocol to
contract message parts, questions, approvals, usage and session lifecycle.
Drivers load lazily. Stop uses the native cancel operation where available; the
core ends processes after 10 seconds and settles a remaining turn 2 seconds
later. Protocol-specific deadlines can be shorter.

| Protocol | Runtime owner |
| --- | --- |
| `claude-sdk` | Claude SDK query, tool gate, hook reports and native session |
| `acp` | ACP initialization, session modes, updates and cancellation |
| `codex-appserver` | Codex JSON-RPC peer, process/session key and turn notifications |
| `muse` | MSP envelope, host sandbox flags and session approval mode |
| `pi` | JSON-line commands, CLI session ID and `agent_settled` completion |
| `dsh` | SDK JSON-RPC lines, Cordis notifications, JSONL checkpoint after `session/wait` |
| `echo` | Deterministic in-process fixture with no network calls |

Codex, Muse and pi share `drivers/stdio.ts` for bounded framing and pending
request lifetime. Each adapter owns its envelopes; each session owns its active
turn and child. A fatal pipe fault closes the transport and rejects pending
requests once, then retires only that session. Late output from a retired child
cannot settle its replacement. User Stop takes precedence over a subsequent
fault. Long-running model requests do not acquire a default request timeout.
[Providers](providers.md) owns protocol details and control-read deadlines.
Permission changes use native setters when available. Agents with launch-time
permissions interrupt and resume within the same Boite turn, retaining the
execution target and accumulating usage across attempts.

`TurnRunner` admits visible turns and publishes their completion after
`settleTurn` commits local state. `TurnAttempts` owns native
handles, retries, live controls, stop timers and reported usage. Both read the
same execution snapshots after a retry replaces them. Provider and account
resolution stays with admission.

Blocking questions hold a turn in `waiting`. Asynchronous questions, which are
those of `boite ask` and of most question tools of a harness, leave work
running and deliver an answer through steering or a later prompt. Skip resolves
a card without inventing an answer. Incoming user input or an asynchronous answer
splits the assistant message at its arrival; earlier running tools finish in
the earlier message. Claude background work can keep a session alive after its
foreground turn and later open a background-completion turn.

A turn Boite opens by itself (background completion, delegation or
coordination mail, a watched pull request's update, restart resume, automatic
compaction) carries on the user's last request (`continuesRequest`). The
exception is another agent writing to a thread at rest: a coordination letter,
or a parent's follow-up to its delegated agent, that finds no turn under way, no
background work, no pull request whose checks it waits on, and no delegated agent
or workflow at work. That turn opens a request of its own
(`TurnExecution.opensRequest`, set at admission), so a mochi writing to a thread
last used yesterday does not count from yesterday. A chat summary's `Worked for`
adds the request's earlier turns to its own (`requestWork`): their durations,
plus the gap before a background or delegation turn, while the agent waited on
work it started. A gap before a pull-request, coordination, resume or compaction
turn counts nothing, so a review that wakes the agent the next morning does not
count the night. A sidebar row counts from the request's first turn
(`ThreadSummary.requestSince`) while the agent works or monitors. A shell left
running keeps its own start, and a compaction its own duration.

Native task observations persist with the provider, session generation and
originating turn. `threads.get` carries the newest 100; the chat lists
none of them and names only the tasks still running in the turn summary. A missing live task is marked ended, not
successful; explicit provider outcomes can complete it later. Session release
and core restart record cancellation without trying to adopt or restart native
work. Delayed callbacks cannot change another session's observations. A completed task turn records which observations it left running in the
same settlement transaction. Wake decisions use that durable checkpoint membership,
so a task ending in the checkpoint's millisecond still wakes it, while a task
already complete before the checkpoint does not. Older observations without that
membership retain their timestamp-based interpretation.

`/btw` asks a tool-free side question over a frozen transcript excerpt. It does
not steer the main turn or append its answer to the journal. A pending request
expires after 90 seconds; at most 64 completed answers stay available for ten
minutes. Fork persists the frozen context, question and answer in a new thread.
Cancellation releases only its current request; a late completion cannot replace
another answer. Pending requests block idle updater shutdown. Pending requests
and retained answers protect their conversation family from automatic archive;
manual family archive cancels them. See [side questions](context.md#side-questions).

### Descriptors, tokens, managed installs

Descriptors declare a supported protocol, executable candidates, OS profiles,
account isolation and optional managed releases. JSON can add a provider for an
existing protocol; a new protocol needs a driver. Load-time tokens and
per-account `{isolationDir}` have different lifetimes. Managed installs check
archive length, SHA-256 and listed file sizes before switching `current`.
[Providers](providers.md) is the schema and installation reference.

### Accounts and isolation

An account combines a descriptor and a login directory. Default accounts use
the user's CLI configuration; isolated accounts receive the descriptor's
environment on every turn, probe and login. Before spawning, `profile-share.ts`
links configured directories and copies files while keeping login files private.
[Accounts](accounts.md) owns login, sharing and removal; [hooks](hooks.md) owns
hook discovery and reports; [usage](usage.md) owns limits and monitoring.

### The models probe

`providers.probe` uses the agent's own discovery operation. Codex and ACP can
read through an explicitly targeted, compatible prepared session; other reads
use a short-lived traced process. Compatibility includes account, descriptor,
environment, workspace and context mode. Missing ACP effort metadata uses an
isolated probe rather than changing a prepared session's selection.
Concurrent reads share an operation; caches belong to a provider and
account. Changed descriptors or account state invalidate them, and a stale
completion cannot replace a newer cache entry. The last list of each account is
also saved in the journal and answers at once, while a fresh read runs, when the
descriptor, executable, gateway and login it was read under still stand. A cached list whose agent was
updated in place or whose model configuration was edited outside Boite answers once more while one
fresh read runs behind it. Disposable processes close on
every path. Background failures retain display fallbacks; explicit refreshes report
their reason. See [provider discovery](providers.md#the-models-probe).

### How it closes

`Core.drain` shares one shutdown promise. It closes new admission and automatic
launchers before waiting for accepted turns, while sockets still deliver terminal
events. Coordination waits for owned asynchronous work; workflow callbacks are
fenced after close. `Core.close` releases drivers, logins, terminals and process
resources before disposing the bus and journal, then flushes diagnostic logs.
A restart continuation remains durable until it starts or is explicitly excluded.
[Restart handoff](restart-handoff.md) owns deadlines and recovery exclusions.
