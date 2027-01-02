# Conversations and projects

Start a conversation for each task. Choose the folder before sending the
first message. The agent can work in the project itself, on a separate
[worktree](#worktrees) or in [Drafts](#drafts-without-a-project) when you
have no project yet.

## Start a conversation

1. Press New conversation at the top of the sidebar, or pick New conversation in a
   project's menu.
2. Open the project name in the heading. Pick a different project or
   choose Open a folder. Boite keeps the text you typed even if you
   switch to a project on another machine.
3. Turn on Worktree in the + menu of the message box (Add to the message) to
   work in a Git worktree on its own branch instead of the project folder.
4. Type your request and send it.

While Boite creates the conversation, Starting on shows which machine is
setting it up. You can send another message or switch conversations. The second
message waits behind the first, even if you leave the conversation. If the
machine refuses to create it, press Send now above the box to retry both in
order.

The chat shows Starting agent while the agent launches, then Working for once
it starts working. The startup timer counts the current turn.
While the agent works, the chat keeps all that it wrote, with one line between
two sentences that counts what it did there: press it to see each step. Under
its last sentence it says its last thought, in two lines at most, and what it
does now. Press Working for and the time to see every step.
When it finishes, a bubble fades in around its answer, and what it
did to get there waits behind Worked for and the time, under the answer. Press
it to see the commands, the reasoning and what the agent wrote between them,
in order; press it again to hide them. In a browser or on a phone, a turn that
is on your screen after you scrolled up stays as it was when it finishes. What
an agent lays out on its way, such as a table, a list or a long explanation,
stays in the chat, and so does a picture or a page a command made.
Numbered lists in replies keep counting across blank lines between items and
start at the first number written.
A new message leaves room below it for the reply. The chat follows the
latest text as soon as the agent starts thinking, uses a tool or finishes.
A queued message lands where it stays, with room for the first lines of its
reply.
A follow-up during the same turn stays with the conversation. Scroll up to
read earlier messages without losing your place as new ones arrive.
Scrolled up, the chat shows Jump to newest, or how many messages arrived
meanwhile, between the conversation and the message box, never over its last
lines. Press it to go back to the end.
A reply that took some work ends on one quiet line: Worked for and the time,
then the files it changed. Point at the reply, or move the keyboard into it, to
see its buttons (Copy, and Retry or Fork where the reply allows them), when it
finished, the tokens it spent, and marks such as a compaction or a memory
update. On a phone the "i" at the end of the line holds those facts. A reply
that needed no work shows its line only when you point at it or, on a phone,
tap it; the last reply always keeps its time.
Press Stop and the line says Stopping at once, for as long as the agent takes to
end. A reply you stopped keeps its line at rest, with a square and Stopped after
and the time, so a cut-short answer never reads as a finished one.
If an update wakes the agent, the line shows the total time spent on your
request. The time beside "this reply" covers just that reply. Tap the "i"
on a phone to see it.
An event that woke the conversation, such as a pull request update or an
agent delegation, is a short line with where it came from, what happened and
its time. Select it to unfold what the agent was told, in place. The line
across the column belongs to the day it opens.

A finished reasoning step in a reply shows as one folded line, its title.
Opening a long one shows its first words and Loading the rest of the
reasoning until the rest arrives, on desktop and phone. A step still being
written shows whole as it arrives.
Time a reply spent waiting on your answer to a card is left out of its time
and shown apart on the same line, as waited 2m 30s for you.
The conversation header names what it is waiting on and how long the wait has
lasted when the start time is available. In the conversation list, rows waiting on
sub-agents (including ones on another machine), pull requests, monitors or
background work show a pulsing icon and the elapsed time (with full details in
the tooltip), while rows waiting on your answer keep the steady Needs you dot.
A conversation whose agent watches a pull request keeps that icon while the
checks or the merge queue run. Once they settle it reads as Done, merged or
not: a review, a new failure or the merge still wakes the agent.
When a pull request watch pauses, the header gives the reason and the next
check time.

### Follow work as it happens

In Nightly or Dev, turn on Work details in Settings > Experiments.
The switch starts off. Turn it off to close the panel and hide the activity
buttons. See [how devices share experiments](experiments.md#how-the-switches-work).

Point at the pulse icon on an active conversation or focus it with Tab to
preview the current step, its duration, the turn total and any known wait.
The last change records progress. A pull request's last check tells you
when Boite heard from GitHub. Open its checks from Work details or the
watch menu, also available in the conversation menu on a phone.
While several subagents work, the time is their working time added up.
Click or tap the icon to open that conversation with Work details pinned.
You can also open Work details from the conversation header.

The details follow the agent's task list and background work when available.
Under Steps and logs, open a tool call to see its input and output. Captures
and results holds files the agent shared in that turn. These sections use the
messages already loaded in the conversation. The owner's preview and details
show CPU and memory when the machine reports them. Trace opens the process list. Press Escape, use Close or tap outside to dismiss
the details.

### Interrupted work

If an agent process exits unexpectedly, the conversation names the background
jobs it last reported as unfinished. An idle conversation gives the agent one
chance to check that work. If the check cannot run, or the work it restarted
is lost again before another message arrives, the notice goes with the next
regular message you send to the agent. Stop holds automatic recovery until
that message. Slash commands leave the notice waiting. If you retry the latest
prompt that failed because the process exited, the retry carries its notice too.

A reply that failed ends on an error card. Its Resume continues the work in the
same session, from where it stopped, without sending your message again. When
Boite plans to resume by itself, the card counts down to it and offers Resume
now and Do not resume.

An agent can warn that something went wrong beside its work while it carries
on: the disk was full and part of the conversation was not saved, attached
files did not reach it, or its instruction files are too long. The warning
shows as a warning line in the reply, with the agent's own report behind its
"i". The turn goes on.

When Claude's model refuses a message under its safety filter, Claude Code has
the message go to another model instead. The reply then says which model
refused and which one took the message, and the name under the reply is that
model. What the refusing model had started writing is dropped. The
conversation keeps the model you picked: your next message goes to it again.

After the agent answers, the empty message box can show the next message the
agent expects, in grey with a Tab key beside it. Press Tab to write it in as
a draft you can edit, then send it as usual; Tab never sends. Press Esc to
hide it until the next answer. On a phone it shows as a chip above the box:
tap it to write it in, or tap its x to hide it. The suggestion goes away once
you type, and is not shown while a question or a permission waits for you.

It comes from Claude and Codex themselves, and only in
conversations you lead, not in subagents, workflows, councils, mochis or team
chats. Claude writes it with one more request to the conversation's model once
the answer is over; its tokens and its cost count in that turn. Codex shows
one only on versions that support it; Claude starts from its second answer. The conversation must be on screen when
the answer ends, unless agents stay warm a few minutes. Turn it off with Suggest the next message in Settings,
General; a Claude conversation already open follows the change the next time
its agent starts.

The message box checks spelling and corrects as you type, as your system
does. Turn off Check spelling and correct as I type in Settings, General, In
the conversation, to keep your text as typed, with no red underline.

On a phone, or in a browser on an HTTPS address, Keep the screen on while the
open conversation works (Settings, General, In the conversation) keeps the
screen lit while the conversation you look at, or one of its agents, works.
It is off by default and set on each device; the desktop app does not offer
it. See [Phone](phone.md) for when the screen may turn off again.

Add a project with the folder button at the top of the sidebar, beside New
conversation, or with Add a project at the end of the Filter menu, under New on a
phone. Before it adds
your whole home folder or a disk root, Boite asks you to confirm: an agent there
could reach every file of the machine, so a folder inside it is usually enough.
The sidebar lists conversations by project or by recent activity: switch between
Projects and Recent under View in the Filter menu, on a desktop as on a phone.
Recent puts pinned conversations on top, then groups the rest under Today,
Yesterday and older dates, by when you last wrote in each; a list from a
single day has no headings. On a phone, each Recent row names its project
under its title. On a desktop, your mochis head the
sidebar, above the conversations ([mochis](mochis.md)), and Activity, Contacts, the work at hand, machines, updates, limits and
Settings sit in a compact bar at its foot. The two arrows at the start of the
list's head go back and forward through the conversations and pages you opened,
as a mouse's side buttons do.

When you reopen Boite on a device you have used before, your projects, pinned
conversations and the last one you opened can appear while it connects. Boite updates them
when the machine answers.

If a machine's conversation list is incomplete, press Try again in the list.
The conversations already loaded stay available while Boite reloads it.

When projects on different machines share a name, the machine name follows
the project name. Click or tap the project name or its arrow to hide or
show its conversations. A folded project shows the conversation count next
to its name. On desktop, the other counts move below the name if they
don't fit beside it. The Done count shows finished conversations. Green
marks a result you have yet to read.

In the Projects view, the projects where something needs you come first.
Below them, Inactive gathers the projects where no conversation runs and nothing
waits on you; fold it to hide them. The project of the conversation you have
open stays among the others until you leave it. When no project has anything
running or waiting, they stay at the top instead. No conversations, closed at launch, lists the
projects without a single conversation: choose one to start a conversation there. A project
whose conversations are all hidden until later counts as Inactive, and its card says so. Archived
projects come last, closed too: choosing one restores it and starts a conversation
there, and a toast says it was restored, with Undo. A project in either list keeps its menu (Rename,
Copy path, Manage project) on the dots at the end of its row; Copy path says in
a toast that the path is copied. Turn off Inactive projects in the Filter menu
to keep every project in the main list. Each switch of the menu says under its
name what it does. Under Sort by, on desktop and phone, choose Last activity or
Custom order; with Custom order, drag a project on a desktop, or use the arrows
beside its name on a phone.

A project keeps its place when you mark one of its conversations done or
archive it. On a desktop, the projects and conversations stay where they are
while the mouse is over the list or one of its menus, so a click never moves
what you are about to click; once the mouse leaves, they slide to their new
places. In the desktop window of a Nightly, opening a conversation moves nothing
in the list, before or after the mouse leaves: a project you opened under
Inactive stays there, one of the main list stays in it once you have read it,
and a conversation you left at work keeps its line. The list is put in order
when you change what it shows, or once you have not used the window for five
minutes. What happens by itself moves nothing under the mouse there either: a
conversation keeps its place when its turn begins or ends, or when its agent
puts it in Done, and what comes above it goes out of sight over the top of the
list. Scrolled down, the list holds the same way without the mouse.

A conversation with a pull request keeps its last badge on this device. When you
reopen Boite, the badge can appear as soon as the conversation is listed, and Boite
updates it when it checks again.

The Conversations tab on a phone shows how many conversations are at work across
your machines. When subagents are at work too, a second, lighter number beside it
counts them.

On a desktop, the sidebar's foot shows what is at work across your machines,
after Contacts: a ring for the conversations at work, mochis at work included,
then a bot for their subagents. They show only while something runs; point at
them to read them in words, or click them to see the tokens your connected
machines used today, a curve by local hour and the share of each provider. Usage
opens the full page. When the sidebar is too narrow for them, the foot drops the
limits' time left first, then the subagents' number; both stay in the cards you
see on hover. At its narrowest, it hides the figures of the work at hand
altogether. The foot shows one card at a time: the button you last pointed at,
or the one the keyboard reached. Escape closes it.

Activity lists four things: the questions and permissions that wait on you,
failures you have not opened, the conversations their agent put in Done before you
read its last answer (Done by their agent), then News from Boite. Such a conversation
stays in your list until you read it, then goes to Done. A turn that only
finished is not listed: its row in the conversation list shows it. A helper's failure
belongs to the conversation that started it, and leaves Activity once that conversation is
in Done.

When a parent conversation shows only a helper's summary, choose Answer or
Allow once to open the helper's conversation and read the full request before
you decide.

While two kinds of requests or more wait, buttons over the list show one kind
at a time, each with its number: All, Questions, Permissions, Failures and
Contacts. The choice holds when Activity comes back after you answered from a
conversation, and goes back to All once its last request is answered or when
you open Activity again yourself.

While the mouse is over Activity, the conversations keep their place and a new
one joins the end of the list, after those Done by their agent. The usual order
returns once the mouse leaves.

A contact request that Activity shows has no bubble in the corner: its row
there lights up instead. On any other screen the bubble still alerts you.

At the top of Activity, Move to Done shows how many finished conversations and
failures it will clear across your machines. It marks them as read without
archiving them: the finished ones go to Done, the failures leave Activity. A
middle click on the Activity button does the same without opening it. Stopped
turns, questions and permissions stay in Activity.
Mark news as read applies only to News from Boite.

In a conversation the New messages line marks where unread replies start.
A reply that arrives on screen is read: only one that comes in out of sight
gets the line. It stays at the first one as more arrive. Scroll to the end or
jump to the latest message to clear it.

When an agent shares a verification, the result and what remains unchecked
appear together. Choose Show command to inspect or copy the exact command
that produced the result. Hide command folds it back up.

![A project in the sidebar and a finished conversation with two reviews](images/chat-controls.png)

[See the same conversation on a phone](images/phone/chat.png).

## Find conversations and messages

![General settings for grouping conversations, file previews and comments](images/settings-general.png)

Press Ctrl+K (Cmd+K on Mac). On a phone, tap the magnifying glass in the
conversation list or Activity, or tap the three dots in a conversation, then
Search all.
Search by conversation title, project, model, branch or pull request number. For example,
type `opus orchard` to find Orchard conversations that used Opus.
You can type right after the shortcut: the keys go to the search, not to
the message box, even while it opens.

A project result lists its conversations on that machine, including Done and
Archived. Type to filter them. The back arrow or Esc returns to your search.
Your open conversation and draft stay in place until you choose a conversation.
The section headings and Enter key hint distinguish opening a conversation,
jumping to a matching passage and running a command.

Mentions in messages, at the end of the list, shows the best matching message
in each conversation, including archives. It arrives last, so the rows above
never move under the pointer or Enter. Put a phrase in double quotes, or in « » guillemets, to find its words together.
Accents, capitals and letters joined as œ or æ make no difference: `oeuvre`
finds « Œuvre ». You can also search by attachment name. Choose a mention to open the
conversation at that message. The palette names machines it could not search.
Type a command's whole name, such as `Show the subagents`, and it comes first,
so Enter runs it.

The same list runs commands, found by their name or by other words for what
they do, in the app's language: in French, `parametres` finds Open settings.
With a conversation or a draft open, it also holds Send the message and Stash
the composer text, which act on the message box as their shortcuts do, and
the model, effort, permissions and Attach files of the box the chat shows.
Stashing empties the box and a note says so, with Take it back. A second text
stashed goes under the first, and both come back together. Stop every agent
[ends all that goes on](task-manager.md#open-the-task-manager), on every
connected machine, after it says in how many conversations.

- With a conversation open, Files lists the files of its project whose name
  matches what you typed, such as `readme`. Choose one to open it in the side
  panel.
- Color themes lists every theme of Appearance, each with a swatch of its
  colors and In use beside the current one. Type `theme` or a theme's name,
  such as `nord`, and choose one to apply it.
- On a computer, the foot of the list names its keys: the arrows move, Enter
  opens, Esc closes.

## Several conversations open

Keep a few conversations open as tabs above the chat and switch between them
in one click. To open one beside the conversation you are reading, choose Open
in a new tab in its row's menu, or Ctrl+click it (Cmd+click on Mac) or click
it with the middle button. On a phone, press and hold the row and choose Open
in a new tab.

Each tab keeps its place in the conversation and what you were typing. A dot
before a title means something arrived there that you have not read. A
conversation opened the usual way, from the list, a link or Ctrl+K, takes the
place of the tab you are on; a new conversation joins the tabs beside it. Close
a tab with its cross or a middle click; the tabs go once only one is left. They
stay on this device after a restart.

## Drafts without a project

The preset you chose in the tour decides where a new device opens: Drafts,
or a draft in your last project ([first steps](first-steps.md#the-preset-question)).
Drafts live in `Documents/Boite`, and each
conversation started there gets a folder of its own, named after the day and
the first words of its title, such as `2026-09-23 Plan the trip to Lisbon`.
The agent works in that folder, so what it writes stays with the conversation.
The folder keeps its name when the title changes later. A folder Boite made
ready while you were still typing the first message keeps a provisional name,
the day then `Draft-` and a code, since the agent already works there.

- The drafts folder is not a Git repository, so the Worktree switch is hidden
  there.
- Under the message box, Work in a folder of mine opens a folder instead.
- A draft that grew can become a project: right-click its row, or press and
  hold it on a phone, then Move to project, Make its folder a project. Its
  folder is added as a project named after the folder, or after the day and the
  first words of the title when the folder still has its provisional name, and
  the conversation moves into it.
- On Windows, Boite follows a Documents folder that OneDrive or you moved. On
  Linux it reads the Documents folder your desktop sets.
- A paired phone can start a draft too.

### Incognito

Turn on Incognito at the right of the draft's header before the first send.
The conversation and its folder are erased as soon as you leave it: open
another conversation, start a new draft, archive it or delete it. It never shows in
the sidebar, the command palette or the phone's lists, and its usage leaves
the Usage page with it, as do the todo cards it wrote. You cannot fork it or move it to a project. Files the
agent's own CLI writes elsewhere, such as its session transcripts in your home
folder, stay. A paired phone knows only of those it started itself, and gets no
notification of the others.

## Worktrees

A new worktree conversation starts from the project's default branch. In the
desktop app its folder is made while you write the first message, and goes if
you never send it. Boite checks the remote for its latest commit. Offline, it uses the cached remote
branch if it is ahead of the local one or the local branch is missing.
If the branches have diverged it keeps the local commits. In the conversation
menu you can copy the starting commit and see which branch Boite used offline.

Boite renames the temporary branch after the conversation's title
while the first turn runs. A branch you named yourself, or one with a remote,
keeps its name. With Branch on in Settings, Appearance, Buttons (Every button
turns it on), the menu under the conversation's title shows the branch in its
group whose name starts with Branch; pick it to copy the name. The conversation's row in the sidebar shows it on hover.

- Worktree by default, in a project's Manage project menu, turns the switch on
  for every new conversation there.
- Settings, General, Worktrees sets where new worktrees go: In each project
  (under `.boite/worktrees`) or One shared folder.
- On Linux with btrfs, a new worktree is a copy that takes no time and no room of
  its own, whatever the size of the project. For this Boite keeps one more copy
  of each project, in `.boite-seed` beside its worktrees, and removes it after
  14 days without a new worktree.
  That copy is read-only, so `rm -rf` of the project and `git clean -ffdx` end
  with "Read-only file system" and leave it there (`git clean -fdx` passes it
  over, as it does the worktrees). To delete a project, remove it in Boite first, which takes the copy away. By hand:
  `btrfs property set <project>/.boite/worktrees/.boite-seed/ready ro false`, and
  then `rm -rf` works.
  Removing such a worktree with Remove also deletes files in it that another user
  of the computer owns, a container's for example, if Git ignores them.
- Show worktrees lists the worktrees still on disk; Remove deletes the folder
  and its branch, and Remove the clean ones clears those with nothing to lose.
  Remove refuses when another worktree or git repository sits inside that
  folder, even after you confirm. It also refuses, and names the file, when a
  change is in a file Git was told to ignore (`skip-worktree` or
  `assume-unchanged`), or in one Boite cannot keep a copy of: over 16 MB, or
  converted by a Git filter such as LFS. Commit that file or move it out of the
  folder first. Cleanup, on the same page, sets what Boite deletes by itself
  (below).
- When a worktree's folder is deleted by hand or by a script while its branch
  stays, the next message to its conversation, yours or one Boite sends,
  checks the branch out there again with all its commits. Changes that were never committed are gone with
  the folder. When that cannot work (the branch is gone, the project folder
  was moved or deleted, or Remove settled worktrees took the folder), the
  conversation stops sending. A card in place of the message box shows
  the last folder. Files saved only there will be missing from a fresh
  worktree. Restore the folder and choose Check again to use them.

  - Check again looks for the folder once more and, when it is back, resumes
    the message that failed.
  - Choose another folder continues in a project you pick, with the
    conversation's history.
  - Continue in a fresh worktree makes a new worktree of the project, on the
    conversation's branch when it still exists on this computer or on the
    remote, else from the project's default branch as it is now.

  When another folder has that branch open, Boite does not open it twice: the
  message is refused and names that folder. Switch it to another branch, then
  send again.

  The card is the same on the phone. An agent or a mochi gets the same choices
  with `boite thread recover`.
- Remove settled worktrees, in Manage project, deletes a worktree an hour
  after all its conversations are done or archived, and a subagent's as soon
  as its result is back. Uncommitted changes and untracked files keep it, and
  so does a detached HEAD. Files Git ignores, such as `node_modules` or build
  output, go with it unless an ignored folder holds a repository of its own;
  set Cleanup, Keep a worktree that has, to Any local file to keep those too.
  When its last commit is on another branch, or a merged pull request names
  that exact commit, the branch goes too. Otherwise only the folder goes: the
  branch keeps every commit and the next message to the conversation checks
  it out again. A commit that only the worktree's reflog still held gets a
  ref under `refs/boite/kept/` first. Boite logs where it saved
  files that changed during removal or that Boite could not verify. Run
  `boite projects recoveries` from your terminal to find those files and
  check them before deleting them by hand. Deleted copies drop out of the list
  the next time you run the command.
- Retire unused worktrees after (Cleanup, 14 days by default, 0 never) does
  the same for a conversation still open but idle that long with no process
  in its folder: the folder goes, the branch stays, the next message brings it
  back.
- When you go back to an older version of Boite that cannot read your Cleanup
  choices, it retires no unused worktree and empties no scratch folder. Your
  choices come back with the newer version, unless you change Cleanup meanwhile.
- Scratch folders (Cleanup) are folders whose subfolders agents make for one
  task, such as `~/projects/.temp`. Boite deletes a subfolder nothing changed
  in for Delete scratch after (7 days by default), unless its name is under
  Never delete, a Boite project or an open conversation is in it, a process
  works in it, or a Git repository in it, bare ones included, has uncommitted
  changes, untracked files, commits no remote has (stashes included) or
  worktrees elsewhere.
  Agents are asked to delete the scratch folders they made once done.
- `boite projects cleanup`, from your terminal, lists what the rules above
  would delete now and why everything else stays, across every project and
  scratch folder, without the hour of grace for subagents and with no limit
  per pass. `boite projects cleanup apply` does it.
- Ask to finish after merge: once every pull request of a worktree conversation
  is merged or closed, Boite asks its agent whether the conversation is done.
  The agent moves it to Done or keeps it open when it still has something to
  say, or when its last answer waits on you: a build to try, a question, a
  choice or an offer. Nothing goes to Done by itself.

On desktop, open Display options in the sidebar and choose After work to
change Ask to finish after merge and Remove settled worktrees. Check the
project name above the switches. The back arrow or Escape takes you back to
Display options.

## Titles

A conversation first takes the first line of your prompt. While the first turn runs,
the agent's small model writes a short title of 2 to 6 words. When your request
leaves the subject unclear ("fix this", a bare link or image), the title is
refined once the first answer is done. A title you set yourself is never
replaced.

- Rename a conversation with Rename in its conversation menu, in the header, or with F2:
  on its row in the sidebar it renames that row, anywhere else the open conversation. In the header, Enter keeps the new title; Escape keeps the old
  one and puts the cursor back in the message box.
- On a computer, click a conversation in the sidebar to type in its message box.
  Click the open conversation again to return to the box without losing your place in the chat.
- Choose Copy conversation ID in the conversation menu to put the conversation's ID on the clipboard.
- Pin and Unpin, in the conversation menu, pin a conversation in the sidebar or release
  it. Move to a project, in the same menu, moves a conversation to another
  project, on a computer or a phone.
- Regenerate title, in the conversation menu or the title menu, asks again. The item
  reads Writing a title while it works.
- Settings, General, Agent replies, Title model picks the model. Automatic
  uses the conversation's own agent on its small model.
- Muse Code, OpenCode, Antigravity and Grok keep the prompt's title under
  Automatic.

## Export a conversation

Choose Export... in the conversation or mochi menu, or Export conversation in the
Command Palette. Pick Markdown (.md) or HTML (.html), then Download. On desktop,
Download saves to your Downloads folder and shows the saved path. HTML opens
offline in a browser. When Markdown is selected, Copy Markdown puts the text on
the clipboard. Include tool calls, Include diffs and Include thinking are optional.
The export covers the complete conversation, every reasoning step whole, and
lists attachments by name. Council
conversations are not exported.

## Notifications

On a desktop, notifications appear in the top-right corner, under the top bar,
without moving the conversation. On a phone, they sit
above the message box or the bottom tabs. In Settings, they sit at the foot of
the page, which makes room for them, so they never cover a setting. The
Getting started tour moves them out beside it.

When a retry succeeds, its error disappears. Other errors stay visible and
the log keeps the original failure. You can also close an error yourself.
Minor errors and notices about a failed subagent clear after five seconds.
The subagent's row in Subagents still says Failed.

On macOS, the installed app sends system notifications as Boite. macOS asks
for permission on the first system notification. Change that permission in
System Settings > Notifications > Boite.

## Hide a conversation until later

Choose Hide until later in the conversation menu, on a computer or a phone, then pick
when the conversation comes back: In an hour, This evening, Tomorrow morning
(9:00), Next week (Monday at 9:00), or Pick a date and time. Each choice shows
the time it stands for. This evening is offered until an hour before 18:00.
Pick a date and time opens a dialog with a date and time field; choose Hide.
The time must be in the future and within a year.

- The conversation leaves Recent, the project lists and Activity. Its row waits
  in Hidden until later, a fold under the Recent list, with the time it comes
  back. Select the row to read the conversation.
- When the time comes, the conversation is listed again, marked unread. The
  time is kept by the machine that holds the conversation, so it comes back even
  if Boite was closed, on every device.
- It comes back early when you send a message in it, or when its agent asks for
  a permission or asks a question.
- Show now, in the same menu, lists it again at once. Archiving the conversation
  or moving it to another machine cancels the hide.
- Incognito and archived conversations cannot be hidden.

Hold Shift over a conversation or press Shift on a focused row, then Tab to
the shortcuts. Pause or resume a goal or loop, hide the conversation until
later, copy its machine-qualified link or archive it. Pausing an activity
prevents the next iteration. On a phone, press and hold the row for its menu.

## Done, archived and deleted

- Mark done moves a conversation to the Done group; its toast says the day the
  conversation will be deleted (Settings, General, Keep conversations).
  Archive keeps it in the Archived list to pick up later; the toast offers Undo,
  or press Ctrl+Z. If you archive several conversations in a row, Undo
  restores them together, even across machines. What it stopped stays stopped:
  a message that was waiting to leave is there again, held until you send it.
  An archived conversation says so over the message box. The
  header menu explains where each action sends the conversation. Delete asks
  for confirmation.
- A project's archived conversations open under its card from the archive count in
  its heading, beside the Done count, on desktop and phone, ten rows at a time.
  Select a row to read the conversation.
- Archived conversations is also a section of Settings, General, for every project.
  Filter and the command palette open it there. Each row shows the
  project, why the conversation was archived (marked done, archived by you, a merged
  pull request or a plugin) and when it will be deleted, with Restore and
  Delete. A conversation you archived yourself says it is kept until you delete it. Select a title to read the conversation. Restore it from
  the row or from the open conversation before sending a message. Restoring brings back your message
  draft. Its agent starts again with your first message.
- A project's Done list opens from the Done count in its heading, on desktop
  and phone, and shows ten rows at a time; scroll it for the rest.
  The row shows when each conversation was put away. To reveal Restore on
  desktop, point to the row or focus it with the keyboard. Restore is visible
  on touch screens.
- A done conversation is deleted after 30 days, or never: [Conversation storage](#conversation-storage)
  is where you choose. Manual archives are kept.
- Delete tells you how long you have to restore the conversation and where
  to find it. Choose Archive in the same dialog to put a current
  conversation aside. Its toast offers Undo for a few seconds.
- The owner can restore a deleted conversation from Show deleted conversations,
  under Settings, General on desktop and Settings, General, Archived
  conversations on a phone. Each says when it is erased, if it ever is. A
  restored conversation comes back with the message you had not sent.
  On a paired phone, use Undo in the confirmation toast immediately after
  deleting a conversation; later, restore it from the machine the dialog and
  the toast name.
- Archive project takes a project out of the list. Its conversations keep running,
  and a new conversation in it, or adding its folder again, brings it back. Remove from Boite stops its conversations
  and hides the project. Add the same folder again to recover its history and
  reopen the conversations that were open. Files on disk stay in place.
  Drafts offers neither: it is where a conversation without a folder lands.

## Import a Claude Code or Codex session

In Nightly and Dev, turn on Session import in Settings, Experiments.
Conversations you've already imported stay available in a Release.

1. Open a project's menu (right click, or the dots beside its name), then
   Manage project, Import a session.
2. Pick a session started in that folder. One already imported shows
   Imported.
3. Boite opens a conversation with its history, and your next message continues the
   same session.

The list holds the Claude Code and the Codex sessions of that folder, for
every account of either agent. When it holds both kinds, each row names its
agent. Other agents' sessions cannot be imported. Subagent conversations are
left out, and the Usage page does not count the imported turns.

## Project icons

Each project shows a tile: the logo found in its folder, else the mark of its
stack (React, Rust, Godot and others), else its first letter. Boite looks for
SVG, PNG, WebP, JPEG or ICO images of at most 256 KB. After you change the
logo, pick Refresh icon in Manage project.

## Going further

- [First steps](first-steps.md): your first project and conversation.
- [Models](models.md): change the agent or model in a conversation.
- [Secrets](secrets.md): give an agent a key without pasting it in the chat.
- [Experiments](experiments.md): unfinished features, in Nightly builds, such as the animated background of a new conversation.
- See the technical reference on [drafts](internals/drafts.md),
  [titles](internals/titles.md), [imports](internals/imports.md),
  [project icons](internals/project-icons.md).


## Conversation storage

One choice decides how long a machine keeps your conversations: Keep
conversations, under Settings, General (Settings, General, Archived
conversations on a phone).

| Choice | What it does |
| --- | --- |
| Persistent data | What was said is never erased by itself. A deleted conversation can be restored at any time. |
| 30 days | A done conversation is deleted after 30 days, can be restored for 30 more, then is erased. |

- With either, a conversation you did not mark done stays, and so does one you
  archived by hand.
- With either, what weighs most leaves old turns, for nobody reads it again.
  A picture that a tool gave goes about an hour after the turn. After 7 days, so
  do the long outputs of the steps, the end of what they were given when that is
  long, the texts of their diffs and documents, the reasoning, and the pictures
  and videos of the conversation. A line says so where they were. Your messages,
  the answers, the plans, the questions, what was asked of other agents, the
  commands you ran and the steps that failed keep every word, and every other
  step keeps its line.
- When you go from Persistent data to 30 days, nothing is erased for the next
  30 days, however old it is. Go back within that time and you lose nothing.
- Usage and costs are kept in both, even for an erased conversation.
- Your agents find and read what is kept, done and archived conversations
  included.
- If you had set delays or a mode before this choice existed, Boite picks the
  one that erases nothing sooner than you had asked for.
- [Compacting the context](context.md#compact-the-conversation) is something
  else: it changes what the agent reads during a task.
