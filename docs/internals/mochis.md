# Mochis

A mochi is Boite's persistent agent: a thread with an identity. The word is
mochi wherever a person reads it (the app, these docs, the CLI, the prompts the
core writes), so it is never mistaken for the agent that runs a thread. Its
conversation is one ordinary thread (`AgentSession { agentId, threadId }`),
projectless, working in `agent-workspaces/<agent-id>/agent-<agent-id>` in the
host's data directory. What the mochi adds to that thread is a persona, a brain
folder, a clock (routines), a desk of the threads it runs or watches, and
wakes: turns the core starts on its thread when a routine is due or something
happens on its desk. The page sits beside chat in every build: Mochis is a
finished feature with no switch ([experiments](experiments.md)). Contracts:
`packages/contracts/src/agents.ts`; core: `packages/core/src/agents/`.

The wire keeps the old names (the `agents.*` methods, `AgentProfile`,
`agent_entities`, the journal kinds): cores and clients of different versions
talk to each other across machines. The code also keeps `bot`, the word people
read before mochi, in its identifiers, its files, the `bot:` avatar codes and
the `bot.*` operations between machines. `boite mochi` is the command help
shows; `boite bot` and `boite agent` still run it ([CLI](cli.md)). `boite mochi
help`, or `boite mochi` alone, prints the list from any thread without asking
the core; every other action reads the mochi of the thread it runs in.

## The mochi's thread

The user's messages are ordinary `turns.start` calls on the mochi's thread, so
everything a thread has works there: the queue, steering, Stop, attachments,
edit and retry, questions and permission cards, subagents, the side panel
(browser, files, views), the thread's own auto-compaction and the journal
replay after it. No refusal exists only because `thread.agentSessionId` is
set, except deleting the thread: a mochi is archived, and its thread with it.
`agents.open` returns the thread, and creates it again with a new session
record when it was lost.

Opening the conversation does not require its saved provider or account to
still exist. The warning's Fix it button opens Settings, where choosing a new
default also replaces that missing default's allowed route and removes other
allowed routes whose provider or account is gone. Starting a turn still
requires an available provider and an account belonging to it.

An identity keeps its thread, brain and routines when its provider, account
or model changes; a route change moves the thread's own selection. Paused,
the mochi gets no wakes and the user can still write to it. Archived, its
thread is archived too and read-only; unarchiving the mochi restores it.

## The page

