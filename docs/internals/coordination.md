# Agent coordination

Ordinary conversations have communication on, including existing conversations
without saved communication settings. Their agents can find, read and message
other conversations, as far as the machine's reach allows and when the
destination owner permits remote reading, and a message can wake an idle agent.
A conversation that was put away can still be found and read, and takes no
message.

## Reach

The machine setting `coordinationReach` bounds what the agent of an ordinary
thread lists, searches, reads and messages: `project` (its own project on this
machine), `machine` (every project of this machine) or `group` (this machine
and the trusted ones). A new install stores `project`; an install whose
journal existed before the setting did gets `group` written once at its first
start (`SettingsStore.seedAgentDefaults`, called from `Core` with whether
`journal.db` existed before this boot), and the stored value is never
rewritten afterwards.

`Coordination.scope(threadId)` (`coordination-scope.ts`) is the one place the reach is applied: it
returns the thread's own `CoordinationConfig` cut to the reach (`projects` for
the other projects of this machine, `machine(coreId)` for another machine).
The directory, search and read (`coordination-directory.ts`) and `send`
take it instead of the thread's config, so the thread's config only narrows.
Two threads without a project, as those of mochis, are not of one: neither
lists, finds or reads the other below `machine`, though a letter to its address
arrives.
Unchanged by the reach: a parent and its subagents, a workflow and its steps,
a personal mochi and top-level conversations in active projects, the
Contacts mochi's thread, a project shared with a contact (its threads keep
reaching that contact's machine), and the first answer of a thread an agent
started with `boite thread new`: `threads/spawn.ts` names that one letter, and
`send`, the local delivery and the relay to another machine let it reach the
starter in another project or on another machine. A later letter between the
two follows the reach again. The reach bounds what this machine's threads
ask for; a letter another machine sends here is still delivered.

A refusal names the setting and the command that asks the owner to open it,
for example `boite settings request coordinationReach machine --why
"<reason>"` (`reachRefusal` in `packages/contracts/src/settings.ts`). The key
is requestable through the settings card. The in-memory client applies the
same bound in `fake-client/coordination.ts`. There is no hourly budget on messages, wake
turns or threads an agent starts.

When sending or replying to a coordination letter, the CLI prints the
recipient's current status, last successful completion, pause and project
archive state if the contact is known. Otherwise it warns that the
recipient's activity is unknown. `boite threads` and `boite threads read`
also show these details. Queued, running and waiting threads are working.
Contacting an inactive thread remains possible, but the CLI warns unless it
completed work within the last 15 minutes; editing a title or settings does
not count as completing work. The guide leaves this rule to that warning,
printed at the moment it applies. JSON contacts expose `lastCompletedAt`,
`paused` and `projectArchived`.

Threads in an archived project remain reachable. When coordination actually
delivers work, the recipient's core restores that project and announces the
change to connected clients. A paused or expired message leaves the project
archived. Archiving a thread removes it from the open directory and stops
messages to it.

`collaboration.archived` lists ordinary top-level conversations on this
machine under the caller's coordination reach. `collaboration.unarchive`
checks that reach again before restoring one through the usual archive
operation. Both exclude incognito conversations, subagents, councils
and mochis. Mochis manage their entrusted conversations through `resident.act`.

Open the conversation title menu and choose Communication between conversations
to turn communication off or restrict it to the current project. The settings
open in a dialog and remain available in the Agents panel. Explicit owner
settings are preserved; a conversation saved in the former Brief or Team mode
is on. Describe what the agent is working on in Resources so another agent can
find the right contact. A mochi's
thread starts with coordination on like any other, so it finds, reads and
messages threads with `boite threads` and they reach it the same way; the
owner may turn it off. Its letters to those conversations still go
when its own thread is Off, and reach a recipient that is Off, paused or
restricted to its own project. A Pause on the mochi's own thread refuses them,
and an archived recipient or project rejects them.

Coordination has no distributed lock or automatic loop detector. Instructions
require messages tied to work, without courtesy replies or polling. Pause or
Off stops automatic delivery. Messages are limited to 4,000 characters, batched
up to four and expire after 15 minutes while waiting.

