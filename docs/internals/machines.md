# Machines and thread views

Boite connects to several cores at once. Each machine owns its projects, files,
accounts and execution. Opening a thread selects its machine for the chat,
composer and settings. It does not move the thread or its processes.

Thread links resolve against the machine that owns the rendered answer, including
archived conversations absent from its active list. An explicit machine or core
name stays scoped to that owner; unresolved or ambiguous names show an error.
Navigation made while an address is being resolved takes precedence.

Selecting a thread in the command palette or a saved draft switches directly to
that destination. A draft retains its ID, project, text and attachments; a machine
switch without a destination still restores the previous conversation.

## Connecting a machine

Machines connect through a [group](groups.md): one invitation per machine,
and each connects to every other, phones included. Existing full-control
connections are merged into one group when opening Machines and updates.
The group card contains each machine's settings, connection status and display
preferences. Click its name to rename the group.

On the first machine, create a group. Invite each additional machine and paste
the invitation on that machine under Join a group. A phone pairs with any
member and reaches the others with the same role. Pairing links and the CLI
remain available for connecting a device or repairing a remembered key.

The client saves the exchanged session key and discards the grant
([pairing](phone.md#adding-a-phone)). Startup restores the selected connection and
connects remembered machines. A fresh local core without threads yields to a
remembered core on the same computer that already has them.

Repairing the primary connection saves its accepted device credential or session
key before reporting the handshake as ready. Draft storage and list loading may
still be pending; reloading then needs no new pairing link. Connecting another
machine saves its credentials without replacing the primary startup endpoint.

A machine that is off does not hold the others back. When the machine the
window opens on has not said hello after two seconds, the other remembered
machines are connected without it, and the window opens on the first that
answers: on the draft a start lands on, and there again at the next start. A
machine that refuses at once gives way the same way. The loading screen stays
for up to six seconds while another machine may still answer, so a laptop that
is off shows neither an empty page nor its connection error first; with nobody
else answering, that machine is shown as it is. Until this, a phone paired with
a laptop that was then switched off stayed blank for ten seconds and landed on
the laptop's error, the rest of its group connected behind it. Three cases
wait as before: a link in the address bar, which names the machine the owner
asked for; the shell's own core, which the shell restarts itself; and a window
where the user already opened something. The machine that was off is retried
in the background and comes back as one more machine of the list.

A start opens on the machine shown last. A device can name its main machine
instead, under Machines and updates in Settings, once it reaches more than one:
every start then opens on that machine, whichever one was shown since. The
choice is made on the device and kept there (`boite.main` in its storage), so a
phone and a browser each have their own. The desktop app has no such row: it
always opens on the machine shown last, and ignores a choice an earlier version
saved. The choice gives the machine nothing: its key, its role and what a
[group](groups.md) may do with it stay as they were. A
main machine that is off gives way like any other, after the same two seconds
at every start, and is asked first again at the next one. A machine the group
brought stays the one chosen when its address changes. A machine this device
holds no key for any more, removed here or dropped by its group, no longer
counts: starts open on the machine shown last until it is connected again. The
desktop app never opens on a machine connected by URL and token, since that
stored key could be its own core's from an earlier start.

Machine names and icons can be changed in Settings. These preferences are saved on this client and follow the core across address changes. Connections to the same host, data directory and channel appear once.

One machine can be held at two addresses, one paired by hand and one its
[group](groups.md) brought: a laptop paired on the network at home, reached
through the group elsewhere. When the entry on screen has not answered for 3
seconds and the other does, the window goes to that one, on the same
conversation (`followMachine` in `machine-routes.ts`), and so does a start. An
entry of the group counts for the machine the group brought it for, never for
the one it says it is. The window stays where it is while a page other than the
chat is open, and while something given there has not reached the machine:
words its core does not have, a prompt that waits, a Stop, an answer. Those
wait in that entry and leave from it. The group looks for a machine paired by
hand only while it has not answered since the app started: one lost later is
looked for at the next start.

Another machine goes by the name it reports now, its host name or
`BOITE_MACHINE_NAME`, unless the owner renamed it here. The saved entry marks a
typed name with `named`; any other saved name is only what the machine was
called last time and gives way once it says hello, so a core that moved hosts
shows its new name. An entry saved before that mark counts as renamed when a
machine profile holds its name under a different host name, which is what a
rename wrote; a name saved automatically, or rewritten by picking an icon,
follows the host. Picking an icon never marks a name as typed.

The shell discovers its local core on startup instead of remembering its temporary
port as another machine. Older generated `This computer` loopback entries are
removed during startup. Paired remote connections are retained. The sidebar
counter and project picker use the workspace's connected machine list.

The machine list shows connection errors and lets you reopen a host or remove
it. Remove machine asks first, then closes that host's socket and forgets it on
this device. It does not stop agents, remove files or take this device out of
the group: **Remove from the group** on the device's row does that, on every
machine. The primary core stays attached.

If a machine goes offline, its known rows remain visible and its machine badge
shows the disconnected state. A turn those rows last saw at work is only a last
known state: the row reads "Unreachable" with that state in its tooltip instead
of spinning and counting time, a folded project drops its summary mark, its
working counter loses its colour, and the Threads count leaves the machine out.
Other hosts remain usable. WebSocket reconnection
reloads the host's project and thread summaries. An initial connection whose
handshake does not finish within twelve seconds shows "did not answer", and
adding the machine or starting the window stops waiting for it, but the
connection is not closed: the client keeps retrying on its own and its first
hello clears the message. Once the machine has said hello, loading its lists is
waited for however long it takes on a slow link; the connection is never
dropped for it.

Each machine keeps its own clock. The hello's answer carries the core's
(`CoreInfo.now`), and the client takes the difference from the middle of the
round trip as that machine's `clockOffset`. A running turn's counters (working
for, compaction elapsed) count the core's timestamps against the device's
clock plus that offset, so a desktop 11 seconds behind its server no longer
shows "Elapsed: 0s" for the first 11 seconds. Each liveness probe's `hello`
measures it again, so a device that sets its clock right on a live socket,
back from sleep, follows within one probe; a change under a second is
round-trip noise and is ignored. The middle of a trip is off by at most half
of it: a sample no more precise than the current offset replaces it only when
their two ranges cannot meet, so slow probes held behind an upload never swap
one guess for another, while a clock set right still shows. An older core
sends no clock and the offset stays zero.

The client detects silent remote sockets (`packages/ui/src/lib/ws-client.ts`).
On a remote host, 12 seconds without any frame while the page is in sight
sends a `hello` (25 seconds until 2026-11-15), which the core
answers on an open connection with its info and nothing else, ahead of that
connection's eight request slots: queued behind its own slow calls (pull
request reads of 1 to 5 seconds), it read as a dead socket. That `hello`
carries no token and no device signature, since the core reads none of its
params once the socket is authenticated. While nobody uses the page
(`data-at-rest`, `lib/at-rest.ts`) it asks after 48 seconds: a phone's radio
stays up for about ten seconds after each frame, and would never rest. The core
asks a client only after 55 seconds without a frame from it
(`crates/core/src/server/quiet.rs`; Bun's server after 60), so it never wakes
the radio of a page that asks by itself.
A call that hears no frame at all for 3 seconds sends the same `hello`, so a
click on a conversation of a machine whose link died shows that machine offline
within 13 seconds. The call counts
frames rather than reading the clock, since a frame and a call can share a
millisecond. An answer whose words stop for 3 seconds in the middle sends it too,
once for each pause (`ws-client-pause.ts`): a phone that lost its network while it
reads has no call that waits. If no frame of any kind arrives within 2 seconds of a `hello`,
another socket opens beside the silent one, as after an absence, and whichever
answers first is kept: after a cut TCP tries the old one again later and later,
up to as long as the cut was. Within 10 seconds the silent socket is given up
in any case, and the calls it carried fail as dropped.
A remote client asks the core to slice every answer (`progress`,
`features.chunkedAnswers`): each 64 KiB slice is a frame, so a long answer on a
slow link keeps the socket alive while a dead link stays silent. A core with
`features.chunkedRequests` takes a long request the same way and says that it has
each piece, so a prompt with 2 MiB of pictures neither looks like a dead link nor
holds the `hello` back. For one without it the `hello` queues behind what the
client still uploads: past the first 64 KiB sent since the last frame arrived,
the deadline grows by the time those bytes take at 32 KiB/s, and no second
socket opens, which would send them again. A core without sliced answers may
still be sending one frame of up to 16 MB: there, while a call waits, only that
call's own 120 second timeout starts the check.
Until 2026-10-22 that rule held on every core, and a VPN
that dropped under an open conversation left the machine reading as connected
for over two minutes while every call made there waited. A failure that only
says the machine went away is not shown in red: the machine's status, its
greyed rows and the composer already say it, and a conversation opened as the
link went shows offline until the reconnect opens it again. Returning to the page, an `online` event or
a page restored from the back/forward cache also send the `hello` first, and
replace the socket only if it stays silent for 4 seconds, so a tab switch no
longer drops a healthy connection or reloads the lists. After 8 seconds or more
out of sight, a remote socket is not waited on: `App.svelte` passes how long the
page was hidden through `Workspace.resumeMachines` to `WsClient.resume`,
which opens a new socket at once beside the `hello` of the old one. The first
to prove alive is kept. An answer on the
old socket closes the new one quietly and nothing changes; the new socket's
hello first replaces the old one as any reconnect does (its calls fail as
dropped, the threads are subscribed again, the clock offset comes from the new
hello, the lists reload). A phone back after 30 seconds on a dead socket is
ready in one handshake instead of 4 seconds plus one. There is never more than
one such socket at a time, and a client still exchanging a one-time grant or
ticket, or a loopback core, only gets the `hello`. An `offline` event asks
a remote socket the same way and drops it after 4 silent seconds, so the
header stops saying Connected while the network is gone. A hidden page is not
checked. With the page in sight, one timer for the whole app compares how far
`Date.now()` and `performance.now()` moved every second; a gap over 5 seconds
means the system slept, a laptop closed on the app, and every remote client is
resumed as after that long away (`watchWake` in `ws-client-utils.ts`). The
timer stops while the page is hidden.

On an app-triggered wake or resume, the workspace skips a saved group key
when a drop mark or the current witness rosters refuse its route or admission.
A page return can open a fresh socket even if the old one still appears ready,
so the same check applies in that state. Explicit reconnects check the key
again before sending the first hello, including on retries before a socket
has become ready. Only a key the group brought, or one this device's key signs
for that member, carries that check into the socket's retries. A machine paired
by hand at a member's address is checked once before it is woken; its socket
then keeps its own key while it retries.

A prompt whose socket went while it was being sent is not reported as an
error at once. The failure carries `data.transport: 'dropped'`, the store waits
up to 15 seconds for the connection to come back, then sends `turns.start`
once more with the same `clientRequestId`. The core answers with the turn it
already took, or starts it if the first request never arrived, and the
composer clears as for any sent prompt. A refused retry shows the error and
keeps the text. A connection that does not come back in time moves the prompt
into the thread's outbox (below) under that same `clientRequestId`, so the core
can still take it only once.

Retries wait a sixth of a second, then 1.5 times longer each time up to 10
seconds, so a machine that comes back is tried again within half the time it was
away.
Each is 20 % longer or shorter at random, so the clients of a restarted core do
not all return at once. The first retry after losing a socket that was ready
waits 125 to 250 ms at random instead, and the one after a `hello`
that went unanswered goes at once, since the probe already waited its deadline.
A socket that closes within 10 seconds of its hello is a host dropping in a
loop, and its first retry waits the backoff from the start, longer at each such
drop in a row. An attempt gets
10 seconds to open and say hello, the next one 20, then 30, so a slow, lossy
link is not cut off every time. The retries go on with their backoff while the
browser reports itself offline, which it often does wrongly; the `online` event
still starts the next attempt at once. Until 2026-11-15 an offline browser
parked a remote host's retries until that event, and a phone could stay
offline for minutes after its network had come back.

The page says nothing of a cut under one second (`ShownConnection`): rows, marks,
the composer and its words read `store.connectionShown`, which stays `ready`
until then, while what is sent or kept reads `store.connection`, which changes
at once.

What a button asks for in that second waits in the client (`UnsaidCut`,
`packages/ui/src/lib/ws-client-cut.ts`), since the button still answers. It has
not left the device, so it goes out once, in the order it was asked, when the
link is back. It is refused when the cut is said, and at once by a client that
was never ready or was closed. A call already on its way when the link drops is
refused at once: the core may have run it.

Pressed 100 ms into a cut of 600 ms, on a desktop and at phone size, Mark done,
Restore, a setting and dictation were all refused, 5 times out of 5. They now
come 5 times out of 5 without an error, at most 952 ms after the press
(`bun run bench/cuts.ts --press --runs 5 --against <interface before>`,
2026-12-24, a shared Linux runner, 4 processors).

Nothing announces the end of a tunnel to a phone that kept its network, and the
system tries a socket that does not open again after 1, 2, 4, 8 and 16 seconds.
While none opens and somebody uses the page, a remote client asks `/health` every
2.5 seconds (`ws-client-lookout.ts`); the first answer starts a new attempt at once.
It does so once until a socket opened, so a machine that answers there and takes
no socket is left to the backoff. The desktop shell has none of this: its
policy lets the page ask only its own core over HTTP.

A change of network immediately retries machines waiting out their backoff and
probes the group's members (`GroupLinks.retry`). `WsClient.wake` keeps any
handshake already in progress so frequent signals cannot restart it. The
`network.changed` event from a connected core, the browser's `online` event,
and changes to `navigator.connection` share one immediate retry and at most one
more a second later.

A machine can also return after losing its link or finish its first hello
after retrying. Either event prompts `Workspace.resumeMachines` to wake other
saved connections and preserves the group's probe and ticket delays. A core
sends `network.changed` to its owner
connections when the set of its non-internal interface addresses changes, so
Tailscale coming up or the computer joining another Wi-Fi is seen within about
2.5 seconds. It reads its interfaces every 2.5 seconds only while an owner
window is connected, and at the same moment probes its own tailnet address and
republishes its group entry instead of waiting for the next 15 second pass
(`packages/core/src/network-watch.ts`).

A machine out of reach has one mark everywhere: a hollow grey ring beside
"Offline", on its list line, in the machine card at the sidebar's foot and its
menu. Its button there has one look per state: the monitor with a green dot while every
machine answers, the monitor with the ring while one is offline, and a crossed
monitor once none answers. A laptop switched off between uses and a machine
the user depends on (one that refused this device's key, the machine the window
runs on, this PC's own core, or one whose last known threads still had a turn
queued, running or waiting when the connection went) look the same; the card
adds how many need attention for the second kind.

A key a remote core refuses is not retried: the machine shows as closed with
the reason. A page opened on its own core with no key says the device is not in
its group yet. A phone then scans the QR code of **Add a device** from any
machine of the group, or pastes its link ([phone](phone.md#adding-a-phone)); a
computer's browser pastes the copied link under **Add a machine**. Both are the affected machine's
**Add again** control too. Only a connected machine is refused as already
connected.

The link decides which machine is reached; the name only labels it. Once a
link is pasted the form names the host it reaches and the listed machine at
that address, if any. A name already used by another machine gets the
newcomer's host beside it, as in `Studio (build.example)`, when pairing and
when renaming.

## The machines page

Settings, Machines and updates folds nothing. Its first card is Boite's
updates: the version this desktop app runs, the release found with its
changelog, the channel (Nightly or Release; Release stays disabled until a
stable release is published), Check for updates and Update. Check reads
everything again: the app, Boite on every machine connected with full control,
another Windows PC's desktop app as its window reports it
([updated from here](updates.md#the-desktop-app-of-another-pc)), and the agents
there. Under it, every other pending update is listed by machine, and Update
starts all of them ([update everything](updates.md#update-everything)); a
server still downloading or waiting can be cancelled from its line. Once the
app's own release is downloaded and nothing else waits, the button restarts
into it after its confirmation. A browser has no app updater: the card shows
the version of the machine the page is on.

The group card lists each machine on one row, then the phones and browsers:
its icon, its name, whether it is connected, its Boite version and one word
about its updates. The row's word is the most pressing of what it finds: a
failed update, then one in progress, then one available, then a check in
progress, then Up to date. A row says nothing until something has answered. A
Docker, hand-made or too old server says how it updates in a tip on its row.
This computer goes by its host name while it keeps the default name, and by
the name it was given once renamed; either way lists add "(you)" after it. A
core started with `BOITE_MACHINE_NAME` goes by that name instead of its host
name, on the roster and wherever it names itself (`machineName` in
`packages/core/src/paths.ts`); the [Android server](android-server.md) sets it,
since every phone's host name is `localhost`. **Add a device**, in the card's
header, draws the QR code and offers the link ([groups](groups.md#using-it)).

Once the group has two machines, each machine's row this window controls
carries a **Conversations from other machines** switch (`groupThreads`), off by
default: on, the agents of the other machines may start threads in its
projects with `boite thread new --machine` ([CLI](cli.md#commands)), add its
folders as projects with `boite projects add --machine`, and read the models
such a thread can run on with `boite delegate models --machine`. The
setting belongs to that machine and is saved there, so the PC with the printer
can accept them while the server does not. Beside it, **Mochis from other
machines** (`groupBots`, off by default) lets a mochi of another machine look
after the projects of this one its owner entrusted to it; off, it cuts them
off at once ([mochis](mochis.md#projects-of-the-other-machines-of-the-group)). A
row shown away hides both.
Agent versions and their automatic update switch are on each machine's
Providers page. How a phone reaches this machine without a server of the
group (Tailscale HTTPS, the local network, a reverse proxy of one's own) is the
Phone app card under Advanced.

## Agent links

Group members establish agent trust and browser origins through the shared
roster. Their agents can find, read and message each other
([coordination](coordination.md)) once both cores are reachable. Removing a
machine from the group removes that trust when the other members hear it.
Paired-device connections do not grant agent trust.

Older manually configured agent links remain supported by the core and CLI.
The Machines page manages group membership instead of offering a second list
of pairwise links.

## Automatic settings synchronization

The group card's **Settings** role picks one member whose settings every
other member follows, or None; that member's row carries a Settings badge. The choice is the group's (`group.settingsHome`,
kept in the roster beside its name and merged the same way: the latest choice
wins), so every member on current Boite shows the same one, and a member that
leaves the group stops holding the role. A core before `features.settingsHome`
reports no choice and keeps its own settings; the card names it.

A window that owns both machines makes the copy: at once, then after each
change on the settings machine and after each reconnect, while that window is
open, Settings closed or not. The remote core persists what it receives and
keeps executing independently when the settings machine or this window is
offline. Copies saved per window by earlier versions are dropped.

The client copies (`SYNCED_SETTINGS` in the contracts):

- deleted-history retention, process guards, question mode, short answers,
  tool summaries, automatic compaction and the cache keepalive;
- **Install updates by itself when nothing runs** (`autoInstallUpdates`), so a
  server as settings machine, which cannot update itself, still carries the
  choice to every desktop ([updates](updates.md#installing-by-itself));
- keybindings where the two differ, including unbound commands and restored
  defaults. A failed or canceled copy attempts to restore entries already changed;
- the brain's Share instructions automatically, instructions, guide and automatic pull switches
  when both machines have a brain folder. The target keeps its own folder.

Resource limits, memory protection, process retention, automatic agent updates,
worktree storage, network access, public URLs, browser origins and provider
sign-ins stay on their own machine. So does **Conversations from other
machines**: it says what one machine lets the others do, a choice made per
machine, and a copy would open every follower as soon as the settings machine
opened.

A synced setting changed on a following machine stays there: the change also
adds it to that machine's `syncOverrides` (a setting's key,
`keybinding:<command>` or `brain:<switch>`), which the copy skips. The settings
part of the copy goes through `settings.follow`, which leaves out what the
follower keeps at the moment it writes, so a change saved there from another
window meanwhile stays. The page
shows it with a star in the accent colour; clicking the star gives it back and
copies the settings machine's value at once when that machine is connected in
this window, at its next connection otherwise. Only a change made on that machine
marks it; the copy itself never does.

`conversationStorage` has one more case. A machine that kept everything through
its mode for the files of agents, which was never copied, holds the choice as its
own until somebody gives it back, so another machine's 30 days never reach what
it kept (`crates/core/src/settings/storage.rs`). A follower whose core is older
than the choice gets the two delays it knows instead, but never a shorter one
for its trash: it has no 30 days of grace, and would erase that very day
(`settings-sync.ts`).

Every settings page that belongs to one machine (General, Keyboard, Voice,
Providers, Plugins, Brain, Limits, System, Diagnostics and Experiments) has
a machine picker in its header, inside the phrase that says what the page
changes (`scopeWords`, `lib/page-scope.svelte.ts`), once this window has more than one
machine to pick, on a phone as on a desktop. Picking another machine shows and
changes that machine's settings without moving the window or its open
conversation; Plugins opens on this PC, the others on the window's machine.
On a machine that follows the settings machine, a note under the picker says
so; the settings machine says it holds the role. Appearance and Browser belong
to the window, Machines to the group, and Usage keeps its own machine filter,
which can read every machine at once.

Methods absent on an older core are skipped for that part. Automatic brain
changes require the settings machine's `brain.configured` event. A failure names
its stage; earlier changes stay copied, and the next change or reconnect tries
again.

## The Mochis machine

The group card's **Mochis** role picks the member that hosts new mochis and the
Contacts mochi, or None (`group.botsHome`, kept in the roster like
`settingsHome`; `features.botsHome`). That member's row carries a Mochis badge,
and one machine may hold both roles. A core before the role shuts the menu
and the card says to update it.

The Mochis page creates a new mochi there while this window reaches that machine
as its owner, else on the machine the page shows
([mochis](mochis.md#the-page)). The Contacts switch makes the group's one Contacts
mochi on the Mochis machine and only there: while that machine is offline it
makes none, since the mochi may be there out of sight, and the Operator card of
the Contacts page says "<mochi> is on <machine>, offline for now"
(`botsHostAway`). With no Mochis role it makes it on the Settings machine while
that one is connected, else on the window's machine. It makes none while any
connected owner machine already lists one (`operatorHost`, `lib/operator.ts`).
A change of the role moves the Contacts mochi to the new Mochis machine by itself,
before its contact links ([contacts](contacts.md#group-to-group)). When that
machine already runs its own, a member's copy is a spare: it hands its contacts
there, then archives itself, and its owner may archive it sooner from its menu
([built-in mochis](mochis.md#built-in-mochis)). The Mochis machine's own and a
group's last one keep Reset only. Other mochis
made before stay where they are; each one moves from its settings
([moving a mochi](mochis.md#moving-a-mochi-to-another-machine)).

The contact lists (`contactRows`, `lib/contacts.svelte.ts`) show the group as
one Boite: a contact that several members hold is one row, keyed by the group
and the contact's core id, opening on the Mochis machine when it holds the
contact, else on the first machine listed that does, with what waits on every
copy added up. No row names a machine of ours.

## Remote terminals

The [thread terminal](terminal.md) runs on the conversation's owning machine
and working directory. Its owner-only access, output reattachment and focus
behavior are documented there.

## Browser and phone connections

The desktop shell is an allowed origin on every core. A browser or phone has
the origin of the machine serving its page, which every machine of that
machine's [group](groups.md#devices) accepts on its own: the addresses it gives
and the origins its page was served at. A page served by something outside the
group needs its exact origin under Advanced, Allowed browser origins, on each
machine it opens a socket on. Origins contain a scheme,
host and optional port, with no wildcard. A pasted address keeps only its
origin: the core drops a trailing `/` or a path, since the browser's `Origin`
header never carries one, and a line given twice is kept once. The list saves
on that core by itself after a pause in typing; until every line is an origin,
nothing is sent and the card says so.
Removing an origin blocks new connections from it; existing authenticated
connections must be revoked separately if they should lose access immediately.

The origin permission does not replace authentication. Every socket still needs
its own credential: a device signature, a token, a one-time grant or a group
ticket. HTTPS pages
need secure WebSocket endpoints. [Phone setup](phone.md#https-and-installation)
owns HTTPS and adding a phone; [server deployment](server.md) owns host
reachability.

## Two views

The sidebar's Display options panel (the sliders icon) chooses between Projects
and Recent, above its grouping switches. Projects is the default. Projects
appear by recent user activity, using the latest accepted user message among
their threads, or creation time when no message exists. Archived and done
threads count through the project's `archivedActivityAt`, so finishing or
archiving the newest conversation leaves the project where it was; only a
deleted thread stops counting; an archive on its way raises that value on the
client first (`archiveWhile` hands the row to `Projects.keepActivity`), so the project does not dip while
the core answers. Assistant output and title changes leave that order alone.
While the mouse is over the list, or over a menu opened from it, the cards keep
their places (`lib/project-hold.svelte.ts`): a turn ending, a new conversation
or the last one archived moves its project once the pointer leaves. Inside a
card the rows keep their order, their working or other group and the rows above
the quiet fold the same way; a row new to the card shows at once. Changing the order, a grouping or the machine filter, or moving a
project by hand, applies at once; a touch holds nothing. The panel's Project order
choice switches to Custom; then drag project headers to rearrange them,
with the mouse or, on a phone, after holding a header still for a moment; a
line shows where the project lands and Escape cancels. Their menus also offer Move project up and Move
project down, including on a phone. Switching back to recent activity keeps
the saved custom arrangement. The view and custom order belong to this device.
So do folded projects: a click on a project's header, or on a phone a tap on
its tile and name, folds it in both layouts, which share one fold. Folded, it
keeps the summary mark of its conversations beside its name. It stays folded after a restart, kept
per core in localStorage (`boite.foldedProjects.v1`); storage that is full or
refused keeps the folds for the session only. They are read each time a
machine's connection becomes ready, including a machine whose first attempt
failed and whose client connected on a later retry. A draft opened in a folded
project, or a conversation moved into it, unfolds it.

Recent flattens the list. Its All projects picker can limit conversations and
drafts to one project on one machine. The new-conversation button and Ctrl+N
then create a draft in that project. An archived or removed selection falls
back to All projects. Inside projects and in Recent, pinned threads come
first, followed by threads needing attention and then recent user messages.

All machines can be narrowed to one machine from the display menu over the
thread list, and on a desktop from the machine button at its foot too. The
search icon over the list opens the command palette in both, also available
with Ctrl+K, without a permanent search field.
It matches thread titles, project names and machine names across connected
hosts. The draft's project picker also includes every connected host.

With several machines connected, Recent cards show the machine icon beside the
title. In Projects the project header carries it once for its cards, in red
while that machine is unreachable. The machine name remains in the tooltip and
accessible label. Every card shows
the provider's logo before the title; its tooltip names the provider and the
model. A second row appears only for the project or an associated PR, shown as
a green underlined number. A card that has that row also names the thread's
worktree branch there; a branch alone does not add the row. A phone's rows
draw the same line (`ThreadRowMeta.svelte`) and write the machine's name after
its icon, since a finger has no tooltip. Connecting another machine leaves cards without project or PR metadata
at their single-machine height. No placeholder appears when there is no PR. PR
metadata comes from the execution machine's `gh`, using the branch
associated with the thread. A shared checkout's current branch alone does not
identify a thread's PR. Non-repositories and detached checkouts have no PR.
Lookups share the common Git directory across worktrees: `git remote -v` is
cached for five minutes. Each GitHub repository has one page, the 100 PRs
updated last (`gh api graphql`, one rate-limit point), kept 15 seconds; a
failed read is kept 15 seconds. The merged-PR question reads the same two caches.
Badges and linked PRs answer from the pages: a branch or a link the pages never
showed gets its own `gh pr list --head` or `gh pr view` once, then the pages
carry its changes. That holds while each page reaches back past the newest
change of the previous one, with five minutes of overlap; after a gap, or on
Refresh PR, the branch is read alone again. Rounds cost one `gh` per
repository, whatever the number of threads. At most two
commands run at once, each with a ten-second deadline through `procs` as
`pull-request:<threadId>`. Folded projects defer lookups until opened. A client
asks again every 15 seconds while the thread works and once a minute at rest,
not while its page is hidden. These rounds skip a merged PR; a status change, a
remount, a reconnect and Refresh PR still ask, so a newer PR on the same branch
replaces it.

When a machine drops, its cards stay listed, greyed, and still open. The client
asks nothing of the core then: it shows the timeline it last read for that
thread, or an empty one for a thread it never opened. Sending in such a thread
puts the prompt in the thread's outbox, and the composer says the machine is
offline. When the machine is back, the reconnect reopens the thread, reads its
team, workflows and coordination, then sends the outbox.

A Stop, or the answer to a question or a permission, that the network lost goes
again once the machine is back and the page has read what happened meanwhile
(`StoreContext.again`). A Stop names its turn and does nothing to another; an
answer goes only while its request is open, so one that another device answered
is let go. Until then the offline notice says that it waits. A machine that is
there and says nothing is asked once more, then its silence is told.

The outbox is the thread's queue with a request on each entry
(`OutboxRequest` in `store/composer.svelte.ts`), a stable ID and the agent,
account, model, effort and speed chosen when it was written. The device's
IndexedDB journal and text backup retain input until synchronization succeeds.
The owning core then stores the queue and broadcasts its revised record to
owner and paired devices. Once accepted, it runs without the app open. Each
outbox entry starts its own turn, in order; it is never steered into a running
turn. Execution uses the captured selection without replacing the current
picker. Permissions and blocking questions still hold delivery.

Ordinary follow-ups typed during a running turn use the same server storage,
but retain native steering at tool boundaries. Send now interrupts the active
turn before delivering them as a new turn. Delivery receipts
prevent a stale cache from replaying consumed entries. A refused or ambiguous
submission pauses the queue with its reason; unconfirmed delivery is never
retried automatically. Taking an entry back into the box and sending it again
creates a new request.

The last thread list is encrypted on the device alongside the recent pages.
It holds projects, their categories, thread summaries, expanded groups and the open thread, and
holds up to 16 MiB of text per list, some 11,000 conversations. Each record is
packed with gzip before it is encrypted, since the rows repeat the same fields:
2,825 of them, 4,005,192 bytes of text, take 308,790 on the device. The device
keeps its longest list and 4 MiB of others, so that one long list never pushes
out those of the other machines. Safari before 16.4 has no `CompressionStream` and keeps
the text itself. A copy that holds the whole list says where the
machine's log of changes stood, and the next launch asks only for what came
after ([performance.md](performance.md)). It is written between frames, 350 ms
after what it opens on changed, once a minute at most while only rows change,
and at once when the page is hidden. It also keeps the machine's
providers and accounts, and the models the open thread's account listed
(`StartupList.agents`). Within the budget the open thread and its parents
come first, then those agents, whole or not at all, then the other rows, so a
long list does not crowd them out. The composer's chips (the model, its effort, the
permission) read them before hello, so the row under the field is drawn whole
and does not change when the machine's lists come. The model and effort chips
stay disabled until the first connection settles (`booted`), since the machine
applies a pick. The saved credential selects
the list before hello. The core's identity and principal are checked when it
answers, and live rows replace the cached data in place. The agents stay the
copy's until `providers.list` and `accounts.list` answer, and a purge in that
window takes them off with the rest of the copy. An account the machine sends
alone before its list (`accounts.updated`) is its own; the copy's other
accounts stay the copy's. The kept model list stays out
of the names remembered across accounts and of the models cache until the
machine sends its own (`Models.showKept`), so a purge leaves none of it. It
stays the copy's after the agents are listed, until that account's own list
comes (`Models.keeps`): a purge before then still takes it, a client attached
under the copy (`Store.attach` with the copy kept) keeps it, and it is written
back only into the copy's own scope. It goes as soon as the machine's
account list no longer names that account, even if its providers never list.
A switch to another machine clears the last one's providers and accounts, so
they are neither drawn for it nor written into its copy; the same machine at a
new port keeps them. Whatever path attached the client (a switch, a machine
paired again at its address), the copy keeps only providers and accounts that
client sent, or the copy's own; a hello that names another core or principal
than the last hello (the same client reaching another core at the address)
drops what the last one sent, its lists even if only one came and its model
lists, before anything draws them; each list still the copy's own stays,
checked against that hello on its own. While the providers or accounts on screen are the copy's, nothing is written
from them outside the copy: the plain models cache waits for the machine's
lists, and the copy's agents go back only into the copy's own scope. The
machine's providers are in whether they come as the answer to its list or as
its `providers.updated` event first, which outdates that answer: the event
counts as that list's arrival for the read-back below. That
cache is read back once the machine has sent both its providers and its
accounts, and only if both match the ones it was written under and it was
written for the same core and principal, never against
rows still the copy's. No write of that cache goes out on a connection before
it was read back, whatever asked for one (an answer, a purge of the copy, the
page leaving): its lists go under this session's own first, so the disk never
holds this session's lists alone. A write asked before the client sent both
lists of a load (the first, or a reload after the link came back) goes under
the ones that load brings, cache or not, so the next launch can read it; one
asked after keeps the lists of its moment, and one still waiting when a reload
starts goes then, before a list of that reload joins it. A reload whose lists
changed an account, or a provider's descriptor, switch or policy (not where it
was found or how its install goes), drops that one's model lists as the event
the client missed while the link was down would have, except a list the machine
answered during that reload. Each list counts against the rows it last came
with, or that a live drop of their lists met (`accounts.updated`,
`accounts.removed`, `providers.updated`), a row a live event brought
before its list ever came included: a reload cut off before its accounts came
compares them on the next one, and a list answered on the cut-off one counts
as old there. A live `providers.updated` drops at once the lists of each agent
whose setup it changed from the row on screen, as the core's
`providers.catalogsDropped` that follows does, so a list answered under the old
setup, even during a reload, is never read back or written under the new one
when the link drops between the two events; an agent with no row on screen yet
(the first list, before the copy is drawn) loses nothing. When that event is
the load's first providers list, a list that came since the load began came
under the setup the core had then: it goes from memory unless the event shows
its agent's setup as the rows held say (a version read after a restart finds
the agent again), and every such list goes when no row is held, while the
cache, read back against the lists themselves, keeps its own; one that came before a
`providers.list` answer stays, since a change in between comes as that event
first: the core announces a changed setup before any `providers.list` answer
shows it, even one that answers while a reload still waits on version reads.
The subscription proxy, which no row shows, counts like a row: the core drops
every list when it changes, so the cache keeps an opaque name of it (a 64-bit
digest of its settings, never the gateway's address) beside the rows and is
read back only under the same one, the read-back waits for the load's settings
as well as its lists and runs once per load, and a load whose settings name
another proxy than the one the lists in memory came under drops those lists,
except the ones answered on that load. A live `settings.updated` that changes
the proxy sends the write held under the old one, then drops every agent's
lists and reads, an account's the load has not listed yet and a first read
still running included; one that comes before the client ever read settings,
or before this load read them (the core may have left the last proxy and come
back to it while the link was down), is no known change: the lists that load answered go from memory, under a proxy
the client cannot know, the cache keeps its own, and the load compares the
proxy itself. The startup copy names the
proxy its model list was answered under, and the first settings of a load that
name another take that list off with the scales it lent. A list is written into
the copy only under the proxy this load's settings name: one answered after a
reconnect and before its settings waits for them. A live change of an
agent or account first sends the write held under the old rows, so a list
answered under the new ones never joins it. The first load
compares against the startup copy's rows, so the copy's model list of an agent
or account changed while the app was closed goes too. A descriptor change the
row does not show (its launch, environment or model sources) shows in
`descriptorRevision`, a digest keyed with a random value the core keeps in its
data folder (`descriptor-revision.key`), so paired devices learn nothing of
the descriptor's content; a provider row that carries it compares by it, its
switch and its policy alone. An account row likewise carries
`loginRevision`, the random name the core gives each sign-in that may have
changed the login, never stored in the row: a sign-in that leaves its status
and identity as they were still changes the row a reload compares, and one
that fails keeps the name, since the login stays as it was. A copy or
a cache written under a core without these fields misses once after that core
is updated. A key the core cannot save is
logged, since each start then makes another. A core without that field
leaves such a change to the next look, which answers the new list. So does an update that ran while the
link was down: it leaves the descriptor as it was. A write the last connection still held for
its own read-back is dropped when the store attaches to the next one, and the list of an account the machine has not answered yet (the
one the copy still shows) stays in it; a purge of the copy before that answer
shows the cache's list for that account instead. A catalog the machine dropped on this
connection does not come back from it, and leaves the disk with that read, so
the next launch does not bring it back either. A machine without the
`catalogDrops` feature drops every list on any `providers.updated`, the
cache's with them: that drop comes before the event counts the providers in. The composer asks the machine for
model lists only once it answers, not from the copy's agents before hello, and
its first look at the copy's model list does not force a fresh read: the
machine answers with the catalog its agent holds. When an ACP agent's general
list names no scale for a model the list on screen showed one for (OpenCode
names it only once a session is on the model, and a restarted core has
forgotten every session but the current one), the chip keeps that scale until
the model's own read answers, whether it came from the copy, the plain models
cache or an earlier answer: the same general list delivered again (the core
sends it as an event and as an answer) keeps it. That scale is drawn over the
machine's list (`Models.lends`), never put in it. A scale only the copy showed
is written back with the list only into the copy's own scope, never into the
plain models cache, and a copy that showed the list stays tracked for a purge,
which takes it off, until then. A scale an earlier answer of the machine named,
or the plain cache names too, is written with the list into both the copy and
the plain cache, and a purge leaves it: it is the machine's, and a list read
back from that cache carries it into the remembered names like any scale the
machine named. Either way, a model read that fails or never comes before the app
closes leaves the next launch the same chip. A send on a lent level still waits
for the model's own read before it trusts the level. Only the model in use is
read on its own, so a lent scale on another model of that list
stays until the user picks it, and after a forced reread of the list the model
in use keeps its lent scale until the next send or a change of model asks its
own read; a changed account or a dropped catalog ends every scale lent to
it. An account label shared with the
machines (an old per-device favorite, a model starred) comes only from the
machine's own account rows, never from the copy's. A copy whose agents do not
read as providers, accounts and models (each provider with its names, protocol
and capabilities, each account with its provider, label and identity, each
model's effort a list of levels, its aliases and speeds rows, the providers'
own models included) opens without them. The
agents are written only whole: a catalog too large for what the open thread
leaves is left out, and a model list that arrives after a write is written
again.

Until that hello, the list's core id and principal stand in for the live ones
(`StartupListState.identity`): `DeviceSnapshots` reads (`mayHold`, `read`, never
`schedule` or `drop`) take them when `store.core` is still unset, so any of the
machine's recent pages opens from the device while the machine is unreachable at
launch, not only the list's own open thread. `store.offlineCopy` is set while
that identity stands and the connection is not ready: the composer sends
nothing, not even into the outbox (`queuePrompt` refuses any caller), since the
page may be stale, and shows the
saved-copy notice (`composer-offline` with `data-kind="copy"`) once the attempt
failed or 3 seconds passed with no hello. It says as of when the page is right
(`copyAsOf`): the time the list was last saved, or that of the page itself when
the list already knew of something newer. A done thread, which has no composer,
shows that notice over its own, and a stop notice that replaces the box keeps it
above. When the machine answers and the notice goes, its room stays under the
last words (`lib/left-room.ts`) and what comes next is written there: they would
otherwise drop by its height while somebody reads them.
Such an open reads its page without the 250 ms cap, since there is
nothing else to show, and keeps it if the machine list attaches a client
meanwhile, as long as the cached identity still stands. In the desktop shell, a
core that does not start, even at once, leaves the copy its last address draws on
a client of that address that never opens by itself (`store/shell-copy.ts`): the
error says why, and Reconnect asks the shell for its core before any socket to
the old address. This holds for the machine the window opened on and for this
computer beside a remote one, which then stays in the list as This computer.
When the core comes back on another port, the conversation read from the copy
opens again once the same machine answers, archived there meanwhile included,
unless the user opened another page during the hello. A socket that never
reached the machine fails as `unreachable` (`lib/rpc-error.ts`), and its error is
minor and toast-free while the copy shows or is still being read. The hello clears the identity; the
reconnect reopens the thread and resumes it from the snapshot's cursor. Until the machine's page applies, every
conversation whose page was read from the copy stays read-only (`startup.copied`, `fromCopy`): Send and the
queue wait, and a purge meanwhile takes that page off screen. A purge
of the machine, its address or the credential's scope discards the list, the
identity and every page, so an unlinked machine or a revoked device leaves
nothing readable.

The client does keep the last page of each machine's 8 most recently opened
threads (`lib/thread-snapshots.ts`), so that one opened after a reload paints
at once. A thread with nothing in memory opens from that snapshot, read from
IndexedDB and decrypted within 250 ms or skipped (so is a read that fails,
the database blocked by another tab), then asks the core with the
snapshot's `after` cursor, as a visit still in the reading cache does. An
answer that does not resume from that cursor (`messagesFrom` absent) drops the
snapshot, and the thread shows only what the core sent. A snapshot is written
once a thread's page has stayed put for one second and the page is idle, and
again when the reader leaves it. Bounds: 8 threads per machine, 512 KiB per
thread, 4 MiB on the device; the least recently opened goes first, never the
one just written, whatever the clock says. Each record
is AES-GCM encrypted under a key made once per machine, non-extractable and
kept in IndexedDB as a `CryptoKey`, with a random 96-bit IV per record and the
machine and thread ids as additional data. The Mac app keeps the key's bytes
instead (`macShell`): WebKit wraps a stored `CryptoKey` with a key of the login
keychain, which macOS gives to the program that made it alone. Our builds are
signed ad hoc, so each update was another program to it: macOS asked for the
keychain's password, and the whole app stood still until the answer. That app opens the database one
version later (3), which drops what earlier builds stored without reading it; an
older build started after it, such as a Release after a Nightly, finds a version
it cannot open and keeps no copy. A record that does not decrypt
with the key a page holds is tried once with the key stored now, which another
window may have made since, and dropped only if that fails too. Two windows
making a machine's first key at once both keep the one stored first: one
IndexedDB transaction reads the machine and adds the key only if it is absent,
and a window whose add still fails reads the stored key back. An incognito thread, a thread whose page holds a secret card, and any
connection other than the owner's or a paired device's are never written. A
rewind, a truncation, a refused open or a forgotten thread drops its record.
Forgetting a saved machine (`removeEnvironment`, which a revoked key also
calls) or a group dropping it (`removeBrought`) purges every machine this
device reached at that address, key included. Every window of the browser
shares the database, so the guards live in it: a purge generation per machine
and one per address, never deleted, and a drop generation per thread, kept
until a purge of its machine outdates it, each moved on in the same
transaction as the deletion. A purge by address moves the address's
generation on even when no key maps the address to a machine yet. A write
reads the generations of its machine, its address and its thread, and the
machine's key, when it is scheduled; it takes its page only after, from the
screen or the reading cache, so a page left before a drop is never written
with the generations read after it, and nothing is written once memory let
the page go. It encrypts outside any transaction and stores the record in one
transaction that writes nothing unless the generations and the stored key are
unchanged. Making a missing key checks the generations of the machine and the
address in its own transaction and records the address with the key, so a
key being made when another window purges does not come back. A drop always deletes in the database. A
purge is also posted on a `BroadcastChannel`, only so other windows let their
waiting writes go early, and a store that lets its machine go cancels its own.
The machine is the core's
`coreId`; a core without one keeps no snapshots, and neither does a browser
without IndexedDB or `crypto.subtle`. Boite has no sign-out and no Settings
action to forget local data, so nothing purges all machines at once.

A new conversation waits the same way. Sending a draft while its core is
offline keeps its first prompt and captured selection on the device. A client
must reconnect to synchronize that input. After the core accepts it, it creates
the conversation and transfers the queue and draft deletion in one transaction;
a restart cannot create a second conversation from that accepted draft. New
text typed while creation was pending remains a draft. The sidebar's clock
and tooltip identify a pending start and its machine. Cancel the start returns
an unsent prompt to the box; an in-flight start remains locked while its result
is unknown.

Incognito drafts and replies use the same core queue through `composer.put`.
Their records and attachments stay in memory, restricted to the originating
connection and discarded when it closes. Consumed IDs remain in memory to
prevent reconnect duplicates and never survive a core restart. The device
writes no private composer metadata to its offline cache. Cores without
`composerPersistence` refuse queued input with an update message before the
composer clears; explicit Send and Steer remain available.

Archiving or restoring a project of a machine that is offline still works: the
project moves at once and the choice is kept on this device, per core, in
localStorage (`boite.pendingArchive.v1`). The machine's next project list is
shown with those choices laid over it, then each is sent with
`projects.archive`. A call lost with the connection waits for the next
reconnect; a refused one, or a project the machine no longer lists, drops the
choice (`store/projects.svelte.ts`).

A lookup the user did not ask for fails quietly, and once `gh` is missing or
signed out the core stops starting it. The thread menu's refresh reads the
repository again, tries `gh` again, and shows a missing `gh`, an
authentication failure or a malformed response in the error notification. A
PR link opens in the system browser.

Older cores that do not implement PR lookup are probed once per connection.
Their cards omit the PR link. A manual refresh explains that the hosting
machine needs an update; other RPC errors still appear in a notification.
Reconnecting clears the capability check so an updated core is detected.

## Back and forward

On a desktop, a mouse's back and forward buttons, and the two arrows at the
start of the thread list's head, walk the views this window showed, in order: a thread, a draft, a settings tab or the Mochis page, on
whichever machine each one was. Back from a thread on another machine returns
to that machine as well as to the view. A view opened after going back replaces
what was ahead of it, as in a browser. An arrow with nothing that way is
dimmed. Projects and Recent, which the head held before, are the View group of
its Filter menu, on a phone as on a desktop.

The trail lives in memory (`lib/view-history.svelte.ts`), holds the last 100
views and starts empty with each window. A thread or project deleted since, or a
machine removed, is stepped over. A thread still loading is not a view yet, and a
machine switch counts once. The browser's own history is left alone: on a
desktop the app cancels the navigation those buttons would start, so Back at
the first view stays in Boite. Under 720 px the buttons keep the browser's
meaning, which closes the open sheet ([phone](phone.md)).

## Merged PR conversations

Git projects default to Ask to finish after merge (`autoArchiveMergedPr`, a
name kept for clients of other versions). An owner can change this per project
in its menu under Manage project, from desktop or phone. Older cores without
the setting omit the toggle. The change is sent through that project's owning
Store, even when another machine has the same project ID.

Once every pull request of an eligible idle worktree conversation is merged or
closed, the core asks its agent, in a turn of its own, whether the conversation
can go to Done. The agent answers with `boite thread done` or leaves it open:
nothing is put away by itself, since an agent often has a last thing to say
after a merge. The merge proof is the one settled worktrees use: the exact
branch tip, or a PR linked with `boite pr link` whose head commit is the
checkout's tip. Linked PRs that were all closed without a merge count too, as
last read. Each PR is asked about once; a restored conversation is not asked
again for the same work.

The core asks no pinned, busy or dirty conversation, and waits for the
agent's turn to end when it merged its own PR. Drafts, shared checkouts,
child/resident-agent conversations, ambiguous/fork PRs, pending cards/input,
active goals/loops/workflows and undelivered results are protected too, and a
root with retained children is asked only once every child is idle and its results are
delivered. The question costs a turn, so it is asked only while the agent's
prompt cache still holds the conversation for its current model and account (within
one hour of the last turn when the agent reports no cache); later the conversation
stays as it is. A pull request
watch whose wake tells of a merge or a close someone else made carries the
question in that wake instead of a second turn. Missing authentication,
unavailable repositories or failed checks ask nothing. The
[lifecycle reference](development.md#merged-pull-requests) details proof
validation and protection checks. Turning the toggle off stops future
questions and reveals the conversations older cores hid after a merge.

## Isolation and tests

Each connection has its own Store. IDs remain native to that core and are never
sent to another one. Notifications, panel state and saved composer text include
the machine identity. Only the visible host subscribes to an open conversation;
all hosts continue receiving summaries. Driver protocols remain unchanged.

`tests/e2e/machines.test.ts` covers two real temporary cores, pairing, routing,
restart, reload, automatic settings copies, a real remote terminal, a phone
reloaded while the machine it paired with answers nothing, and that phone
naming its main machine. Its fake fixture deliberately reuses thread and
project IDs on two hosts and produces desktop and phone captures. Core tests
cover user-message timestamps, origin validation and PR metadata parsing.
`tests/e2e/project-views.test.ts` checks project filtering, draft routing,
recent and custom ordering, drag and menu moves, reloads and phone layouts.