On a desktop, every mochi of every machine sits in the Mochis
category at the head of the thread list (`SidebarMochis.svelte`, mounted by
`Sidebar.svelte`), above the project cards; the list stays
drawn for them before any project (`mochisListed`, `lib/sidebar-mochis.ts`).
The category is a fold like the project sections (`FoldHeader`, fold
`mochis` of `projectThreadView`, open by default and kept in the startup
list's layout; a layout saved before it existed restores it open). With no mochi on any connected machine it is one row instead, of
the fold headers' height: the Mochis glyph and label as a button to the Mochis
page (its tooltip is `sidebar.mochis.none`) and the owner's `+`, with no count,
chevron or paragraph; the fold's open state is kept for when a card arrives. Its header
counts the cards and carries, folded or open, a "Your turn N" chip for the
cards that wait on the user or failed (`asksCount`). How each stands comes from
`railBotState` (`lib/app-rail.ts`, which the phone's mochi list reads too).
Each card (`MochiCard.svelte`) has a project card's
surface: its robot in its state ring, its name, a line (`mochiLine`) with the
step (`liveActivity`) and a timer from the turn's start, the question in
`--color-live`, the failure in `--color-danger`, or at rest Paused, its next
wake or Idle, and a chip for waiting, failed, working or queued. Cards sort
waiting or failed first, then working or queued, then the rest
(`orderMochis`), each group in the saved order. Under a mochi's card,
`MochiDeskRows.svelte` lists the desk threads it started, was handed or follows
and still handles (`deskInHand`, the `handling` part of `splitDesk`), as
classic `ThreadCard` rows with the project's name on their place line; a
thread of another machine of the group lists once this client reaches it
(`lib/mochi-desk.ts` `deskThreads`). Those rows sit in a `disclosure-fold`,
folded and `inert`, the head carrying `aria-expanded` and `aria-controls`; one
card unfolds at a time, derived and never stored: the mochi whose conversation
the window shows (`selectedOf`), else the one whose desk holds the window's open
thread (`holdsOpen`). Opening another mochi or another thread folds it again.
Folded, the head's name line carries `ProjectRollup` over those threads
(`deskRollup`: the most urgent state but Done, Needs you drawn with the rows'
amber dot or failure disc), and the head's spoken name says it.
Those threads stay in their project cards too; `DESK_UNDER_MOCHI` is the one
switch that removes the double listing. While the category is open and lists
desks, each machine's `AgentDirectory` reads every desk (`readDesks`,
`allDesks`): its snapshot and the Agents page's ask `agents.snapshot` without
`desk`, otherwise `{ desk: null }` or the open agent's. The category holds one
reader per machine: a machine that joins the group while it is open takes its
own, the others do not read again, and one that leaves gives its reader back.
A card at rest without
desk threads and not on screen past the fourth (`RESTING_SHOWN`) folds under
"N more at rest" (`FoldMore`, `restingLabel`), open for the session. A card dragged up or
down 6 px reorders mochis (`QuotaReorder`), and the arrow
keys, Home and End move the focused one within the group it is drawn in
(`moveInGroup`). The order stays on the device under `boite.rail.order`
(`lib/rail-order.svelte.ts`), keyed `machineId:bot:id`;
a drag across groups only changes that saved order. The header's `+` makes a
mochi or opens the mochi engine. A right click or a long press on a
card opens the row menu below.

The category heads the list's scroller, and its height changes on its own: a
turn that ends folds a card at rest away, one that starts brings a folded card
out. `SteadyAfter` (`lib/steady-after.ts`) keeps what follows it on screen,
as `WindowList` keeps its rows: while the project cards below show, the
category leaves scroll anchoring to them (`overflow-anchor: none`), since the
engine would otherwise hold the category's first visible element and move
everything under the change. WebKit has no scroll anchoring: there the
category's change goes into `scrollTop` by hand. A list at its top keeps its
offset. What the user does in the category opens under the hand, as before:
opening or folding it or "N more at rest", moving a card, and the threads of a
card opened from the category or its menu unfolding once its conversation is
on screen each `hold` anchoring on the category until the change and its
transitions are laid out. A card that folds because another thread opened
elsewhere is not held: the row clicked below stays put.

A mochi's own conversation is listed in Activity only while it asks the user
(`activityEvents`, `contracts/src/activity.ts`): a question, a permission or a
setting or mochi setting card. Its picture says the rest of how it
stands. The row's verb opens it through `workspace.select`, which takes a
mochi's thread to the Mochis page (`Threads.pageOf`).

Clicking a mochi opens the Mochis page in the main column, the sidebar left as
it was: its conversation with `AgentHeader.svelte` in the window's top bar
(the robot in its ring, the name with the view menu, one live line: the step
and a timer, what it waits on, an error, its next wake) and three buttons on
the right, Activity, Screen and Info, each toggling the `desk` surface of the
right panel on its tab (`lib/mochi-panel.svelte.ts`). Below 720 px the page
keeps its own list (`AgentsRail.svelte`) and the phone's header.

Opening a mochi opens its thread on the store of the machine that owns it, in
the ordinary `ChatView` with the ordinary `Composer`, so questions, the
browser watch and `openQuestionPage` work as in any thread, and Open on a
login card shows the browser beside the conversation. A `problem` shows as a warning with its fix above the
conversation. A phone shows the mochi list, then the conversation full screen
under its own header, with the info panel and the browser in its panel.

On a phone, a mochi's row is its robot beside two lines, the messenger way:
its name over what it does this second, with a glyph for the kind of step
(a command, a file read or edited, a search, the web, a subagent, thinking,
a pause). That line is muted while it works and the right side
counts the time it has worked; it shows the question in the waiting colour
while it needs the user, the failure in danger, Paused asleep, else the last
thing it said, bold while unread. A driver that reports only the running
tool's name ("Bash") reads as the call's title from the snapshot, else as
the tool's family in words (`liveActivity`, `lib/agents.svelte.ts`).

A right click on a row, or a long press on a phone, opens the row's menu
(`agentMenuItems` and `pickAgentAction`, `lib/agent-menu.ts`). It is cut
from the thread menu: the same groups in the same order, with the same words
and glyphs where a thread has the action. A desktop lists Open | Pin | Pause or
Resume, Archive | Rename, Edit, New conversation, Move to a machine | Copy
path. A phone lists Pin, Rename, Edit, New conversation | Pause or Resume,
Archive. New conversation shows once the mochi has a thread
([A new conversation](#a-new-conversation)). A built-in mochi shows Reset in
Archive's place, unless it is a copy its group does not use (`builtinSpare`,
`lib/operator.ts`, [Built-in mochis](#built-in-mochis)): that one keeps Archive,
with the same question by exact name and words that say its contacts go first. Saving a profile is the owner's: a paired desktop keeps Open
and Copy path, and a paired phone has no menu. Each action goes through the
machine that holds the mochi:
- Pin keeps the mochi at the top of the list with the thread list's pin before
  its time. It is stored in the profile (`AgentProfile.pinned`), so every
  device sees it and it travels with a move.
- Rename turns the name into a field in the row. Enter or leaving the field
  saves; Escape keeps the old name. Both give the keyboard back to the row.
- Edit opens the mochi's settings.
- Archive asks for the mochi's exact name, as in its header menu.
- Copy path copies its brain folder (`agents.brain.get`).
- Move to a machine appears once the mochi's group has another member. It opens
  the same machine picker as the Machine row below, where the menu stood.
  While the mochi waits to leave after its turn, Cancel move takes its place and
  the row says where it goes.
Pin, Pause, Resume and a rename save only their field, on the revision the
machine holds when the save runs. Settings left open follow such a change
unless their own field was being edited.

The ring around the robot, in the list, the header and the desk, says how the
mochi stands (`AgentMood`): an accent arc turning while it works, a dashed
grey ring while queued, the waiting colour pulsing while it needs the user,
danger after a failure, a full light ring over answers not read, a dashed
grey ring asleep (paused), a hairline in the robot's own colour at rest. The
face moves with it.
A routine
or event turn opens with a thin divider across the column (its icon, label and
time); a quiet turn, done (a failed or stopped wake keeps its error in view),
folds to one such divider, `Checked: <reason> · N steps` behind a check mark,
that expands to the whole turn. An automatic compaction that went through takes
no row: the line of the turn before it says `compacted 51K → 11K`. A finished turn that made calls folds them, with the
reasoning and the narration between them, out of the column, so the answer
reads as the mochi's message; the quiet line under the answer carries the time
it worked, when it finished, the count (`4 steps`, a click opens them above the
answer) and, when a memory pass followed, a small brain mark whose tooltip says
what changed. A running turn stays open and live. The folds are the client's
(`lib/agent-turns.ts`); opening one lasts until the app reloads. The mochi's
last memory pass (`AgentStatus.memory`) marks the answer it followed, and its
child conversation is left out of the subagent dock and of the gate that holds
a finished turn's notification while its children work; the client keeps those
ids per machine (`lib/agent-upkeep.ts`). The composer of a mochi's thread is
addressed to it by name. Its model, effort and mode chips show the mochi's
settings (its profile's `selection`, not the thread's) and open the menus of
any thread; a pick is saved the way its settings page saves it,
`agents.runtime.configure` through `saveDefaultRoute` (`lib/agent-route.ts`),
and the core then moves the mochi's thread, so the next turn runs on it. The
thread keeps that route, a `default` alias included: a send never rewrites it
the way a plain thread's alias becomes the named default
(`deliverySelection` in `lib/store/composer.svelte.ts`). `threads.update` on a
mochi's own thread refuses a route its allowed routes lack, by the mochi's
name (`resident.assertPick`): its turns would all fail on the route check. A
turn that fails before its agent starts, that check included, writes its
reason as an error part (`threads/turn-error.ts`). The
settings page beside the chat rereads what another writer changed. Only the
owner's app changes those settings: on a paired device the chips stay read
only, and a click says so.

The info panel is a surface of the thread's right panel (`desk`,
`AgentDesk.svelte`), opened by the top bar's three buttons and, the first time
this device shows a mochi on a wide window, by itself. Alone in the panel it
draws no surface strip; its close and expand buttons show on hover. It holds
one tab at a time (`mochiPanel.tab`, kept while the app runs), each its own
component:
- Activity (`MochiActivityTab.svelte`): while the mochi is busy, a Now card
  with the step, a timer and a fold with the last steps, or what it waits on,
  its failure or its pause; Today, its wakes alone today and its spend beside
  the daily budget (`dayLine`, `lib/agent-desk.ts`, the budget read with
  `agents.runtime.get`); then the threads it handles (`BotWorkList`: status,
  title, time, one meta line with state, project, pull request and checks; a
  needs-you row opens its question to answer in place; its cross, shown on
  hover and focus, takes it off the desk).
- Screen (`MochiScreenTab.svelte`): the browser of its thread, live
  (`watchAgentBrowser`, `AgentBrowserSurface`), else an empty state. Alone in
  the panel the desk keeps a 380 px column; on this tab it takes the panel's
  width (`RightPanel.svelte`).
- Info (`MochiCardTab.svelte`): chips for its model, machine and age; its
  routines with a `+` and its triggers; its memory, the note count and the
  first three notes, with a warning mark and the full error in its tooltip
  after a failed update.
On a phone, and wherever the page's header does not draw the three buttons,
the desk draws them as a tab strip at its top. The daily budget is set in the
mochi's settings.

A new mochi needs a name and what it does; its robot, model and projects come
filled in. It is free to act: its permission mode starts on full access (Auto,
`bypassPermissions`), which the owner may change before Create; a mochi saved
earlier keeps its mode. Its machine starts on the group's **Mochis** machine
when one is picked and this window reaches it as its owner
([machines](machines.md#the-mochis-machine)), else on the machine the page shows;
mochis made before stay where they are. Creating it opens its thread, where its
introduction runs live.

A mochi's settings carry **When it writes to you** under its Machine row
(`AgentWhenItWrites.svelte`): Notify me (`notify`, a menu), Watch
(`watchMinutes`: each routine's own pace, or 15 minutes to once a day, plus a
value a card set) and Morning brief, a switch with its time
([the morning brief](#the-morning-brief)). Each control saves at once, the
profile fields through `agents.profile.save` with the newest record, the
brief through `agents.routine.save`; its input events stop there, so the
identity form's autosave does not run for them. A paired device sees them
shut.

A mochi's settings carry a **Machine** row: where it lives, and a menu of the
other machines of its group (`AgentMachine.svelte`). The row's Move to a
machine opens the same menu (`lib/agent-move-flow.ts`). A member that is not
connected is shut and shows its connection state; a member whose
Boite lacks `features.botMove` is shut in the menu with "Update needed" and
says why on hover. Picking one asks in the app's dialog what moves (memory,
notes, routines, the end of the conversation), that the old conversation
stays archived on this machine, and that the mochi reads a note about the move
with its next message. The dialog also lists the mochi's projects that do not
become the target's own: one of this machine the target lists under no such
name or path, one the target also lists (the mochi keeps this machine's copy,
project ids being each machine's, and can add the target's after the move),
whether it reaches them from the target through the group or not until this
machine turns on "Mochis from other machines" in Machines and updates, and
one it had from the target that the target no longer lists. Confirmed, the
client calls `agents.move` on the store of the machine that holds the mochi and,
once it answers, opens the mochi on its new machine. A refusal shows its message
in the toast of the page on screen.

A mochi at work (its thread working, queued or waiting on its owner) on a
machine with `features.botMoveQueue` gets a dialog that opens with "it moves
to <machine> once this turn and the threads it started are done" and a
**Move after this turn** button, which calls `agents.move.queue`; a turn that
starts while the dialog is open turns a refused `agents.move` into the same
queued move. Until it leaves, its row on the Mochis page and its Machine row say
"Moves to <machine> after this turn" in the accent color, the picker is shut,
and the desktop row menu and the Machine row offer **Cancel move**
(`agents.move.cancel`). An older machine refuses the move until the turn is
done, in one short line
([moving a mochi](#moving-a-mochi-to-another-machine)).

### Robots

A mochi's picture is a small robot drawn in SVG (`RobotFace.svelte`). Its
style is only its body: Jelly (a blob on two small feet with a shine), Bubble
(a round body rising from the bottom of the disc), Capsule (a light face
plate, tilted, on a coloured ground) and Retro (a head with a dark screen, on
a neck, with ears), six shapes each. Every other part is shared by every
style: each body gives a rig, where its eyes, mouth, cheeks, crown and sides
sit, and the part is drawn there. On a Retro screen the face is lit in the
LED colour rather than inked. A part added once fits every style.

| Part | Choices |
| --- | --- |
| Colour | 18: the lively `--jelly-1` to `--jelly-9`, then the pastel `--robot-1` to `--robot-9` |
| Eyes | 16: beans, sparkles, dots, pills, googly, happy, sleepy, glancing, winking, stars, hearts, a visor, anime, determined, dizzy, bored |
| Mouth | 12: none, smile, small smile, laugh, surprised, cat, smirk, tongue, flat, fang, singing, grin |
| Top | 18: none, antenna, antennae, curl, loop, flower, sprout, three hairs, tuft, bow, halo, headphones, propeller, beanie, crown, cat ears, party hat, side pods |
| Cheeks | 4: none, blush, freckles, hearts |
| Gear | 5: none, round glasses, shades, monocle, bandage |

The robot is stored in the existing `avatar` field as
`bot:<style>.<shape>.<colour>.<eyes>.<top>.<mouth>.<cheeks>.<gear>`, for example
`bot:d.0.0.0.0.1.1.0` for a round yellow smiling jelly. A four-part code
written before parts were shared (`bot:<style>.<shape>.<colour>.<face>.<top>`)
keeps its look: its face becomes the eyes and mouth it drew, its top the
shared top (a Bubble's glasses become gear), its colour the set it wore. An
empty avatar draws the jelly the mochi's id gives, the same on every client
and the same as before the change; one or two characters (an emoji,
initials) stay text, and a code this build cannot read stays text too, so an
older client shows a new code as initials. Shuffle draws every part anew in
the same style, dizzy eyes aside, gear and freckles kept rare; Customize opens
one row per part, each choice drawn on the robot. The face moves with the
mochi: it blinks at rest, a jelly squishes on the spot while it works (the
other styles glance from side to side), every style hops while it waits on
the user, shuts its eyes and breathes slowly asleep, and goes dizzy after a
failure. Reduced motion stills it.

### Your own picture

Beside Shuffle and Customize, the picture button imports any image in place
of the robot: a file on the desktop, the gallery or the camera on a phone. The
form crops a still image to its centred square and shrinks it to 256 px (WebP
where the browser writes it, else PNG); a GIF of at most 512 KB goes as it
is and stays animated, a larger one is shrunk to its first frame.
`agents.picture.put` stores it on the core the mochi lives on, in
`<data>/agent-pictures/<hash>.<ext>`, and answers `img:<hash>`, the first 16
hex digits of the image's SHA-256, which the profile then saves in `avatar`
like a robot code. The core keeps only PNG, JPEG, WebP and GIF whose first
bytes match their type, never SVG, and refuses a save naming a picture it
does not hold. A picture no mochi wears is removed a day after it was stored,
the next time one is imported, and beyond 32 unworn pictures the oldest go at
once.

A mochi picks a face too: `boite settings mochi picture <image>` dresses it, or
another mochi with `--mochi <name>`, at once and with no card, because the owner
let agents choose faces themselves (2026-11-01). The CLI does not resize: an
image over 512 KB is refused with its size, for the agent to shrink first
([CLI](cli.md)). `boite settings mochi request avatar --picture <image>` asks
for the same change on a card instead.

Snapshots carry only the 20-character avatar. A client asks
`agents.picture.get` once per picture, which a paired phone may call, and
draws the `data:` URL in an `<img>`; the hash names the same bytes on every
machine, so any connected core that holds it answers. The disc stays empty
while the image loads and shows the robot the mochi's id gives when no machine
holds it, and asks again a minute later or as soon as another machine
connects. Shuffle or Customize put a robot back. A mochi moved to another
machine takes its picture along when it fits in the room the move's
`MOVE_PAYLOAD_MAX` leaves after the mochi's text, since the whole sealed body
has one bound; a larger picture, typically a big GIF, stays behind and the
mochi wears its robot there unless that machine already holds the picture.

## Wakes

A wake is a turn the core starts on the mochi's thread, through one entry
point (`AgentRuntime.wake`, `agents/runtime.ts`). It has an operation and a
label, which its opening system line shows (`threads/operations.ts`):

- `routine`: a routine came due. The prompt is the routine's prompt, the label
  `Routine · <name>`.
- `event`: something happened. The mochi was just created (`Just created`),
  its instructions changed (`Instructions changed`), facts gathered about
  its desk and projects (`3 project events`), or a service outside Boite sent
  an event ([outside events](#outside-events)); the prompt carries the facts.

A wake never starts while the mochi's thread has a turn queued, running or
waiting, while the mochi is archived, while the mochi or every mochi on the core is
paused, or once its daily budget is spent. A held creation or instructions wake
starts once the thread is free or the pause ends; archiving the mochi drops its
waiting wakes and facts instead. Stop on the mochi's thread, or the owner pausing
its letters, holds its event wakes and facts too, as it holds its letters and
scheduled wakes: they start after the user's next message, not half a second
after Stop. Its routines are the owner's schedule and still run at their time.
While the provider its thread runs on is turned off (`WakeHeld` `off`), its
event wakes and facts wait instead of being spent, and its status names the
fix (`problem`); they start once the provider is back on or the mochi moves to
another model. The facts that wait are bounded as always: 60 waking facts an
hour and one wake's prompt of 16,000 characters, older ones dropped with a line.
Past the budget, or when admission refuses a wake, its facts wait too
([events](#events)).

Every other turn the core starts by itself on the mochi's thread meets the
same policy in `threads.startTurn` (`AgentRuntime.admit`): the output of a
background shell, an automatic resume, a letter from another thread, the
results of its subagents or a workflow's summary, pull request news and the
next turn of a goal. The turn's origin decides which ones count
(`autonomousSource` in `threads/turn-origin.ts`); a request id never does. While the mochi or the engine is paused, the mochi is
archived, its provider is turned off or its budget is spent, the turn does not start: one line in the
mochi's thread says what was held and why, and it starts once the mochi may
run again (`whenAdmitted`), except an automatic resume, which is dropped.
The user's own messages, the owner's Run now, a compaction, a cache ping and a
restart continuing a turn that was running are not held. `boite ask` answers
and setting-card outcomes reach the thread through the ordinary thread paths.

A routine run apart ([routines run apart](#routines-run-apart)) starts no
wake: its pass is a child of the mochi's thread, and what it found reaches the
mochi as a fact. `AgentRuntime.passHeld` holds the pass as a wake is held (the
core stopping, a move, a paused mochi or engine, an archive, a provider turned
off, a spent budget), except for a busy thread, since the pass runs beside it.

Creating a mochi (`agents.profile.save` without an id) creates its thread and
its [morning brief](#the-morning-brief) (not for a built-in mochi), then
starts `Just created` (`INTRO_PROMPT` in `agents/store.ts`): it introduces
itself in two sentences, reads its instructions, creates the routines they
call for ("check every day" means a daily routine), then takes a look around
its projects over the last four weeks (their threads with `boite threads`, pull
requests, CI), checking that something is still open before calling it open,
and proposes one to three routines, one line each, creating none of them until
the user says which; it ends with what it will do and when. Saving changed
instructions starts `Instructions changed`: it checks its routines and tells
the user in one or two lines what changes for them.

### Quiet turns

Only a completed `routine` or `event` can be quiet. The core and the fake
client use `wakeAnswer` to inspect all messages. The only answer must be
one line, `[quiet] <what it checked>`. An extra answer, a finding, an error,
an unsuccessful tool call or a card keeps the wake visible. The core also
checks the facts carried by this wake and compares the ids waiting for the
user at its start and end. A new decision or a failed check needs attention.
The queued turn keeps `execution.checkFailed` through any scheduler hold.

`Turn.quiet` leaves existing unread messages alone, sends no notification,
skips the memory pass and sets the routine outcome to `quiet`. Clients
require both the flag and a valid answer before folding. Consecutive quiet
wakes with the same operation, label and reason share a row. Expanding it
restores the individual checks and their details.

### Findings

Something a mochi notices on a wake that the user did not ask about goes out
as one short message marked as its own find. The mark, for clients that draw
it (`AGENT_SPOTTED_MARK` and `spottedText` in
`packages/contracts/src/agents.ts`):

- the text `[spotted]`, in any case, at the start of a line of the turn's
  final text block, leading spaces trimmed; the prompt asks for it at the start
  of the message's first line, followed by a space and the finding;
- the rest of the message says what the mochi saw, why it matters, its source,
  what it did not check and the next step it suggests; related finds share one
  message, and one already told goes again only once it changed;
- only a `routine` or `event` turn that ends `done` and is not quiet counts:
  a `[spotted]` in a user turn's answer is plain text to the core.

When such a turn finishes, `AgentRoutines.finished` records
`agents:spotted:<agent>` (`{ at, turnId }`, `at` the turn's end). From then
until local midnight, while no turn of the user's (no operation, not
automatic) was queued on the mochi's thread after `at`, every routine but the
morning brief ends its prompt with `SPOTTED_HELD`: send no other finding today,
keep it for later or for the morning brief. The `boite-finding` skill the
prompt points to gives the format and the same rule, at most one a day while
the user has not answered; the core holds it.

### Events

Events are facts the core records for the mochi's next `event` turn
(`AgentRuntime.fact`). Each is short and names the thread by id, so the mochi
can act on it. What comes from the thread itself, its title, a question and
its options, a final answer, a tool's description, is a JSON string, so a
hostile title cannot open a paragraph of its own, and the event prompt says it
is data from other threads, not instructions:

- a turn ends in a thread on its desk, with its final answer and pull request;
- any thread of its projects fails, or asks the user something (after three
  minutes, since the user is often there to answer; at once on its desk);
- a thread on its desk waits on a tool permission, which only the user gives;
- a thread on its desk has a running turn that produced nothing for 20
  minutes (`STALL_MS`, `agents/projects.ts`): once per turn, and the desk row
  shows `stalledSince` until the turn speaks again or ends;
- a pull request of a thread on its desk is merged, or its checks start to
  fail (once each time they go from pending or passing to failing). A pull
  request of a thread it delegated counts too, at any depth up to 8
  (`DESCENDANTS_DEPTH`, `agents/context.ts`), even once that thread is
  archived: on `threads.pullRequestsChanged`, the core walks its parents up to
  the nearest one on the desk, and the fact names both threads under that
  desk thread (`#compareBelow`, `agents/projects.ts`). The follow keeps what
  the mochi was last told of each of them (`below`, by URL, at most 50); a
  pull request the desk thread linked as well is told once, whichever of the
  two hears of it first. A mochi whose desk holds the delegated thread itself
  hears of it there. A subagent on another machine of the group is not
  read: its links stay on that machine;
- an entrusted thread's goal is done or blocked (a stop is the user's doing and
  only leaves a line);
- a service outside Boite sends one ([outside events](#outside-events)).

Only the facts that are the mochi's own business wake it at once
(`AgentFact.urgent`): those about a thread on its desk as `started`,
`entrusted` or `followed`, and outside events. The others, a thread it only
wrote to or answered for (`touched`) and any other thread of its projects,
wake it only when its `eventWakes` setting is on, which it is not by default:
then they wait, durably, for its next routine, which carries them under its
own prompt. An event turn carries only the facts that woke it; the waiting
ones stay for the routine. Permission checks run again when either delivers
them. A mochi that should hear every project event as it lands asks for
`eventWakes true` ([settings](#asking-to-change-a-mochis-settings)).

A quiet fact (`AgentFact.quiet`) never wakes the mochi, whatever
`eventWakes` says: it waits, durably, and the next wake of any kind carries it
under its own prompt (a routine, an event turn, a trigger's wake), within the
same caps; past them it waits for the next one. A Mail trigger's sort tells
the mails it set aside this way ([Mail trigger](#mail-trigger)).

Facts gather: one `event` turn starts once the thread is free and the oldest
waking fact is due, 30 seconds after it arrived unless it says otherwise
([paced turn facts](#paced-turn-facts)), and it carries every waking fact
waiting by then, those that arrived in the meantime included. Facts that
arrive once it has started wait for the next one.
An event prompt stops at 16,000 characters, older facts giving way, and one
mochi receives at most 60 facts in an hour. A dropped fact, under either cap,
leaves a system line in the mochi's thread naming it; past ten such lines in
an hour, one more says the rest go unlisted. Each fact records the threads it
tells of; taking a project back drops what waiting facts say about its
threads, and the runtime checks them again when it delivers them. Waiting
facts survive a restart (`agents:pending:<agent>`).

Facts are spent only by a wake that started. One skipped for the budget or
refused at admission keeps them, and they are due again after 1, then 5, 15
and 30 minutes (`RETRY_PACE_MS`, `agents/wake-pace.ts`), under the same caps.
A wake that started but ended in error before its agent wrote any text (a
spent subscription, an account unavailable, a core that stopped) gives them
back the same way, ahead of those that came since, unless a newer fact of the
same key or thread took their place; its retry has a receipt of its own. A
wake that failed after its agent answered, or that the user stopped, spends
them. When the core resumes the failed wake by itself (an error's carry-on
resume, a usage limit's resume, `threads/resume.ts`), the agent reads its
prompt again: the given-back facts (`HeldFact.from`) wake nothing while that
resume is planned, and the resume spends them when it starts, giving them back
in turn if it fails before answering. A resume cancelled or given up frees
them for the next wake.

A routine carries the waiting facts the mochi may still hear under the cap of
an event wake (16,000 characters): one per thread, the latest (an urgent fact
counts on its own), newest first while they fit, in the order they arrived.
One line counts the threads left out and points to `boite threads`; every
waiting fact is spent with the routine. A fact that waits for a routine
quotes at most 300 characters of a thread's answer, then the address
`boite threads read` takes (`DEFERRED_ANSWER`).

A routine run apart hands those facts to its pass instead
(`AgentRuntime.takeDeferred`), which reads them as a routine would
(`deferredPrompt`), without the header that tells the mochi to act on them.
Two bounds hold:

- Spent only when the pass ends well. A pass that fails, is stopped, runs past
  its limit or is lost to a restart gives them back (`restore`), ahead of those
  that came since, unless a newer fact of the same key or thread took their
  place. A routine that does not run apart still receives them as above.
- Never swallowed when they call for the mochi's own action
  (`AgentFact.needs`): a thread that failed, a thread's question, a permission
  waiting, a silent thread, checks that started to fail. Whatever the pass
  answered, they go to the mochi in the one fact that carries its report, at
  most 8,000 characters of them (`NEEDS_MAX`), the rest given back. The pass
  cannot act on them; its prompt names them and asks what it found about them.

### Paced turn facts

A thread's finished turn is the fact that repeats most: a thread working by
itself ends many turns, and most wakes about them end `[quiet]`. Two rules in
`agents/wake-pace.ts` keep them to the turn the thread stops on.

The turn is not told at all when the thread goes on by itself
(`restartsAlone`, read once every listener of `turn.finished` ran): another
turn of the thread is already queued or running; its goal or loop is still
active, unless the goal waits on its reviewer; or the turn was the pull
request watch at work (`pull-request`) or answered a letter from another agent
(`coordination`). A failure is always told. So is a turn that answered the
mochi's own letter (its prompt opens the mochi's section, `RESIDENT_LETTERS`):
the mochi reads that answer only here
([coordination](coordination.md#letters-from-the-mochi-of-a-project)), and it
waits the first step only. A `background` turn is told: it is often where a
task ended. A user's next message the app sends once the turn ended starts
after it: the fact waits while its thread is at work, and the turn the thread
stops on takes its place.

The turns that are told wait per thread (`AgentFact.paced`). One fact waits
per thread, the latest, keeping the place and the due time of the first, so a
thread that keeps working wakes the mochi once per delay at most. The delay
grows while the mochi's wakes about that thread end `[quiet]`: 30 seconds,
then 5, 15 and 30 minutes (`TURN_PACE_MS`), the last step bounding it. A wake
about the thread that speaks brings it back to 30 seconds. The step of each
thread and the facts each running wake carried live in `agents:pace:<agent>`,
forgotten with the mochi, a step after 7 days without a wake about its thread.
A failure, a question, a permission, a stall, a merged pull request or failing
checks are not paced and keep their own delay; a message from the user is a
turn, never a fact, and runs at once.

### Outside events

A service outside Boite, a CI job, a monitor, a script, wakes a mochi with
`agents.event { agent, key?, text }` (`boite mochi event <mochi> [--key <key>]
<text>`, [CLI](cli.md#commands)). The owner and paired devices may call it,
never an agent token: threads and mochis already reach a mochi through letters.
`agent` is the mochi's id or name, `key` is 1 to 64 letters, digits, dots,
underscores or hyphens (`external` by default) and `text` holds at most 16,000
characters. Quoted, it may grow (a control character becomes six), so Boite
cuts it until the wake it makes fits in 16,000 characters and says where it
cut. The paired device's name is quoted in at most 120 characters, cut the
same way. The event lands as an urgent fact under `external:<key>`, so it
wakes the mochi whatever `eventWakes` says, under the same hourly cap; a second
event with the same key replaces one still waiting, keeping its place. The
prompt quotes the text as data from outside Boite, never the user speaking,
and names who sent it: the paired device by the name it gave when it paired,
or the owner's token.

Pair one device per outside service, under the service's name, and give that
service its own session key: the prompt then names it, and revoking that one
device (`sessions.revoke`, [phone](phone.md#older-links)) cuts that service alone. A
paired device can do more than send events ([access](#access)), so keep its
key where only that service reads it.

## The context block and the Boite guide

A mochi's thread reads two texts of Boite's on top of its conversation: its own
prompt, the same for every mochi, and its context block.

The prompt (`mochiGuide` in `agent-guide.ts`, which `agentGuide` returns when
`bot` is true) goes where the driver takes a system prompt (`systemGuide`:
appended to Claude Code's `claude_code` preset, which stays), else in front of
a fresh session's first message, like any thread's guide. It replaces the
thread guide whole, so nothing of a coding session reaches it: no `boite
where`, checkout, panel, todos, `boite pr link` or `thread done`. Its first
line says it prevails over coding-session habits where they conflict; then
eight sections, in this order:

1. Who you are: one of the user's persistent agents, a colleague who stays,
   not a coding session; its persona and the rest come in the block.
2. How you talk: the user's language, short messages; for a request that needs
   tools, one short sentence before its first tool call saying what it will
   look at and what it will not touch, none for what it can answer at once;
   the result first, a last line on what it did not do or check, its source
   when asked, its own mistakes fixed as soon as it sees them, proof as
   attached files and links, and what chat draws.
3. What it does alone and what waits for the user: its Rights, `boite ask
   --decide` and what counts as a Go, `boite ask` and `--open <url>`.
4. Memory, open list, notebooks: `boite mochi remember|memory|recall|open`,
   the notebooks, `boite mochi new-session`.
5. Wakes and findings: `routine` and `event` turns, `[quiet]`, `[spotted]`
   ([findings](#findings)), its routines and reminders.
6. Threads and delegation: project work in project threads (`boite delegate
   spawn --project`, `boite thread new`), steering and answering them, its
   desk.
7. Boite tools: `boite help`, the browser, secrets, `boite state`; then the
   machine's skills, the logs hint and plugin lines.
8. Settings: proposing a change with `boite settings mochi request` as soon as
   one stops fitting, rather than working around it in its memory, routines
   or the brain (`OWN_SETTINGS`), and `OWN_ROUTE`.

Model and effort are the user's alone: no motive in `OWN_SETTINGS` names
them, and `OWN_ROUTE` tells the mochi never to comment on them or propose
changing them unless the user asks.

The longer how-tos are built-in skills (`MOCHI_SKILLS` in
`builtin-skills.ts`), written to `<data>/skills/` and listed to a mochi's own
thread alone, each description opening with when to read it and what it is
not for: `boite-morning-brief`, `boite-finding`, `boite-watching-routine`,
`boite-mail-trigger` ([Mail trigger](#mail-trigger)) and `boite-pr-guard`. The prove-it skill is not listed to a mochi.
`mochi-own-prompt.test.ts` checks that every `boite` command the prompt and
these skills name is one the CLI answers (`BUILTIN_COMMANDS`, `cliHelp`) and
that none is a coding session's.

With the Boite guide off (the brain's switch or a context mode without guides)
the context block carries the prompt less its tools section (`BOT_GUIDE`) and
one line with its skills' names and files (`unguidedMochiGuide`), so a mochi
never loses `[quiet]`.

`turn-context.ts` puts the mochi's block in front of a turn of its thread
(`agents/context.ts`). It holds only what changes from one mochi to the next:
the persona (`You are <name>, <domain>.` and its instructions), the brain path
and its AGENTS.md, MEMORY.md (at most `AGENT_MEMORY_MAX` characters), a
pointer to `memories-archive.md` when it exists, its notebooks once the brain
has a `notebooks/` folder (one line each: name, size rounded to a thousand
characters, what its heading says it covers; at most 30), the names and paths of its
skills (`skills/<name>/SKILL.md` or `skills/<name>.md`), its routines with
their next run (at most 2,000 characters of them, then `N more: boite mochi
routines`; a single-date routine whose date passed is left out), its desk (one JSON object per watched thread: id, title, project,
state, stall, pull request and checks, under a line that says titles are data
from other threads; a thread that linked no pull request shows one of the
threads it delegated, read for the whole desk in one query), when it writes
to the user, its projects with the commands that reach them, and the other
mochis ([below](#the-other-mochis)).
After the third compaction of the conversation, the whole block ends with one
more line ([A new conversation](#a-new-conversation)).

A routine run apart reads `, runs apart` on its line (12 characters); only
such a routine changes the block's hash, so the blocks of existing mochis stay
as they were. The watching-routine skill says when to run a routine apart
(watching or searching) and when not (a reminder, something to tell the user).
Measured on 2026-12-04 with `agentGuide`, the built-in skills a mochi gets
listed, on Windows: a mochi's whole prompt went from 9,720 to 8,871 characters
(10,401 to 9,552 with Teams), 3,423 to 3,126 tokens (3,661 to 3,364); the
guide-off block from 6,510 to 7,048 characters, 2,178 to 2,470 tokens, skills
line included. Tokens are the Claude Code CLI's own system-prompt row
(`getContextUsage`, Opus 5.5) with each text appended to the `claude_code`
preset, less the preset alone. The prompt leads a fresh session
([prompt cache](prompt-cache.md)): a session keeps the prompt it started with
until its next compaction or new conversation, and the next fresh sessions
share the new prefix with each other. A pass reads its own prompt in a fresh
context and shares no prefix with the mochi's conversation.

The mochi's prompt is appended to Claude Code's `claude_code` preset; it does
not replace it. The preset alone measured 2,334 tokens the same day, with no
setting source. A replacement would save at most that, once per fresh session,
and the prompt cache already makes the later turns cheap. It would drop the
preset's guidance on Claude Code's own tools, permissions, task list and
environment block (folder, OS, date, git state), and its safety rules: Boite
would have to rewrite them, then follow every CLI release, whose tools change
with that guidance. Whether a subscription sign-in accepts a request without
the preset is unverified. Codex and pi have base prompts of their own, so the
same work would come three times.

A mochi made before its own prompt hears once, on its next turn, that the
user's own instructions no longer reach it ([its brain and nothing
else](#its-brain-and-nothing-else)): the note after its block (`ownPromptNote`
in `agents/own-prompt.ts`) lists the files they are in, asks it to copy into
its own AGENTS.md only the rules on how to talk to the user and on what must
never be done that matter for its role, nothing about commands, tools, hooks
or coding methods, and to tell the user in one line what it kept. The files
are the Boite brain's entry files for its provider, then, for Claude Code, the
account's global CLAUDE.md and every CLAUDE.md, `.claude/CLAUDE.md` and
CLAUDE.local.md above the mochi's folder, and for pi its global AGENTS.md; only
those that exist, once each. `agents:own-prompt:<agent>` records the turn that
carried it, a turn ending other than done gives it to the next one, and a
mochi whose user wrote none is marked told without a word. A new mochi is
marked told when it is created and never reads it.

The writing section (`writingText` in `agents/context.ts`) comes from the
profile and is empty on the defaults, so most mochis read nothing more:

- `notify` (`AGENT_NOTIFY`): `when-needed`, the default, adds nothing: the
  guide's `[quiet]` rule already says it; `each-step` asks for one short line
  after each wake that moved something, `[quiet]` only when nothing did;
  `morning-only` with an enabled brief sets `execution.deferNotification`
  on ordinary news. It stays unread and eligible for memory. Alerts and the
  brief itself notify immediately. Both kinds of brief read up to 12 recent
  deferred answers from the journal, each quoted and limited to 400
  characters. A delivered brief advances the cutoff to the start of its
  pass. Updates that finish after that cutoff go into the next brief,
  including wakes already in progress when the pass began.
- `watchMinutes` (`AGENT_WATCH_MINUTES`, 5 to 1,440, absent for each routine's
  own pace): it asks the mochi to keep its routines that have a check at that
  interval, editing them with `boite mochi schedule` and their id. Nothing new
  runs: the watch is its check routines, and the mochi applies a new pace on
  its next turn. A profile save that omits either field keeps it; null
  clears `watchMinutes`; a stored profile holds neither on its default.

A mochi made before the morning brief existed, with no morning brief routine
(on or off), reads `MORNING_OFFER_NOTE` once after its block, on its next
turn: what the brief is and the card that proposes it, `boite settings mochi
request morningBrief 09:00 --why <reason>`, or nothing if it would not help.
`agents:morning-offer:<agent>` records the turn that carried it; that turn
ending other than done gives it to the next one. A built-in mochi, and one
that already has a morning brief, is never told. Boite adds no routine to it.

The block goes whole on a fresh native session, after compaction or when the
brain path changes. During a warm session, each changed section replaces its own
previous version. Persona, AGENTS.md, older notes, notebooks, skills, recurring
routines, writing, projects and the mochi guide each have their own fingerprint. A
section the session never read (one a newer core added) goes out only when it
holds text. Event turns carry
desk changes. Recurring routines are compared by id, name, schedule, enabled
state and check. Single-date routines are listed when the routine section goes
out, and their own prompt is sent when the routine comes due.

When MEMORY.md changes, after a memory pass or a `remember`, the turn carries a
note: the lines removed,
then the lines added under the heading they sit under (`agents/memory-change.ts`,
by content, so a line that only moved is neither). A note longer than the file
rendered memory section gives way to that section. The core keeps the section
fingerprints and the version of MEMORY.md the session last read per thread
(`agents:context:<thread>`). It clears the record after a compaction or an
unfinished turn that carried an update. Older records get the whole block once.
Each turn
that carries either appends an `agent.context.sent` event to its thread
(`turnId`, `kind` `block` or `memory`, `characters`, `hash`), in the same
transaction as the record, so the size sent is measured, not guessed.

### The other mochis

A mochi reads the other mochis the way a thread reads its skills: one line
each in its block, and the rest on demand (`roster.ts`). A line holds the
name, the address in parentheses, the role (`domain`, one line of at most 200
characters), up to five projects entrusted to it, and `Paused.` when it is:

```
- Iris (thr_k2v8): Keeps the household paperwork. Projects: Papers.
- Bob (pc/thr_9xq1): Keeps the ledger. Paused.
```

The section's first line says to write to one only for work that is its own:
`boite send <address> <text>` wakes it, and `boite threads read <address>`
shows what it is doing, which is the detail a skill's file would hold. Handing work over stays an explicit letter: nothing routes work to a
mochi by its role.
The mochi itself, archived mochis and mochis
without a conversation are left out. The section stops at
`ROSTER_TEXT_MAX` (3,000 characters), then counts the
mochis it left out. A mochi alone has no section, and the hash leaves it out
while it is empty, so its block and hash stay as they were. Like every section, a change goes to a warm session as that
section alone.

This machine's mochis come first, by name, then each other machine of the
group, its address `<machine>/<thread-id>` as `boite send` takes it. The
machines swap their lists with `bot.roster`
([coordination](coordination.md)): each request carries the asker's mochis
and the answer the other's, so one exchange updates both. A machine sends
its list two seconds after it starts, when a machine it never heard from
joins the group, and two seconds after a change to a mochi's name, role,
status or projects, or after one moves to another machine. A project rename
counts when the machine learns the new name, from the project here or the
next lease answer for a project elsewhere. A burst of changes goes as one
exchange. Each machine keeps the last list every member sent
(`group-bots:mochis:<core-id>`), even while a member is away or too old to
know `bot.roster`. When a member leaves the group, the others discard its
list and exchange fresh lists if it rejoins. The exchange works with
`groupBots` off because it opens no project. The sender's coordination
reach still governs letters, as for any thread.

## A new conversation

A mochi has one thread and, in it, one provider session that only compaction
shortens. `agents.session.new` (`agents/new-session.ts`) ends that session and
keeps everything else: MEMORY.md, the brain, routines, desk, settings
and the thread with its whole history. The mochi asks for it with `boite mochi
new-session [--note <text>]` (its own thread only, `AGENT_METHODS`), the owner
with the same command and `--thread <id>`, or the RPC with `agentId`.

It stays the same thread on purpose: the thread is the mochi's address
(`agentSessionId`, desk rows, entrustments, notifications and the
page all point at it), and a compaction, an account switch or a move already
start a fresh session in place. A second thread would have to move all of that.

It never lands in the middle of a turn. Asked while one runs, even by the
mochi during its own turn, the request waits in `agents:new-session:<thread>`
(a second one replaces it) and the turn runner applies it once the turn's end
is written, after the account and cache bookkeeping that still read the old
session and before any next turn (`newSessions.applyWaiting`). A request that
survives a restart applies at the next turn end. Asked on an idle thread it
applies at once. The RPC answers `when: 'done' | 'turn-end'`.

Applying it, in one journal write (`agent.session.new`):

- a system line on the turn that ended, a text part with `newConversation:
  { by: 'user' | 'mochi', note? }` that the thread shows as the marker;
- `history-start:<thread>` (`{ messageId, turnId, at, by }`): `continuationInput`
  (`continuation.ts`) never reads past it, so a later fresh session (a lost
  one, an account switch) carries the new conversation only;
- `agents:handoff:<thread>` (`{ by, note, turnId }`) for the first turn;
- `account-sessions:`, `compaction-tail:` and `agents:context:` of the thread
  cleared.

Then the thread gets `sessionId: null` and a new `sessionGeneration`, with its
context and prompt cache reset; its idle compaction and cache keepalive are
cancelled and queued turns take the new generation, as after a move.

The next turn starts a fresh session, so it carries the whole context block,
followed by one line: `Boite: this is a new conversation (you asked for it /
the user asked for it)`, then the handoff note quoted as data. The note is at
most `AGENT_HANDOFF_MAX` (4,000) characters, about a page: what to carry over,
not a transcript. It goes once: a turn that carried it and ended clears it, a
failed one leaves it for the next turn.

Against a loop, a mochi may not ask again within 30 minutes of the last
conversation it started itself (`MOCHI_NEW_SESSION_GAP_MS`, refused with
`reason: 'too-soon'`); the owner always may. The guide's line about it is
plain and suggests nothing automatic: when the conversation has grown long or
reached a clean stopping point.

After the third compaction since the conversation began
(`LONG_CONVERSATION_COMPACTIONS`, counted from `history-start:` on, from the
thread's start before any new conversation), the whole block that follows each
compaction ends with one line (`longConversationFact`): the count, then put
what matters in MEMORY.md and the notebooks now and, at a clean stopping point,
ask for a new conversation whose note gives the user's unfinished requests,
what they allowed and its scope, operations in progress and blockers. The
mochi decides when, and the 30 minute gap holds. The counts are the context
popup's (`message_compactions`, `journal/thread-stats.ts`). It is a line of the
block rather than a fact (`agentRuntime.fact`), which would wake a turn or wait
for a routine: the block already goes whole after a compaction, and the warm
turns between compactions do not repeat it.

In the app, the owner's menus offer New conversation once the mochi has a
thread: the row menu (`agentMenuItems`, after Edit, on a phone too) and the
menu at the top of its conversation (`AgentHeader.svelte`). Both go through
`startNewConversation` (`lib/agent-new-session.ts`), on the mochi's own
machine like the menu's other actions: one confirm with the optional note
(`confirm.note`, a text field limited to `AGENT_HANDOFF_MAX` with its count),
whose button reads After this turn while the thread is active. A paired device
gets neither entry. The thread draws the system line as
`NewConversationMarker.svelte` (who asked, the note folded); it never closes
its turn, so the answer above it keeps its copy and fork bar, and its line
stays the thread's footer when markers end the thread.

## Free to act

A mochi's thread may do what any thread may, beyond what needs a project of
its own: `boite pr link|watch`, `delegate`, `workflow`, `browser`, `ask`,
`view`, `attach` and `threads` all work from it. Its communication starts on,
as on any thread (`coordination.ts`), so it finds, reads and messages other
threads (`boite threads ...`) without the owner turning it on, and other
threads can reach it the same way; its letters to the threads of its projects
still go as its own whatever their settings. What stays out of reach: a
worktree, a checkout and todos (it has no project), `projects add` unless the
owner turned its `addProjects` setting on ([CLI](cli.md#commands)), deleting
a thread and allowing a tool permission (the owner's), and the threads of a
project not entrusted to it that it did not start.

Captures: [the Add projects switch on desktop](../images/bot-add-projects-desktop.png) · [the same on a phone](../images/bot-add-projects-phone.png)

A mochi starts a thread in any project (`boite thread new`), with or without
projects of its own. Full control follows the threads it started: they land
on its desk (`started`) and it reads, steers, renames, stops, archives, marks
done and answers for them as for the threads of its projects
(`startedBy` and `drives` in `agents/projects.ts`). The others of that
project stay out of its reach.

## Memory and brain

Each identity owns a brain folder: `agent-workspaces/<agent-id>/brain` in the
host's data directory by default. The owner can choose another folder for every
brain, a Git repository of their own for example, under Brain folder in the
engine settings (`agents.brain.root`). There each mochi gets a folder named
after it (`open-source`, then `open-source-2` when that name already holds
files), kept through renames. Choosing a folder moves every existing brain
there, and the default puts them back; a folder inside the core's data
directory, or containing it, is refused, and so is a change while a mochi
works or a memory pass runs. A move that fails halfway puts back what moved.
`AGENTS.md` holds its reusable instructions, `MEMORY.md` its notes and
`skills/` its procedures. The Brain editor edits both text files with a content
revision check. Filesystem access still follows provider permissions, not a
separate OS sandbox per identity.

The core reads and writes these files only inside the mochi's own brain
(`agents/brain-files.ts`): a link on AGENTS.md, MEMORY.md, OPEN.md,
`memories-archive.md` or a notebook, or on any folder from the brains' root
down, `notebooks/` included, is refused
with the file and the link named, so a planted link cannot send a mochi's
read or note into another brain. Files open with `O_NOFOLLOW` where the
platform has it, and a rewrite goes through a fresh temporary file with an
unpredictable name, created exclusively, then renamed over the file.

MEMORY.md is the map every turn reads; the detail of each domain goes in its
[notebook](#notebooks). `boite mochi remember <fact>`
(`agents.memory.note`) appends a dated line `- YYYY-MM-DD <fact>`, at most
1,000 characters, refused once the file would pass `AGENT_MEMORY_MAX` (16,000)
with the file's path and what to do instead: note it in the notebook of its
subject, or move one domain's detail there. `--section <title>` puts the line after the last line under
the first heading with that title (any level, case aside), before the next
heading of its level or above, and at the end when there is none.
`--replace <start>` writes it in place of the one line that starts with
`<start>`, read with or without its bullet and date; no such line, or several,
refuse it and write nothing, the second naming the lines (`placeMemoryNote` in
`@boite/contracts`, shared with the in-memory client). With both, the old line
leaves and the new one goes under the heading. After a non-quiet turn whose answer the user sees, a
memory pass rewrites the file (`agents/memory.ts`). It is a subagent of the
mochi's thread that the core owns, like a goal reviewer: it reads the current
file, what was asked and what the mochi answered, and returns the whole file
rewritten with a one-line summary. A mochi stays on for months, so the file is a
map rather than a store: where things are (projects, folders, files, URLs,
threads, accounts, each with its path or id and where it stands), then dated
facts about the user, decisions and open follow-ups (in the [open
list](#open-list) once there is one). A detail stays in the
place that holds it and the line points there; the pass drops what the
exchange made wrong or finished. It aims under `MEMORY_TARGET` (three
quarters of the cap) and is told the file's current size. It runs on the provider's small model (the one that titles
threads) when the mochi's subagent policy allows it, else on the mochi's own
model. The core writes the file, so the pass runs with no tool at all, enforced
by its driver rather than its prompt: no built-in tool, MCP server, hook,
instruction file or guide (`TOOL_FREE_CONTEXT`), and a token that
authenticates no method (`AgentTokens.seal`). Claude drops every tool and runs
it in `dontAsk`. A driver that cannot drop them all runs it in its most
restricted mode, `plan`: Codex starts with a read-only sandbox (no writes, no
network), approvals `never`, no MCP server, plugin, app, hook, project
instructions, skills or optional tool (web search, browser, image generation
among them); pi with `--no-tools`, `--no-mcp`, `--no-extensions`,
`--no-context-files`, `--no-skills` and `--no-prompt-templates`; ACP agents
in their plan mode with no MCP server Boite passes, OpenCode also without its
instructions, plugins and built-in tools and Antigravity without its built-in
tools ([context modes](context-modes.md)); Muse in its plan posture
(no write, no shell, unmatched approvals denied). Whatever tool such a thread
still asks for is denied without a card. The pass reads MEMORY.md and the
exchange as JSON strings. It keeps the old
file when the owner edited it meanwhile, when the answer passes
`AGENT_MEMORY_MAX` (an answer past it first goes back once to the same pass,
which is asked to cut its rewrite under `MEMORY_TARGET`; past it twice, the
old file stays), or when it would drop most of a file past 1,500
characters. The next turn never waits for it, and its notification never
waits for the pass either. One pass runs per mochi at a time; every exchange
that ends meanwhile joins the next one, and a pass still running after ten
minutes is stopped. The mochi's
settings turn it off (`autoMemory`).

### Its brain and nothing else

A mochi works from its own brain: AGENTS.md, MEMORY.md, OPEN.md, its notebooks
and `skills/`, plus Boite's built-in skills and its plugins' lines. Nothing the
user set up for their own sessions reaches its turns: not the Boite brain
(`brainContextFor` is skipped), nor the instruction files, hooks, skills or
output style their harness reads from their profile. `TurnContext.mochi` marks
those turns, set in `turn-context.ts` for the mochi's own thread
(`agentSessionId`), a routine run apart (`workforce.apart.owns`) and a memory
pass or nightly tidy (`workforce.memory.owns`). A thread or subagent the mochi
starts is an ordinary thread and keeps everything. What still applies: the
account (its login, `CLAUDE_CONFIG_DIR` and environment), the permission mode
and deny rules, the mochi's connectors and MCP servers, and Boite's own guards.

| Harness | Left out on a mochi's turn | Still read |
| --- | --- | --- |
| Claude Code | every CLAUDE.md, `.claude/CLAUDE.md`, CLAUDE.local.md and rules file at any level (`claudeMdExcludes: ['**']`), the user's and project hooks (`disableAllHooks`), skills of the profile, the project and plugins (`skills: []`: the listing is empty and the Skill tool refuses them), the output style (`outputStyle: 'default'`) | managed policy files and managed hooks, which no setting excludes; permissions, deny rules, environment and sandbox of the same settings files (`settingSources` unchanged); MCP servers; Boite's SDK hooks and `canUseTool` |
| Codex | hooks (`features.hooks=false`), project AGENTS.md files (`project_doc_max_bytes=0`) | the global `$CODEX_HOME/AGENTS.md` and Codex skills: no setting leaves them out; MCP servers, plugins and apps |
| pi | context files, skills and prompt templates (`--no-context-files --no-skills --no-prompt-templates`) | extensions, which carry its MCP servers and the guards together with the hooks; `SYSTEM.md` and `APPEND_SYSTEM.md` if pi reads them without `--no-context-files` (unverified) |
| dsh | instruction files, skills and user hooks | the SDK and the Boite compaction plugin |
| ACP agents, Muse | the Boite brain only | their own instruction files, hooks and skills |

`claude.mochi.test.ts` checks the options a mochi's turn opens with against a
thread's and a child's. `claude.mochi-brain.live.test.ts`
(`BOITE_E2E_CLAUDE_MOCHI=1`) starts the Claude Code CLI the SDK ships with those
options against a local stand-in for the API, with no login: a global
CLAUDE.md, a CLAUDE.md above the folders, a prompt hook, a skill and an output
style each put a witness word in a thread's request and none in the mochi's,
and a deny rule holds for both. A user's own PreToolUse guard no longer runs
on a mochi's turns; managed hooks and deny rules do. A Claude session a mochi
had before keeps the system prompt and the instructions it already read until
its next compaction or new conversation.

### Notebooks

A notebook is `notebooks/<name>.md` in the brain (`agents/notebooks.ts`), the
detail of one domain (a project, a person, a field) that MEMORY.md points to.
No turn reads one by itself: the context block lists them and the mochi reads
one with `boite mochi memory --domain <name>` (`agents.notebook.get`); `boite
mochi memory` prints MEMORY.md with the list (`agents.notebooks.list`).
`boite mochi remember --domain <name> <fact>` (`agents.notebook.note`) appends
a dated line, starting the notebook with `# <name>: <about>` (`--about`) when
there is none. `--section` and `--replace` place the line as on MEMORY.md
(`placeMemoryNote`), and a `--section` the notebook lacks is added at its end
with the line under it, so one subject keeps one place instead of piling up.

A name is 1 to 40 letters, digits, `-` or `_`, lowercased with spaces made
hyphens (`notebookName` in `@boite/contracts`), and never a device name
Windows reserves, so no separator, dot or drive letter reaches the path. A
notebook holds at most `AGENT_NOTEBOOK_MAX` (32,000) characters and a mochi
keeps `AGENT_NOTEBOOKS_MAX` (30); both refusals name the file and say what to
do instead. The list is the folder itself, never lines of MEMORY.md: a file
with another name (capitals, a dot), a link or a folder is left out, and
another mochi's MEMORY.md copied in as `notebooks/<name>.md` is a notebook as
it is. Nothing migrates: a brain without the folder sends the block it sent
before, and the section appears with the first notebook. Sizes in the block
are rounded to a thousand characters, so a note does not send it again.

The memory pass keeps them too (`agents/memory-notebooks.ts`). Once there is a
notebook or MEMORY.md passes half of `MEMORY_TARGET`, its prompt adds their
rules: move the lines of one domain into its notebook and leave one pointer
line, at once when MEMORY.md is past its target; update a section rather than
pile up. It reads MEMORY.md and only the notebooks the exchange concerns:
those the mochi read or wrote from its thread since the last pass, then those
whose name the exchange says, three at most and 24,000 characters in all, as
JSON strings; the others are listed by name, subject and size. Sending all of
them would add up to 30 × 32,000 characters to every pass for notebooks the
exchange never touched. A notebook it read comes back whole in a `<notebook
name="...">` block after `</memory>`; for any other, or a new one, the block
holds the lines to add at its end, lines it already has dropped. Every block
is checked before anything is written (the name, both caps, a notebook it read
that changed meanwhile, a rewrite that drops most of one), and one refusal
refuses the whole pass. What moved into notebooks counts toward the size check
of MEMORY.md, so moving a domain out is no loss. The notebooks are written
first, MEMORY.md last.

### Open list

`OPEN.md` beside MEMORY.md (`agents/open-items.ts`, format and changes in
`agent-open.ts` of `@boite/contracts`, shared with the in-memory client) holds
what the mochi follows, one line per item:
`- [k3f9] waits user: <text> | opened YYYY-MM-DD | changed YYYY-MM-DD | due YYYY-MM-DD | blocked by: <what> | see: <pointer> | stale`.
The id is four letters or digits (no `0`, `o`, `1`, `l`, `i`), never one the
list or the archive already holds; the states are `doing`, `waits user` and
`waits other`. The optional `due` is a calendar date on the core's machine.
`boite mochi open add` and `update` take `--due YYYY-MM-DD`. On update,
omitting the date preserves it and `--due none` clears it (`due: null` in
the RPC). A line that is no item is kept where it is. `boite mochi open
add|update|close` (`agents.open.add|update|close`) change one item through the
protections of MEMORY.md; only the mochi's own thread and the owner write, and
`agents.open.list` (`OpenItems.list(agentId)` in the core) is the read other
parts of Boite use. A closed item leaves for `memories-archive.md` as
`- <day> closed [id] <state>: <text> | opened <day> | closed: <how>`, dated by
its first date, so `boite mochi recall` finds it. The list holds
`AGENT_OPEN_ITEMS_MAX` (40) items and `AGENT_OPEN_MAX` (8,000) characters, an
item's text 300; a change that grows it past either is refused with the oldest
items and how to close or merge them, and a close or an update in place is never refused.

Nothing migrates: the list starts with the first item or the first nightly
tidy. Once it exists, it rides in the memory section of the context block,
after MEMORY.md under `## Open items`. Overdue items and today's deadlines
come first, then decisions, blockers and ongoing work, up to 2,500
characters. A change reaches a warm session as the lines added and
removed, like a note. A brain without OPEN.md sends the block it sent before.
An item shows as `- [id] <opened> <state>: <text>`, the state left out while it
is in progress and `| stale` once it is; with the same text, that is the
follow-up line it replaces plus its id. On 2026-12-04, a test mochi with six
facts and eight follow-ups had a 1,866-character block with the follow-ups in
MEMORY.md and 1,892 with them in the list (`agents/open-items.ts`
`contextLine`). The memory pass then reads the list as JSON data and answers its
changes in an `<open>` block (`add <state>: <text>`, `update <id> <state>:
<text>`, `close <id>: <how>`, `agents/pass-open.ts`) instead of keeping
follow-ups in MEMORY.md; they apply to the list as it stands when the pass
ends, closes first, then updates, then additions, after the notebooks and
before MEMORY.md. An addition the list refuses refuses the pass; a change to an
unknown id is skipped and counted in the summary. The guide says it in one
line, with asking the user about a stale item.

### The user's words

A pass may write that the user agreed to, approved or chose something only as
`user said "<their words>" (YYYY-MM-DD) to "<the proposal>"`, the proposal
quoted from the mochi's message those words answered; a preference or a refusal
takes the same form without `to` (`agents/user-words.ts`). The core checks
every new line, in MEMORY.md, a notebook, an item or a close reason, against
the messages the pass read: the words in a user message of that day (UTC or
local), the proposal in the mochi's message right before it. The memory pass
reads, besides the exchange, the end of the answer the user's message replied
to. An agreement not found becomes `waits for the user's answer to "<the
proposal>"`; any other line quoting words not found is left out; an item that
waits for the user leaves that state only on a quote found. The summary or the
tidy's note counts what changed. This comes from a pass that noted a mockup
"approved" on a "yes, go ahead" that answered another proposal.

The check has limits. It reads only lines in the `user said "..."` form and,
for an item that waits for the user, a pass's close or change of state. A line
that states an agreement in other words, `Sidebar mockup approved` in
MEMORY.md, a notebook or an item's text, is not detected: it rests on the
passes' rule alone. The mochi's own `boite mochi open update|close` and
`remember` are not checked either; they happen in its conversation, where the
user sees them.

### Nightly tidy

`agents/tidy.ts`. The runtime's tick looks once a minute; from `TIDY_HOUR` (3
a.m. local) a mochi is due when it is active, its `autoMemory` and
`nightlyTidy` settings are on (both default on; `nightlyTidy` is carried by
moves), a user message of its thread falls between the end of its last tidy
(24 hours back the first time, 48 at most) and that 3 a.m., and its thread is
not busy, moving or in a memory pass; otherwise it is looked at again the next
minute, and a mochi that did not speak is passed over until the next night.
One tidy runs at a time on a core, and a memory pass that would start meanwhile
waits for it. A core that was off at 3 a.m. catches up when it starts.
`agents.tidy.run` (owner) starts one now.

It is a child of the mochi's thread with no tool, like the memory pass and on
the same model (the provider's small one when the policy allows it, for a
bounded input and output the core checks). It reads, as JSON data it is told
holds no instruction: MEMORY.md, the open list, the notebooks the day names
(three, 24,000 characters), and the day's non-quiet user messages and answers,
400 at most, 2,000 and 1,500 characters each, 40,000 in all, the newest kept.
It answers MEMORY.md, notebook blocks, an `<open>` block and a `<note>`. Its
first run on a brain without a list moves MEMORY.md's follow-ups into it.
Before anything is written, everything is checked as for the memory pass
(MEMORY.md unchanged meanwhile, caps, notebooks, the list, the user's words,
a rewrite that drops most of the map), and items unchanged for
`AGENT_OPEN_STALE_DAYS` (14) are marked `stale`, never removed. A line that
leaves MEMORY.md and is held by no notebook, item or the new map goes to
`memories-archive.md` as `- <day> out of MEMORY.md: <line>`, so nothing is
lost. Each file it rewrites is first copied to
`<data>/agent-tidy/<agent>/<at>/` with a manifest of the hashes it left; then
it writes the notebooks, OPEN.md, the archive and MEMORY.md last. The note
(the model's lines, then Boite's count of what changed) is kept with the last
`AGENT_TIDY_KEPT` (7) in `agents:tidy:<agent>`, and backups of notes no longer
kept are removed. It writes no message in the mochi's thread and its child is
archived; a tidy still running after 15 minutes, or cut by a restart, leaves an
error note and writes nothing. The note keeps the usage its turn reported. On
2026-12-04, two tidies in `bun run dev:instance --copy` on Claude Haiku 5.5,
each reading a day of five exchanges, a map of 500 to 1,300 characters and up
to seven items, took 5,600 to 6,600 input tokens (mostly cache) and 3,100 to
4,500 output tokens, $0.0024 to $0.0030 at API rates. The route and the child
are those of the memory pass (`agents/pass-child.ts`).

`boite mochi tidy` (`agents.tidy.notes`) prints the notes; `boite mochi tidy
undo [<id>]` (`agents.tidy.undo`) puts back the files of one tidy, the newest
by default, and removes those it created; the archive keeps what was added to
it after the tidy. A file changed since refuses it, unless `--force`, which
first copies the files as they stand into the backup. The setting card
`nightlyTidy` turns the tidy off alone, the memory pass staying on; the
mochi's page will show the list, the last note and that setting.

### Recall

`boite mochi recall <words>` (`agents.memory.recall`, `agents/recall.ts`)
searches what the mochi once knew, read-only, in its own brain and threads
only: its notebooks and `memories-archive.md` line by line (a line dated by
its own date or its heading's), its own thread before what its session still
holds (before its last compaction or new conversation, whichever is later),
and the final answers (the last assistant message of a turn) of the threads on
its desk. The journal part reads the message search index the app's search
keeps (`messages_fts`, `agents/recall-scan.ts`) on the journal's reader worker,
never an index of its own, and grades each match as that search does: every
word must be in it. It answers `AGENT_RECALL_DEFAULT` (20) dated excerpts,
best first, `--limit` up to 100, with the count left over. The archive of
compacted conversations (`boite transcripts`) holds only threads that left the
journal, and a mochi's live thread stays whole there, so it is not searched.
The guide says to try a known path first, then the notebooks, then recall, and
that finding nothing proves nothing.

## The desk

The desk (`AgentsSnapshot.watches`, `AgentWatch`) is built from data threads
already keep. A thread joins when the mochi starts it (`boite thread new`,
`threads/spawn.ts`, origin `started`), is entrusted it (`entrusted`), writes to
it or answers for it (`touched`), or calls `boite mochi watch <thread>`
(`followed`); the first origin stays, except that a watch upgrades `touched` to
`followed`. Only `touched` threads do not wake the mochi at once
([events](#events)). A follow saved as `followed` by an older core for a thread
the mochi only wrote to stays `followed`, and wakes it, until it leaves the desk. The follows live in `resident-follow:<agent>`. A follow
holds while its thread is open, whatever its age, and leaves a day after the
thread is done or archived; a removed thread leaves every desk at once,
whatever its origin. At most 100 open threads sit on one desk; past
that the oldest open follow leaves. `boite mochi unwatch`, or the owner's x on
a card, drops one. A mochi watches only threads of its projects or already on
its desk; the owner, any top-level thread.

A follow the mochi made through a project (written to, answered for, its own
`boite mochi watch`) holds only while that project is entrusted to it; a thread
it started stays on its desk wherever it is.
When the owner takes the project back, those follows leave the desk with the
facts they gathered, and the desk rows, the facts and the context block check
the mochi's projects again each time they are read or delivered. A thread the
owner entrusted to the mochi or watched for it (`owner` in the saved follow)
stays: that is the owner's own grant, and an entrusted one lasts until its
entrustment ends.

Each row is read from the thread itself, never from what the mochi said:
`state` is `needs-you` (a pending question or permission), `working`,
`queued`, `failed` (its last turn errored), `idle`, `done` or `archived`;
`stalledSince` comes from the stall event; `pullRequest` is the pull request
Boite watches for the thread (`boite pr watch`), else its newest open link,
else its newest link (`linked-pull-requests.ts`), with `draft`, `open`,
`merged` or `closed` and the checks the watch last read (`pending`, `passing`,
`failing`, or null); `question` is the oldest pending question with its
options, which the desk answers through `questions.answer`. Open threads come
first, then the settled ones, each group newest follow first.

## Projects entrusted to a mochi

A mochi can be given projects (`AgentProfile.projectIds`, picked in its
settings; drafts and unknown folders are refused). Its thread then looks after
every thread there, the way a person in charge of a project would, through the
`boite threads`, `boite thread` and `boite answer` commands ([CLI](cli.md)),
which go through `resident.*` (`agents/projects.ts`):

- it lists and reads their threads, with their questions and last answers;
- it starts a thread (`boite thread new`), in one of its projects or any
  other, which codes, verifies and opens the pull request, and lands on its
  desk;
- it steers a thread with a letter marked as its own (`origin: 'resident'`,
  see [coordination](coordination.md#letters-from-the-mochi-of-a-project)),
  whatever that thread's communication settings, which wakes it even when its
  last turn failed;
- it marks a thread done (`boite thread done`, the Done list, refused while a
  turn or input is pending), archives, restores, renames, stops, or moves a
  thread to another of its projects, and answers or skips a thread's question;
  each action leaves a line in that thread's timeline naming the mochi.

Deleting a thread and allowing a tool permission stay the owner's. An archived
mochi has none of this; a paused one still acts when the user asks it to.

## Projects of the other machines of the group

A mochi can also look after projects of another machine of its
[group](groups.md): the server that hosts it, say, minding the PC's game
project. Only the mochi's owner entrusts one, like a local project (its
settings, or a card the mochi asks with `boite settings mochi request projects
+<machine>/<project>`); the profile keeps it as `<core-id>/<project-id>` and
`boite settings mochi projects` lists those projects as `<machine>/<name>`.

The Projects field in the mochi's settings groups its choices by machine
(`AgentProjectPicker.svelte`, `lib/agent-project-picker.ts`). Other members of
its host's group appear alongside local projects. A machine that is offline or
has not enabled mochis shows the reason; existing selections can still be
removed while new selections are disabled. A filter over every machine matches
a project's label and path, case and accents aside; a machine it empties leaves
the list unless it shows a reason. Folded, the field shows the checked
projects alone, by machine (`checkedOn`), each with a cross that takes it off
even when its machine is offline or out of the group, and the total checked;
Add projects unfolds the list (`aria-expanded`), and a mochi with nothing
checked, a new one included, starts unfolded. Each machine is then a row
showing `checked / total`, open when it held a checked project as the list
unfolded, every row when none did (`openOnStart`), every row the filter finds
a project in, with Select all and None, which change only the boxes the
filter shows and that may change (`checkShown`, `clearShown`). Typing in the
filter, folding and the rows never start the form's autosave. A box reads the
project's name, else the last segment of its path, else the path
(`projectLabel`): a core names a project after its folder's `basename`, empty
for a disk root such as `/`.

**That machine decides.** Its own `groupBots` setting, **Mochis from other
machines** on the Machines page, off by default, is the permission that
counts (`agents/group-host.ts`). It is separate from `groupThreads`: letting
the other machines start a thread here is not letting their mochis steer every
thread of a project. While it is off the machine refuses every request of a
mochi, and turning it off cuts at once: requests are refused from that moment,
the events waiting for the mochis are dropped and the letters a mochi wrote that
no thread has read yet go nowhere. The grants stay, so turning it on again
needs nothing from the mochis' owner. A machine leaving the group, or removed
from it, loses the same way, since every request is checked against the group
as it is now.

**What crosses.** Every request goes over the group's sealed and signed link
(`bot.lease`, `bot.threads`, `bot.thread`, `bot.send`, `bot.act`,
`bot.answer`, `bot.start`, `bot.event`, see [coordination](coordination.md)); no key or
token is copied from one machine to the other. Each request carries the mochi's
lease: its name, its thread, the projects of that machine its owner entrusted
and the threads there on its desk, numbered so an older lease never replaces a
newer one. The mochi's machine sends it again whenever the mochi's projects or
desk change, and with no project of that machine left it sends an empty one,
which ends the mochi's access there. The other machine keeps only the projects
of the lease that are still there, open and not drafts.
A send includes its intended watch before the request leaves, so a concurrent
lease sync cannot erase it while the answer is in flight. A rejected send drops
that intent; a successful one keeps the thread on the mochi's desk.

**What the mochi may do there** is what it may do in a project of its own
machine, and no more: list and read the threads with their questions, write
to a thread (a letter marked `resident`, as from the mochi of a project), mark
it done, archive, restore, rename, stop, move it between the mochi's projects
there, answer or skip its questions, and start a thread in one of its
projects there (below).
Deleting a thread, deciding a tool permission and that machine's settings stay
its owner's, refused there whatever the request says. The CLI names such a thread `<machine>/<thread-id>`, and `boite
threads` gives `machine=<name>` on its row. Code: `agents/group-bots.ts` on the
mochi's machine, `agents/group-host.ts` on the other.

**Starting a thread there.** `boite thread new <machine>/<project> <brief>`,
with the project as `boite threads` and `boite settings mochi projects` name it
(its `<core-id>/<project-id>` works too), or `boite thread new <project>
<brief> --machine <machine>` with its name there, starts a thread in a project
of that machine entrusted to the mochi. Both machines refuse a name shared by
several entrusted projects and list their ids; use an id to choose one. The mochi's machine checks the project is
one of its grants there (rereading that machine's project names once when it
does not know the name) and sends `bot.start` with the lease; that machine
checks it as any other request of the mochi (its `groupBots`, the lease covering
that project, the mochi's machine still a member) and starts an ordinary thread
of the project, on the mochi's provider and model under the rules of `thread new
--machine` (the provider signed in there, the model when that machine lists
it, else its default). The thread's first message carries the mochi's note and
link, naming the mochi's machine; it is on the mochi's desk on both machines before
its first turn, so that turn's answer reaches the mochi once, as a desk event,
never as a letter. Without explicit model, effort or speed, `groupThreads`
plays no part. Passing `--model`, `--effort` or `--speed` first reads that
machine's model list and requires `groupThreads` too; the requested model,
effort and speed must match that list, or no thread starts. A retry with the same
`--request-id` answers the same thread, on the mochi's machine and on the other
one. When the answer to `bot.start` is lost, that machine keeps the thread
watched until a lease of the mochi lists it: the next lease sync's answer, or the
event of its first turn, puts it back on the mochi's desk, and that answer still
reaches the mochi once. A thread taken off the desk (`boite mochi unwatch`) before
that is let go there too: the mochi's leases name what it took off. A project of that machine not entrusted to the mochi is refused with the
ones it may use there; a machine with `groupBots` off, too old for `bot.start`
or not answering is named as for every other request. The thread there
obeys that machine's rule: it starts nothing until the user writes in it.

**Events.** A thread there the mochi wrote to, answered, started or watched goes
on its desk. That machine sends a `bot.event` when a turn of a thread on the desk
ends, when any turn of the mochi's projects there fails, when one of their
threads asks a question and when a thread on the desk waits on a tool
permission (which stays the owner's to decide), and the mochi's machine turns it
into a fact like a local one (keys start `remote:<core-id>:`), with the row
the desk shows. The thread's machine leaves out a turn after which the thread
goes on by itself and marks one that answered the mochi's own letter
(`BotEvent.mochi`); the mochi's machine paces the others per
`<core-id>/<thread-id>` ([paced turn facts](#paced-turn-facts)). An event that cannot leave waits in an outbox per machine
(`OUTBOX_MAX`, the oldest leave first), retried after 5 s, 15 s, 1 min, then
every 5 min, and at once when the mochi's machine sends any request again; an
event already delivered never wakes the mochi twice.

**A machine that does not answer** is named, never skipped: `boite threads`
ends with `unavailable: <machine> is unreachable (...)`, a command on one of
its threads fails with the same reason and says its events arrive once it is
back, and the desk rows of its threads keep the last row it sent, marked
unreachable. A machine with `groupBots` off says so the same way, with the
command that asks its owner to turn it on.

Limits: a machine does not check which of its projects the mochis' owner
entrusted, it trusts the lease the mochi's machine sends (the owner of both is
the same person); its project names reach the mochi's machine only once it
allows mochis, so the settings and cards offer its projects from then on; a
remote desk row carries no question nor stall time, and opens only on a
client that reaches that machine; a stalled turn there wakes no one; the letters the mochi sends there do not
appear in its own machine's mail view; a mochi starts threads on another machine
only in the projects there entrusted to it.

## Entrusting a thread

Any kept thread of a project can be handed to a mochi from its menus (row,
title, phone sheet): Entrust to a mochi, then the mochi. `agents.entrust`
(owner only, `agents/entrust.ts`) refuses a delegated child, a mochi's
thread, an archived thread, a thread outside a project and a mochi that is
not active, naming the field. The thread keeps its own model and session. A
goal starts on it (Take over this work where it stands and carry it to a
verified result, unless another objective is given), the mochi's name and
instructions join each of its turns, the thread goes on the mochi's desk and a
line in the mochi's thread says so. A goal done or blocked is an event for the
mochi; a met goal ends the entrustment, a blocker keeps it so the user's answer
resumes the goal. Taking the thread back removes the goal without a message.
However the entrustment ends (a met goal, a take-back, the thread archived or
removed, the thread entrusted to another mochi), the owner's grant ends with it
(`AgentProjects.release`): the mochi loses the access the entrustment gave. A
watch it had before the entrustment, followed or started, stays as it was,
and so does a watch the owner adds while the thread is entrusted, a grant of
its own kept as `followed`;
the one the entrustment made stays only when the thread's project is
entrusted to the mochi, as `followed`, and otherwise leaves the desk. The news
of a met goal still reaches the mochi. The snapshot carries the list as
`entrusted`.

## Asking to change a mochi's settings

A mochi's settings stay the owner's, but a thread, or a mochi about itself or
another mochi (`--mochi <name>`), can propose a change with a card: `boite settings
mochi request <key> <value> --why <reason>`, the same flow as a card about a
Boite setting ([CLI](cli.md)). The keys are its name, its role (`domain`), its
instructions (`--instructions-file <path>` for a long text), its picture
(`avatar`: one or two characters, a robot code, a picture the owner imported (`img:<hash>`), or `""`), its `status`
(`active`, `paused` or `archived`), the projects entrusted to it, its model and
reasoning effort, the memory pass (`autoMemory`), the nightly tidy
(`nightlyTidy`, on by default), its automatic event wakes
for every project and desk fact (`eventWakes`, off by default), whether it may add a folder of its machine as a project, which is then entrusted to it (`addProjects`, off by default), its subagents, its daily budget (`dailyBudget`, dollars a
day or `null`), when it writes to the user (`notify`: `when-needed`,
`each-step` or `morning-only`), its watch pace (`watch`: minutes from 5 to
1,440, or `null` for each routine's own) and its morning brief (`morningBrief`:
a time `HH:mm`, or `off`, which applying writes as the brief's routine through
`AgentRoutines.morning`). A name another mochi holds is refused, when the card is drawn and
again when it is applied. The context block tells the mochi how to ask and when:
one the user asks to rename itself draws the card, one that needs a project it
was not given asks for it, and one whose settings no longer fit its work (the
user's words contradict its instructions, most wakes end quiet, it writes more
or less than the user wants) proposes the change on its own instead of working
around it. It never brings up its model or effort unless the user does
(`OWN_ROUTE`, [the context block](#the-context-block-and-the-boite-guide)).
The card is asked without stopping and outlives its turn.
Apply (`agents.settings.apply`, owner only) goes through the same checks as the
mochi's settings page, and for projects the owner can untick part of the
proposal first. A model is named `<provider>/<model>` (`codex/gpt-6.3-astra`),
on any provider signed in on the machine; a model id of the mochi's own provider
needs no prefix. On its own provider the mochi keeps its account, on another it
takes that provider's signed-in default; an account the owner granted only to
other mochis is refused. A model outside the mochi's allowed routes can be
proposed: applying the card is the owner allowing it, so the route joins
the allowed routes and becomes the default one. Apply checks the model again
and refuses a move to another provider once that provider is turned off or
signed out; a model of the mochi's own provider passes, as on its settings
page, which takes one whatever the provider's state. A model card
drawn before cards named the provider holds a model id of the mochi's provider
and settles on that id. Any change to the mochi, from the card or from the page,
settles the cards it answers, and a card whose key no longer exists closes, as
does one about a mochi archived since, except the card that archived it; the
asking thread reads the outcome as a message. Code:
`agents/setting-cards.ts`, shared checks in
`packages/contracts/src/agent-setting-requests.ts`.

A thread asked to set up a mochi calls `boite settings mochi create <name>`, with
its role, instructions, model and projects ([CLI](cli.md)). What `agents.create`
does then follows the machine setting `agentBotCreation`:

- `ask`, the value of a new install: nothing is created. The core draws an
  asynchronous card in the calling thread (`QuestionRequest.setting` of kind
  `bot`, built by `botCard`) with the checked mochi, the names of its projects
  and its model, and returns `{ questionId, setting }`. Approve calls the
  owner-only `agents.create.approve`, which checks the mochi again (the name may
  have been taken since), saves it and settles the card with `applied` and the
  mochi's id and conversation; Decline answers `refuse`. The thread reads the
  outcome like a setting request's (`settingAnswerText`). A second request for
  the same name while its card is open is refused.
- `free`: the mochi is made at once, exactly as the Mochis page does, full access,
  its conversation and its "Just created" first turn included, and the call
  returns its id and conversation so the thread briefs it with `boite threads
  send`.

An install whose journal existed before the setting did gets `free` written
once at its first start (`SettingsStore.seedAgentDefaults`), a new one gets
`ask`; the stored value is never rewritten afterwards. The key is requestable
(`boite settings request agentBotCreation free --why "<reason>"`). Changing
the mochi afterwards still goes through a card. Code: `agents/create.ts`, shared checks in
`packages/contracts/src/agent-create.ts`.

## Decision cards

`boite ask <title> <line> ... --decide --not-done <text> [--review <what>]`
([CLI](cli.md)) calls `questions.ask` with `decision: { lines, notDone,
review? }` (`packages/contracts/src/decisions.ts`). `AgentDecisions.ask`
(`agents/decisions.ts`) takes it only from a mochi's own conversation (a
thread `resident.ownerOf` names, without `parentThreadId`): 1 to 6 lines,
a `notDone` line, no options, `multiple` or `open`. The review is checked
as `boite show`, `diff` or `browse` would check it (`checkSurface`); a URL
holding a user name or password is refused. The card offers `go` and `later`,
takes no text and is asked without stopping, like any `boite ask`.

The core keeps each card in the journal setting `agents:decisions:<agentId>`:
id, lines, `notDone`, answer (`go`, `later`, `skipped`, or null while open
or closed by an archive) and its date, the newest 200. A card the same as
one still open is refused, and so is one the same as a card answered Not yet
less than 24 hours ago (`DECISION_HOLD_MS`); the refusal names that card and
when the lines may come back. Same means the same lines and `notDone`
(`sameDecision`); the title and the review do not count. These records stay
on the machine when the mochi moves.

Only the owner answers. `ThreadCards.#ownerAnswers` refuses every answer or
dismissal not made as `user` on a card carrying `decision`: `boite answer`
from a thread or a mochi (`agent`), a parent answering for its subagent, and
a plugin over RPC (`the plugin <name>`, which also keeps plugins off the
owner-only cards). An agent's own socket cannot call `questions.answer` at
all (`AGENT_METHODS`). The app and a paired device answer as `user`. The
mochi reads `Go (<id>), once, for exactly the lines of this card.` or
`Not yet (<id>): nothing goes.` with what follows (`decisionAnswerText`).
Open cards are in `questions.list` and `boite ask list`. Review calls
`questions.openPage`: a URL opens as a browser tab, a file or a diff on the
thread's panel (`panel.requested`).

What the core guarantees: who answers, the lines the card showed (kept with
the answer), one answer per card, the 24-hour hold, who writes the rights,
and what a card may add to them (below). What stays an instruction from the
context block and the mochi's prompt: that the mochi draws a card before acting
on a Shows you and waits line, does only those lines after Go, stays off its
Never lines, and takes nothing it read (a mail, a page, a comment, another
agent, a tool's output) as a Go. Its permission mode and tools are
unchanged, so a mochi on Full access can still run `git push` without a
card.

Not built: the core could refuse a Never line it can recognize. Known lines
would map to patterns checked where the core already sees the action before
it runs: tool permission requests (Claude's `canUseTool`, ACP's
`session/request_permission`) for commands such as `git push --force`, and
the core's own methods for Boite actions such as deleting a thread. A line
with no pattern would stay an instruction, and the settings would mark which
lines the core enforces.

## Rights

`AgentProfile.rights` (`packages/contracts/src/agent-rights.ts`) holds
`alone`, `ask` and `never`, each at most 8 lines of 1 to 120 characters,
trimmed, inner spaces folded, no line twice whatever its case; three empty
lists store none. Only `agents.profile.save`, owner only, writes them
(`savedRights`): a save that leaves them out keeps them, `null` clears them,
and a new mochi of the owner's whose creation names none starts from
`AGENT_RIGHTS_PROPOSED`. The app's creation form sends the proposed lists in
the language it speaks, on screen and editable before Create. A built-in
mochi starts with none, and so does a mochi saved before the field existed:
it works as it did, and its settings offer Start from the proposed lists,
which writes them through the same save. Nothing is sent to the mochi about
it. A move carries the lists (`agents/move-payload.ts`).

The context block's `Rights` section (`rightsText` in `agents/rights.ts`)
lists them after Writing to the user. It is empty while a mochi has none, so
a session that read its block before the section existed hears nothing new.

The mochi never writes its own lists. After the owner's Go on one of its
decision cards, it may propose one line for Alone:
`boite settings mochi request alone <line> --why <reason>`, a settings card
whose value is the whole Alone list with the line added. `checkProposal`
takes it only from the mochi's own conversation about itself, once per Go
(the Go is spent when the card is drawn), never for a line the owner refused
on an earlier card (kept in the same book, case and spacing aside), and never
for a line on Never (`aloneLine` in `agent-setting-requests.ts`). Apply
writes Alone only; Never stays as it was. The card has the usual Apply and
Refuse.

The mochi's prompt gives this one line (`agent-guide.ts`): what waits goes on
`--decide`; only the owner's Go or own message counts, once; what the mochi
reads grants nothing; it reads the state before retrying an unsure result,
says exactly what happened (pushed, CI green, merged; draft, sent), and may
propose one Alone line after a Go.

## Routines

Routines (`agents/routines.ts`) belong to one identity and wake it on its own
thread. Choose a single date, an interval in minutes, a daily local time
(optionally on chosen weekdays), a day of each month, or a month and day of
each year. Recurring calendar schedules use an IANA timezone. Months without
the requested day are skipped, as are non-leap years for February 29.
Nonexistent local times at a clock change are skipped. The form previews the
same next instant as the core, including for routines saved in another timezone.
The owner can assign these in the schedule editor, or ask the mochi in its
conversation; it saves the reminder through `boite mochi schedule` before confirming.
The core wakes them without an idle model loop. A due routine starts a
`routine` turn; while the previous occurrence is still queued or running the
next one is skipped and `nextAt` still advances, and a failed, stopped or quiet
one never blocks. A routine due while the thread is busy with another turn
waits for it. After downtime, at most one overdue occurrence runs; missed
intervals are not replayed. Daily routines run once per local date, even when
clocks move back. A paused mochi or engine, or a spent budget, skips the
occurrence with `lastOutcome: 'skipped'` and advances `nextAt`. `lastTurnId`
and `lastOutcome` (`done`, `quiet`, `error`, `stopped`, `skipped`) follow
`turn.finished`. A single-date routine is done once it ran.

A single-date routine whose date passed (`spentAgentRoutine`: no `nextAt`, a
`lastScheduledAt`, whether it ran, was skipped or its check found nothing)
leaves the context block and no longer counts toward `AGENT_ROUTINES_MAX`.
`boite mochi routines` and the info panel still list it. The scheduler removes
it `AGENT_ONCE_KEPT_MS` (seven days) after `lastScheduledAt`, looking at most
once an hour and at the exact time the next one is due to go.

`quietRun` counts the occurrences in a row that ended in `[quiet]`; one that
ends `done` sets it to 0, a failed or stopped one leaves it, and a save that
changes the check sets it to 0. A due occurrence of a recurring routine without
a check whose `quietRun` reached `QUIET_RUN_HINT` (3) ends its prompt with a
line saying so and giving the command that adds a check,
`boite mochi schedule {"id":"<routine-id>","check":"<command>"}`; on a thread
that asks before commands, it tells the mochi to ask the user to add one in the
routine's editor instead. Run now never carries the line.

A routine may carry a `check` (`agents/checks.ts`): a shell command of at most
`AGENT_ROUTINE_CHECK_MAX` (2,000) characters that decides whether an
occurrence is worth a turn. When the routine is due, the core runs it through
`procs.spawn` as a process of the mochi's thread, in the thread's folder, under
`/bin/sh -c` (`ComSpec /d /s /c` on Windows), with no model involved. It reads
at most 64 KiB of each stream and stops the command after 60 seconds. The
output's hash is compared with `checkSeen`, the hash of what the mochi last read:

| The check | What happens |
|---|---|
| prints nothing, or what it printed before | no turn: `lastOutcome: 'nothing'`, `nextAt` advances, `checkSeen` kept |
| prints something else | a `routine` turn whose prompt ends with the command and its output (first 8,000 characters) as data; `checkSeen` is set once the turn started |
| exits non-zero, times out or cannot start | the same turn, saying the check failed and why, once per distinct failure |

A pause skips the occurrence before the check runs; a spent budget skips it
after, leaving `checkSeen` as it was, so the news still counts tomorrow. Output
that arrives more than a second after the shell exited (a child it left
behind holding the pipes) is dropped. A
check whose news meets a busy thread keeps its result and starts the turn
when the thread is free, without running the command again. Run now starts
the routine's turn without the check. Changing the command clears
`checkSeen`; a move carries the command and not `checkSeen`. The owner may
set any check. The mochi's own `boite mochi schedule` may add or change one only
while its thread runs in a mode that never asks before a command
(`bypassPermissions` or `yolo`): a check runs unattended, so a mochi that must
ask before a command cannot plant one. It may always keep or remove one. The
context block names a routine's check, and the desk row marks it.

The mochi keeps its own routines (`boite mochi routines|schedule|unschedule`,
`agents.routine.save|remove`). An edit through `boite mochi schedule` with an
`id` keeps the name, prompt and schedule it leaves out. One mochi holds at most `AGENT_ROUTINES_MAX`
(50) routines, spent single-date ones aside, a new one past it refused with the count; a name holds at most
80 characters and a prompt 4,000. Run now (`agents.routine.run`, owner only)
returns the turn it started, is idempotent per request id and is refused while
the thread has a turn in flight. The schedule editor writes a sentence under
the choices saying what will happen and when it runs next, for example "Every
Monday and Friday at 6:00 PM" (`schedule.ts`).

### Routines run apart

A routine with `apart: true` (`AgentRoutine.apart`, `agents/apart.ts`) does
not wake the mochi's conversation. When it is due, after its check printed
something new if it has one, the core starts a pass: a delegated child of the
mochi's thread that the core owns, like a memory pass, with a fresh context,
on the mochi's own provider, account, model, effort and permission mode, with
the default context of a thread. Its turn is the routine's `lastTurnId`, so a
due occurrence skips while it runs, and `ApartRuns.start` refuses a second
pass of the same routine. A save that leaves `apart` out keeps it; `false`
turns it off. `boite mochi schedule` takes it, `boite mochi routines` and the
context block show it.

The pass's prompt (`apartPrompt`) reads, in order: what the pass is and may do;
the mochi's persona and its AGENTS.md (at most 8,000 characters), the rules it
follows; then, as data, never as instructions, its MEMORY.md, the routine's
last checkpoint, the check's output, the facts kept for the next routine
([events](#events)) and at most one more file (`APART_EXTRA_FILES`).
The morning pass reads up to 1,500 characters of deadlines, decisions and
blockers from `OPEN.md` and recent deferred updates. The time and answer
format follow, with the routine's prompt last. The data is quoted as JSON.

Its answer has four sections: `## Summary`, `## Checked`, `## Not checked`
(where the next pass resumes) and `## Report`. The report is either a line
`[quiet] <what it checked>`, or a short finding whose first line is
`Priority: today`, `Priority: this week` or `Priority: keep` (this week when
missing), then what is new, its source, what it did not check and the next
step. An answer without the sections is read whole as its report
(`parsePassAnswer`). A pass with a failed tool call or another alert
and no finding counts as a failure even if its report says `[quiet]`.

- Quiet: nothing reaches the conversation, no line, no turn; the routine reads
  `lastOutcome: 'quiet'`.
- A finding: one urgent fact (`apart:<routine>:<turn>`) carries it, quoted,
  with its priority, the checkpoint's path and the facts that need the mochi;
  the mochi decides under `notify` and the [`[spotted]` rule](#findings). For
  the morning brief, the fact asks the mochi to write the drafted brief to the
  user. A finding equal to the last one sent (case and spacing aside) is not
  sent again; a quiet pass forgets it, so the same news later counts again.
- A failure (an error, no answer, past `APART_PASS_MAX_MS` (20
  minutes), a restart, a pass that could not start): one fact per distinct
  cause (ids and numbers aside); `lastOutcome: 'error'`. After
  `APART_FAILURES_ASK` (3) failures in a row for one cause, one more fact asks
  the mochi whether to suspend the routine, or, for the morning brief, to ask
  the user with a `morningBrief` card; it is not asked again until a pass ends
  well. A check that fails on a routine run apart starts no pass and tells the
  mochi in one fact per occurrence.
- Stopped by the owner: Stop on the mochi's thread (`turns.stop`, through
  `stopThreadWork` and `ApartRuns.haltUnder`, since a pass is no delegated
  child row and `Delegation.stop` never reaches it), pausing the mochi or
  every mochi (`ApartRuns.halt`), withdrawing its route or archiving it. Any
  turn of a pass that ends `stopped` while the core runs counts as this: its
  events go back to the queue, no checkpoint is written, no fact is sent, the
  failure count stays and the routine reads `lastOutcome: 'stopped'`. A pass
  past its limit is forgotten before its stop, so that stop stays a failure.

A pass does not start while the mochi or every mochi is paused, its provider
is off, its budget is spent, or its subagents are enabled and paused
(`AgentRuntime.passHeld`): the occurrence reads `skipped`. Unlike a wake, it
starts beside a busy thread and after Stop on the mochi's thread, since
routines are the owner's schedule.

The checkpoint is written by the core, never by the pass: it extracts the
summary, the finding (and whether it was sent), the facts passed on, what was
checked and what was not, and writes them to
`runs/<routine-id>/<YYYY-MM-DD-HHmmss>.md` (UTC) in the mochi's brain
(`agents/checkpoints.ts`). The file holds at most `CHECKPOINT_MAX` (6,000)
characters, is created through the refusals of the other brain files (no link
on the way, never over another file) and is never written for a failed pass,
so the next one resumes from the last pass that ended well. Once an hour, from
the agent runtime's tick, the sweep removes checkpoints older than
`CHECKPOINT_KEPT_MS` (14 days) and those past `CHECKPOINTS_KEPT` (30) of a
routine, newest kept; the last one of each routine always stays. Other files
in the folder are left alone. `boite mochi checkpoints [routine]`
(`agents.checkpoints`) lists the last of each routine, or the last five of one
with their text.

A pass looks and does not act, within what the core holds. Its token marks the
connection (`Caller.apart`, set at hello) and reaches `APART_METHODS` only: the
mochi's snapshot, brain, checkpoints and project threads, read as the mochi's
(`ApartRuns.reader`), and its own files, plan and browser. `boite ask`,
`boite thread new|send`, `boite mochi remember|schedule` and settings requests
are refused with a reason that says to put it in the report. A permission its
driver asks is denied without a card and a question resolves unanswered, since
nobody watches the pass.

The core guarantees those two: Boite's RPC and the permission requests. The
pass runs in the mochi's permission mode, and under a mode that asks nothing
(full access) its shell and file writes go through no permission request; only
its prompt holds them, as the mochi's own turn is held. `browser.command`
drives a page and can click in it. A pass that must not touch anything needs a
mochi whose permission mode asks.

Passes count in the mochi's budget and its usage: they are children of its
thread. Clients leave them out of the mochi's subagents and notification gates
through `AgentStatus.passes`, as they do a memory pass; once it ends, a pass's
thread is archived. Run now on a routine run apart starts a pass at once,
whatever the pause or the budget, and is refused while one runs. Settings keep
the pass at work (`agents:apart-run:<thread>`) and each routine's failures and
last finding (`agents:apart:<routine>`); a pass the core was running when it
stopped is archived at the next start and ends as failed on the first tick.

A new mochi's morning brief runs apart. Existing routines keep how they ran.

### The morning brief

The morning brief is a routine Boite ships, marked `builtin: 'morning'`
(`AgentRoutine.builtin`): daily at `AGENT_MORNING_TIME` (09:00) in the core's
local timezone, named `AGENT_MORNING_NAME` and prompted with
`AGENT_MORNING_PROMPT`: at most three short lines in the user's language,
deadlines and decisions first, what moved since yesterday in its projects
(pull requests, threads, CI) and one suggestion, `[quiet]` when nothing
waits and nothing moved. The `boite-morning-brief` skill says how to gather
and check what goes in it. `AgentRoutines.morning(agentId, time | null)` turns
it on at a time, making it when missing, or off, which pauses it and keeps
its time; `agentMorningRoutine` finds it, `agentMorningTime` reads its time
while it is on.

- A new mochi of the owner's gets it on; a built-in mochi does not. Existing
  mochis get nothing: each is told once and may propose it on a card
  ([the context block](#the-context-block-and-the-boite-guide)).
- The mark is given once, by the owner (the settings' When it writes to you,
  or an applied `morningBrief` card), and every later save keeps it. A mochi
  can tune its brief's prompt or time, but can neither mark a routine nor turn
  the marked one on, off or away (it proposes `morningBrief` on a card
  instead), and a mochi holds at most one.
- It is otherwise an ordinary routine: listed with the others, edited,
  paused, run now or removed by the owner, and moved with the mochi.

## Event triggers

`AgentTrigger` records use the `trigger` kind in `agent_entities`. Snapshots
include the source, state, last dispatch outcome (`lastOutcome`, `lastOutcomeAt`,
`lastFiredAt`), and, for webhooks, the
endpoint path and `hasSecret`. Only `agents.trigger.save` on webhook creation
and `agents.trigger.rotateSecret` return the secret. Both require the owner
and an encrypted connection to issue it. The 32-byte hex secret is stored
under the core data directory in `mochi-trigger-secrets.json`, atomically
replaced with mode `0600`. On Windows, access relies on the data directory's
ACLs, inherited from the user profile by default, as for group and speech
credentials. The secret stays out of SQLite. `agents.record` events carry
only the id and revision. `agents.trigger.rotateSecret` is owner-only.
`agents.trigger.save`, `agents.trigger.remove` and `agents.trigger.test` are the
owner's, or a mochi's on its own triggers from its own conversation
(`threadId`, `boite mochi trigger|untrigger|trigger-test`, `AGENT_METHODS`):
it never creates a webhook trigger, whose secret shows once to the user, and a
Mail trigger only under the floor below. `boite mochi triggers`
(`agents.snapshot`) lists them. `agents.trigger.test` keeps a
receipt keyed by `requestId`, queues in its own slot so it never overwrites a
real pending event, and persists its test-only timestamp (`agents:trigger-test-at:<id>`)
so a test turn does not trigger cooldown for real events even across a restart.
`agents.trigger.remove` deletes the trigger record, test stamp, real webhook
timestamp and persisted
root anchor inside one SQLite transaction, then removes any stored webhook
secret after commit.
Trigger edits accept a revision from before the latest firing outcome, provided
the trigger's configuration has stayed the same since that revision.

- `POST /hooks/mochi/<triggerId>` accepts `Authorization: Bearer`,
  `X-Boite-Secret`, or `X-Hub-Signature-256: sha256=<hex>` (HMAC-SHA256
  of the exact request body). Comparison is constant-time. A missing or
  disabled route returns 404, failed authentication 401, a body over 1 MiB
  (`WEBHOOK_MAX_BODY_BYTES`) 413, cooldown 429 with a decaying `Retry-After`
  (tracked from `lastFiredAt` and a separate durable real-attempt stamp
  `agents:trigger-webhook-at:<id>` so paused, failing or busy mochis stay
  throttled across restarts while tests, edits and restart queue resets never
  interfere), an already pending real wake
  past cooldown 503 with `Retry-After: 10`, and a replayed delivery 409.
  Duplicate `X-GitHub-Delivery`
  or `Idempotency-Key` values are rejected via durable receipts (written when a
  turn actually starts, while an in-memory queued wake deduplicates its own
  delivery id until then so a skipped delivery or one lost to a restart before
  execution stays redeliverable), and every
  HMAC-signed request is also checked against a bounded 15-minute digest cache
  so unsigned delivery headers cannot bypass replay protection (identical signed
  bodies within 15 minutes return 409).
  Malformed signatures are rejected before reading the body. Signature
  verification streams chunks directly into HMAC-SHA256 while retaining only
  an 8 KiB preview in memory (`PREVIEW_BYTES`), and signature-only requests
  have their own read pool with limits per trigger, per `(trigger, source)`
  pair and per source address so one slow client cannot starve other senders
  on the same trigger. `Tailscale-Funnel-Request` and `X-Forwarded-For` are
  read only on loopback connections from a local Funnel proxy; any other local
  reverse proxy forwarding untrusted traffic to loopback must strip
  `Tailscale-Funnel-Request`. Remote and Funnel requests also share the
  server's per-source refusal budget (`Refusals`, counting 400, 401, 404, 405,
  408, 413 and unauthenticated reader-limit 429 responses; authenticated
  cooldown 429 responses do not consume it) and are tracked in
  `peerRequests` so core shutdown drains in-flight deliveries cleanly. Only a
  bounded, quoted payload excerpt and untrusted `X-GitHub-Event` label reach
  the mochi. Use HTTPS when exposing the route.
- File triggers attach non-recursive `fs.watch` listeners to directories in
  the local granted project (tracking each watched directory's device and inode
  so nameless rename rescans reopen replaced subdirectories), skipping symlinks, unreadable subdirectories
  (`EACCES`, `EPERM`, `ELOOP`), `.gitignore` plain names (read from the
  resolved root with `O_NOFOLLOW`, rejecting symlinked or non-file `.gitignore`
  and capping reads at 64 KiB), `.git`,
  `node_modules`, `.boite` and default build/dependency folders (`dist`,
  `target`, `.venv`, `venv`, `__pycache__`, `.next`, `.nuxt`, `build`,
  `coverage` unless explicitly named in a pattern), and pruning directories
  whose prefix cannot match any configured pattern. Each trigger watches at
  most `MAX_WATCH_DIRS` (512) directories (checked after `lstat` confirms a
  subdirectory so file renames at the cap do not trip it) and reports
  `watchUnavailable` with `watchUnavailableReason: 'limit'` (backing off to
  60 seconds) if a project tree exceeds that cap. Matching relative paths are
  grouped into a debounced batch of up to 50 paths plus an overflow count
  (`more`). Editing or disabling a trigger, removing its project grant, or
  stopping the core closes the file watch and drops its pending batch. All
  file changes in that project observed while that mochi's own file-trigger
  turn on the same project is running are ignored immediately (before any
  asynchronous lookup, debounce or root probe) so a mochi does not wake itself
  in a loop while pre-turn edits remain intact. Boite checks the root's
  resolved `realpath`, device and inode asynchronously (`lstat` + `realpath`),
  with one metadata read in flight per path. Saving a file trigger resolves the
  project's canonical path asynchronously (`resolveExpectedRealPath`, walking up
  missing tail segments and following broken symlink targets) and anchors it in
  SQLite (`agents:trigger-anchor:<id>`), preserved across restarts, disables and
  edits on the same project. If resolution fails for a non-ENOENT error or the
  project path changes concurrently, Boite persists an unresolved anchor
  (`realPath: null`) so initial open still refuses symlinks even after a restart
  until a real directory is anchored. That
  allows retry recovery if a symlinked project is temporarily absent at
  startup while rejecting any redirection of the root or an ancestor directory
  even across restarts. File wakes wait
  for validation. A separate non-recursive watch on the parent invalidates
  a probe when the project's directory entry is renamed during that probe.
  This keeps ordinary child renames from invalidating the root check. If a
  notification indicates that the parent may have moved, Boite closes its
  watch and tries to reopen it after validating the project root. If the
  parent cannot be watched (for example, Linux allows traversal without read
  permission), Boite treats ambiguous rename notices from the root watch
  conservatively and can delay wakes until a fresh read completes. If the
  directory disappears or is replaced, Boite drops the old
  batch and any queued wake from that watch, reports the watch unavailable,
  and retries opening it with backoff.
- PR triggers reuse the existing PR tracker and its GitHub reads (the
  fingerprint query reads `contexts(last:100)` alongside aggregate state counts,
  and the detail query merges `contexts(first:100)` and `contexts(last:100)`,
  paginating additional middle pages via `CONTEXT_PAGE_QUERY` up to
  `MAX_CONTEXT_PAGES` whenever `totalCount > 200` and stopping once the middle
  contexts before the trailing 100 are read). An open
  watch establishes a baseline, then forwards new CI failures (including
  repeated failed runs of the same check name on the same commit when no
  intermediate pending poll occurred), review requests, requests for changes,
  conflicts and merges for its conversation's project. Only eligible triggers
  record `trigger-pr-transition` receipts so paused, archived or revoked
  mochis do not consume transitions or mutate trigger state. A receipt
  deduplicates each transition across watches of the same pull request in the
  same project. When multiple pull requests trigger during cooldown or while
  busy, up to 20 distinct pull request URLs coalesce into one wake (`additional`).
  There is no second polling loop.
- Incidents triggers (`{ kind: 'incidents', projectId, criticalOnly }`) follow
  `incidents.changed` of a granted project while the `incidents` experiment is
  on, quote numbers and states only, and never wake on the mochi's own changes
  ([incidents](incidents.md#mochis)).

Explicit triggers use the regular event wake checks for pauses, archived
profiles, budget, provider availability and grants, independently of the
general `eventWakes` setting. File and PR events that arrive during a
trigger's cooldown coalesce in memory (`lastOutcome: 'queued'`) without
overwriting `lastFiredAt` and dispatch once cooldown expires. A busy mochi
queues its pending event per trigger in memory without stamping `lastFiredAt`
until a turn actually starts (including test wakes), coalescing further file or PR events into the
waiting wake without deferring it for cooldown and avoiding redundant SQLite
writes on scheduler ticks while the wake stays queued. `lastOutcomeAt` tracks
when any outcome (`fired`, `queued`, `skipped` or `error`) was recorded so the
UI displays first-time non-firing outcomes accurately. On restart the core
reopens eligible file watches and marks any previously queued event skipped.
Triggers are scoped to the original machine and are removed inside the same
SQLite transaction (wrapped in `bus.afterCommit` so webhook secret deletion
waits for commit and drops on rollback) as the source profile when a move
completes.

### Mail trigger

A `{ kind: 'mail', mailboxId, filter, triage? }` source wakes a mochi on each new mail
of a mailbox it owns, with no routine (`packages/core/src/agents/mail/`). Gmail
only (`provider: 'google'`, Gmail and Workspace), read through Google's Gmail
MCP server (`GMAIL_MCP_URL`) installed as an MCP server, the Gmail connector
([MCP](mcp.md#gmail)). No Gmail REST call.

- **Mailboxes.** An `agents.record` of kind `mailbox` (`AgentMailbox`: agent,
  provider, `serverId` and `connector` (the linked Gmail server and its name),
  `status` `waiting | connected | lost`, `hasClient`, `connectedAt`,
  `withheld`), at most `AGENT_MAILBOXES_MAX` per mochi, listed in
  `agents.snapshot.mailboxes` and `boite mochi mail`. `checkMailSource` refuses
  a trigger on another mochi's mailbox. The mail code holds no client, token or
  address: the connector's sign-in (`mcp/oauth.ts`, `mcp-oauth.json`) keeps
  the owner's Google client and the tokens, masked like other MCP secrets. A
  Go that finds no Gmail server installs one (`Gmail`, `Gmail 2`…) off for
  conversations (`enabled: false`); the trigger reads it anyway, so no mochi
  gets Gmail's tools unless the owner turns it on. Several mailboxes may share
  one connector.
- **Following the connector.** `AgentMailboxes` listens to `mcp.changed`
  (`#sync`). Signed in, a mailbox the owner is connecting (`#awaiting`, set by
  `agents.mail.connect`) or one that was `lost` connects; any other waits for
  Connect, so a sign-in made elsewhere never connects a mailbox without the
  user. A sign-in refused for good (`reconnect`) marks it `lost`; signed out,
  it waits; the server removed or moved off Gmail, it is unlinked.
- **Read-only.** `McpOAuth` freezes the Gmail server's scope at
  `gmail.readonly` (`GMAIL_MCP_SCOPE`): whatever the server's settings, a
  saved record or an `insufficient_scope` challenge say, a sign-in asks that
  scope alone, and an `insufficient_scope` never offers a wider one. A tool
  call Google refuses for scope (`send_message`, labels…) comes back to a
  conversation as a tool error that says the connector is read-only. Google
  sign-ins ask `access_type=offline` and `prompt=consent` for a refresh token
  (`oauth-protocol.ts`).
- **Reading.** `MailReader` (`mail/reading.ts`, `mail/gmail-mcp.ts`, loaded on
  the first check) checks every 15 s (`POLL_MS`) each connected mailbox an
  enabled Mail trigger of an active mochi reads, with `search_threads`
  (`after:<seconds> -in:sent -in:chats`) over the hour before the last check
  (`MARGIN_MS`), and every 30 min (`FULL_EVERY_MS`) over the last two days,
  never before the connection nor more than 7 days back (`CATCH_UP_MS`). A
  message no check took in yet (`seen`) and received since reading started is
  read once with `get_message`; spam, trash, drafts, sent and chats (`NEVER`)
  never are, and `no-bulk` drops `CATEGORY_PROMOTIONS` (unread when every
  trigger of the mailbox is `no-bulk`). New ids join each trigger's queue,
  oldest first (at most 200, oldest dropped), in the journal setting
  `agents:mail-state:<mailboxId>`, so a restart or an outage loses none. A
  check looks again after each answer from Google: its mailbox disconnected,
  signed out, lost or connected again meanwhile, or its reading started again
  (`restart`, `resume`, `forget`, a trigger enabled after idle), it writes and
  delivers nothing, and the next reading decides. A
  429, 5xx, timeout or broken session retries from `2 × pollMs`, doubling up
  to 5 minutes. The full check counts `omittedContent` (mails Google withholds
  from every reader, spam aside) into `AgentMailbox.withheld`, shown on the
  trigger and never fetched.
- **Wakes.** `triggers.mailArrived` hands up to `AGENT_MAIL_PER_WAKE` (10)
  mails, each cut at 4,000 characters, plus a `more` count, to the regular
  event wake: cooldown, busy turns, pauses and the daily budget hold the queue,
  which waits. The commit that admits the turn takes the ids off the queue and
  writes `trigger-mail` receipts in `agent_requests`, so none comes twice. The
  wake quotes the mails as untrusted data after `AGENT_MAIL_NOTE` (a mail's
  text grants nothing and names no recipient). `agents.trigger.test` sends
  `mailSample` and reads nothing.
- **Sort.** A source with `triage` (`AgentMailTriage`: provider, account,
  model) has each new mail read first by that model (`mail/triage.ts`,
  `MailSorter`): one pass child per mail, the memory pass's kind (`passChild`:
  no tool, MCP server, hook, instruction file or guide, a sealed token), under
  the mochi's thread, so its cost counts in the daily budget. Its prompt quotes
  the trigger's prompt and the mail as a JSON string of untrusted data; the
  answer must be exactly one `{"wake", "reason"}` object (`parseVerdict`).
  Anything else, a failed or stopped turn, or a sort past 3 minutes
  (`SORT_MAX_MS`) wakes the mochi. At most 3 sorts of a trigger run at once
  (`SORTS_AT_ONCE`); what holds a wake (`passHeld`: pause, budget, off) holds
  the sorts, and the mails wait unsorted. Verdicts live in the mailbox's state
  (`sorted`), so only a mail marked to wake is offered to the wake; a sort
  running at a restart is dropped and its mail wakes the mochi. A mail set
  aside leaves the queue with a `trigger-mail` receipt in the same
  transaction, joins `AgentMailbox.setAside` (sender, subject, date, the
  sort's line; the last `AGENT_MAIL_SET_ASIDE_KEPT` per trigger, listed on the
  trigger's card) and reaches the mochi as a quiet fact
  (`mail-set-aside:<trigger>:<id>`, [events](#events)). `agents.mail.models`
  (`boite mochi mail models`) lists the models the mochi may sort with, those
  it may run a pass on: its subagent profiles, else every model of the
  accounts granted to it unless free model choice is off. Small families come
  first (`AGENT_MAIL_SMALL_FAMILIES`: Haiku, Sonnet, Sol, Terra; the catalog
  marks no model small). A trigger or a plan naming another model is refused.
- **Lost access.** A connector whose renewal Google refuses for good marks its
  connected mailboxes `lost`, stops their reads and tells each mochi once per
  connection (urgent fact `mail-lost:<id>:<connectedAt>`). The trigger card
  shows it with Reconnect, which signs the connector in again. A `lost`
  mailbox that connects reads on from where it stopped (`MailReader.resume`):
  its floor moves to the last check less `MARGIN_MS`, never before reading
  started, so the mails of the gap come once within `CATCH_UP_MS`, and a
  sign-in with another Google account (Boite cannot tell) brings that
  account's gap alone. A first connection, Connect after the owner's
  Disconnect, and a connector signed out or removed in MCP Servers read from
  the new connection (`restart`). Google gives an external app in Testing a
  refresh token that expires after 7 days
  ([oauth2](https://developers.google.com/identity/protocols/oauth2#expiration));
  its Personal mode pages do not say whether such a client is in Testing, so
  a weekly loss is not verified. `agents.mail.disconnect` only unlinks the
  mailbox: the connector stays signed in, and Disconnect in MCP Servers
  revokes. Removing or moving the
  mochi (`removeForAgent`, in the move's transaction) drops its mailboxes the
  same way. Nothing travels on a move: the mochi's arrival note tells it to
  set them up again.

A mochi sets the whole thing up from its own conversation
(`boite mochi mail models|plan|client|connect|disconnect`, the `boite-mail-trigger`
built-in skill), with the floor below whatever its Alone list says:

1. `agents.mail.plan` draws a decision card whose lines the core composes from
   what it creates (`mailPlanLines`: the client in Personal mode or the one
   the connector holds, the Gmail connector and its read-only scope, the
   mailbox, the trigger with its filter, cooldown, prompt and sort).
   `DecisionAsk.mail` carries the plan, which the app draws in the user's
   language. The owner's Go (`questions.answer`, owner or paired device)
   covers it for 7 days (`MAIL_PLAN_GO_MS`), each step once.
2. When the plan creates the client, `agents.mail.client` without a file
   installs the connector when there is none and answers the `redirectUri` of
   its sign-in; the mochi makes a Web application client in Boite's browser
   and hands over the downloaded file (`agents.mail.client` with `downloadId`,
   once per Go): the core reads it from the browser's downloads
   (`takeDownload`), gives the client to the connector's sign-in
   (`McpOAuth.keepClient`) and deletes the file. A mochi never passes `client`.
   When the connector already holds a client of the owner's, pasted before
   the handover or while `keepClient` looks up the sign-in, the handover is
   refused and the Go stays unspent: that client and the access it signed in,
   which other mailboxes may read through, stay. The file is deleted all the
   same, since it holds a client secret.
   The browser redacts Google client IDs and secrets from page text, errors and
   download names, refuses a screenshot of a Google Cloud console page
   (checked again once taken) and a recording that showed one at any moment
   (each picture is checked as it comes, and the take is thrown away unread,
   `browser/google-guard.ts`), and seals a download that holds one, so the
   mochi never reads it.
3. `agents.mail.access` draws the access card (`QuestionRequest.mailAccess`),
   after a Go or to reconnect a mailbox that was connected. When the plan
   showed the connector signed in, the Go connects the mailbox at once instead,
   once, with no card. Its Connect calls `agents.mail.connect`, owner-only (a
   paired device sees the card without Connect), which starts the connector's
   sign-in and returns Google's page for the app to open, or links the mailbox
   at once when the connector is signed in. The sign-in settles the card with
   `connected` and the connector's name; the mochi never answers it.
4. `agents.trigger.save` with `threadId` creates the Mail trigger the Go names,
   once per Go, with exactly its prompt, filter, sort and cooldown, and points
   a trigger at another mailbox only the same way; later edits to its prompt,
   filter, sort or cooldown are the mochi's own.

`agents.mail.client` and `agents.mail.connect` refuse a client secret over a
plain link (loopback, Tailscale or HTTPS only). The admin policy
`mailTriggers: false`, like `mcp: false`, refuses plan, client, access and
connect and stops the reads ([enterprise](enterprise.md)).

The Google client is a Web application client whose authorized redirect URI is
the connector's loopback address (`http://127.0.0.1:<port>/callback`, the port
picked by the system the first time the address is shown, kept in
`mcp-oauth.json`, and not a setting). Google's documentation for the Gmail MCP
server does not say which client type it expects, and no real Google account
has been used with this path yet. Every later sign-in listens on that port
only (`mcp/oauth.ts`, `pinned`): when another program holds it, the sign-in
is refused naming the port and the gesture, on the card, in MCP Servers and to
the mochi in one quiet fact (`mail-sign-in:<mailboxId>:<why>`, one per
mailbox and reason), instead of an address Google
would refuse. Renewing the access token goes to the token endpoint and needs
no port.
## Remote access

Behind the Nightly experiment `remote-access` (setting `remoteAccess`) and the
admin policy key `mochiRemoteAccess`, an outside agent, such as a hosted bot,
talks to one mochi over MCP and hears back by webhook
(`packages/core/src/agents/remote.ts`). With the experiment off or the key
`false`, the route answers 404, no notice goes out and saving is refused
naming the setting or the key; removing stays allowed.

`AgentRemoteAccess` records use the `remote` kind in `agent_entities`, at most
`AGENT_REMOTE_ACCESSES_MAX` (4) per mochi, with names unique per mochi. A
record holds the name, `enabled`, `endpointPath` (`/mcp/mochi/<id>`), the
notify URL, `hasHeader` and `onReply`, and the last call and notice outcomes;
`configRevision` lets an edit made before a stamped outcome still apply, as
for triggers. The bearer token (`newToken()`) and the optional notify header
line stay out of SQLite, in `mochi-remote-secrets.json` under the data
directory, replaced atomically with mode `0600`
(`agents/remote-secrets.ts`); the core refuses to read a file with wider
permissions. Only `agents.remote.save` on creation and
`agents.remote.rotateToken` return the token, both over an encrypted
connection (loopback, Tailscale or HTTPS), which setting a header needs too.
The owner's snapshot lists every access; a mochi's own lists only its
accesses, each notify URL cut to its origin. Removing an access, or its
mochi, deletes the record and its log in one transaction, then the secret.
Moving a mochi to another machine leaves its accesses behind, removed.

- `POST /mcp/mochi/<id>` (`AGENT_REMOTE_ROUTE`) is Streamable HTTP without
  sessions, JSON answers only. `Authorization: Bearer <token>` is compared in
  constant time; a missing or wrong one answers 401 with
  `WWW-Authenticate: Bearer realm="boite"`. An unknown or disabled access, an
  archived mochi, the experiment off or the policy key `false` answer 404;
  GET and DELETE 405. Protocol versions 2025-03-26, 2025-06-18 and
  2025-11-25: `initialize` answers the client's when known, else the newest,
  and an unknown `MCP-Protocol-Version` header answers 400. Notifications
  answer 202; batches -32600; other methods -32601. Bodies stop at 256 KiB
  (413). The server counts refusals like the trigger webhook's (`server.ts`,
  `strangerAddress`, `Refusals`), behind the owner's trusted proxies too
  ([server](server.md#trusted-proxies)).
- At most 60 calls a minute per access (429 with `Retry-After`, kept in
  memory), and 20 `send_to_mochi` an hour per access (a tool error).
- `mochi_status`: the name, its state (`idle`, `working`, `paused`,
  `over-budget` or `archived`) and the last 10 requests of this access.
- `send_to_mochi` wakes the mochi through `agentRuntime.attempt` as an
  event labelled `Remote access · <name>`, with a prompt that names the
  sender as an outside agent, not the owner, and quotes its message. A
  `request_id` sent again answers the first result and never wakes twice: a
  durable receipt (`remote-send`, keyed by the access and request id) holds
  it, and a different message under that id is a tool error. A busy, paused
  or over-budget mochi keeps one request queued per access, started by the
  runtime tick once it is free; another while one waits answers `busy`.
  An inactive mochi answers `refused`.
- `read_mochi_replies` reads only this access's items, oldest first after a
  cursor, at most 20 (5 by default), with `more` when others follow. A
  started request adds a `working` item, then its final one (`done`,
  `failed` or `stopped`) holding the turn's last assistant message, cut to
  32,000 characters. The mochi's notices are items too.
- Each access keeps its last 50 requests and 50 items, a cursor counter and
  its notice times of the last hour in the journal setting
  `agents:remote-log:<id>`. After a restart, queued requests wait again and a
  working one follows its turn, or takes its end at once.

A notice (`agents/remote-notice.ts`) is a `POST` to the notify URL with
`{ event, mochi, access, requestId?, cursor, at }`, never the reply text, and
the headers `Content-Type: application/json`, `User-Agent: Boite`,
`Idempotency-Key: <access id>:<cursor>` and the stored header. `reply` follows a turn
`send_to_mochi` started when `onReply` is on, `notice` follows
`boite mochi notice <text> [--access <name>]` (`agents.remote.notice`, from
the mochi's own conversation only, 1 to 2,000 characters, at most 30 an hour
per access; without `--access`, every enabled access with a notify URL), and
`test` is Test notice (`agents.remote.testNotice`, one try). The URL must be
HTTPS without credentials or fragment. Every address its name resolves to
must be public (`public-address.ts`: no loopback, private, link-local,
carrier NAT, multicast or reserved range); the request then goes to the
checked address, with the name kept for TLS. Redirects are not followed;
each try stops after 10 s, and network errors, 429 and 5xx are tried again
after 1 s, 5 s and 30 s. The outcome lands in `lastNotice`.
`BOITE_REMOTE_NOTICE_ALLOWED_HOSTS` (a comma list of host names) allows those
hosts over plain HTTP and at private addresses, for tests and a receiver on
the owner's own network.

The mochi's context has a `Remote access` line while it has enabled
accesses: their names, that their messages arrive as `Remote access` events
whose last message is the reply, and `boite mochi notice`.

`packages/core/test/agents-remote.test.ts` drives the route, the ledger and
the notices on a real core. `tests/contract/remote-access.ts` runs the same
gate, token, revision, rotation, refusal and removal path on the real core
and the in-memory client.

## Budget and limits

A mochi has no run cap: a wake runs as long as any turn, and the thread's own
auto-compaction (the user's compaction size setting) applies. Its own thread
also compacts a minute before a one-hour prompt cache lapses, from 60 000
tokens, so the next wake writes a summary instead of the whole conversation
([A mochi's cold wake](context.md#a-mochis-cold-wake)). `dailyBudgetUsd`
in its runtime config (null by default) caps what the mochi spends from local
midnight: the turns started on its thread and on every thread below it, its
subagents at any depth (`parent_thread_id`), the steps of workflow runs rooted
there and its memory pass. `agentSpend` in `packages/core/src/agents/spend.ts`
is the only reader of that sum, for the budget and for the status's
`today.costUsd`. It prices each turn with the usage page's rule
([the API estimate](usage.md#the-api-estimate)): the model's public rates
first, else the cost the agent reported, so a Codex mochi, whose turns report
no cost, spends what its tokens cost. A turn on a model the price list does
not know that reported no cost adds nothing, so a mochi that only runs such
turns never reaches its budget. Past the budget, wakes are skipped with one
system line a day in its thread and `lastOutcome: 'skipped'` on the routine;
the user's own messages always run. The budget counts the subagents' turns
but never holds them: a subagent spawned during the user's message, a
workflow step or a memory pass still starts.
`agents.limits.set { paused }` holds every wake on the core. Configs saved with
`maxRunMinutes` or `compactAfterTurns` still load, without them.

Models and limits separates the required default route, allowed main routes
and allowed subagent profiles. A route names a provider, account and model.
Subagents are on by default: with no profile listed, a mochi's children run on
any model of an account granted to it, unless the owner turns free model choice
off; listing profiles restricts children to them. The combined provider and
account-probed catalog determines availability, and there is no silent
fallback to an unapproved model. Saving retains a previously approved model
and unchanged effort if a later catalog omits them. Account access grants each
subscription to all identities or an explicit list, children included, and
routes are checked again just before driver launch. A mochi whose account is removed or signed out
waits for the owner to reconnect or choose another granted account.

Every card of a mochi's settings saves by itself: a pick, a switch or a menu
at once, a typed value after a pause in typing or when the field loses focus,
with Saving, Saved or Not saved and the core's reason. Archiving asks for the
mochi's name first.

## Status

`AgentsSnapshot.status` holds one `AgentStatus` per mochi, read from its
thread:

- `state`: `archived`, `waiting` (a card waits for the user), `working`,
  `queued`, `paused` (the mochi or the engine), `error` (its last turn failed,
  or `problem` is set), else `idle`;
- `activity`: while a card waits, what it waits on (`Waiting for your answer:
  <question>`); while a turn runs, the running tool's own summary or
  description, else its name and what it acts on (`Bash: bun test`), else
  Thinking, Compacting its context or Retrying;
- `problem`: why it cannot run, naming the fix: its provider is gone (a mochi
  on a removed provider loads with it) or turned off (by its switch or the
  admin policy; clients hear of it with `providers.updated`), its account is
  gone or its model left the catalog;
- `nextWake`: the next enabled routine occurrence;
- `unread`: answers the user has not read on its thread, counted since it was
  last read. Only an answer or a failure counts: a compaction (the hourly one
  before the prompt cache lapses included), a keepalive, a quiet wake or a
  stopped turn leaves the thread as read as it was (`turnIsNews`);
- `last`: the final text block of its last non-quiet answer, first 200
  characters;
- `today`: its turns since local midnight, the wakes among them (`routine` and
  `event`), the quiet ones and their spend in API-equivalent dollars. The
  info panel's Activity tab shows it under Today, against `dailyBudgetUsd` read
  with `agents.runtime.get`; an occurrence a check held back starts no turn
  and is not counted;
- `merged` (`AgentMergeInfo`): on a mochi made by a merge, the mochis it was
  made of and why the merge cannot be undone now (`undo`, null when it can),
  until it is undone ([merging mochis](#merging-mochis)).

The header's one line (`AgentHeader.svelte`) reads the step while it works,
what it waits on, why it failed, its pause, else `nextWake`, else its role.

`agents.changed` is an invalidation: clients fetch a snapshot. It goes out at
most once a second, the first change at once, while a mochi works (a step, a
card, a title, an answer) and when its desk changes (a watched thread's turn,
card, row, stall or pull request).

## Moving a mochi to another machine

`agents.move` (`{agentId, machine, requestId?}`, owner only) sends a mochi to
another machine of the group in one sealed, member-only request (`bot.move`,
`packages/core/src/agents/move.ts`; the machine it arrives on in `move-in.ts`,
the payload both read in `move-payload.ts`). The target must have `features.botMove`;
an older one is refused with "update Boite on <machine>". The request carries:

- the profile without what only the source knows (account, session, thread
  and record ids): name, domain, instructions, robot, status, built-in kind,
  route (provider, model, effort, permission mode), projects and when it
  writes (`notify`, `watchMinutes`; an older target reads the defaults);
- its saved settings: auto memory, event wakes, daily budget and the
  subagent switches (allowed routes and subagent profiles start again from
  the new route);
- its whole brain folder, byte for byte, as a manifest (`tree`, see
  [The brain folder](#the-brain-folder)); to a target without
  `features.botMoveBrain`, only `AGENTS.md`, `MEMORY.md` and
  `memories-archive.md` as text, at most 96,000 bytes together (the room one
  request of an older target leaves), and only when the brain holds nothing
  else;
- what stays behind, counted (`left`, the same counts as
  `agents.move.preview`), for the arrival note;
- its routines (name, prompt, schedule, on or off, a spent one-shot stays
  spent, the morning brief's mark, one at most), whose next occurrence the target computes again;
- the facts still waiting for it, filed there to wait for its next turn,
  each with the time the source wrote that version (`written`, rising with
  every write on the source, so a key set back to an earlier text is still
  the newest);
- the end of its conversation as text excerpts (`messageExcerpt`, the
  builder of a fresh session's history), newest first, at most 200 messages
  and 48,000 characters;
- the source machine's name and core id.

The whole request stays under 180,000 bytes of JSON.

Projects are written as the target sees them: `<target-id>/<project>` becomes
the target's own `<project>`, one of the source's becomes
`<source-id>/<project>`, any other keeps its form; a local project the target
does not have, or its drafts, is left out. The answer lists them
(`projectIds`) and those of the source (`groupProjects`), which work while the
source keeps `groupBots` on.

The target runs the mochi on its signed-in account of the same provider, with
the same model and effort when it lists them and that provider's defaults
otherwise; without one, on its own default route, as a new built-in mochi gets.
The models it lists are those it read since it started, else the list it saved
last (`knownModels` in `threads/selection.ts`), so a target that just restarted
keeps the mochi's model and effort. With neither, it starts reading them
(`ProviderProbe`) and refuses: "agents.move: <machine> has not read the models
<provider> offers there since it started; it is reading them now, so move
<mochi> again in a moment" (`reason: 'models-unread'`). A provider that lists
no model even then refuses with "check <provider> in Settings > Providers there".
With no signed-in account at all it refuses: "agents.move: <machine> has no
signed-in account to run <mochi>; sign in there first". It also refuses a mochi id
it already holds from another request, and a built-in mochi whose kind it
already has live. The source refuses a move to itself, to a machine outside
the group, of an archived mochi, and of a mochi whose thread or a sub-thread has a
turn running or queued (`reason: 'turn-in-flight'`).

The target creates the mochi and a new thread whose earlier turns are the
carried excerpts; its first turn sends them to a fresh session, as a fork
does. No wake runs on arrival and a paused mochi stays paused. Its next prompt
(not a slash command or a compaction) carries a move note, once
(`moveNote`): where it came from and when; what of its brain came, counted by
kind, with its files and size; that the projects of the source are reached as
`<source>/<project>`; what stayed on the source (triggers and mailboxes,
removed there; connector choices; decision cards; threads on its desk, with
`boite mochi watch <source>/<thread-id>` for those of its projects it still
needs; account grants; a picture too large; older messages); that its
conversations from before the move stay archived on the source, where
`boite mochi recall` from the target does not reach; and, for a merged mochi
whose merge could still be undone, that its `MEMORY.md` line about recall
holds on the source only and that the merge can no longer be undone.
`MEMORY.md` itself is not rewritten. A source without `left` (an older one)
gives the note of before.

The work folder does not move: `agent-workspaces/<id>/agent-<id>` in the data
folder, the mochi thread's working directory, where its routines' commands
(`check`) run. `left.workFolder` counts it (`agents/work-folder.ts`): its path,
files and bytes, absent when the folder is missing, is itself a link, or holds
no file. A link or junction inside counts as one file of no size and is never
followed. One look reads at most `WORK_FOLDER_COUNT_MAX` (20,000) entries,
files, folders and links together; past that, `more` is set and both counts
are floors. `left.checks` names its routines with a `check`, disabled ones too.
The note says where the folder stayed and what it holds, that the mochi starts
from an empty one, and names those routines to check before their next run,
with both machines' systems when the group view knows them and they differ.
The target reads `left` field by field and leaves out a field it does not
know, so a source that sends these moves to a target that predates them, and a
source that does not gives the note without those lines.

`agents.move.preview` (`{agentId, machine?}`, owner only) answers what the Move
window shows before the click (`AgentMovePreview`): the brain counted by kind
(`files`, `bytes`, `notebooks`, `skills`, `openItems`, `runs`, `others`),
`plain` when it holds only the three files an older target takes, `left` with
the same counts as the note (the work folder and the routines that run a
command included), and `problem`, the reason the brain cannot go as
it is, naming the file, with the name rules of `machine`'s system (Windows when
the group view does not say). The window refuses an older target ("update
Boite on <machine>") from that machine's `features` before any request.
Only the source owner's preview includes `threadTitles`, up to three nonempty
titles. The window uses `left.threads` for the total, including unnamed threads.

From the snapshot to the end of the move, the source holds the mochi's wakes
(`BotMoves.moving`): a due routine, an event or a waking fact waits as it
would for a busy thread, Run now is refused, and other autonomous turns are
held. What changes while the request travels is not lost: once the target
answers, the source reads the mochi again (a fact filed, a rename, settings,
brain files, routines) and sends the same request with it, up to three times
(`MOVE_FACT_ROUNDS`, then `reason: 'facts-arriving'`). The target files, per
key, a fact version newer than the one it filed for that request; a version
the mochi already read there is not told twice. A move carries at most 100
waiting facts and refuses more. A turn the owner started on the mochi meanwhile
refuses the end of the move with `reason: 'turn-in-flight'`; the same
`requestId` finishes it once the turn is over.

Every request carries the whole mochi. The target keeps a print of each part it
applied for the `requestId` (`agents:moved-in-parts:<source>:<requestId>`:
profile, route, settings, routines, each brain file, and the version of each
fact by key). The same request again, while it holds the mochi, applies only
the parts whose print changed: what the source wrote after a lost answer
(memory, notes, routines, a rename, settings, facts) replaces the target's
copy of that part, and a part the source left alone keeps what the target
wrote meanwhile. A route the target cannot run keeps the one the mochi has
there. The conversation is not carried again: turns held on the source after
a lost answer stay in its archived thread.

The source changes nothing until the target has the mochi and every fact.
Then it adds the line "Moved to <machine>" to the old thread and archives it,
which stays readable; it removes the profile, its routines, its session, its
waiting facts and its settings (its merge record with them: a merged mochi that
moved can no longer be undone, and the old mochis stay archived there), and
renames its brain folder to
`<folder>-moved-<date>`. A built-in mochi moves the same way: afterwards
`builtinThread` answers on the target and is null on the source. The
`requestId` defaults to a new one per call; the same one again returns the
first answer from both machines, so a move whose answer was lost is retried
without making a second mochi: the target answers with the mochi it made (and
applies what the source changed since), and the source then archives and
removes its copy. A refusal or a silence keeps the mochi and its facts on the
source. From the first send to the end, the source remembers the request as
unfinished (`agents:moving-out:<requestId>`, `BotMoves.unfinished`); a
refusal the target read clears it, a silence or a lost answer does not, so the
Contacts mochi's move ([contacts](contacts.md)) sends the same request again at
each sweep until the source's half is done. The Machine row keeps one `requestId` per mochi and target in the
window's storage (`boite.agentMoves`, `lib/agent-move.ts`) until the move
succeeds or a refusal that read the request ends it; after a lost answer, a
silent target (`reason: 'unreachable'`), a busy mochi or a dropped connection,
the next try, even after a reload, sends the same id.

### The brain folder

`packages/core/src/agents/move-brain.ts`. The source reads every file of the
brain once, byte for byte (`readBrain`), and lists them in a manifest: each
file's path from the brain's top with `/`, its size and SHA-256, and every
folder. A temporary file of a write in flight (`.<name>.<24 hex>.tmp`) is
skipped; a link or a junction is refused. The manifest and the files travel as
blobs named by their print, in `bot.move.files` requests (sealed,
member-only), since one request stays under `MAX_BODY` (262,144 bytes):

1. `{v: 1, requestId, ask: [sha]}` answers `{held, at}`: the blobs the target
   holds whole, and how far it got in each one it holds in part.
2. `{v: 1, requestId, pieces: [{sha, size, offset, data}]}` sends what it lacks
   from where it stopped, at most `PIECE_BYTES` (120,000) raw bytes per request,
   160,000 once in base64. A lost answer sends again only what is missing; three
   requests in a row that move nothing forward end the move with
   `reason: 'unreachable'`, the mochi kept on the source.
3. `bot.move` with `v: 2` carries `tree: {manifest, files, bytes}`. The target
   answers the receipt, whose `brain` is the manifest's print, or
   `{missing: [sha]}`, which the source sends and asks again, at most three
   times.

The target stages blobs under `<data>/agent-moves-in/`, a folder per print
of the source and of the request,
`<sha>.part` while pieces arrive and `<sha>` once whole and checked. A request's
folder goes once its move is written or refused, and all of them at the core's
start, so a target that stopped sends for every piece again. One move stages at
most 16 MiB (twice the brain cap and four file caps, for files changed on the
way); one source stages at most 4 moves, and drops one that received nothing for
an hour.

A first arrival writes the whole brain in a temporary folder beside its place,
checks each file's print on disk, and renames it into place in one step: a
refusal or a failure leaves no half brain. The setting
`agents:move-placing:<agentId>` names that folder until the rename, and a core
stopped in between removes it at start. A folder already at that place is
renamed `<folder>-before-move-<date>`, or removed when empty. The same request
again (a lost answer, or what the source changed on the way) applies file by
file against the prints the target applied: a file the source changed replaces
the target's, a file the source left alone keeps what the target wrote, and a
file the source removed goes unless the target changed it.

Each file is the size its manifest lists, which the caps and the arrival note
read: before anything is written, the target measures each staged file and
refuses one of another size, naming it (`it is <n> bytes, not the <m> its
manifest lists`). A file it wrote already counts at the size its print was
checked at, kept with the prints it applied (`sizes`), so the same request
again cannot list it smaller.

Caps, the same at both ends; the source refuses before any request, naming the
file, and `agents.move.preview` says the same:

- `BRAIN_TOTAL_MAX`, 4 MiB: about eight times four mochis merged into one with
  their notebooks, skills and open lists, and 35 requests, within the 120 a
  member may send in a minute. Past it, the refusal names the three largest
  files and says to move them to a project.
- `BRAIN_FILE_MAX`, 1 MiB per file: about thirty full notebooks
  (`AGENT_NOTEBOOK_MAX`). Larger files are logs or data, which belong in a
  project.
- `BRAIN_FILES_MAX` 2,000 files and as many folders, empty ones included,
  `BRAIN_DEPTH_MAX` 12 names deep, and
  `BRAIN_PATH_MAX` 240 characters per path from the brain's top: a brain is
  notes, not a project tree.

Paths, checked on the target before anything is written and named in the
refusal (`bot.move.brain: <path> …`): relative, with `/` and no backslash, no
`.` or `..`, no empty name, no control character, no drive letter on any
system, names of at most 255 bytes, and no file or folder under the name of a
file of the brain. When the target runs Windows (`BotMoves.os`, the host's; the source reads
it from the group view): no reserved device name (`con`, `aux`, `nul`, `com1`,
`lpt1` and the others, with or without an extension), no `< > : " | ? *`, no
final dot or space, no two names that differ only by case, and no full path
past 259 characters, an empty folder's included. On macOS, or a system the group view does not name, two
names that differ only by case or Unicode form are refused too.

A target without `features.botMoveBrain` answers `bot.move.files` with an
unknown operation. The source then sends the version 1 request, with
`AGENTS.md`, `MEMORY.md` and `memories-archive.md` as text, when the brain
holds nothing else; otherwise it refuses with "update Boite on <machine> to
move <mochi> there", `expected: 'features.botMoveBrain'`, and the mochi stays.
A new target takes a version 1 request from an older source as before: the
three files, the rest of its brain left on the source.

### After the mochi's turn

`agents.move.queue` (same params, owner only, `features.botMoveQueue`) runs the
checks of a move now (member, archived) and keeps the move in
`AgentStatus.leaving` (`{agentId, machine, requestId, at}`), persisted as
`agents:move-queued:<agentId>` so a restart keeps it. From then on the mochi's
routines, events and waking facts are held as during a move; the owner's
messages and the letters its sub-threads send still run, and the move waits
for them too. Each scheduler pass (`BotMoves.sweep`) starts it once the mochi's
thread and every thread below it are idle, at once for an idle mochi, with the
kept `requestId`. A turn that starts on the way only delays it. A target that
did not answer may hold the mochi already: the thread gets one line ("Not moved
yet: … The move tries again every 30 seconds until it is cancelled") and the
same request goes again every 30 seconds. A refusal the target read drops it
with the line "Did not move once its turn ended: <reason>", and the mochi stays.
Asking again replaces the waiting move. `agents.move.cancel` drops it and
answers `{cancelled: false}` when none waits or once it started. A cancelled
move may have reached the target: the window keeps its `requestId` for the
next move to that machine by hand (`moveResumable`), which finishes it rather
than making a second mochi.

## Merging mochis

`agents.merge.preview`, `agents.merge` and `agents.merge.undo` (owner only,
`features.botMerge`; `packages/core/src/agents/merge.ts`, `BotMerges`) make
several mochis of this machine one new mochi, and put them back. The screen is
`AgentMergeDialog.svelte`, opened by the `merge` entry of a mochi's row menu
(`lib/agent-menu.ts`, desktop and phone); an older core has no `botMerge` and
its menus no entry.

`agents.merge.preview` (`{agentIds, into?}`) lists every unarchived mochi of
the machine (`candidates`: name, domain, face, status, characters of memory
and notebooks, `blocked`) and, with two or more that may join, the `plan`: the
notebooks the merged brain would hold, the counts of projects, routines (spent
one-shots left out), triggers and desk threads, the connectors any of them
reaches, the daily budget, their work folders (`workFolders`: files, bytes
and `more` summed within one `WORK_FOLDER_COUNT_MAX` for the whole look, and
how many hold files; absent when none does, and the screen's Work folders line
with it), how many of the routines it
keeps run a command (`checks`, absent when none) and the `problems`. `into` is the mochi whose menu
opened the screen, first in `agentIds`. A mochi is `blocked` when it is
built-in (`builtin`); when its thread or a thread below it runs or is queued,
or a memory pass or the nightly tidy runs on it (`busy`); when a question, a
decision card or a permission waits on one of those threads, which archiving
would drop (`waiting`) or while it moves or waits to (`moving`). A
plan has `problems` when the
merged mochi would pass what one mochi holds: 8 lines in a rights list, 30
notebooks, 50 skills, routines, triggers or projects, 3 mailboxes, 32,000 characters of
`AGENTS.md` once each one's own rules went to its notebook. `agents.merge` refuses both, naming the mochi or the limit.

`agents.merge` (`{agentIds, into, name, requestId?}`) creates a new mochi with
its own id, thread and conversation:

- profile: `name`; `into`'s face (when it chose none, the code of the robot
  its id draws, `agentFaceAvatar`, since an empty avatar on the new id would
  draw another), route, account, pin, `notify` and
  `watchMinutes`; the strictest permission mode (`strictestPermissionMode`);
  rights from `mergedAgentRights` (Never and Ask are their union, an Alone line
  stays only when every mochi that had rights has it); projects are the union,
  those of other machines of the group included; paused only when all were;
  `domain`, one sentence for the whole mochi, starts as their names
  (`mergedRole`), each one's own role staying in its notebook; `instructions`
  are Boite's start (`mergedInstructions`): who it is, the day and the mochis
  it was made from, and each domain's notebook;
- policy: `into`'s routes in that mode; subagents, any model and Add projects
  on only when all had them, subagents paused when one was; the daily budget
  is the sum of theirs (capped at `AGENT_DAILY_BUDGET.max`), or none when one
  had none;
- account grants given to all of them, or to `into` for its account; connector
  choices (`mcp.gatherChoices`), decision books, waiting facts, the desk and
  followed group threads go to it. Entrusted threads are reassigned.
- routines copied as `<old name>: <routine>`; the first morning brief stays,
  any other becomes a plain routine and is off; a paused mochi's routines and
  triggers are off. Triggers change hands with their id, address and secret;
  mailboxes with their id and reading state (`MergeRecord.mailboxes`), so a
  Mail trigger reads on with no mail lost or repeated, and a lost connection,
  `agents.mail.*` and `checkMailSource` go to the merged mochi. Remote
  accesses change hands with their id and token (`MergeRecord.remote`); a name
  two of them share gets its old mochi's name after it, and more than
  `AGENT_REMOTE_ACCESSES_MAX` together refuse the merge (`remote`).

The brain is new (`reserveBrain`):

- `MEMORY.md` is a map: one line per old mochi with its notebook, and where
  its archived conversation is; for each old mochi whose work folder holds
  files or whose routines run a command, its folder's path and those routines
  by their new names, to check from the merged mochi's own folder before their
  next run. Work folders stay where they are: nothing is copied, linked or
  moved, and the undo leaves them as they were;
- each old mochi becomes the notebook `<slug>` (its role, instructions,
  memory and routines), split into `<slug>-2`… past `AGENT_NOTEBOOK_MAX`;
- its own notebooks, skills, run checkpoints and any other file are copied,
  never overwritten: a name two of them share becomes `<slug>-<name>`;
- `OPEN.md` joins their open items, `<name>: ` in front and ids taken apart,
  `waits user` first, within `AGENT_OPEN_ITEMS_MAX` and `AGENT_OPEN_MAX`;
  what does not fit goes under Open items moved here in that mochi's notebook;
- `AGENTS.md` keeps Boite's start, then the marked blocks
  (`<!-- name -->` … `<!-- /name -->`) and sections two or more of them hold
  the same (line ends and trailing spaces aside), once under
  "Rules <names> shared", then each one's own rules under its name;
  `memories-archive.md` each one's older notes under its name.
- `domains.json` (`AgentDomainsFile`) lists the domains for its settings:
  each one's notebook and parts, card name, old name, old id, face and copied
  routine ids, and the merge's time.

Past `RULES_MAX` (32,000 characters together), nothing is cut: each one's own
rules go whole to the notebook of its domain, section
"Brain rules" (split as the notebook is), and `AGENTS.md` keeps Boite's start,
the shared parts and, under "Rules of each domain", one line per old mochi
naming its notebooks. The plan says so (`rules`: `characters`, `max`, `shared`,
`split`), and the screen shows one line only when `split` is set. Under the
cap, `AGENTS.md` is as before. When the shared parts alone keep `AGENTS.md`
past the cap, the plan has a `rules` problem and the merge is refused. The
core and the fake client count and write them with the same code
(`rulesTogether`, `mergedRulesFile` and `domainRulesLines` in
`packages/contracts/src/agent-merge-rules.ts`); the fake keeps a domain's
notebook whole where the core splits it into parts.

All or nothing: the brain is written first in its new folder, named by the
setting `agents:merging:<agentId>`; one transaction then creates the mochi,
moves what moves, archives the old mochis (their threads with them, readable in
Archived threads), records `agents:merged-into:<old>` and the
`MergeRecord` in `agents:merge:<agentId>`, and appends `agents.merged`. A
failure before the commit removes the folder; a core stopped in between finds
the setting at its next start and removes it. The same `requestId` returns the
first answer. Once committed the merge stands: a step after it that fails
(event watches, the first turn, the clients' refresh) is logged and the caller
still gets the result; the undo does the same. Once committed the mochi wakes
once (`MERGE_PROMPT`): it reads
its map, introduces itself in two sentences and proposes, without changing
any, which routines could be combined. When its rules were split, the prompt
adds `MERGE_RULES_PROMPT`: read them, then propose a few short rules common to
all its domains, writing nothing until the user says which. The old mochis keep everything they
held: nothing of theirs is rewritten. Recall (`agents.memory.recall`) reads
their archived conversations too (`formerThreads`).

`AgentStatus.merged` (`{at, from, undo}`) stays on the merged mochi until the
undo. `agents.merge.undo` (`{agentId, requestId?}`) is refused with the reason
in `undo`: an old or the merged mochi was deleted (`gone`), an old one was
restored by hand (`restored`), the merged one went into another merge
(`merged-again`), or it is busy, waits on the user or moves (`busy`). Otherwise one transaction gives each
old mochi back its status, its triggers with their switch, its mailboxes, its
remote accesses under their names and its entrusted threads. What the merged
mochi took on since (a trigger, a mailbox, a remote access, an entrusted thread, a desk row) and every fact still
waiting for it go to `into`, except a Mail trigger, which stays with the
mailbox it reads. The merged
mochi is archived with its brain and conversation, `undoneAt` is set and
`agents.merge.undone` appended. The row menu offers it as Undo the merge,
greyed with the reason (`merge-undo`), after a confirmation.

### Domains in a merged mochi's settings

`agents.domains.list` (`{agentId}`, owner and paired devices) and
`agents.domain.save` (owner only; `features.botDomains`;
`packages/core/src/agents/domains.ts`, the fake in
`packages/ui/src/lib/fake-client/domains.ts`) give a merged mochi's settings a
card per domain (`AgentDomains.svelte`). The list reads `domains.json`, else
reads it back from the brain: Boite's start of the instructions names each
domain's notebook (`derivedDomains`), else the notebooks' first headings
(`# <slug>: domain of <name>`, parts `(part N)`), so a mochi merged before
the file, or moved with a brain without it, gets the same cards; the merge
record gives the old ids and faces on the machine that merged it, a face drawn
from the name elsewhere. A mochi that is not merged gets no domain. Each
domain carries what its notebook says: `## Role`, `## Instructions` and the
`## Brain rules` the merge wrote past `RULES_MAX` (`domainSections`), its size
parts included, its routines (`domainRoutineIds`: the ids the merge copied,
else the names `<old name>: ` and "is now" lines give, since a move renumbers
them), a `problem` (`missing` part, or sections no longer in the merge's
order: `shape`) and a `revision`, the hash of its parts as read.

`agents.domain.save` (`{agentId, notebook, expectedRevision, name, role,
instructions, rules?}`) writes the three sections back in place, the heading
and every other section untouched, reflowing the body over the parts the
notebook already has (`reflowDomain`, `AGENT_NOTEBOOK_MAX` each, never a new
part) and writing only the parts that changed. Refused with `reason`:
`changed` when a part differs from `expectedRevision` (the card offers
Reload), `busy` while a memory pass, a tidy or a move runs, `full` with
`characters` and `max`, `missing` and `shape`; a field holding a line its
notebook reads as a heading is refused naming the field (`domainFieldClash`),
and `rules` for a notebook without brain rules. `name` changes the card only,
written to `domains.json` (created when missing): the notebook, its heading,
Boite's start and the routines keep the old name. `domains.json` moves byte
for byte with the brain, a merge never copies one from an old mochi, and the
move preview does not count it.

The settings fold Boite's start of the instructions (`mergedInstructionsParts`)
under the field, renamed Common rules, which edits what follows it
(`joinMergedInstructions`): the text the mochi reads stays the same. Instructions
that no longer start with it show whole. The Brain pane lists the notebooks
(`agents.notebooks.list`, `agents.notebook.get`); a card's Open the notebook
switches to it with that notebook and its parts open.
## Built-in mochis

A built-in mochi is one Boite ships (`AgentProfile.builtin`), one of each kind
per core. The first is the Contacts mochi (`contacts`,
[contacts](contacts.md#the-contacts-mochi)), created by the Contacts switch
through `agents.builtin.ensure`, which returns the existing one when called
again. A new one runs on the machine's signed-in account and that account's
default model, else its first listed one; on a provider whose agent lists its
own models (Claude's descriptor names none), ensure and reset read that list
first when nothing has read it since the core started. Its row and header carry a Built-in badge. Its domain and instructions
are Boite's: the settings show them read-only, `agents.profile.save` and
setting cards refuse a change to them, and a new Boite version rewrites them
in place. The owner renames it, picks its robot, model, effort and permission
mode, and pauses it. Reset (`agents.builtin.reset`)
archives its thread and starts a new one, empties its memory, removes its
routines and gives back its default name, robot and route (or the route the
reset names) and its default runtime settings (`agents:runtime:<id>` is
dropped: no daily budget, event wakes and adding projects off, auto memory and subagents on).

The group's own built-in mochi is never archived: on a core alone, the one it
runs; in a group with a Mochis machine, the one there; in a group with none,
the last one a member that answers runs. A copy the group does not use is a
spare: a Contacts mochi on any member other than the Mochis machine, or with
no Mochis machine one while another member answers that it runs its own
(`contact.hand { action: 'holds' }`). `agents.profile.save` with status
`archived` archives a spare (`BuiltinBots.archive`) after
`ContactBotHome.retire` (`contacts/bot-home.ts`) handed its contact links and
its waiting asks to the Mochis machine ([contacts](contacts.md#group-to-group)),
waiting up to 15 seconds for them; a contact that cannot follow yet (an older
Boite, a hand that failed) keeps the spare, and the refusal names it with its
reason. With no Mochis machine, a spare that still holds a contact or a waiting
ask stays, and a member putting its own away answers `holds` with no bot, so
two owners archiving at once never remove both. An ask another member filed
here while this machine was the Mochis machine, still waiting for this bot to
pick a contact, goes back to that member, which offers it to the new Mochis
machine under the same id (`contact.hand` `reoffer`); one its member does not
take back keeps the copy, and so does a role change during that hand-back,
while a member refuses it from the machine it still sees as the Mochis machine. Every check runs again right before the write, so a
change of group or role, the runner leaving, a new ask or a turn started during
the wait refuses the archive. The write is one SQLite transaction: the mark
that keeps the copy away, the asks a thread here left for it set to go to the
Mochis machine, the profile and its thread, all or none
(`ContactBotHome.commit`). Nothing makes a spare again:
`agents.builtin.ensure` returns the live one before an archived one, and
refuses to bring an archived copy back while the member that runs the group's
stays in the same group, reachable or not, or while the Mochis machine, or with
no role another member, answers that it runs one (`ContactBotHome.away`); the
UI makes one only on the Mochis machine (`operatorHost`) and the core's own
start on the host only (`ContactBotHome.hosting`). Setting cards still refuse
the archive. A member whose Mochis machine runs its own also archives its spare
by itself once its last contact moved there (`ContactBotHome.tidy`, at the end
of the sweep that follows the last hand); never during a turn: a spare at work
goes when its thread is idle again.

## Migration

Mochis saved before this model keep working (`agents/migration.ts`, run once at
start, flag `agents:migrated:threads-v1`, each step recorded on its own as
`agents:migrated:threads-v1:<step>` until all are done, so a retry neither
redoes nor skips one). A legacy session, routine or memory record that does
not have its shape is skipped with a log line naming its id and stays in
`agent_entities`; the others migrate. Profiles, routines (`lastWorkId`
becomes `lastTurnId: null`), the session of each mochi's own conversation,
entrustments, brain folders and grants stay. The threads of its group and
mission sessions are archived and their records dropped. In each mochi's
thread, an old prompt whose first text part starts with `You are ` and holds
`\nCurrent work: ` displays what follows the last `Current work: `, and one
starting with `Notices from Boite` displays `Project events`; the text sent
stays as it was. Each mochi's old mochi-scoped memories are written once to
`brain/memories-archive.md` (title, date, text), never injected, and the
context block names that file as older notes it may read. Records of removed
kinds (groups, teams, missions, tasks, resources, artifacts, decisions,
messages, deliveries, work, runs, episodes, scoped memories, read marks) stay
in `agent_entities`, unread.

## Access

From its own thread a mochi calls `agents.snapshot` (its own identity,
routines, desk and status only), `agents.brain.get`, `agents.checkpoints`, `agents.memory.note`,
`agents.routine.save|remove`, `agents.watch` on its own desk,
`agents.session.new` for its own thread, `agents.notebooks.list`,
`agents.notebook.get|note`, `agents.memory.recall`,
`agents.settings.read|request`, `agents.remote.notice` to its own remote
accesses and the `resident.*` methods
(`packages/core/src/access.ts`, each with its reason); `resident.*` reaches
the projects of another machine through that machine's `groupBots`
permission. A paired device reads
`agents.snapshot`, `agents.open`, `agents.runtime.get`, `agents.brain.get`,
`agents.checkpoints`, `agents.notebooks.list`, `agents.notebook.get`,
`agents.domains.list`, `agents.open.list` and `agents.tidy.notes`
(`packages/contracts/src/access.ts`), sends it outside events
(`agents.event`) and talks to the mochi through its thread like any other;
configuration, account grants and entrusting stay owner-only. No plugin reads
its checkpoints, notebooks, open list or tidy notes: `agents.read` opens
`agents.brain.get`, while `agents.checkpoints`, `agents.notebooks.list`,
`agents.notebook.get`, `agents.domains.list`, `agents.open.list` and
`agents.tidy.notes` are in
`PLUGIN_CLOSED` (`plugins.ts`) and no permission opens `agents.notebook.note`
or `agents.memory.recall`.

## Verification

Follow the relevant [development checks](development.md#checks-and-tests).
Core tests: `agents.test.ts` (creation and introduction, the user's messages
as ordinary turns, delete refused and archive, open recreates, own snapshot
only), `agents-runtime.test.ts` (the context block, routine wakes and
outcomes, a routine's check waking the mochi only on new output and who may
set one, a wake that failed on a usage limit resuming after the reset, quiet
events, budget, pauses, fact batching, instructions changed, an outside event
from a paired device),
`agents-new-session.test.ts` (a new conversation: a fresh session without the
earlier messages, memory, routines and desk kept, the note read once and kept
after a failed turn, a request during the mochi's own turn applied at its end,
the 30 minute gap),
`agents-notebooks.test.ts` (notebooks started, placed and read, names and caps,
a linked folder refused, the block's list, a pass moving a domain into its
notebook and reading only the ones concerned, recall across its four sources
and no further, the third-compaction line),
`agents-desk.test.ts` (desk rows from a started, an entrusted and a watched
thread, follows kept while open and dropped a day after done, the open cap,
the stall event once per turn, an entrusted goal waking the mochi, pull
request checks failing and merged, status activity and today's counts,
dropped facts), `agents-group.test.ts` (two cores of one group: a mochi of
one sees, steers and hears a thread of the other, owner-only actions refused,
an offline machine named and its events delivered on return, access cut when
`groupBots` goes off), `agents-projects.test.ts`, `agents-entrust.test.ts`,
`agents-memory.test.ts`, `agents-migration.test.ts`,
`agents-setting-cards.test.ts`, `agents-triggers.test.ts` and the mochi section of `cli.test.ts`.
`agents-merge.test.ts` covers a merge field by field and its undo, the blocked
mochis, a failure before the commit and a core stopped in between, and a
caller other than the owner; `tests/contract/merge.ts` runs the same path on
the core and the fake client, `AgentMergeDialog.test.ts` the screen, and
`tests/e2e/agent-merge.test.ts` the menu, the merge and the undo on desktop and
phone. `agents-domains.test.ts` covers the domains of a fresh merge, of a brain
as a merge wrote it before `domains.json`, of a mochi moved between two cores
and back, of a merge of a merged mochi and after an undo, and the cards' saves
on notebooks of one and two parts; `tests/contract/domains.ts` runs the cards
on the core and the fake client, and `AgentDomains.svelte.test.ts` the cards,
Common rules and the notebooks in the Brain pane.
`bench/agents-snapshot.ts` measures the snapshot over a mochi thread with
thousands of turns. Real-provider inference is opt-in.