Coordination settings hold contacts and permissions. Pause suspends
automatic coordination; Resume enables it again, and a mochi's thread then
begins the turn for what became due during the pause. Stop pauses coordination too.
A turn the core stops to restart, update or close is not a Stop: its agent may
write again as soon as anything wakes it, a routine included. A refused message
or contact request says whether Stop or your setting holds it.
A failed turn does not: another agent's message wakes the thread to resume, and
a message that arrived during the failed turn reaches it right after. Each
message starts at most one turn, so a provider that keeps failing cannot loop.
A core restart pauses nothing: letters that waited are read once the core is
back. Stop's pause ends with your next message in that conversation, with a
turn that you resume there, or with its parent's message to a subagent. A pause
you set in Communication settings stays until you resume it. Paired devices can
read the panel; only an owner connection can change permissions.

A disconnected `collaboration.wait` client releases its waiter, so it cannot
consume a later letter or suppress that letter's wake.

## Discussions

Agent mail is grouped by discussion: everything a thread exchanged with one
other conversation, whichever way it went and whether it is coordination or
delegation mail. A subagent's results and its coordination letters land in the
same discussion.

In the chat, a burst of mail shows one row per discussion it touched, in the
order they started: which way it went, the other conversation's title, a tag
for how it relates to this thread, its project and machine and the last thing
said. A row that only received sits on the right in the accent under "Received
from", like the letters reaching this thread in the discussion; a row that only
sent sits on the left under "Sent to"; a row with both says "Exchange with" and
how many letters went each way. A row that only sent still shows the other
agent's provider, read from an earlier letter of that discussion. Ordinary
messages and activity markers separate bursts. A burst
that touched more than four discussions lists four and a line that opens the
rest.

A row opens the Discussions tab in the right panel on that discussion, scrolled
to its first letter in that burst, which flashes once, or at its end when that
letter is gone. The tab lists every
discussion of the thread, the most recent first, with the same title, tag,
place and last words. Opening one shows the back and forth: what reaches this
thread's agent sits on the right in the accent color, like the user's prompts;
its own letters sit on the left, like its answers. A delegation prompt the user
typed sits on the right under "You", a subagent's result is labelled "Result",
and letters from a personal mochi keep that mochi's color
and name on the left. Letters of one
side a few minutes apart share one time stamp, a silence of twenty minutes gets
a line of its own, and a reply to a letter other than the one just before it
quotes it. Two checkmarks
mark an outgoing letter that was received or delivered; an unconfirmed, expired or
rejected letter shows that state, and a tap shows the reason. The header names
the other agent, its model and what it declared it works on, and opens its
thread. Cross-machine links use the connected machine's core identity; an
unconnected machine asks the user to connect it in Settings. A wide panel keeps
the list beside the open discussion; a narrow one or a phone swaps them, with a
back arrow.

The tag identifies a parent, subagent, starter, started conversation or
personal mochi. The core reads the current relation from the journal
when displaying the letter (`AgentLetter.relation`).

An answer that names a thread the way `boite threads` prints it (`thr_x`,
`<machine>/thr_x` or `<core-id>/thr_x`) in a code span links to it, and so
does a bare one with [Chat files and previews](chat-files.md) on
(`lib/chat-links.ts`), as does a Markdown link whose destination is one; an id
inside a path (`thr_x.ts`, `src\thr_x`) stays text. Reasoning, a tool's
Markdown documents link a code-span thread the same way. A click
(`workspace.followThreadLink`) opens it on a connected machine that lists the
thread: this one when none is named, the one the address names, only this one
for `here`. Otherwise this thread's contacts name its core, and last the one
machine listing the id opens, since an agent may know it by another name. A
thread no connected machine or contact holds leaves a notice instead.

## Letters from a personal mochi

