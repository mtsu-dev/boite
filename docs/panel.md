# The right panel

Open the panel beside the conversation to inspect the files the agent
changed, run a review or watch a browser. Each conversation keeps its own
tabs. Files and Changes use its working folder, including its worktree if it
has one.

![Changes beside the conversation that added a signup form](images/panel-changes-desktop.png)

[See the same diff on a phone](images/panel-changes-phone.png).

## Open the panel

1. Press the panel icon at the right of the conversation header or use
   Ctrl+Alt+B. On a phone, tap Panels.
2. If the panel is empty, choose a card. With focus in the panel, you can
   also press the letter on the card. For example, B opens Browser.
3. To add a tab, press + in the tab strip. Type part of a name and press
   Enter to open the first match. A middle click closes a tab.
4. Drag the panel's left edge to resize it. The active tab stays in view
   even if you reverse the drag. Escape cancels a drag.
   Double-click the edge to reset the width to 420 px. Repeat to restore
   your previous width, even after reloading the page. From the keyboard,
   Tab to the edge: the arrows resize it and Home resets or restores the
   width the same way.
5. Hide the panel at the right end of the strip. Its tabs stay for the next
   time you open it.

The conversation list stays open beside the panel. In a narrow window, where
the list and the panel would leave the conversation too little room, the panel
lies over the conversation instead and stops above the message box, so the
text, the mode and Send stay in reach; click outside it to hide it. Maximized
there, it covers the whole conversation. When the window gets wider, the
conversation gets the added room and the panel keeps the width it showed;
double-click the edge to reset or restore the saved width.

Tabs are kept per conversation. The width is shared by every conversation on
this device. Settings, Keyboard lists the shortcuts that open the panel and
each surface.

## What each surface shows

![Panel choices with Design canvas enabled](images/panels.png)

[See the panel menu on a phone](images/phone/panels.png).

The choices depend on your permissions, enabled experiments and button
settings. A paired device can have fewer choices than the owner.

