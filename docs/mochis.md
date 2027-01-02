# Mochis

Create a mochi for work that repeats. Give it a role and a model. Name the
projects in its instructions or in the conversation. Two mochis never have the
same name, unless one of them is archived. A mochi keeps its memory across conversations. A
routine runs on a schedule. A [trigger](#triggers) wakes it when an event
occurs.

On desktop, Mochis lists the mochis of every machine above your
projects. Boite remembers whether you left it open or closed. Even when closed, its header
shows To do for requests and failures and To read for unread replies. A mochi
can appear in both. Hover over either counter to preview the matching
conversations without changing the order or scroll position. Press the
counter to open the list. Neither action marks the replies as read. Pick a name
to open the conversation.

Pin a mochi from its card menu to keep it at the top. Other cards follow in
order of what needs you, what's running and what's at rest. The mark on the
picture shows the state. Under its name, each card says what the mochi
does, asks, failed on, or its next routine at rest. Requests and errors get
up to two lines. The next wake time sits on the right. Focus the card with the keyboard or point at the time to see
the full date. For a remote machine, you also see the routine's time zone
when it differs from yours. On a phone's Mochis screen, an answer you have
not read comes before the wake.

The conversations a mochi started, was handed or follows and has not finished
are stacked in one line under its card: how many, how many need you and how many
are at work. Click the line to unfold them, each with its project's name, the
ones that need you first. They stay unfolded until you click it again, even
after a restart, on this device. Opening a mochi or a conversation neither
unfolds nor folds them, so the list does not move.
They stay in their project's card too. A mochi at rest without conversations
shows only its line; past
four of them, the others wait under "3 more at rest", which opens them in
place. When a mochi finishes or starts work and its card folds away or comes
out, the projects below the category stay where they are on screen. A circle
runs around the picture while the mochi works; a mochi with
unread answers shows how many. Click a card to open
its conversation. Drag a card up or down to put mochis in your own
order within their group, which this device keeps; with the keyboard, the
arrow keys, Home and End move the one in focus. A phone shows a Mochis tab in
its bottom bar.

Before your first mochi, Mochis takes one row at the head of the sidebar.
Click it to open the Mochis page. Only the owner sees the `+` to create a mochi.

What a mochi asks you (a question, a permission, a change to approve) is
listed in Activity with your other conversations, on every machine. Answer opens
that mochi; Deny and Allow once settle a permission right in the list, and
Review opens the mochi for a command too long to read there.

## Create a mochi

[See its Desk on a phone](images/mochis-phone.png).

1. On the desktop, press the `+` beside Mochis at the head of the sidebar and
   pick New mochi (before your first project the sidebar is folded away:
   press Ctrl+S to show it). On a phone, open Mochis and press New mochi.
   A paired phone or browser lists the mochis and opens their conversations,
   but new mochis are created on the computer running Boite: its Mochis
   screen says so in place of New mochi. To change a mochi from the phone,
   ask it in its conversation; a change to its settings comes back as a card
   you apply there or on the computer.
2. Give it a name and, under What it does, its standing instructions, for
   example "every morning, read the new issues and sum them up in five lines".
   Its settings keep that field under the same name. Escape leaves the form,
   as Cancel does.
3. Check its robot, model and permissions. It starts on Auto,
   which runs everything without asking (the line under Permissions says
   what the chosen mode allows); pick another permission mode before Create
   if you want it to ask.
4. Press Create. Its conversation opens: it introduces itself, reads its
   instructions, sets up the routines they call for and tells you its plan.
   It also reviews the last four weeks in the projects you named (conversations, pull
   requests, CI) and proposes one to three routines; it sets up none of those until you say which. A mochi
   you create starts with its morning brief on.

You can also ask the agent of any conversation to set a mochi up for you. A
card then appears in that conversation with the mochi's name, role and
model, and the line "This mochi runs with full access to this machine". Approve
creates it; Decline creates nothing, and the agent is told either way. To let
agents create mochis without that card, turn on Create mochis without asking in
Settings, General, What agents may do alone. A mochi created this way has full
access to this machine. An install that already had conversations before this
setting existed starts with it on.

You talk to a mochi in its conversation like in any other. A request it
needs tools for gets one sentence first, saying what it will look at and what
it will not touch; then the result, and a last line on what it did
not do or check. A quick question gets its answer straight away. Ask it how it
knows and it gives its source. On the desktop,
clicking it at the head of the sidebar opens its conversation in the middle of
the window, and the sidebar stays as it was. The conversation's head shows its
picture, its name and what it does right now, what it waits on, an error, or
its next wake. The menu beside its name holds Settings, Brain, Pause or Resume
and Archive. A right click on the mochi in the sidebar opens its list menu:
Open, Rename, Pin, Edit, Move to a machine, Pause or Resume and Archive. Rename
opens its settings with the name selected, ready to type over. Archive asks
you to type the mochi's exact name, then shows Undo for a few seconds; after
that its conversation stays readable in Archived conversations, in Settings,
General, and Restore there brings the mochi back to the sidebar.

## Routines and wakes

- A new mochi writes you a morning brief at 9:00, in the time zone of the
  machine that runs it. In up to three lines it puts overdue items, today's
  deadlines and decisions first, then project news and one suggestion. With nothing to say it sends
  nothing. It is listed with its routines as Morning brief. A mochi without
  one may propose one to you, once, on a card.
- In the mochi's settings, When it writes to you sets:
  - Notify me: When needed (it writes when something needs you), At each step
    (a short line each time a wake moved something) or Only in the morning
    brief. In that last mode you can still read updates in the conversation.
    Notifications wait for the brief. Failures, findings and requests for your
    input still reach you right away. If you turn the brief off, notifications
    resume as usual.
  - Watch: how often its routines that only look for news (those with
    "Only when there is news") check. Each routine's own pace keeps theirs;
    another pace applies to all of them from the mochi's next turn.
  - Morning brief: on or off, and its time.
- A mochi that notices something on its own sends one short message starting
  with `[spotted]`: what it saw, why it matters, where, what it did not check
  and the next step it suggests. Related things come in one message, and it
  does not repeat one unless it changed. It sends at most one a day while you
  have not answered.
- Add a routine with the `+` beside its routines in the info panel, or ask
  the mochi to plan one. A routine runs Once, Every day, Some days, Monthly,
  Yearly or Repeatedly. Run now starts one at once. A mochi holds up to 50
  routines. A Once routine stays in the list for seven days after it ran,
  then goes; it no longer counts toward the 50.
- A mochi also wakes on its own when a turn ends in a conversation on its desk, when
  that conversation fails, asks you something, waits on a permission or stays
  silent for 20 minutes, and when a pull request there is merged or its
  checks start to fail. That includes a pull request opened by a subagent of
  one of those conversations, even after the subagent is archived.
- A conversation that carries on by itself, with its next message already sent, a
  goal or loop still running or its pull request being watched, wakes the
  mochi only once it stops. While the mochi's wakes about a conversation find
  nothing to report, it waits longer before the next one: 30 seconds, then
  5, 15 and at most 30 minutes. A wake that has something to say brings it
  back to 30 seconds. Failures, questions, permissions, silences and merges
  never wait longer.
- A wake skipped for the daily budget, or one that failed before the mochi
  answered, keeps its news for the next wake.
- A routine brings what waited for it: the latest news of each conversation, and
  how many more conversations moved when they do not all fit.
- The conversation shows what the mochi has to say. What it did to get there
  waits behind Worked for and the time, under its message. While it works on
  something nobody asked for, only that line shows: its message comes when it
  ends.
- A wake with nothing to report folds to one "Checked" line and sends no
  notification, whatever woke the mochi: a routine, an event, another agent.
  Checks in a row share a line with the count, what the last one found and its
  time. Open the line to see each check, then open a check to read it whole.

  ![Four release checks expanded to show the time of each run](images/mochi-checks.png)

  [See the same checks folded on a phone](images/mochi-checks-phone.png).

- A routine can wake the mochi only when there is news. Under More options,
  "Only when there is news" takes a command, for example
  `gh pr list --json number,title`. When the routine is due, Boite runs it in
  the mochi's folder: the mochi wakes only if the command prints something it did
  not print the time before, or fails in a new way. A check that finds nothing new costs
  nothing, and the routine reads "nothing new". Run now skips the check. You
  can always set one; the mochi sets its own only when it runs with full access.
- Give a check to a routine that only watches for something: new issues or
  pull requests, a build that fails, a price, a reply, a file that changes. A
  routine that does work each time (a report, a post, a weekly review) needs
  none. The command prints only what should wake the mochi and nothing when all
  is as before. For example, a routine "New issues", every 30 minutes, with the
  check `gh issue list --repo owner/repo --state open --json number,title`
  wakes the mochi only when the list of open issues changes.
- When a routine without a check ends in "Checked" three times in a row, its
  next run tells the mochi so, with the command that adds a check. The count
  starts over when the mochi has something to say or the routine gets a check.
- A routine can run apart. When it is due, after its check if it has one, a
  separate helper with a fresh start prepares it instead of the mochi's
  conversation. The helper reads the mochi's instructions and memory, the note
  the routine's last run left and what the check printed, then looks without
  acting: it cannot ask you anything, start or steer a conversation, or change the
  mochi's memory, routines or settings. Boite enforces those limits and refuses
  permissions it would ask for; with full access, what it runs and writes on
  your computer is held back only by its instructions, as in the conversation.
  - Nothing new: nothing appears in the conversation.
  - Something new: the mochi hears it once, with a priority in words (today,
    this week, keep), and decides whether to tell you. The same news is not
    passed on again while nothing changed.
  - A run that fails is told to the mochi once. After three failures in a row
    for the same reason, the mochi is asked whether to suspend the routine.
  - News that waited for the routine goes to the helper. What needs the mochi
    (a conversation that failed, asks you something, waits on a permission or stays
    silent) reaches it with the helper's report, even when nothing else was
    found. When the run fails, that news waits for the next one.
- Running apart suits a routine that watches or searches. A reminder, or a
  routine whose point is to tell you something, stays in the conversation. The
  routine's editor does not offer the choice: ask the mochi. The morning
  brief of a new mochi runs apart, and the mochi writes you the brief the
  helper drafted.
- Each run apart leaves a dated note in the mochi's brain folder, under
  `runs/`, one folder per routine: what it did, what it found, what it checked
  and did not, and where the next run picks up. The next run reads the last
  one. Notes older than 14 days go, a routine keeps at most 30, and its last
  one always stays.
- Runs apart count in the mochi's daily budget. None runs while the mochi is
  paused, over its budget or on a provider that is turned off. Stop on the
  mochi's conversation, Pause or Pause every mochi also ends a run in progress;
  that does not count as a failure, and the news it held waits for the next
  run.
- After downtime, at most one missed occurrence of a routine runs.
- With "Resume conversations after a usage limit" on (Settings,
  Limits), a routine or event that failed on a spent limit runs again once
  the limit resets.

## Triggers

Open Triggers below a mochi's routines. Use Add trigger to choose
the event that should wake it and say what to do when it wakes.

- Incidents watches a project the mochi can access when the Incidents
  experiment is on. Choose Only active P0 and P1 incidents to limit wakeups
  to urgent problems. A mochi's own updates do not wake it again.
- Webhook gives another service a URL to POST to. Copy the secret when
  you create the trigger. Rotate secret gives you a new one and disables
  the old one immediately. Use the local app, an encrypted connection or
  your private network to create or rotate it. Use HTTPS when sending events over the internet.
  Boite's built-in Tailscale Funnel routes expose contacts and coordination
  only; to receive webhooks from the internet, configure a public URL or a
  Tailscale Funnel route to Boite's server.
- Project files watches an active project on this
  machine. Enter comma-separated paths or patterns such as `src/**/*.{ts,tsx}`,
  or leave them blank for all source paths. Boite groups changes before
  waking the mochi, skips ignored, dependency, build and Git folders, and
  ignores changes made in that project while one of that mochi's file-trigger
  turns on that project is running, yours included (an edit made just before
  the turn waits for the next wake; edits during chat, routine or pull-request turns
  still trigger, and two mochis watching the same project can wake each other up
  to their cooldown and daily budget).
  The trigger shows when Boite cannot watch the project (for example, if it
  has more than 512 watchable folders) and is retrying.
- Pull requests listens to pull requests that Boite already watches in an
  active project. Choose failed CI, review requests, requests for changes,
  merge conflicts or merges.
- Mail wakes the mochi on each new mail of a Gmail or Google Workspace
  mailbox, read through the Gmail server of MCP Servers, read-only.
  Choose All or All but Gmail's Promotions, and whether A small
  model sorts first so only the mails that may need the mochi wake it. Ask
  the mochi to set it up: its built-in Mail trigger guide does the work and
  you answer two cards, or one when the Gmail server is already connected. See
  [Mail triggers](mail-trigger.md), including how to create your own Google
  client.

Use Test to send a sample event without affecting real events or cooldowns.
The trigger shows when it received an event and whether the mochi woke, waited
or skipped it. Wakes at most every (the cooldown, in seconds) limits how
often a trigger wakes it: project file
and pull request changes that arrive during cooldown wait and combine until it
ends, while webhooks receive a retry delay (a webhook received while the mochi
is paused or over budget still starts its cooldown). A busy mochi takes the waiting
event for each trigger after its turn (for webhooks, the first request waits
and additional ones receive a cooldown or busy retry response until it finishes).
External services such as GitHub do not automatically retry rejected webhook
deliveries, so use a short cooldown when back-to-back events matter. Paused or archived mochis and
mochis over their daily budget do not wake. A mochi may also add and change
its own triggers from its conversation, following [What it may do](#what-it-may-do):
a webhook's secret reaches only you, and a Mail trigger or a mailbox always
takes your card. Triggers belong to their machine and are removed when a mochi
moves to another one.

## Remote access

Remote access lets an outside agent, such as a hosted bot with custom MCP
connectors, talk to one mochi, and lets Boite call that agent back when a
reply is ready. It is an experiment: turn on Remote access in Settings,
Experiments. An administrator's policy can turn it off.

1. Open the mochi's settings. Below Triggers, choose Add remote access, type
   the name the mochi will call the outside agent (for example Juniper), then
   Create. A mochi has 4 remote accesses at most.
2. Copy the MCP server address and the token. Boite shows the token once;
   Hide token removes it from the screen. In the outside agent's MCP
   connector settings, paste the address and add the custom header
   `Authorization: Bearer <token>`.
3. If the outside agent can be woken by a webhook, paste its address in
   Notify URL and, when it asks for one, its header line in Notify header
   (for example `Authorization: Bearer abc`). A stored header shows as Set;
   Clear, then Save, removes it. Turn on Notify when a reply is ready, then
   Save.
4. Use Test notice to send a sample notice. The card shows the last call
   from the outside agent and the last notice, with the HTTP status when one
   failed.

The outside agent sends the mochi a request, then reads the reply once the
mochi has answered; a notice tells it a reply is ready, never what it says.
It sees only its own requests, their replies and the notes the mochi leaves
it, never the rest of the mochi's conversation or your messages. The mochi
treats each request as coming from an outside agent, not from you: it
follows its instructions and [What it may do](#what-it-may-do), and asks you
before anything that needs your approval. The mochi can also leave the
outside agent a note on its own, which wakes it the same way.

Rotate token gives a new token and stops the old one at once. The Enabled
switch turns an access off without removing it; Remove deletes it with its
requests and replies. Create an access, rotate its token or set its header
from the local app, over an encrypted connection or from your private network.

The address must be reachable from the internet. Without a Public HTTPS
address (Settings, Phone app), the card shows only the path: serve it
through your own HTTPS reverse proxy, relaying only `/mcp/mochi/` to Boite.
Behind your own reverse proxy, list its address in `BOITE_TRUSTED_PROXIES`
(for example `BOITE_TRUSTED_PROXIES=127.0.0.1`) so Boite tells outside agents
apart: one that keeps sending a wrong token is turned away without blocking
the others. Remote accesses belong to their machine and are removed when a
mochi moves to another one.

## Delegating work

When you allow subagents, the mochi can hand off independent tasks and use
a [workflow](workflows.md) when one step depends on another. It keeps the
conversation with you and links ongoing work to the relevant conversation
in its open list. It compares each result with your request and follows up
with the same agent if something is missing or unclear.

## The info panel

Three buttons at the right of the conversation's head open the mochi's panel
on the right, each on its own tab; pressing the one that is lit closes it.

- Activity (the clock): while it has something in hand, a Now card with the
  step, a timer and its last steps, what it waits on, its failure or its
  pause; then Today, how often it woke on its own today (a Run now is yours
  and does not count) and what it spent in
  all, your messages included, beside its daily budget when it has one; then
  the conversations it started, was entrusted or follows, with their state, pull
  request and checks. A conversation with no pull request of its own shows the one
  its subagents opened. A Needs you row lets you answer its question in
  place. Each section lists its conversations in the order they were started, first
  on top; a row moves only when it changes section.
- Its screen (the monitor): the browser it drives, live, or a short note when
  none is open. This tab takes the panel's full width.
- Its info (the sliders): its model, machine and age; its routines and
  triggers (a paused mochi says above them that none of them wakes it, and
  each routine reads Paused or Archived instead of its next run); and its
  memory, with the note count and the first three notes. A
  warning mark there means a memory update failed; its tooltip holds the
  error.

On a phone, the panel opens from the panel button in the conversation's head
and shows the three tabs at its top.

You set its daily budget in the mochi's settings.

## Memory and brain

Each mochi has a brain folder: `AGENTS.md` holds its ways of working,
`MEMORY.md` its notes and `skills/` its procedures. After an answer you saw, a
small helper rewrites its memory from what you asked and what it answered;
turn off Update memory after each answer to stop it. The helper runs on the
small model of the mochi's own account, never on one that a gateway bills by
the token. If that model refuses (a limit, a login that is over, a budget that
is spent), the mochi's own model writes the memory, or what was said waits until
one of them is back; Boite tells you once, with the account to look at. The mochi also notes facts
as it learns them, under a heading of its memory or in place of the one line a
newer fact replaces. When only its memory changed since its last answer, the
mochi is told the lines added and removed rather than all it knows again. Its
memory and identity stay when you change its model.

`MEMORY.md` stays a short map. The detail of one subject, a project or a
person, goes in a notebook of its own, `notebooks/<name>.md` in the brain
folder: the mochi sees the list every time but reads a notebook only when that
subject comes up. When its memory grows past its target, the helper moves the
detail of the largest subjects into their notebooks and leaves a line pointing
to each. To find something it once knew, the mochi can also search its
notebooks, its older notes, its earlier conversations and the final answers of
the conversations on its desk. A notebook you copy into that folder, another mochi's
`MEMORY.md` for example, is read like the others. Its Brain lists its
notebooks under its memory and ways of working: open one to read it.

What the mochi follows or waits for, a promise it made, an answer it waits
from you, a review it waits on, goes in its open list, `OPEN.md` in the brain
folder. Each entry has a short id, a state and an optional deadline. Tell
the mochi when something is due or when a date changes. After a conversation
is summarized, the mochi sees overdue items, today's deadlines, decisions
and blockers first. It moves closed items to its older notes. The list starts with the first item, or with
the first nightly tidy, which moves the follow-ups out of `MEMORY.md`.

At night, around 3 a.m., after a day you spoke with it and while it is not
working, a mochi tidies its memory on its own, outside its conversation and
without a message: it merges repeated lines, drops what the day made stale,
moves the detail of a subject into its notebook, closes in its open list what
the day settled and marks the items that have not moved in two weeks, so it
asks you whether they still hold. A line it drops goes to the older notes, and
each tidy keeps the files as they were for a week, so the last one can be
undone. The mochi notes that you agreed to something only with your own words,
the day you said them and what they answered; a "yes" it cannot tie to one
proposal is noted as still waiting for your answer. To stop the tidy alone, ask
the mochi: it proposes a Tidy memory at night card that you apply. Turning off
Update memory after each answer stops it too.

A mochi works from its own brain and nothing else. What you wrote for your own
sessions does not reach it: not your Boite brain, nor your agent's own global
instructions (Claude Code's CLAUDE.md files, pi's AGENTS.md), hooks, skills or
output style. Its account, permission mode, the tools you denied, its
connectors and its servers still apply, and so does Boite's own guide for
mochis, the same for all of them. What it should know of your ways goes in its
own `AGENTS.md`. A mochi made before this hears it once, with the files your
instructions are in: it copies into its own `AGENTS.md` only how to talk to
you and what must never be done, when that matters for its role, and tells
you in one line what it kept. On Codex, your global `AGENTS.md` and Codex
skills still reach it.

The model, effort and permission chips under its message box change its
settings, as its settings page does, and its next answer uses them. On a
paired device they only show its settings. The mochi never comments on its
model or effort, nor proposes changing them, unless you ask.

Under Engine settings, Brain folder moves every mochi's brain to a folder you
choose, a Git repository of your own for example. Each mochi gets a folder named
after it. Account access, on the same page, chooses which mochis may use each
account, their subagents included. A mochi that may no longer use its account
says so in the list and on its page, and its routines wait until it may. Stop
this core stops every mochi on this machine and disconnects its clients.

### A new conversation

A mochi keeps one conversation, which grows until it is compacted. When it has
grown long or a piece of work is finished, the mochi can start a new
session in the same conversation, with a short note of what to carry over. Its
memory, routines, desk and settings stay, and you still see everything above.
A line in the conversation marks where the new session starts. If the mochi is
answering, the new session starts once that answer ends. A mochi starts
one by itself at most every 30 minutes; ask it when you want one sooner. Once
its conversation has been compacted three times, the mochi is reminded to put
what matters in its memory and notebooks, then to start a new session
when its work reaches a clean stopping point.

You can also start one yourself: open the mochi's menu, in the list or at the
top of its conversation, and choose New session. The note is optional and
the mochi reads it once, with its first message. While the mochi is answering,
the button reads After this turn. The line in the conversation says who asked for it
and opens on the note.

## Projects and conversations

- Personal mochis can work in any active project outside Drafts. Tell a mochi
  which project to use for the task. Its helpers stay in its own folder unless
  it names a project. Another machine in your group must allow mochis, and
  must also allow remote conversations for a helper to run there.
- A conversation wakes the mochi when it started it, you gave it the work,
  or it watches the conversation. Reading a project does not subscribe the
  mochi to every conversation in it.
- To hand one conversation over, open its menu and pick Give to a mochi. The mochi
  takes the work where it stands and carries it to a verified result. Take it
  back ends it.
- Deleting a conversation and approving a tool permission always stay yours.
- A mochi can propose a change to its own settings on a card. Nothing changes
  until you apply it, on the computer or on a paired phone. Every paired
  device can apply it, including a script you paired to send events to a
  mochi, so pair only what you trust. If the card shows only Refuse on the
  phone, update Boite on the machine that runs the mochi and, if you use it,
  the Android app on the phone.

## What it may do

In its settings, What it may do holds three lists, one rule per line, eight
lines at most:

- Alone: what it does without asking you.
- Shows you and waits: what it puts on a Your call card first.
- Never, even with your go: set apart under the other two. It does not do
  these, even if you say yes.

A new mochi starts from proposed lists, shown on the creation form so you can
change them before Create: reading, searching, preparing a fix or a draft and
committing locally alone; pushing, merging, sending a message or a mail,
writing to an outside service, touching a server and spending money on a
card; never force-pushing, deleting a conversation or reading a password. A mochi
made before these lists has none and works as it did; press Start from the
proposed lists in its settings to give it some. Only you write the lists.
The proposed rules show in the app's language, and switch with it; a rule you
wrote stays as you wrote it. Mochis started from the proposed lists share
them, so merging them adds no line. A list past eight lines, a rule past 120
characters or a rule listed twice stays in its box with the reason under it,
and nothing saves until you fix it.

The lists are rules the mochi follows, not a lock: its permission mode still
decides what its tools may run.

### Your call

When something on Shows you and waits is ready, the mochi shows a Your call
card: what it is about, Exactly what goes with up to six lines, what is not
done, then Not yet, Review and Go ahead.

- Go ahead is good once, for exactly those lines. Anything more needs a
  new card.
- Not yet sends nothing. The same card cannot come back for a day; a card
  about something that changed can.
- Review opens the file, the changes or the page the card names.
- Only you answer it, in the app or on a paired phone. Another conversation,
  another mochi, a subagent or a plugin cannot.

After a Go ahead, the mochi may propose once to move that kind of action to
Alone, on a settings card. Refuse it and the mochi never proposes that line
again. No card touches the Never list.

## Connectors

Connectors, in its settings, lists the [MCP servers](mcp.md) installed on its
machine: what each one reads, what it writes, and a switch for this mochi
alone. A change applies from its next message, to the mochi and its
subagents. Until you change it, a mochi gets the servers set to All projects.
All connectors opens Settings, MCP Servers, where you add servers. A
server turned off there is off for every mochi. A server that signs in, such
as Notion or Linear, shows Connect: you sign in on a separate page, and the
mochi never sees your password.

## Cost and control

| Setting | What it does |
| --- | --- |
| Daily budget for its own wakes, in dollars | Past it, routines and events wait until tomorrow. Your messages always run |
| Add projects | Lets it register an existing local folder as a project. Off until you allow it. The Contacts mochi does not have it |
| Allow subagents | Lets it hand work to [subagents](subagents.md), on the models listed under Subagent models |
| Pause | No routine or event wakes it. You can still write to it |
| Pause every mochi | The same for every mochi on this machine |

The budget counts its subagents and workflow steps, priced at the models'
public rates. A model with no known price that reports no cost adds nothing.

A mochi with a long conversation that stays idle for about an hour compacts it
just before its next wake would have to read it all again, unless automatic
compaction is off. The divider in its conversation says `auto`.

## Move it to another machine

On the desktop, right click the mochi at the head of the sidebar and pick Move
to a machine, or use the Machine row of its settings. The destination needs a
signed-in account with a model; it keeps the mochi's provider when it is signed
in there. A destination that does not know that provider's models yet starts
reading them and asks you to move the mochi again in a moment.
Its whole brain folder goes along, file for file: memory and rules, notebooks,
skills, open list and any other file. Its routines and the end of its
conversation go too. Before you confirm, the window counts what goes and what
does not follow. It shows up to three conversation titles from the mochi's
desk and how many more stay behind. A mochi at work moves once its turn and
the conversations it started are done.

What does not follow:

- Its triggers and mailboxes: Boite removes them, the Gmail server stays in MCP
  Servers, and the mochi sets up again there those it still needs, a mailbox on
  your card.
- Its choice of connectors (those of the destination apply), its decision cards,
  its account grants and the conversations on its desk. It can watch again a conversation of
  one of its projects there.
- Its earlier conversations: they stay archived on the machine it left, and the
  mochi cannot search them from its new machine.
- The apps of its panel: they stay with that conversation, and the mochi makes
  again those it still needs. The window counts them.
- For a merged mochi, the Undo the merge entry: the old mochis stay archived on
  the machine it left.
- Its work folder, where it runs commands and keeps the files it makes: it
  stays on the machine it left, and the mochi starts from an empty one. The
  window counts its files and how many of its routines run a command, to check
  on the destination; the mochi gets the folder's path and those routines' names
  when it arrives.

A brain holds at most 4 MB, 1 MB in one file, 2,000 files and 2,000 folders. Larger files,
such as logs or data, belong in a project; the window names the largest. A file
name Windows cannot write, such as `aux.md`, a name ending in a dot or two names
that differ only by case, is refused when the destination runs Windows. Rename
it and move again.

A destination with an older Boite takes only the memory and rules. A mochi with
more in its brain, such as notebooks or skills, does not move there: update
Boite on that machine first.

On the machine it left, its brain folder is renamed, not deleted.

## Merge mochis into one

Right-click a mochi in the sidebar and pick Merge into one…, or press and hold
it on a phone's Mochis screen. Check the mochis that go together, give the
merged mochi a name and press Merge. The screen shows before the click what the
merged mochi gets, and how many mochis you will have after. With a single
mochi on the machine the entry stays greyed: a merge takes two or more.

- The merged mochi is new, with a fresh conversation. It takes the face, model,
  account and When it writes to you of the mochi whose menu you opened.
- Its memory stays light: a short map, and a notebook per old mochi with its
  role, instructions and memory, read only when that subject comes up. Their
  notebooks and skills come along; two with the same name get the old mochi's
  name in front.
- Its rules keep what they share once. When their rules together are too long
  for one mochi, the Rules line says so: each one's rules go whole to the
  notebook of its domain, nothing is cut, and the merged mochi proposes short
  common rules for you to approve. Only when the rules they share are too long
  on their own does the merge stop, the reason in red under the plan.
- It keeps every routine, event trigger (same address and secret),
  connected mailbox and conversation on their desks. A Mail trigger keeps
  its mailbox and reads on from where it was, so no mail is lost or comes
  twice. Remote accesses keep their address and token. A mochi keeps at most 3
  mailboxes and 4 remote accesses. Its rights and permission mode are the
  strictest of theirs; its daily budget is the sum of theirs, or none if one of
  them had no cap.
- Their work folders stay where they are and nothing is copied: the merged
  mochi starts in an empty one. When one holds files, the Work folders line
  counts them, with how many routines run a command to check; the merged mochi's
  map names each old folder and those routines.
- The old mochis are archived, not deleted. Their conversations stay readable in
  Archived conversations, in Settings, General. The apps of their panels stay
  with these conversations, out of view: the merged mochi is told their names
  and asks you which to make again.

A greyed-out mochi shows the reason under its name. Answer opens a request
and Open takes you to a mochi at work. Use Check again after a move finishes. Built-in mochis
cannot merge.

To read before merging lists unread replies for the mochis you selected.
Open a conversation to read the replies, then choose Back to the merge.
Boite keeps your selection and checks it again before enabling Merge.
Returning to the window also runs this check. If Boite cannot check the
selection or unread replies, choose Try again. Only pressing Merge starts the
merge.

Undo, right after the merge or later from the merged mochi's menu with Undo the
merge, brings the old mochis back as they were and archives the merged one.
The entry is greyed with the reason when it cannot, for instance once you
restored one of the old mochis yourself.

### A merged mochi's settings

- Its Role is one sentence for the whole mochi. A new merge starts it with the
  names of its domains; edit it as you like.
- Domains shows a card per old mochi: its face, the domain's name, the mochi it
  was, its role, the size of its memory and its routines. Edit opens one card
  at a time, across the page: the domain's name, its role, the rules of this
  domain and, when its rules went to its notebook, its brain rules. Its memory
  line names its notebook; Open the notebook shows it in the mochi's Brain.
  Click a routine to go to it in Routines. Save writes the role and rules into
  the notebook; Cancel leaves it as it was. Renaming a domain changes the name
  on its card only.
- If the mochi wrote in that notebook while the card was open, Save writes
  nothing and says so: press Reload to see the notebook as it is now. While
  its memory is being rewritten, by a memory pass, a tidy or a move, Save asks
  you to save again once that ends. When the text no longer fits its notebook,
  it says how many characters it holds and how many fit.
- Common rules holds what holds for every domain. What Boite wrote at the merge,
  who the mochi is and the notebook of each domain, is folded below it under
  What Boite wrote at the merge, read only: the mochi reads both, as before.
- Moved to another machine, a merged mochi keeps its cards.


## Going further

- [Brain](brain.md): instructions and skills shared by every agent.
- [Subagents](subagents.md) and [Goals](goals.md).
- [Coordination](coordination.md): how conversations message each other.
- [Machines](machines.md): your group of machines.
- See the technical reference on [mochis](internals/mochis.md).