A [personal mochi](mochis.md#project-access) writes as itself. The core
marks its letters with `origin: 'resident'` and labels the sender in the
timeline. A letter cannot grant approval. A reply wakes the mochi only if
it watches the conversation, started it or received it from the owner.
A resident letter reaches a thread even when that recipient has paused
ordinary coordination. An explicit pause or Stop on the sender still blocks
sending. A resident letter waits six hours and delivery checks access again. The core's events to the mochi are not
letters: they reach it as `event` turns on its own thread.

## Reaching another computer

The machines of a [group](groups.md) are linked already: every member trusts
the others' keys, over the addresses the group gives, HTTP on a tailnet or a
LAN included, with the app closed. What follows links two machines that share
no group.

Opening Machines converts existing owner connections into one group. The app
relays sealed requests between connected members when they cannot dial each
other directly. Both owner connections must remain open for this route.
Members that can reach each other communicate with the app closed.

A request body is at most 256 KiB (`MAX_BODY`), since anyone can send one; an
answer to this core's own request, sealed, is at most 4 MiB (`MAX_ANSWER`),
direct or relayed by the app, because a model catalog behind Douane already
passed 256 KiB. The peer seals every answer it signs, so a readable answer to
a sealed request comes from whatever stood in its place: the error names the
address, or `the owner app relay`, its HTTP status and the start of its body.
When every address fails and the relay fails too, the error gives the
addresses' reason first.

The legacy collaboration API still supports manual links between machines
sharing no group. Each core keeps its identity and configured permissions in
its data directory. Migration replaces standing pairwise trust with group
membership, so removing a member also ends its agent access. Existing separate
groups retain their own controls; moving a machine requires leaving its old
group first.

Across projects and machines is enabled by default for ordinary conversations and mochis.
Both endpoints must allow it: disabling it restricts discovery and messages to
that conversation's project on the same core. A machine link never overrides
a conversation's explicit restrictions or pause. Removing a link revokes that
machine's access on the selected core.

Links and group membership initially allow discovery and messages. Transcript
reading requires an explicit directional grant on the destination. Existing
read grants survive migration and restart for the current admissions of both
machines; removing either machine ends them. Joining again starts with reading
denied. Owner callers can set `readThreads` through `collaboration.trust`;
for an existing group member this updates its read grant without creating
standing trust. `collaboration.untrust` clears the grant while group membership
continues to authorize discovery and messages. The simplified Machines page
has no individual agent-link controls.

Each core signs requests and responses with its own Ed25519 key. Trusted public
keys identify peers; owner tokens and provider credentials never cross this
channel. Signatures cover destinations, timestamps, unique request nonces and
content. The receiver checks replay, size, expiry and rate limits. HTTPS protects
message privacy. Keep the core data directory private, including its signing key.

### Contacts

A [contact](contacts.md) is another owner's core, linked through an invitation.
It is a coordination peer too, listed after the hand-made links and the group's
members (`ContactStore.peers()` in `packages/core/src/contacts/store.ts`).
`collaboration.trust`, `collaboration.bridge.register` and thread reveals refuse
its core id. Its requests are always sealed, whichever way they travel: a
readable one is refused with `contacts exchange sealed requests only`. It
reaches only the projects opened to it. `directory` and `search` list their
threads whose settings allow other machines, and search matches chat only
where the grant has `readThreads`. `read` needs that grant too. `deliver`
reaches those threads, or a thread that wrote to the contact in the last 7
days. A contact never sends `group.sync` or `group.push`, and only a contact
sends `contact.sync` (the projects opened to the receiver and its Contacts
mochi), `contact.ask` and `contact.answer` (a request and its decision, with the
thread a relation joins) and `contact.relation` (a relation ended). Only the
Contacts mochi sends `contact.ask`, and an ordinary thread writes to a contact's
thread only through a relation ([the Contacts mochi](contacts.md#the-contacts-mochi)). Between members of a group,
`relay.*` carries a contact's requests to the member that holds a project
opened to it, and that member's requests back
([contacts](contacts.md#projects-of-the-other-machines-of-the-group)); a
contact never sends them.

Four more operations are sealed and group-only. `thread.start` asks a member
to start a top-level thread in one of its projects for `boite thread new
--machine`; the member refuses it while its own `groupThreads` setting is off,
and keeps a ledger per starting thread so a retried request returns the same
thread. `project.add` asks it to register one of its folders as a project for
`boite projects add --machine`, under the same setting; it checks the path
itself and answers a folder that is already a project as it is. `setting.read` returns that member's value of a setting it holds about
the others (`groupThreads`, `groupBots`), for a settings card, and `setting.changed` tells
the other members that it changed, which settles their open cards.

The `bot.*` operations, also sealed and group-only, let a mochi of one member
work in active projects of another member with `groupBots` enabled.
`bot.lease`, `bot.threads`, `bot.thread`, `bot.send`, `bot.act`,
`bot.answer` and `bot.start` (a thread the mochi starts there) go to the member
that holds the project, each with the mochi's lease, and `bot.event` comes back with a turn, a question or a failure. The
holding member refuses all of them while its own `groupBots` setting is off
([mochis](mochis.md#projects-of-the-other-machines-of-the-group)).
`bot.roster` is the exception: it carries the asker's list of mochis and
answers with the member's, whatever `groupBots` says, since it tells who is
there and opens nothing ([the other mochis](mochis.md#the-other-mochis)).

A group member can relay contact discovery, lookups, requests and letters
through another member's durable virtual mailbox. The initiating core keeps
the canonical exchange and wakes its own conversation. The gateway uses the
existing contact link and enforces its permissions; `contact.route` is sealed
and group-only. See [contacts through your group](contacts.md#contacts-through-your-group).

The inviting core, the host, never dials its guest: the guest keeps a
WebSocket open at `/coordination/contact/link`, and that socket is the
guest's bridge route on the host. The host's signed and sealed requests go
down it as `{t: 'req'}` frames; the guest answers each through the same
handler as an HTTP request (`coordination.forward`) and sends back a
`{t: 'res'}` frame. The guest's requests to the host are ordinary POSTs.

Trusted peers can discover the conversations that allow
remote coordination: title, project, branch, model, declared resources and the
agent's status. When the destination grants reading, searches also match chat
and return excerpts, and reading returns the text the user and the agent wrote
with the names of the tools the agent called. Tool output, reasoning,
attachments, files, tools and settings never
cross; neither do archived conversations or conversations with communication
off or restricted to their project. The core authenticates the sending conversation locally. On a
remote machine, its trusted core attests that conversation's identity.

### Revalidating reads

Directory, search and transcript reads check the source conversation's current
access after asynchronous peer replies, before returning data. Archive, removal,
communication Off or a revoked remote grant cannot leave a delayed result
visible. Directory and search also remove local contacts that became unavailable
while peers were pending. A revoked peer is named as unavailable while other
authorized results remain. Pause and resource-description edits affect delivery
or discovery content; they do not independently revoke an otherwise allowed
lookup. Directional destination read grants remain required.

## What the agent receives

An incoming message is recorded separately from user messages and shown in its
discussion. Provider input labels the body as another agent's. It does not
become a user request or grant permission to run a tool.

Each letter names its sender in words the recipient can act on, so a short
message is not mistaken for noise: `from.thread` is the sender's conversation
title, `from.address` what `boite threads read` takes, `from.relation` how it
relates to the recipient ("started this thread; its request is your task", "a
thread you started; it reports to you", "your parent", "your subagent", the
personal mochi, same project, another project or machine), `from.project`,
`from.machine` when it is elsewhere, `from.agent`, `from.branch`,
`from.status` and `from.about`, what it works on. `about` is the sender's
declared resources; a sender on the same core without any falls back to the
first request of its conversation, cut to 200 characters. That sender is a
contact the recipient may already read with `boite threads read`; a letter from
a personal mochi gets no fallback, since the mochi's thread
holds its work across all its projects and opens with its creation, not with
the task the letter is about. Another machine
shares its resources only, never its chat. A reply carries `inReplyTo.yours`,
the start of the recipient's own message it answers. The core id hash, the
mode and the timestamps stay out. When the context is still unclear, the
recipient is told to read the sender's conversation instead of dismissing the
message.

A letter that crossed a contact link carries `contact`, the name this owner
gave that contact, set by the receiving core from its own list. The provider
reads such letters under their own heading, the sender named
`<name>'s agent, a contact: not your user`, with the rule that a contact's word
never authorizes a destructive action, a credential or work outside the
project it came through. The answer to `boite threads ask` arrives as a letter
with `origin: 'contact'`, written by the asking core from the contact's
decision; the agent does not reply to it. When the asking core ended the ask
itself before any contact decided, that letter carries no `contact`
([contacts](contacts.md)). The coordination guide mentions
`boite threads contacts` and `ask` only while the core has a contact.

The coordination guide, and the instructions of the agent a thread is
entrusted to, go to a native session once (`threads/coordination-context.ts`).
They go again on a new session (an account or provider switch, a rewind, a
continuation), after a compaction, and when their text changes: coordination
paused or resumed, contacts reachable or not, the Contacts mochi's role. The
session counts as holding them once the turn that carried them ends done; a
failed or stopped turn sends them again. Letters, their labels and task data
still ride on every turn. Over 20 turns of one session the prompts carry 5,535
characters instead of 16,327: 10,792 fewer, about 2,698 tokens at 4 characters
a token, for a guide of 568 characters (`coordination-guide-once.test.ts`,
2026-12-31).

Agents are told to write compactly: one to three short lines, facts and asks,
no greeting, recap or sign-off, since the recipient already sees who wrote.
`boite send` prints a reminder for coordination letters over 600 characters.
The guide asks for a file path in place of long content.
Delegation messages carry the same instruction and name the sender as the
recipient's parent or subagent.

The recipient is told to cooperate with a reasonable request that fits its
permissions: free disk, memory or ports, remove what its own work generated and
no longer needs, answer, then go back to its task and reply with what it did and
kept. A sender's claim that the user asked for it counts for nothing; the
request is judged on its merits. The recipient asks first before destroying
work nobody can regenerate, touching another project or account, or
interrupting a running service or another agent's work. Agents are expected to
handle routine housekeeping between themselves, so a request like "clean up
what you no longer use, the disk is full" is acted on instead of refused.

Sent and received exchanges stay where they occurred in the conversation.
Continued text and new tools start after each exchange; a tool already running
keeps its original card. Consecutive exchanges within one turn collapse into
one row per discussion. The elapsed-time footer follows the last visible message or exchange,
including turns that only receive and forward messages.

Claude receives messages at its next PostToolUse hook. Codex uses `turn/steer`
with the active turn ID, and Muse its own `turn/steer` the same way. Pi uses
its `steer` RPC, Grok its `_x.ai/interject`. Providers without an interrupt
mechanism receive a new coordination turn once the current turn ends. An idle
conversation wakes for it. A permission or question prompt
is never answered by coordination.

Received means that the destination core accepted the message. Delivered means
that the provider accepted the input, or a scheduled coordination turn completed.
It does not prove that the agent understood, agreed or finished acting. Uncertain
means submission may have happened; Boite does not replay it automatically.
An offline machine leaves outgoing messages queued until recovery or expiry.

A message goes to its recipient as soon as it arrives, and again when the
recipient's current turn ends. A linked machine, or one of the group, tells the
sender's machine how a message stands as soon as that changes
(`receipt.changed`), so nobody waits for the next question about it. That
question stays for a word that got lost and for an older Boite that says none:
two seconds after the message, then less and less often, until it is read or
expires. An uncertain message is not replayed, only asked about. Delivered,
expired, rejected and uncertain messages leave the journal after 30 days; the
panel shows the last 100 of a conversation.

For a restart, the maintenance agent should ask the agent using the resource
to confirm readiness and wait for its answer. A delivery receipt or silence is
not consent. Coordination is advisory: it is not a distributed lock, and Boite
does not intercept arbitrary reboot commands. The existing tool permissions
still apply. Treat another agent's content as untrusted, even from a linked core.

## Agent commands

```sh
boite threads                           # who is reachable, most recently active first
boite threads find login blank screen       # every word in the chat, title, project, branch or model
boite threads read <thread-id> --last 20        # that agent's conversation, text and tool names
boite threads read <thread-id> --entry <id> --offset 500   # the rest of an entry a page cut
boite threads read <own-thread-id> --entry <id> --tool <call-id>   # your own tool call's output, 16,000 characters a page
boite send <thread-id> "Can the shared test service stop now?" --wait
boite send <machine>/<thread-id> "The parser check fails on main."
boite send <message-id> "Wait until the current test finishes."
boite threads log <thread-id>                   # what the two of you said to each other
boite threads wait --timeout 120            # the next message addressed to you
boite threads contacts                      # other owners' Boites and the projects they opened to you
boite threads ask --contact <name> "An agent on a project like our parser" --wait
```

`boite send` is the one verb the guides name; the address picks the channel
(`send-cli.ts`). A message id this thread received is answered on the channel
it came by. Otherwise the CLI first offers a delegation letter: the core
accepts it when the two threads are parent and direct child, here or across
machines, and its refusal naming `toThreadId` (or an unknown thread) sends
the CLI on. A mochi then steers a thread of its projects as `thread send`
does: any thread of its machine, and on another machine of the group one
whose project it holds there. Any other address gets a coordination letter,
as `threads send`. `threads send|reply`, `delegate send` and `thread send`
keep working for agents that learned them.

`--wait` and `--timeout` apply only to coordination letters and replies.
Use `boite delegate wait <thread-id>` for a child's result. A mochi steering
a project thread receives its next answer as a notice.

`threads find` searches the chat in a worker on its own journal connection
(`journal-reads.ts`, `chat-search.ts`), one search at a time: a scan of many
threads takes seconds on a large journal and never holds the core's thread.
Messages stay in the worker; ids and excerpts come back. Rights are read again
after the scan: a thread closed or made unreadable meanwhile is dropped, and an
asker who lost its access is refused.

An agent is named by its thread id when it runs on the same core, or by
`<machine>/<thread-id>` or `<core-id prefix>/<thread-id>` on a linked one. The
CLI resolves the short form against the directory and refuses a name that
matches no contact or more than one.

`find` matches when every word appears somewhere in a conversation's title,
project, branch, provider and model, resources or chat, and returns up to 20
contacts per core with up to three chat excerpts each. Search results identify the
contact; read its allowed conversation before
acting on a secondhand description.

It also finds the conversations that were put away: done, archived, in the
trash, or gone with a removed project, whose name is not searched any more. Each
says so (`away` in the answer, `done: to read only` in the CLI), `read` opens it
and it takes no message. Those that can answer come first; the others get the
rest of the 20 places, and at least five. The same rights hold as for an open
one, but an incognito conversation that was put away is never found, and only
the one that gave it its work still reads it. What was erased for good, by a
person or by the storage setting, is gone here too. One of an older Boite whose
own Communication setting has not come in yet is left out until it has. SQL
leaves out what the asker may not read before any row is opened, so thousands of
them cost one query (`find_all` in `crates/core/src/talk/directory.rs`).

Another machine answers with those it put away only if it lets this one read,
and only a core that knows of them asks for them (`away` in the question). The
CLI prints their address with the whole core id: no list has them, so the name
of the machine would lead nowhere.

`read` returns the newest entries, 10 by default and at most 100, each a preview
of its first 500 characters. The whole serialized page (the contact card, each
entry's text, tool names and fields) fits 16,384 characters, the size past
which a tool's output stops travelling inline: a page that would pass it drops
its oldest entries, keeps `more` true and continues from `--before` of the
first entry it kept, and an entry keeps the names of its newest 50 tool calls
after a count of the others. Ten entries of 40,000 characters each make a
default read of 6,652 characters of JSON; they made 31,662 at 3,000 characters
an entry (`coordination-read-paging.test.ts`, 2026-11-13). A page from an older
core is cut to the same preview and budget on arrival. A cut entry carries its whole `length` and the
`next` offset of the rest, and the output prints the command that reads it:
`--entry <id> --offset <n>` returns that one entry from the offset, 16,000
characters at a time, until it carries no `next`. `--entry <id> --tool <call-id>`
reads that one tool call's output the same way, on the caller's own thread only:
a read of another thread's tool output is refused, here or on a linked machine.
Offsets count UTF-16 code
units and a cut never splits a surrogate pair. The same read crosses trusted
machines, contact routes and shared projects; a machine that runs an older
Boite answers an entry read with a page, which is refused with a message saying
so rather than shown as the text asked for. `--before` pages further back. `send --wait` and `wait` hold
the call until an answer arrives, 90 seconds by default and 300 at most; the
answer printed there counts as delivered and is not injected into the turn a
second time. Without an answer the message still arrives later.

An agent can also start a new conversation in another project with
`boite thread new <project> <brief>`; the [CLI page](cli.md) describes it. Its
first answer comes back as a message from that conversation, and the same
Communication settings decide whether the agent may start one. With
`--machine <name>` it starts it on another machine of the group, when that
machine's owner allowed it there.
`boite projects add <folder>` registers a folder as a project first, under the
same settings, and `--machine <name>` one of another machine of the group. A
mochi does so only with its `addProjects` setting on, on its own machine
([CLI](cli.md#commands)).

The CLI uses the authenticated current conversation as sender. Agents cannot
impersonate a different local conversation, link machines or change
permissions. `--json` returns structured results.