| Surface | What it shows |
| --- | --- |
| [Incidents](#incidents) | Incidents this conversation's agent created or resolved. Requires the Incidents experiment. |
| Changes | The working tree's changed files, or the files the agent changed in a folder without Git. Click one to see its diff. |
| Files | The working directory as a tree, with a Filter files field that searches the open folders (Escape clears it). If nothing matches, Search the whole project checks names in the working directory. It skips `.git`, `.boite` and `node_modules`. Choose Continue search after each 400 folders or Cancel to stop. It reads the folders again when a turn ends, so files the agent wrote appear; Refresh does it at any time. Press the folder name, Drafts for a draft, to read its whole path. |
| File | One file: a text editor, an image viewer, or a video or sound player. |
| Goal and todos | Goal and loop, Pull request watches, Agent tasks, Project todos. |
| Processes | The processes of this conversation ([task manager](task-manager.md)). The menu lists it once Customize shows it. |
| Browser | The browser the agent drives ([the agent's browser](browser.md)). |
| Preview | A local page the agent opened for you, in a tab named after the page. It opens by itself when the agent shares the page, and is not in the menu. |
| Device | Simulators, emulators and connected Android devices ([devices](devices.md)). |
| Screen | The game or program the agent runs now, live, with its mouse and keyboard when you take control ([devices](devices.md#the-screen-of-an-agent-on-boiteos)). In the menu once the agent ran one, on BoiteOS. |
| Design | Artboards and feedback pins when [Design canvas](design.md) is on. |
| Window | A desktop window an agent watches ([devices](devices.md)). It opens by itself when an agent starts watching, and is not in the menu. |
| Subagents | The conversation's subagents and workflow runs ([subagents](subagents.md)). |
| Messages | What the agents said to each other ([coordination](coordination.md)). |

The menu also opens Terminal in a drawer under the conversation and
Linked conversations in a dialog where you let other agents find and
message this conversation ([coordination](coordination.md)).

## Panel apps

In Nightly or Dev, turn on **Settings > Experiments > Panel apps** on the
machine that hosts the conversation. It starts off. Describe what you want
in a project conversation or to a [mochi](mochis.md), for example "Make me a
reading journal with one square per chapter and remember where I stopped."

The agent writes the app and opens a new tab. Ask for another app in the
same conversation to keep both. Close either tab and reopen it by name
from **+** or **Open a panel**. On a phone, use **Panels**.

Open **App details** to see which conversation maintains the app and what
it should do. **Pin to project** makes it available in the other conversations
of this project on the same machine. Everyone using that app shares its saved
state. An app of a mochi belongs to its own conversation and cannot be
pinned. Ask for changes in the original conversation. The tab reloads when
the agent publishes an edit. You can ask the agent to restore an earlier
version of the page and keep your progress.

An app can request a file of its project, or of the work folder of its mochi,
a public HTTPS address that returns JSON, or the status of its conversation.
Check the exact source in **App details** before choosing **Allow**. Anyone who
can use the app and the agent that maintains it can read approved data. Only
approve non-sensitive data.
The host checks approved sources even with the tab closed. **Revoke** stops
the checks and removes the current reading. Copies already saved by the
app or agent may remain. A paired phone can use an app but cannot grant access.

**Delete app** removes the page, its versions, saved state and sources.
Archiving the maintaining conversation hides its apps and pauses their
sources. Reopen that conversation to use or manage them again. Apps and
approvals stay with the original project and machine.
Turning off the experiment closes the tabs and stops the checks, keeping
the apps and their approvals for the next time you turn it on.

## Incidents

Turn on Incidents in Settings, Experiments on each machine you want to
include. Choose Incidents below Mochis or press Ctrl+K and search for
Incidents. On a phone, choose Incidents at the top of Conversations.

All projects lists reports from unarchived projects on connected machines. Each
row names its project. Two projects can both have an incident !1. Use the
project filter to focus on one, or open Incidents from a project's menu.

![Two projects with an incident numbered !1 and the selected report](images/incidents.png)

Use + and choose a project to report a problem. Filter by priority, tag or reporter.
Choose an incident to see who reported it, the machine and its history.
Choose Take it to work on it yourself. Choose Resolve and explain the fix.
The Resolved tab keeps the explanation and who fixed it. If the problem
returns, choose Reopen.

An agent that fixes an incident can name its pull request. The incident then
closes by itself when that pull request is merged into the default branch, also
when it was reported in another project of the machine. An agent can also send
a report to the project that can fix the problem. Agents never read the
incidents of another project. To keep each agent to its own project, open
Settings, General, What agents may do alone, and set Other conversations an
agent reaches to This project.

In a conversation, the Incidents panel shows only what its agent created
or resolved. Taking an incident or adding a note does not count. A resolution
still counts after someone reopens the incident. Select a row to read it on
the project page, or choose Project incidents to see the whole list.

![The agent created one incident and resolved another](images/incidents-agent.png)

Type ! and a number in a message to link to an incident, such as !12.
Select the link in the conversation to open its details. A [mochi
trigger](mochis.md#triggers) can watch the project for you.

[See all projects on a phone](images/phone/incidents.png).

## Changes and files

- If the conversation's folder is outside a Git repository, Changes lists the
  files this conversation's agent created, changed or deleted there, each with
  its diff against what the file held before the agent touched it. A file
  changed again after the agent's edits shows those edits alone, with a line
  saying so. Refresh checks the folder again, and lists Git's changes once the
  folder is a repository. A folder that the repository around it ignores counts
  as outside.
- The files of a new folder are listed one by one, each with its text. A new
  folder with more than 1,000 files stays one line, as does a folder that is a
  Git repository of its own, such as a submodule.
- When the conversation works in a subfolder of a repository, changes elsewhere
  in it are listed with `../` in front, without their diff: add the folder that
  holds them as a project to read it.
- A file that only became a program, or stopped being one (`chmod +x`), says so
  in place of a diff.
- The Changes tab draws additions in green and deletions in red. On a narrow
  panel it shows the list or one diff, with All changes, Previous file and
  Next file to move between them. A long diff shows its first 300 lines and
  a very long line its start, with a button under them to show the rest. A
  diff over 1 MB is cut short, with a line saying so. With more than 30
  changed files, each diff starts folded under its file's name, except the
  file you opened Changes on: click a name to open its diff.
- Review, in the Changes tab's bar, writes a request in the message box for
  the agent to review the uncommitted changes and list the problems it finds,
  without editing files. Add to it or send it as it is; on a phone the panel
  steps aside for the box.
- The panel never locks the repository: the agent's own git commands keep
  working while you read.
- A text file opens in an editor. Save with the Save button or your system's
  save shortcut. When the head is narrow, the file's name keeps its room: the
  file type hides and Save shows its icon only. Saving a file your account may
  not change, such as a system file, says so. A file cut short at its size
  limit opens read only, as does one in neither UTF-8 nor UTF-16, whose accents a
  save would lose; Download still gives the whole file as it is. When an agent
  or another program changed the file since you opened it, Save writes nothing
  and asks: Save mine, or Take the new one. An
  unsaved edit stays with its tab when you switch tabs or conversations, close
  the panel or restart the app, and closing the tab asks first.
- Markdown files open as rendered pages. Choose the pencil to edit the
  source or the eye to read the page. A read-only view lets you inspect
  the source without editing it. Choose Markdown and page side by side
  to see both. In a narrow panel the page appears below the source. The
  preview follows unsaved edits and scrolls with the source. A link to a
  line opens both views at that line.
- An image opens fitted to the panel; one smaller than the panel opens at its
  own size. The wheel zooms, a drag pans, and the
  bar has Fit and 1:1. A PDF up to 8 MB shows its pages, with a download link
  under them. Any other file shows its size and a download link.
- Syntax colors follow the file's extension. A text over 200,000 characters
  stays plain.

A finished turn that wrote files ends with a card listing them as New, Changed
or Deleted. A row opens the file in a File tab. In the desktop app on its own
machine, Show in folder opens your file manager with the file selected; it
never runs the file.

![A project README open as a rendered Markdown page](images/markdown.png)

[See the rendered page on a phone](images/markdown-phone.png).

## Tasks and pull requests

![Goal and todos with a project todo awaiting confirmation](images/panel-tasks-desktop.png)

The Goal and todos tab has four sections:

- Goal and loop: the [goal](goals.md) or loop running in this conversation.
- Pull request watches: the pull requests the agent asked Boite to watch.
  Boite reads each one on GitHub about once a minute and wakes the agent when
  a check fails, the checks pass, a review or comment lands, the branch
  conflicts or it leaves the merge queue unmerged. Stop watching ends it.
  If a check fails on the target branch, the watch identifies its commit
  and first failure separately.
- Agent tasks: the agent's own task list.
- Project todos: the project's list. Type in Add a todo to add one, up to
  2,000 characters; a longer one stays in the field with a line asking to shorten it. A
  card marked Awaiting you waits for your confirmation: press Confirm, or Move
  back to open. To remove a todo, open its More actions menu (or right-click
  or long-press it) and choose Remove this todo. Undo restores the text and
  status. Only you can remove a todo or mark it done.

## Point the agent at a page element

Preview comments is on by default, in Settings, General.

1. Open a Browser tab and choose Reference an element.
2. Click an element. A mention is added to your message at the cursor.
3. Write around it and send. Click a sent mention to show the element again.

A message holds at most 8 references. Escape cancels the selection. A draft
with references cannot be stashed or sent with /goal or /loop.

## Give the agent a file or a conversation

Drag a file tab, a row of the Files tree, a subagent of the Agents panel or a
conversation of the conversation list onto the message box. It adds a mention at the
cursor: `@docs/plan.md` for a file, `@` and the conversation's id then its
title in parentheses for a conversation. The agent reads the file or the conversation itself; nothing is
copied into your message.

Without a drag, open the row's or tab's menu and choose Add to message: a
right click, a long press on a phone, or the menu key (Shift+F10) on the
focused row. An open file also has an Add to message button in its bar. On a
phone the panel or the list closes and the message box shows the mention.

The conversation you are writing in is never offered. A file of another
machine's project cannot be added to this machine's message.

## Choose what the panel offers

- Settings, General, Workspace, The side panel opens on: Its menu, Files
  or Changes. It applies to a panel with no tab yet: a conversation that
  already has tabs reopens on the tab it showed last.
- Settings, Appearance, Buttons, Side panel menu hides surfaces you never use.
  A right click on a card of the empty panel, or on a surface's row of the
  menu, does the same, and the menu's last row,
  Customize, leads back there: the Side panel menu row is scrolled to and
  briefly outlined. A phone has no Buttons settings and no Customize row.
  Searching the menu for a hidden surface says it is hidden from the list,
  above the Customize row.

A hidden surface still opens from the command palette, its shortcut, or when
the agent opens it.

## The floating panel

In the desktop app, Float inside the app in the browser toolbar turns the
panel into a card over the conversation. Drag its top bar to move it and any
edge or corner to resize it. Return to panel puts it back. Pages keep their
forms and history through all of this. At phone width the card fills the
screen.

## On a phone

- At 720 px wide and below, the panel covers the chat. Chat or Back hides it
  without closing the agent's browser tabs.
- In a window under 981 px wide, the panel lies over the chat, and Escape
  hides it when the keyboard is not in a field.
- A reload keeps the tabs and starts with the panel closed.
- A paired phone offers Changes, Files, Subagents, Messages, Browser, Device,
  Screen and Window. Files are read only, with no Save. Goal and todos and Processes
  stay in the owner's app.

## Limits

- The panel only reads files inside the conversation's working directory. A
  path that leads outside, through a link or `..`, is refused.
- What an agent opens never takes the place where you are typing. Its tab is
  added with a dot, and on a phone it comes first in the panel's menu.
- Switching conversations keeps browser pages alive. Closing a tab, archiving
  the conversation or quitting the app releases them.
- The Linux app has no built-in browser for your own pages: it offers to open
  them in your system browser. The Browser tab still shows and controls the
  agent's pages.

## Going further

- [The agent's browser](browser.md): watch the agent's pages and take over.
- [Files and previews](files-and-previews.md): files and pages in the chat.
- [Terminal](terminal.md): a shell under the chat.
- [Task manager](task-manager.md): processes, CPU and memory.
- [Phone](phone.md): the app on a paired phone.
- See the technical reference on [panel](internals/panel.md)
